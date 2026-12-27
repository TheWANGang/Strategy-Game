//! The task behind a client. It has all the state, and makes every handler call.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bytes::Bytes;
use crypto::peer_key::{Audience, Nonce, PeerKey};
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use signaling_protocol::prost::Message;
use signaling_protocol::v1;
use signaling_protocol::v1::client_message::Body;
use signaling_protocol::v1::server_message::Body as Received;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;
use transport_ws::{MaybeSend, MaybeSync, Socket};

use crate::client::Outbound;
use crate::types::{from_wire, to_wire};
use crate::{
    ClientConfig, CloseCause, CloseReason, Error, IncomingLink, Link, LinkHandler, PeerAddress,
    RejectReason, Result, Room, SignalingHandler, runtime,
};

/// How many messages can wait for an incoming link to be accepted. More close it.
const MAX_EARLY_MESSAGES: usize = 64;

/// The client does not renew more often than this, whatever the server says.
const MIN_RENEWAL: Duration = Duration::from_millis(100);

/// What the driver reacts to, in the order it happened.
pub enum Event {
    Message(Bytes),
    SocketError(transport_ws::Error),
    SocketClosed,
    Command(Command),
}

/// From a [`Client`](crate::Client) or a [`Link`].
pub enum Command {
    Advertise {
        room: Room,
        reply: oneshot::Sender<Result<()>>,
    },
    Dial {
        room: Room,
        address: PeerAddress,
        handler: Box<dyn LinkHandler>,
        reply: oneshot::Sender<Result<Link>>,
    },
    Accept {
        id: u64,
        handler: Box<dyn LinkHandler>,
    },
    CloseLink {
        id: u64,
        reason: Option<String>,
    },
    Shutdown,
}

/// A time that has come.
enum Due {
    /// The advert has not changed since it had this turn.
    Advert {
        room: Room,
        turn: u64,
    },
    Dial {
        nonce: u64,
    },
}

trait Timer: Future<Output = Due> + MaybeSend {}
impl<T: Future<Output = Due> + MaybeSend> Timer for T {}

struct Advert {
    /// Goes up with each request and answer, so that old timers can be told apart.
    turn: u64,
    /// Whether the server has yet to answer.
    pending: bool,
    /// Whether the server ever accepted it.
    accepted: bool,
    waiting: Vec<oneshot::Sender<Result<()>>>,
}

struct Dial {
    handler: Box<dyn LinkHandler>,
    reply: oneshot::Sender<Result<Link>>,
}

struct LinkState {
    open: Arc<AtomicBool>,
    stage: Stage,
}

enum Stage {
    /// Waits to be accepted here.
    Incoming {
        early: Vec<Bytes>,
        /// Set if the link closed in the meantime.
        closed: Option<CloseReason>,
    },
    Active(Box<dyn LinkHandler>),
}

/// Whether the connection goes on.
enum Next {
    Continue,
    /// This side ends it. Links are told the cause.
    Close(CloseCause),
    /// It has ended.
    Closed,
}

pub struct Driver<S> {
    key: Arc<PeerKey>,
    address: PeerAddress,
    host: String,
    reply_timeout: Duration,
    socket: Arc<S>,
    /// For new links.
    events: UnboundedSender<Event>,
    handler: Box<dyn SignalingHandler>,
    adverts: HashMap<Room, Advert>,
    dials: HashMap<u64, Dial>,
    last_nonce: u64,
    links: HashMap<u64, LinkState>,
    timers: FuturesUnordered<Pin<Box<dyn Timer>>>,
}

impl<S: Socket + MaybeSend + MaybeSync + 'static> Driver<S> {
    pub fn new(
        config: &ClientConfig,
        host: String,
        socket: Arc<S>,
        events: UnboundedSender<Event>,
        handler: Box<dyn SignalingHandler>,
    ) -> Self {
        Self {
            key: Arc::clone(&config.key),
            address: PeerAddress {
                peer: config.key.id(),
                session: config.session,
            },
            host,
            reply_timeout: config.reply_timeout,
            socket,
            events,
            handler,
            adverts: HashMap::new(),
            dials: HashMap::new(),
            last_nonce: 0,
            links: HashMap::new(),
            timers: FuturesUnordered::new(),
        }
    }

    /// Run until the connection has closed and every handler has had its last call.
    pub async fn run(mut self, mut queue: UnboundedReceiver<Event>) {
        let (cause, connected) = loop {
            let next = tokio::select! {
                // The driver holds a sender, so the queue does not end.
                Some(event) = queue.recv() => self.on_event(event),
                Some(due) = self.timers.next() => self.on_due(due),
            };
            match next {
                Next::Continue => {}
                Next::Close(cause) => break (cause, true),
                Next::Closed => break (CloseCause::Disconnected, false),
            }
        };

        for (_, link) in self.links.drain() {
            link.open.store(false, Ordering::SeqCst);
            if let Stage::Active(handler) = link.stage {
                handler.on_close(cause.into());
            }
        }
        for (_, dial) in self.dials.drain() {
            let _ = dial.reply.send(Err(Error::Closed));
        }
        for (_, advert) in self.adverts.drain() {
            for waiting in advert.waiting {
                let _ = waiting.send(Err(Error::Closed));
            }
        }
        if connected {
            self.socket.close().await;
        }
        // A link may have been accepted just now. Other requests fail as their reply is
        // dropped.
        queue.close();
        while let Ok(event) = queue.try_recv() {
            if let Event::Command(Command::Accept { handler, .. }) = event {
                handler.on_close(cause.into());
            }
        }
        self.handler.on_close();
    }

    fn on_event(&mut self, event: Event) -> Next {
        match event {
            Event::Message(bytes) => {
                if let Err(error) = self.on_message(bytes) {
                    self.handler.on_error(error);
                }
            }
            Event::SocketError(error) => self.handler.on_error(error.into()),
            Event::SocketClosed => return Next::Closed,
            Event::Command(Command::Advertise { room, reply }) => self.advertise(room, reply),
            Event::Command(Command::Dial {
                room,
                address,
                handler,
                reply,
            }) => self.dial(&room, address, Dial { handler, reply }),
            Event::Command(Command::Accept { id, handler }) => self.accept(id, handler),
            Event::Command(Command::CloseLink { id, reason }) => self.close_link(id, reason),
            Event::Command(Command::Shutdown) => return Next::Close(CloseCause::Local),
        }
        Next::Continue
    }

    fn on_message(&mut self, bytes: Bytes) -> Result<()> {
        let message =
            v1::ServerMessage::decode(bytes).map_err(|error| Error::Protocol(error.to_string()))?;
        match message.body {
            Some(Received::Challenge(challenge)) => self.on_challenge(&challenge),
            Some(Received::Advertised(accepted)) => self.on_advertised(&accepted),
            Some(Received::AdvertiseRejected(rejected)) => self.on_rejected(&rejected),
            Some(Received::PeerList(list)) => self.on_peer_list(list),
            Some(Received::Dialed(dialed)) => self.on_dialed(&dialed),
            Some(Received::DialFailed(failed)) => {
                self.on_dial_failed(&failed);
                Ok(())
            }
            Some(Received::IncomingLink(incoming)) => self.on_incoming_link(&incoming),
            Some(Received::LinkMessage(message)) => {
                self.on_link_message(message);
                Ok(())
            }
            Some(Received::LinkClosed(closed)) => {
                self.on_link_closed(closed);
                Ok(())
            }
            // A kind of message this version does not know.
            None => Ok(()),
        }
    }

    // Advertising

    fn advertise(&mut self, room: Room, reply: oneshot::Sender<Result<()>>) {
        if let Some(advert) = self.adverts.get_mut(&room) {
            if advert.accepted {
                let _ = reply.send(Ok(()));
            } else {
                advert.waiting.push(reply);
            }
            return;
        }
        if let Err(error) = self.send_advert(&room) {
            let _ = reply.send(Err(error));
            return;
        }
        self.adverts.insert(
            room.clone(),
            Advert {
                turn: 0,
                pending: true,
                accepted: false,
                waiting: vec![reply],
            },
        );
        self.after(self.reply_timeout, Due::Advert { room, turn: 0 });
    }

    fn send_advert(&self, room: &Room) -> Result<()> {
        self.send(Body::Advertise(v1::Advertise {
            room: room.as_str().into(),
            address: Some(to_wire(self.address)),
        }))
    }

    fn on_challenge(&mut self, challenge: &v1::Challenge) -> Result<()> {
        let room = Room::new(&*challenge.room).map_err(|_| invalid("room"))?;
        // Nobody gets a proof that this peer did not start asking for.
        if !self.adverts.get(&room).is_some_and(|advert| advert.pending) {
            return Err(Error::Protocol("unexpected challenge".into()));
        }
        let nonce =
            <[u8; Nonce::BYTES]>::try_from(&challenge.nonce[..]).map_err(|_| invalid("nonce"))?;
        let audience = Audience::Server {
            host: self.host.clone(),
        };
        let proof = self.key.prove(&Nonce::from_bytes(nonce), &audience);
        // If this fails, the advert gets no answer and times out.
        let _ = self.send(Body::Prove(v1::Prove {
            room: challenge.room.clone(),
            proof: proof.to_bytes().to_vec().into(),
        }));
        Ok(())
    }

    fn on_advertised(&mut self, accepted: &v1::Advertised) -> Result<()> {
        let room = Room::new(&*accepted.room).map_err(|_| invalid("room"))?;
        let Some(advert) = self.adverts.get_mut(&room).filter(|advert| advert.pending) else {
            return Ok(());
        };
        advert.turn += 1;
        advert.pending = false;
        advert.accepted = true;
        for waiting in advert.waiting.drain(..) {
            let _ = waiting.send(Ok(()));
        }
        // Early enough that the peer stays listed while the server answers.
        let turn = advert.turn;
        let renewal = millis(accepted.ttl_ms) * 3 / 4;
        self.after(renewal.max(MIN_RENEWAL), Due::Advert { room, turn });
        Ok(())
    }

    fn on_rejected(&mut self, rejected: &v1::AdvertiseRejected) -> Result<()> {
        use v1::AdvertiseRejectReason as Reason;

        let room = Room::new(&*rejected.room).map_err(|_| invalid("room"))?;
        let Some(advert) = self.adverts.remove(&room) else {
            return Ok(());
        };
        let reason = match rejected.reason() {
            Reason::BadProof => RejectReason::BadProof,
            Reason::RoomFull => RejectReason::RoomFull,
            Reason::Invalid => RejectReason::Invalid,
            Reason::Limited => RejectReason::Limited,
            Reason::Unspecified => RejectReason::Unknown,
        };
        let error = Error::Rejected { room, reason };
        let mut told = false;
        for waiting in advert.waiting {
            told |= waiting.send(Err(error.clone())).is_ok();
        }
        if !told {
            self.handler.on_error(error);
        }
        Ok(())
    }

    fn on_advert_due(&mut self, room: Room, turn: u64) -> Next {
        let Some(advert) = self
            .adverts
            .get_mut(&room)
            .filter(|advert| advert.turn == turn)
        else {
            return Next::Continue;
        };
        if !advert.pending {
            advert.pending = true;
            advert.turn += 1;
            let turn = advert.turn;
            // If this fails, there is no answer and it times out.
            let _ = self.send_advert(&room);
            self.after(self.reply_timeout, Due::Advert { room, turn });
            return Next::Continue;
        }
        if advert.accepted {
            // The server used to answer, so the connection is dead.
            self.handler.on_error(Error::TimedOut);
            return Next::Close(CloseCause::Disconnected);
        }
        if let Some(advert) = self.adverts.remove(&room) {
            for waiting in advert.waiting {
                let _ = waiting.send(Err(Error::TimedOut));
            }
        }
        Next::Continue
    }

    // Peers

    fn on_peer_list(&mut self, list: v1::PeerList) -> Result<()> {
        let room = Room::new(list.room).map_err(|_| invalid("room"))?;
        let count = list.peers.len();
        let peers: Vec<PeerAddress> = list
            .peers
            .into_iter()
            .filter_map(|peer| from_wire(&peer).ok())
            .collect();
        let all_valid = peers.len() == count;
        self.handler.on_peer_list(&room, peers);
        if all_valid {
            Ok(())
        } else {
            Err(invalid("peer id in a list"))
        }
    }

    // Links

    fn dial(&mut self, room: &Room, address: PeerAddress, dial: Dial) {
        self.last_nonce += 1;
        let nonce = self.last_nonce;
        let sent = self.send(Body::Dial(v1::Dial {
            nonce,
            room: room.as_str().into(),
            address: Some(to_wire(address)),
        }));
        if let Err(error) = sent {
            let _ = dial.reply.send(Err(error));
            return;
        }
        self.dials.insert(nonce, dial);
        self.after(self.reply_timeout, Due::Dial { nonce });
    }

    fn on_dialed(&mut self, dialed: &v1::Dialed) -> Result<()> {
        let id = dialed.link_id;
        let Some(dial) = self.dials.remove(&dialed.nonce) else {
            // It took too long.
            self.send_close(id, None);
            return Ok(());
        };
        let Some(link) = self.add_link(id, dialed.ttl_ms, Stage::Active(dial.handler)) else {
            let error = invalid("link id");
            let _ = dial.reply.send(Err(error.clone()));
            return Err(error);
        };
        if dial.reply.send(Ok(link)).is_err() {
            // Nobody waits for it any more, so the handler is not told either.
            self.links.remove(&id);
            self.send_close(id, None);
        }
        Ok(())
    }

    fn on_dial_failed(&mut self, failed: &v1::DialFailed) {
        if let Some(dial) = self.dials.remove(&failed.nonce) {
            let error = match failed.reason() {
                v1::DialFailReason::Limited => Error::Limited,
                _ => Error::Inaccessible,
            };
            let _ = dial.reply.send(Err(error));
        }
    }

    fn on_incoming_link(&mut self, incoming: &v1::IncomingLink) -> Result<()> {
        let room = Room::new(&*incoming.room).map_err(|_| invalid("room"))?;
        let stage = Stage::Incoming {
            early: Vec::new(),
            closed: None,
        };
        let link = self
            .add_link(incoming.link_id, incoming.ttl_ms, stage)
            .ok_or_else(|| invalid("link id"))?;
        self.handler.on_incoming_link(IncomingLink { link, room });
        Ok(())
    }

    /// Nothing if the id is in use.
    fn add_link(&mut self, id: u64, ttl_ms: u32, stage: Stage) -> Option<Link> {
        let Entry::Vacant(entry) = self.links.entry(id) else {
            return None;
        };
        let open = Arc::new(AtomicBool::new(true));
        entry.insert(LinkState {
            open: Arc::clone(&open),
            stage,
        });
        let outbound: Arc<dyn Outbound> = self.socket.clone();
        Some(Link {
            id,
            lifetime: millis(ttl_ms),
            open,
            outbound,
            events: self.events.clone(),
        })
    }

    fn accept(&mut self, id: u64, handler: Box<dyn LinkHandler>) {
        let Some(link) = self.links.get_mut(&id) else {
            return;
        };
        let Stage::Incoming { early, closed } = &mut link.stage else {
            return;
        };
        for payload in early.drain(..) {
            handler.on_message(payload);
        }
        if let Some(reason) = closed.take() {
            self.links.remove(&id);
            handler.on_close(reason);
        } else {
            link.stage = Stage::Active(handler);
        }
    }

    fn on_link_message(&mut self, message: v1::LinkMessage) {
        let id = message.link_id;
        let Some(link) = self.links.get_mut(&id) else {
            return;
        };
        match &mut link.stage {
            Stage::Active(handler) => handler.on_message(message.payload),
            Stage::Incoming {
                closed: Some(_), ..
            } => {}
            Stage::Incoming { early, closed } => {
                if early.len() < MAX_EARLY_MESSAGES {
                    early.push(message.payload);
                    return;
                }
                *closed = Some(CloseCause::Limit.into());
                link.open.store(false, Ordering::SeqCst);
                self.send_close(id, Some("too many messages before accepting".into()));
            }
        }
    }

    fn on_link_closed(&mut self, message: v1::LinkClosed) {
        use v1::LinkCloseCause as Cause;

        let cause = match message.cause() {
            Cause::Peer => CloseCause::Peer,
            Cause::Expired => CloseCause::Expired,
            Cause::Limit => CloseCause::Limit,
            Cause::PeerGone => CloseCause::PeerGone,
            Cause::Unspecified => CloseCause::Unknown,
        };
        let reason = CloseReason {
            cause,
            message: message.reason,
        };
        let Entry::Occupied(mut link) = self.links.entry(message.link_id) else {
            return;
        };
        link.get().open.store(false, Ordering::SeqCst);
        // An incoming link stays until its owner accepts or drops it.
        if let Stage::Incoming { closed, .. } = &mut link.get_mut().stage {
            closed.get_or_insert(reason);
        } else if let Stage::Active(handler) = link.remove().stage {
            handler.on_close(reason);
        }
    }

    fn close_link(&mut self, id: u64, reason: Option<String>) {
        let Some(link) = self.links.remove(&id) else {
            return;
        };
        match link.stage {
            Stage::Active(handler) => {
                self.send_close(id, reason);
                handler.on_close(CloseCause::Local.into());
            }
            Stage::Incoming { closed: None, .. } => self.send_close(id, reason),
            Stage::Incoming { .. } => {}
        }
    }

    /// If this cannot be sent, the server closes the link when its time is up.
    fn send_close(&self, link_id: u64, reason: Option<String>) {
        let _ = self.send(Body::CloseLink(v1::CloseLink { link_id, reason }));
    }

    // Shared

    fn send(&self, body: Body) -> Result<()> {
        Outbound::send(&*self.socket, body)
    }

    fn after(&self, time: Duration, due: Due) {
        self.timers.push(Box::pin(async move {
            runtime::sleep(time).await;
            due
        }));
    }

    fn on_due(&mut self, due: Due) -> Next {
        match due {
            Due::Advert { room, turn } => self.on_advert_due(room, turn),
            Due::Dial { nonce } => {
                if let Some(dial) = self.dials.remove(&nonce) {
                    let _ = dial.reply.send(Err(Error::TimedOut));
                }
                Next::Continue
            }
        }
    }
}

fn millis(millis: u32) -> Duration {
    Duration::from_millis(millis.into())
}

fn invalid(what: &str) -> Error {
    Error::Protocol(format!("invalid {what}"))
}
