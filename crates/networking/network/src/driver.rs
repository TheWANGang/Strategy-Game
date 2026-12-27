//! The task behind a network. It keeps the connection to the signaling server, carries out
//! what the mesh decides, and makes the calls to the [`NetworkHandler`].

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crypto::peer_key::PeerId;
use mesh::{Attempt, AttemptId, Mesh, MeshHandler, PeerTable};
use peer::PeerAddress;
use signaling::{Client, ClientConfig, IncomingLink, Room, SignalingHandler};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::{Semaphore, oneshot};

use crate::connection::{self, Context, Ready, Role};
use crate::gate::Gate;
use crate::introduction::Conversation;
use crate::network::Shared;
use crate::{Error, NetworkHandler, PeerError, runtime};

/// How many callers can be there that have not said who they are.
const MAX_CALLERS: usize = 16;

/// The wait before connecting to the signaling server again. It doubles up to the second.
const REJOIN: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(30));

/// What the driver reacts to.
pub(crate) enum Event {
    Shutdown,

    /// The signaling server lists this peer.
    Joined(u64, Arc<Client>),
    /// From the signaling client with this number. Old ones are ignored.
    Signaling(u64, SignalingEvent),
    Mesh(MeshEvent),

    /// A task asks whether this peer may be connected to.
    Admits {
        peer: PeerId,
        reply: oneshot::Sender<bool>,
    },
    /// An attempt to answer a call begins. Dials are counted when they are made.
    Answering,
    /// An attempt has succeeded. The mesh now decides whether to use it.
    Ready {
        id: AttemptId,
        ready: Ready,
    },
    /// The last event of an attempt. Without a reason, nothing went wrong.
    Ended {
        id: AttemptId,
        peer: PeerAddress,
        reason: Option<PeerError>,
    },
}

/// What the mesh decides, and what becomes of it.
pub(crate) enum MeshEvent {
    Dial(Attempt),
    PeersWanted,
    Connected(PeerAddress, AttemptId),
    Disconnected(PeerAddress),
    TableChanged(Arc<PeerTable>),
}

/// Passes what the mesh says on to the driver.
pub(crate) struct FromMesh(pub UnboundedSender<Event>);

impl FromMesh {
    fn send(&self, event: MeshEvent) {
        let _ = self.0.send(Event::Mesh(event));
    }
}

impl MeshHandler for FromMesh {
    fn on_dial(&self, attempt: Attempt) {
        self.send(MeshEvent::Dial(attempt));
    }

    fn on_peers_wanted(&self) {
        self.send(MeshEvent::PeersWanted);
    }

    fn on_connected(&self, peer: PeerAddress, attempt: AttemptId) {
        self.send(MeshEvent::Connected(peer, attempt));
    }

    fn on_disconnected(&self, peer: PeerAddress) {
        self.send(MeshEvent::Disconnected(peer));
    }

    fn on_table_changed(&self, table: &Arc<PeerTable>) {
        self.send(MeshEvent::TableChanged(Arc::clone(table)));
    }
}

pub(crate) enum SignalingEvent {
    Peers(Vec<PeerAddress>),
    Call(IncomingLink),
    Error(signaling::Error),
    /// It could not connect, or is not connected any more.
    Closed(Option<signaling::Error>),
}

/// Passes what the signaling client reports on to the driver.
struct FromSignaling(u64, UnboundedSender<Event>);

impl FromSignaling {
    fn send(&self, event: SignalingEvent) {
        let _ = self.1.send(Event::Signaling(self.0, event));
    }
}

impl SignalingHandler for FromSignaling {
    fn on_incoming_link(&self, link: IncomingLink) {
        self.send(SignalingEvent::Call(link));
    }

    fn on_peer_list(&self, _: &Room, peers: Vec<PeerAddress>) {
        self.send(SignalingEvent::Peers(peers));
    }

    fn on_error(&self, error: signaling::Error) {
        self.send(SignalingEvent::Error(error));
    }

    fn on_close(&self) {
        self.send(SignalingEvent::Closed(None));
    }
}

pub(crate) struct Driver {
    context: Arc<Context>,
    shared: Arc<Shared>,
    mesh: Mesh,
    handler: Box<dyn NetworkHandler>,
    /// Attempts that succeeded, until the mesh uses them.
    ready: HashMap<AttemptId, Ready>,
    up: HashMap<PeerAddress, Arc<Gate>>,
    /// How many attempts have not ended.
    running: usize,
    callers: Arc<Semaphore>,
    signaling: ClientConfig,
    client: Option<Arc<Client>>,
    /// Number of the latest signaling client.
    joins: u64,
    /// How many times in a row it could not be used.
    failed_joins: u32,
}

impl Driver {
    pub fn new(
        context: Arc<Context>,
        shared: Arc<Shared>,
        mesh: Mesh,
        handler: Box<dyn NetworkHandler>,
        signaling: ClientConfig,
    ) -> Self {
        Self {
            context,
            shared,
            mesh,
            handler,
            ready: HashMap::new(),
            up: HashMap::new(),
            running: 0,
            callers: Arc::new(Semaphore::new(MAX_CALLERS)),
            signaling,
            client: None,
            joins: 0,
            failed_joins: 0,
        }
    }

    /// Run until the network is closed, and everything in it.
    pub async fn run(mut self, mut queue: UnboundedReceiver<Event>) {
        self.join(Duration::ZERO);
        // The driver holds a sender, so the queue does not end.
        while let Some(event) = queue.recv().await {
            if matches!(event, Event::Shutdown) {
                break;
            }
            self.on_event(event);
        }

        // This also asks every connection to close. All that the mesh had to say is then in
        // the queue.
        self.mesh.close().await;
        if let Some(client) = self.client.take() {
            client.close().await;
        }
        loop {
            let event = match queue.try_recv() {
                Ok(event) => event,
                Err(_) if self.running == 0 => break,
                Err(_) => match queue.recv().await {
                    Some(event) => event,
                    None => break,
                },
            };
            match event {
                Event::Mesh(MeshEvent::Disconnected(peer)) => self.disconnect(peer),
                Event::Answering => self.running += 1,
                Event::Ended { .. } => self.running -= 1,
                // Whoever waits for an answer sees that there will be none.
                _ => {}
            }
        }
    }

    fn on_event(&mut self, event: Event) {
        match event {
            // Handled by the caller.
            Event::Shutdown => {}
            Event::Joined(number, client) => {
                if number == self.joins {
                    self.failed_joins = 0;
                    self.client = Some(client);
                    self.context.mesh.set_online(true);
                    self.handler.on_signaling(true);
                }
            }
            Event::Signaling(number, event) => {
                if number == self.joins {
                    self.on_signaling(event);
                }
            }
            Event::Mesh(event) => self.on_mesh(event),
            Event::Admits { peer, reply } => {
                let _ = reply.send(self.handler.admits(peer));
            }
            Event::Answering => self.running += 1,
            Event::Ready { id, ready } => drop(self.ready.insert(id, ready)),
            Event::Ended { id, peer, reason } => {
                self.running -= 1;
                self.ready.remove(&id);
                if let Some(reason) = reason {
                    self.handler.on_error(Error::Peer { peer, reason });
                }
            }
        }
    }

    // Signaling

    /// Connect to the signaling server after a while.
    fn join(&mut self, wait: Duration) {
        self.joins += 1;
        let number = self.joins;
        let events = self.context.events.clone();
        let config = self.signaling.clone();
        let room = self.context.room.clone();
        runtime::spawn(async move {
            let join = async {
                runtime::sleep(wait).await;
                let handler = FromSignaling(number, events.clone());
                let client = Client::connect(&config, handler).await?;
                client.advertise(&room).await?;
                Ok(client)
            };
            let event = tokio::select! {
                joined = join => match joined {
                    Ok(client) => Event::Joined(number, Arc::new(client)),
                    Err(error) => {
                        Event::Signaling(number, SignalingEvent::Closed(Some(error)))
                    }
                },
                // The network is closed.
                () = events.closed() => return,
            };
            let _ = events.send(event);
        });
    }

    fn on_signaling(&mut self, event: SignalingEvent) {
        match event {
            SignalingEvent::Peers(peers) => self.context.mesh.set_peers(peers),
            SignalingEvent::Call(link) => {
                // Without a permit, dropping the link rejects it.
                if let Ok(permit) = Arc::clone(&self.callers).try_acquire_owned()
                    && let Ok(talk) = Conversation::accept(link)
                {
                    let context = Arc::clone(&self.context);
                    runtime::spawn(connection::answer(context, talk, permit));
                }
            }
            SignalingEvent::Error(error) => {
                let unlisted = matches!(error, signaling::Error::Rejected { .. });
                self.handler.on_error(Error::Signaling(error));
                if unlisted {
                    self.rejoin();
                }
            }
            SignalingEvent::Closed(error) => {
                if let Some(error) = error {
                    self.handler.on_error(Error::Signaling(error));
                }
                self.rejoin();
            }
        }
    }

    fn rejoin(&mut self) {
        if self.client.take().is_some() {
            self.context.mesh.set_online(false);
            self.handler.on_signaling(false);
        }
        let (first, last) = REJOIN;
        let wait = first.saturating_mul(2u32.saturating_pow(self.failed_joins));
        self.failed_joins += 1;
        self.join(wait.min(last));
    }

    // The mesh

    fn on_mesh(&mut self, event: MeshEvent) {
        match event {
            MeshEvent::Dial(attempt) => self.dial(attempt),
            MeshEvent::PeersWanted => {
                if let Some(client) = &self.client {
                    // If the connection is gone, that is reported too.
                    let _ = client.request_peers(&self.context.room);
                }
            }
            MeshEvent::Connected(peer, id) => self.connect(peer, id),
            MeshEvent::Disconnected(peer) => self.disconnect(peer),
            MeshEvent::TableChanged(table) => self.handler.on_table_changed(&table),
        }
    }

    fn dial(&mut self, attempt: Attempt) {
        // Without a client, the attempt fails, and the mesh tries again later.
        if let Some(client) = &self.client {
            let role = Role::Caller(Arc::clone(client));
            let context = Arc::clone(&self.context);
            self.running += 1;
            runtime::spawn(connection::run(context, attempt, role));
        }
    }

    fn connect(&mut self, peer: PeerAddress, id: AttemptId) {
        // If it has ended already, the mesh is about to say so too.
        if let Some(Ready { gate, channels }) = self.ready.remove(&id) {
            self.shared.connect(peer, channels);
            gate.open(peer, || self.handler.on_connected(peer));
            self.up.insert(peer, gate);
        }
    }

    fn disconnect(&mut self, peer: PeerAddress) {
        if let Some(gate) = self.up.remove(&peer) {
            self.shared.disconnect(peer);
            gate.close();
            self.handler.on_disconnected(peer);
        }
    }
}
