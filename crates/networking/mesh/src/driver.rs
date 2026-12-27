//! The task behind a mesh. It tells the [`Controller`] what happens, does what it asks for,
//! and makes the calls to the [`MeshHandler`].

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use signaling::{Client, ClientConfig, IncomingLink, PeerAddress, Room, SignalingHandler};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::{Semaphore, oneshot};
use transport_rtc::DataChannel;
use web_time::Instant;

use crate::connection::{self, Attempt, Channels, Context, Role, Waiting};
use crate::controller::{Action, AttemptId, Controller, Refusal};
use crate::gate::Gate;
use crate::introduction::Conversation;
use crate::mesh::Shared;
use crate::record::Record;
use crate::wire::{self, Received};
use crate::{Error, MeshHandler, PeerError, Topology, runtime};

/// How many callers can be there that have not said who they are.
const MAX_CALLERS: usize = 16;

/// The wait before connecting to the signaling server again. It doubles up to the second.
const REJOIN: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(30));

/// What the driver reacts to.
pub(crate) enum Event {
    SetTopology(Topology),
    Shutdown,

    /// The signaling server lists this peer.
    Joined(u64, Arc<Client>),
    /// From the signaling client with this number. Old ones are ignored.
    Signaling(u64, SignalingEvent),

    /// Somebody calls, and says who it is.
    Called {
        from: PeerAddress,
        reply: oneshot::Sender<Result<Attempt, Refusal>>,
    },
    /// The other peer has proven who it is, and every channel is open.
    Proven {
        id: AttemptId,
        channels: Channels,
    },
    /// The last event of an attempt. Without a reason, the driver ended it.
    Ended {
        id: AttemptId,
        reason: Option<PeerError>,
    },
    Message {
        id: AttemptId,
        message: Bytes,
        waiting: Waiting,
    },
    Writable {
        id: AttemptId,
    },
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

/// The driver's side of an attempt.
struct Line {
    peer: PeerAddress,
    gate: Arc<Gate>,
    /// Dropped to end the attempt.
    cancel: Option<oneshot::Sender<()>>,
    /// Once the other peer has proven who it is.
    channels: Option<Channels>,
    /// Messages from before that.
    early: Vec<(Bytes, Waiting)>,
    /// Whether the buffer of the mesh's own channel is full.
    blocked: bool,
}

pub(crate) struct Driver {
    context: Arc<Context>,
    shared: Arc<Shared>,
    controller: Controller,
    handler: Box<dyn MeshHandler>,
    started: Instant,
    /// Each until its task has ended.
    lines: HashMap<AttemptId, Line>,
    /// Which attempt is the connection to a peer.
    up: HashMap<PeerAddress, AttemptId>,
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
        controller: Controller,
        handler: Box<dyn MeshHandler>,
        signaling: ClientConfig,
    ) -> Self {
        Self {
            context,
            shared,
            controller,
            handler,
            started: Instant::now(),
            lines: HashMap::new(),
            up: HashMap::new(),
            callers: Arc::new(Semaphore::new(MAX_CALLERS)),
            signaling,
            client: None,
            joins: 0,
            failed_joins: 0,
        }
    }

    /// Run until the mesh is closed, and everything in it.
    pub async fn run(mut self, mut queue: UnboundedReceiver<Event>) {
        self.join(Duration::ZERO);
        loop {
            let now = self.now();
            let wait = self.controller.next_tick(now).saturating_sub(now);
            tokio::select! {
                // The driver holds a sender, so the queue does not end.
                Some(event) = queue.recv() => {
                    if matches!(event, Event::Shutdown) {
                        break;
                    }
                    self.on_event(event);
                }
                () = runtime::sleep(wait) => self.controller.tick(self.now()),
            }
            self.act();
        }

        for (peer, id) in std::mem::take(&mut self.up) {
            self.disconnect(peer, id);
        }
        for line in self.lines.values_mut() {
            line.cancel = None;
        }
        if let Some(client) = self.client.take() {
            client.close().await;
        }
        while !self.lines.is_empty() {
            if let Some(Event::Ended { id, .. }) = queue.recv().await {
                self.lines.remove(&id);
            }
        }
    }

    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    fn on_event(&mut self, event: Event) {
        let now = self.now();
        match event {
            // Handled by the caller.
            Event::Shutdown => {}
            Event::SetTopology(topology) => self.controller.set_topology(topology, now),
            Event::Joined(number, client) => {
                if number == self.joins {
                    self.failed_joins = 0;
                    self.client = Some(client);
                    self.controller.on_signaling(true, now);
                    self.handler.on_signaling(true);
                }
            }
            Event::Signaling(number, event) => {
                if number == self.joins {
                    self.on_signaling(event);
                }
            }
            Event::Called { from, reply } => {
                let attempt = if self.handler.admits(from.peer) {
                    self.controller.on_call(from, now)
                } else {
                    Err(Refusal::NotWelcome)
                };
                // If the caller is gone, the attempt runs out of time.
                let _ = reply.send(attempt.map(|id| self.open_line(id, from)));
            }
            Event::Proven { id, channels } => self.on_proven(id, channels),
            Event::Ended { id, reason } => {
                self.controller.on_ended(id, now);
                // While the line is still there, as it can be a connection.
                self.act();
                if let Some(line) = self.lines.remove(&id)
                    && let Some(reason) = reason
                {
                    self.report(line.peer, reason);
                }
            }
            Event::Message {
                id,
                message,
                waiting,
            } => {
                let Some(line) = self.lines.get_mut(&id) else {
                    return;
                };
                if line.channels.is_none() {
                    line.early.push((message, waiting));
                    return;
                }
                self.on_message(id, message);
            }
            Event::Writable { id } => {
                if let Some(line) = self.lines.get_mut(&id) {
                    line.blocked = false;
                }
            }
        }
    }

    fn report(&self, peer: PeerAddress, reason: PeerError) {
        self.handler.on_error(Error::Peer { peer, reason });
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
                // The mesh is closed.
                () = events.closed() => return,
            };
            let _ = events.send(event);
        });
    }

    fn on_signaling(&mut self, event: SignalingEvent) {
        match event {
            SignalingEvent::Peers(peers) => {
                let now = self.now();
                self.controller.on_peer_list(&peers, now);
            }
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
            let now = self.now();
            self.controller.on_signaling(false, now);
            self.handler.on_signaling(false);
        }
        let (first, last) = REJOIN;
        let wait = first.saturating_mul(2u32.saturating_pow(self.failed_joins));
        self.failed_joins += 1;
        self.join(wait.min(last));
    }

    // Connections

    fn open_line(&mut self, id: AttemptId, peer: PeerAddress) -> Attempt {
        let gate = Arc::new(Gate::new(Arc::clone(&self.context.handlers)));
        let (cancel, cancelled) = oneshot::channel();
        self.lines.insert(
            id,
            Line {
                peer,
                gate: Arc::clone(&gate),
                cancel: Some(cancel),
                channels: None,
                early: Vec::new(),
                blocked: false,
            },
        );
        Attempt {
            id,
            peer,
            gate,
            cancelled,
        }
    }

    fn dial(&mut self, id: AttemptId, to: PeerAddress) {
        let attempt = self.open_line(id, to);
        let context = Arc::clone(&self.context);
        let reason = match &self.client {
            _ if !self.handler.admits(to.peer) => PeerError::NotAdmitted,
            Some(client) => {
                let role = Role::Caller(Arc::clone(client));
                runtime::spawn(connection::run(context, attempt, role));
                return;
            }
            None => PeerError::Signaling(signaling::Error::Closed),
        };
        let reason = Some(reason);
        let _ = context.events.send(Event::Ended { id, reason });
    }

    fn on_proven(&mut self, id: AttemptId, channels: Channels) {
        let now = self.now();
        let Some(line) = self.lines.get_mut(&id).filter(|line| line.cancel.is_some()) else {
            return;
        };
        let peer = line.peer;
        if !self.handler.admits(peer.peer) {
            line.cancel = None;
            self.controller.on_ended(id, now);
            self.report(peer, PeerError::NotAdmitted);
            return;
        }
        line.channels = Some(channels);
        let early = std::mem::take(&mut line.early);
        self.controller.on_proven(id, now);
        for (message, _) in early {
            self.on_message(id, message);
        }
    }

    /// A message on the mesh's own channel, from a peer that has proven who it is.
    fn on_message(&mut self, id: AttemptId, message: Bytes) {
        let now = self.now();
        let controller = &self.controller;
        let wants = |author, version| controller.wants(id, author, version);
        let result = match wire::decode(message, wants) {
            Ok(Some(Received::Record(record))) => {
                match Record::verify(record, &self.context.room) {
                    Some(record) => {
                        self.controller.on_record(id, &Arc::new(record), now);
                        Ok(())
                    }
                    // Whoever passes such a record on should have noticed.
                    None => Err("a record is not signed by its author"),
                }
            }
            Ok(Some(Received::TableRequest(known))) => {
                self.controller.on_table_request(id, &known);
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(reason) => Err(reason),
        };
        if let Err(reason) = result
            && let Some(line) = self.lines.get_mut(&id)
            && line.cancel.take().is_some()
        {
            let peer = line.peer;
            self.controller.on_ended(id, now);
            self.report(peer, PeerError::Protocol(reason));
        }
    }

    // What the controller asks for

    fn act(&mut self) {
        let actions = self.controller.take_actions();
        if !actions.is_empty() {
            self.shared.set_table(self.controller.view());
        }
        for action in actions {
            match action {
                Action::Dial { attempt, to } => self.dial(attempt, to),
                Action::Close { attempt } => {
                    if let Some(line) = self.lines.get_mut(&attempt) {
                        line.cancel = None;
                    }
                }
                Action::Up { attempt, peer } => self.connect(peer, attempt),
                Action::Down { peer } => {
                    if let Some(id) = self.up.remove(&peer) {
                        self.disconnect(peer, id);
                    }
                }
                Action::RequestPeers => {
                    if let Some(client) = &self.client {
                        // If the connection is gone, that is reported too.
                        let _ = client.request_peers(&self.context.room);
                    }
                }
                Action::TableChanged => self.handler.on_table_changed(self.controller.view()),
            }
        }
        self.send();
    }

    fn connect(&mut self, peer: PeerAddress, id: AttemptId) {
        let Some(line) = self.lines.get(&id) else {
            return;
        };
        let Some(channels) = &line.channels else {
            return;
        };
        self.up.insert(peer, id);
        self.shared.connect(peer, channels.others.clone());
        line.gate.open(peer, || self.handler.on_connected(peer));
    }

    fn disconnect(&self, peer: PeerAddress, id: AttemptId) {
        self.shared.disconnect(peer);
        if let Some(line) = self.lines.get(&id) {
            line.gate.close();
        }
        self.handler.on_disconnected(peer);
    }

    /// Send what the controller has for each connection, as far as there is room.
    fn send(&mut self) {
        for id in self.up.values() {
            let Some(line) = self.lines.get_mut(id) else {
                continue;
            };
            let Some(channels) = &line.channels else {
                continue;
            };
            while !line.blocked
                && let Some(message) = self.controller.next_message(*id)
            {
                match channels.mesh.send(wire::encode(&message)) {
                    Ok(()) => {}
                    Err(transport_rtc::Error::BufferFull) => {
                        self.controller.put_back(*id, &message);
                        line.blocked = true;
                    }
                    // The connection is about to end.
                    Err(_) => break,
                }
            }
        }
    }
}
