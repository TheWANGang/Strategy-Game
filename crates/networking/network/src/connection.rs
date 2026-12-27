//! One attempt to connect, from the first message until the connection is gone.
//!
//! The mesh decides that there should be one, and when to close it. Each runs as a task of
//! its own, and tells the driver when it is ready and when it has ended.

use std::convert::Infallible;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use crypto::peer_key::{PeerId, PeerKey};
use identity::Identity;
use mesh::{Attempt, CloseReason, MeshHandle};
use peer::PeerAddress;
use signaling::{Client, Room};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{OwnedSemaphorePermit, oneshot, watch};
use transport_rtc::{
    Channel, IceCandidate, Peer, PeerConfig, PeerConnection, PeerHandler, PeerState,
    SessionDescription,
};

use crate::driver::Event;
use crate::gate::{ChannelEvent, Gate, Handlers};
use crate::introduction::Conversation;
use crate::wire::{Refusal, Setup};
use crate::{PeerError, runtime};

/// How long a connection without contact is kept, as it may come back.
const RECOVERY: Duration = Duration::from_secs(5);

/// What is the same for all connections.
pub(crate) struct Context {
    pub me: PeerAddress,
    pub key: Arc<PeerKey>,
    pub room: Room,
    pub transport: PeerConfig,
    pub handlers: Handlers,
    pub mesh: MeshHandle,
    pub events: UnboundedSender<Event>,
}

/// Which side this is.
pub(crate) enum Role {
    Caller(Arc<Client>),
    Called { talk: Conversation, offer: String },
}

/// A connection on which every channel is open, and the other peer has proven who it is.
pub(crate) struct Ready {
    pub gate: Arc<Gate>,
    /// Those of the other subsystems.
    pub channels: Vec<Channel>,
}

/// Run an attempt to its end.
pub(crate) async fn run(context: Arc<Context>, attempt: Attempt, role: Role) {
    let connection = OnceLock::new();
    let reason = tokio::select! {
        biased;
        reason = attempt.closed() => match reason {
            CloseReason::Decided => None,
            CloseReason::Protocol(reason) => Some(PeerError::Protocol(reason)),
            CloseReason::TooMuch => Some(PeerError::TooMuch),
            _ => Some(PeerError::Lost),
        },
        result = stay_connected(&context, &attempt, role, &connection) => match result {
            Err(reason) => Some(reason),
        }
    };
    if let Some(connection) = connection.get() {
        Peer::close(connection).await;
    }
    let (id, peer) = (attempt.id(), attempt.peer());
    drop(attempt);
    let _ = context.events.send(Event::Ended { id, peer, reason });
}

/// Wait for a caller to say who it is, and run the attempt if the mesh agrees.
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
    let refusal = if is_admitted(&context, from.peer).await {
        match context.mesh.accept(from).await {
            Ok(attempt) => {
                let _ = context.events.send(Event::Answering);
                let role = Role::Called { talk, offer: sdp };
                return run(context, attempt, role).await;
            }
            Err(mesh::Refusal::Full) => Some(Refusal::Full),
            Err(mesh::Refusal::Myself) => Some(Refusal::NotWelcome),
            Err(_) => None,
        }
    } else {
        Some(Refusal::NotWelcome)
    };
    let _ = talk.send(Setup::Refuse(refusal));
}

/// Ask the driver, as only it calls the handler.
async fn is_admitted(context: &Context, peer: PeerId) -> bool {
    let (reply, answer) = oneshot::channel();
    let _ = context.events.send(Event::Admits { peer, reply });
    // Without an answer, the network is closing.
    answer.await.unwrap_or(false)
}

async fn stay_connected(
    context: &Context,
    attempt: &Attempt,
    role: Role,
    connection: &OnceLock<Peer>,
) -> Result<Infallible, PeerError> {
    let remote = attempt.peer();
    // Dial first, as this fails most often.
    let (mut talk, offer) = match role {
        Role::Caller(client) => {
            if !is_admitted(context, remote.peer).await {
                return Err(PeerError::NotAdmitted);
            }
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
    attempt.open(peer).await?;
    let gate = Arc::new(Gate::new(Arc::clone(&context.handlers)));
    let mut channels = Vec::new();
    for (index, (config, _)) in context.handlers.iter().enumerate() {
        let handler = Guarded {
            gate: Arc::clone(&gate),
            index,
            signals: signals.clone(),
        };
        channels.push(peer.open_channel(config, handler).await?);
    }

    if let Some(offer) = offer {
        let answer = peer.accept_offer(SessionDescription::offer(offer)).await?;
        talk.send(Setup::Answer { sdp: answer.sdp })?;
    } else {
        call(context.me, peer, &mut talk, &mut local).await?;
    }

    let prove = async {
        let expected = Some(remote.peer);
        identity.exchange(peer, &context.key, expected).await?;
        wait_until_open(&mut signal, channels.len()).await
    };
    tokio::select! {
        result = prove => result?,
        never = trickle(peer, &mut talk, &mut local) => match never {},
        () = lost(&mut states) => return Err(PeerError::Lost),
    }
    drop(talk);

    // Again, as this can have changed.
    if !is_admitted(context, remote.peer).await {
        return Err(PeerError::NotAdmitted);
    }
    let _ = context.events.send(Event::Ready {
        id: attempt.id(),
        ready: Ready { gate, channels },
    });
    attempt.proven();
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
