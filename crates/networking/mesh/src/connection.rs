//! One attempt to connect, from the first message until the connection is gone.
//!
//! Each runs as a task of its own, and tells the driver twice: when the other peer has
//! proven who it is, and at the end.

use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use crypto::peer_key::PeerKey;
use identity::Identity;
use signaling::{Client, PeerAddress, Room};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{OwnedSemaphorePermit, oneshot, watch};
use transport_rtc::{
    Channel, IceCandidate, Peer, PeerConfig, PeerConnection, PeerHandler, PeerState,
    SessionDescription,
};

use crate::controller::{AttemptId, Refusal};
use crate::driver::Event;
use crate::gate::{ChannelEvent, Gate, Handlers};
use crate::introduction::Conversation;
use crate::wire::Setup;
use crate::{CHANNEL, PeerError, runtime};

/// How long a connection without contact is kept, as it may come back.
const RECOVERY: Duration = Duration::from_secs(5);

/// How many bytes on the mesh's own channel can wait for the driver, for each connection.
const MAX_BACKLOG_BYTES: usize = 4 * 1024 * 1024;

/// What is the same for all connections.
pub(crate) struct Context {
    pub me: PeerAddress,
    pub key: Arc<PeerKey>,
    pub room: Room,
    pub transport: PeerConfig,
    pub handlers: Handlers,
    pub events: UnboundedSender<Event>,
}

/// What belongs to one attempt.
pub(crate) struct Attempt {
    pub id: AttemptId,
    pub peer: PeerAddress,
    pub gate: Arc<Gate>,
    /// Ends the attempt when the other half is dropped.
    pub cancelled: oneshot::Receiver<()>,
}

/// Which side this is.
pub(crate) enum Role {
    Caller(Arc<Client>),
    Called { talk: Conversation, offer: String },
}

/// The channels of a connection: the mesh's own, and those of the other subsystems.
pub(crate) struct Channels {
    pub mesh: Channel,
    pub others: Vec<Channel>,
}

/// Run an attempt to its end.
pub(crate) async fn run(context: Arc<Context>, attempt: Attempt, role: Role) {
    let Attempt {
        id,
        peer: remote,
        gate,
        mut cancelled,
    } = attempt;
    let connection = OnceLock::new();
    let reason = tokio::select! {
        biased;
        _ = &mut cancelled => None,
        result = stay_connected(&context, id, remote, &gate, role, &connection) => {
            match result {
                Err(reason) => Some(reason),
            }
        }
    };
    if let Some(connection) = connection.get() {
        Peer::close(connection).await;
    }
    let _ = context.events.send(Event::Ended { id, reason });
}

/// Wait for a caller to say who it is, and run the attempt if the driver agrees.
///
/// The permit is given back once the caller has said it.
pub(crate) async fn answer(
    context: Arc<Context>,
    mut talk: Conversation,
    permit: OwnedSemaphorePermit,
) {
    // The link ends by itself if nothing comes.
    let Ok(Setup::Offer { from, sdp }) = talk.next().await else {
        return;
    };
    drop(permit);
    let (reply, answer) = oneshot::channel();
    let _ = context.events.send(Event::Called { from, reply });
    match answer.await {
        Ok(Ok(attempt)) => run(context, attempt, Role::Called { talk, offer: sdp }).await,
        Ok(Err(refusal)) => {
            let _ = talk.send(Setup::Refuse(Some(refusal)));
        }
        // The mesh is closing.
        Err(_) => {}
    }
}

async fn stay_connected(
    context: &Context,
    id: AttemptId,
    remote: PeerAddress,
    gate: &Arc<Gate>,
    role: Role,
    connection: &OnceLock<Peer>,
) -> Result<Infallible, PeerError> {
    // Dial first, as this fails most often.
    let (mut talk, offer) = match role {
        Role::Caller(client) => {
            let talk = Conversation::dial(&client, &context.room, remote).await?;
            (talk, None)
        }
        Role::Called { talk, offer } => (talk, Some(offer)),
    };

    let (candidates, mut local) = unbounded_channel();
    let (state, mut states) = watch::channel(PeerState::New);
    let peer = Peer::connect(&context.transport, Events { candidates, state }).await?;
    let peer = connection.get_or_init(|| peer);

    let identity = Identity::open(peer).await?;
    let (signals, mut signal) = unbounded_channel();
    let mesh = MeshEvents {
        id,
        events: context.events.clone(),
        signals: signals.clone(),
        backlog: Arc::default(),
    };
    let mesh = peer.open_channel(&CHANNEL, mesh).await?;
    let mut others = Vec::new();
    for (index, (config, _)) in context.handlers.iter().enumerate() {
        let handler = Guarded {
            gate: Arc::clone(gate),
            index,
            signals: signals.clone(),
        };
        others.push(peer.open_channel(config, handler).await?);
    }
    let channels = Channels { mesh, others };

    if let Some(offer) = offer {
        let answer = peer.accept_offer(SessionDescription::offer(offer)).await?;
        talk.send(Setup::Answer { sdp: answer.sdp })?;
    } else {
        call(context.me, peer, &mut talk, &mut local).await?;
    }

    let prove = async {
        let expected = Some(remote.peer);
        identity.exchange(peer, &context.key, expected).await?;
        wait_until_open(&mut signal, 1 + channels.others.len()).await
    };
    tokio::select! {
        result = prove => result?,
        never = trickle(peer, &mut talk, &mut local) => match never {},
        () = lost(&mut states) => return Err(PeerError::Lost),
    }
    drop(talk);

    let _ = context.events.send(Event::Proven { id, channels });
    tokio::select! {
        () = lost(&mut states) => Err(PeerError::Lost),
        reason = broken(&mut signal) => Err(reason),
    }
}

/// Send an offer, and wait for the answer.
async fn call(
    me: PeerAddress,
    peer: &Peer,
    talk: &mut Conversation,
    local: &mut UnboundedReceiver<IceCandidate>,
) -> Result<(), PeerError> {
    let offer = peer.create_offer().await?;
    talk.send(Setup::Offer {
        from: me,
        sdp: offer.sdp,
    })?;
    loop {
        tokio::select! {
            Some(candidate) = local.recv() => talk.send(Setup::Candidate(candidate))?,
            message = talk.next() => match message? {
                Setup::Answer { sdp } => {
                    return Ok(peer.accept_answer(SessionDescription::answer(sdp)).await?);
                }
                // Another one may work.
                Setup::Candidate(candidate) => drop(peer.add_ice_candidate(candidate).await),
                Setup::Refuse(Some(Refusal::Full)) => return Err(PeerError::Full),
                Setup::Refuse(Some(Refusal::NotWelcome)) => return Err(PeerError::NotWelcome),
                Setup::Refuse(None) => return Err(PeerError::HungUp),
                Setup::Offer { .. } => {
                    return Err(PeerError::Protocol("an offer came instead of an answer"));
                }
            },
        }
    }
}

/// Swap candidates, for as long as this is polled.
async fn trickle(
    peer: &Peer,
    talk: &mut Conversation,
    local: &mut UnboundedReceiver<IceCandidate>,
) -> Infallible {
    let mut listening = true;
    loop {
        tokio::select! {
            // If this fails, the candidates so far may be enough.
            Some(candidate) = local.recv() => drop(talk.send(Setup::Candidate(candidate))),
            message = talk.next(), if listening => match message {
                Ok(Setup::Candidate(candidate)) => {
                    let _ = peer.add_ice_candidate(candidate).await;
                }
                Ok(_) => {}
                // The other peer needs it no longer, or its time is up.
                Err(_) => listening = false,
            },
            else => std::future::pending().await,
        }
    }
}

/// Wait until the connection is gone for good.
async fn lost(states: &mut watch::Receiver<PeerState>) {
    loop {
        let state = *states.borrow_and_update();
        let changed = match state {
            PeerState::Failed | PeerState::Closed => return,
            PeerState::Disconnected => tokio::select! {
                changed = states.changed() => changed,
                () = runtime::sleep(RECOVERY) => return,
            },
            _ => states.changed().await,
        };
        if changed.is_err() {
            return;
        }
    }
}

/// What the task of a connection needs to know of its channels.
enum Signal {
    Opened,
    Broken(PeerError),
}

async fn wait_until_open(
    signals: &mut UnboundedReceiver<Signal>,
    count: usize,
) -> Result<(), PeerError> {
    for _ in 0..count {
        match signals.recv().await {
            Some(Signal::Opened) => {}
            Some(Signal::Broken(reason)) => return Err(reason),
            None => return Err(PeerError::Lost),
        }
    }
    Ok(())
}

async fn broken(signals: &mut UnboundedReceiver<Signal>) -> PeerError {
    loop {
        match signals.recv().await {
            Some(Signal::Opened) => {}
            Some(Signal::Broken(reason)) => return reason,
            None => return PeerError::Lost,
        }
    }
}

/// Events of the connection. If the task has ended, nobody wants to know.
struct Events {
    candidates: UnboundedSender<IceCandidate>,
    state: watch::Sender<PeerState>,
}

impl PeerHandler for Events {
    fn on_ice_candidate(&self, candidate: IceCandidate) {
        let _ = self.candidates.send(candidate);
    }

    fn on_state(&self, state: PeerState) {
        let _ = self.state.send(state);
    }
}

/// Events of a channel of another subsystem, which go through the gate.
struct Guarded {
    gate: Arc<Gate>,
    index: usize,
    signals: UnboundedSender<Signal>,
}

impl Guarded {
    fn push(&self, event: ChannelEvent) {
        if !self.gate.push(self.index, event) {
            let _ = self.signals.send(Signal::Broken(PeerError::TooMuch));
        }
    }
}

impl transport_rtc::ChannelHandler for Guarded {
    fn on_open(&self) {
        let _ = self.signals.send(Signal::Opened);
    }

    fn on_message(&self, message: Bytes) {
        self.push(ChannelEvent::Message(message));
    }

    fn on_writable(&self) {
        self.push(ChannelEvent::Writable);
    }

    fn on_close(&self) {
        let _ = self.signals.send(Signal::Broken(PeerError::Lost));
    }
}

/// Events of the mesh's own channel, which go to the driver.
struct MeshEvents {
    id: AttemptId,
    events: UnboundedSender<Event>,
    signals: UnboundedSender<Signal>,
    backlog: Arc<AtomicUsize>,
}

/// Counts a message as waiting until it is dropped.
pub(crate) struct Waiting {
    backlog: Arc<AtomicUsize>,
    bytes: usize,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.backlog.fetch_sub(self.bytes, Ordering::SeqCst);
    }
}

impl transport_rtc::ChannelHandler for MeshEvents {
    fn on_open(&self) {
        let _ = self.signals.send(Signal::Opened);
    }

    fn on_message(&self, message: Bytes) {
        // Empty ones take room too.
        let bytes = message.len() + size_of::<Event>();
        let waiting = Waiting {
            backlog: Arc::clone(&self.backlog),
            bytes,
        };
        if self.backlog.fetch_add(bytes, Ordering::SeqCst) + bytes > MAX_BACKLOG_BYTES {
            let _ = self.signals.send(Signal::Broken(PeerError::TooMuch));
            return;
        }
        let _ = self.events.send(Event::Message {
            id: self.id,
            message,
            waiting,
        });
    }

    fn on_writable(&self) {
        let _ = self.events.send(Event::Writable { id: self.id });
    }

    fn on_close(&self) {
        let _ = self.signals.send(Signal::Broken(PeerError::Lost));
    }
}
