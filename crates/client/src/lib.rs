//! A transport-generic runtime for one player's networked game session.
//!
//! [`ClientBuilder::join_network`] joins the room and returns a client handle
//! plus a [`ClientTask`]. The application runs that task on its executor and
//! uses the handle for commands, queries, and the event stream. This keeps the
//! single mesh loop and reducer state inside the client while allowing browser
//! and native transport implementations.
#![warn(missing_docs)]

mod runtime;

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

use futures_channel::{mpsc, oneshot};
use futures_util::SinkExt;

pub use leadership::{ElectionCertificate, GameId as LeadershipGameId, LeadershipState, Roster};
pub use mesh::transport::{IceServer, RtcConfig};
pub use mesh::{MeshConfig as NetworkConfig, PeerId, PeerStatus, PeerTopology};
pub use runtime::{ClientBuilder, ClientTask};
pub use turnstate::{
    Action, ActionOrigin, AttributedLog, ReadyUpdate, SeatId, TurnContext, TurnId, TurnPhase,
    TurnResolution,
};

/// A point-in-time view of the local peer mesh.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetworkGraph {
    /// Known peers and their current local reachability status.
    pub peers: BTreeMap<PeerId, PeerStatus>,
    /// Known topology edges, each listed once in stable peer-id order.
    pub edges: Vec<(PeerId, PeerId)>,
    /// Signed peer topology snapshots, including stale claims.
    pub topology: Vec<PeerTopology>,
}

/// Observable state of the current turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnStatus {
    /// Game, turn, and leadership term that identify the current turn.
    pub context: TurnContext,
    /// Current turn protocol phase.
    pub phase: TurnPhase,
    /// Seats currently marked ready.
    pub ready_seats: Vec<SeatId>,
    /// Seats whose final action batches have been collected.
    pub submitted_seats: Vec<SeatId>,
}

/// An ordered set of game actions for one seat and turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionBatch<A> {
    /// Turn to which these actions belong.
    pub context: TurnContext,
    /// Seat that owns these actions.
    pub seat: SeatId,
    /// Actions in player-selected order.
    pub actions: Vec<A>,
}

/// An action batch signed by its originating player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedActionBatch<A> {
    /// The ordered action batch.
    pub batch: ActionBatch<A>,
    /// Signature bytes over the codec-defined canonical batch encoding.
    pub signature: Vec<u8>,
}

/// Typed client messages carried as opaque mesh application payloads.
///
/// The application codec must provide a versioned encoding and reject
/// unsupported versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientMessage<A, N, R> {
    /// A peer started a game with the given fixed roster.
    GameStarted {
        /// Opaque leadership game id.
        game_id: Vec<u8>,
        /// Membership epoch for the initial roster.
        roster_epoch: u64,
        /// Fixed electorate, in seat-assignment order.
        roster: Vec<PeerId>,
    },
    /// A signed player action batch sent to the referee or relayed by it.
    ActionBatchBroadcast(SignedActionBatch<A>),
    /// A player's latest ready/unready vote.
    Ready(ReadyUpdate),
    /// The referee has closed action entry for the turn.
    TurnClosing {
        /// Turn that was closed.
        context: TurnContext,
        /// Why the referee closed it.
        reason: turnstate::TurnClosingReason,
    },
    /// A completed turn certificate.
    TurnCertificate(turnstate::SignedCertificate<R, A>),
    /// Application data outside the authoritative turn log.
    NonLogged(N),
}

/// A client message parameterized by one codec's application types.
pub type ClientMessageFor<C> = ClientMessage<
    <C as ClientCodec>::Action,
    <C as ClientCodec>::NonLoggedEvent,
    <C as ClientCodec>::TurnResult,
>;

/// Codec for the typed application messages carried by the client.
///
/// Signing encodings must be canonical, deterministic, and domain-separated
/// from other signed statements. The client owns framing and version
/// framing; the codec owns encoding the typed message body and version
/// dispatch.
pub trait ClientCodec: 'static {
    /// Game-specific action type.
    type Action: Clone + fmt::Debug + PartialEq + Eq + Ord + Send + 'static;
    /// Game-specific transient event type.
    type NonLoggedEvent: Clone + fmt::Debug + PartialEq + Eq + Send + 'static;
    /// Game-specific result of a completed turn.
    type TurnResult: Clone + fmt::Debug + PartialEq + Eq + Send + 'static;
    /// Codec error.
    type Error: Error + Send + Sync + 'static;

    /// Encode one typed client message body.
    ///
    /// # Errors
    ///
    /// Returns an error if a message cannot be encoded.
    fn encode(&self, message: &ClientMessageFor<Self>) -> Result<Vec<u8>, Self::Error>;

    /// Decode one typed client message body.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed or unsupported message bodies.
    fn decode(&self, bytes: &[u8]) -> Result<ClientMessageFor<Self>, Self::Error>;

    /// Return the canonical bytes to sign for an action batch.
    ///
    /// # Errors
    ///
    /// Returns an error if the batch cannot be encoded for signing.
    fn action_batch_signing_bytes(
        &self,
        batch: &ActionBatch<Self::Action>,
    ) -> Result<Vec<u8>, Self::Error>;

    /// Return the canonical bytes to sign for a completed-turn certificate.
    ///
    /// # Errors
    ///
    /// Returns an error if the certificate body cannot be encoded for signing.
    fn turn_certificate_signing_bytes(
        &self,
        body: &turnstate::CertificateBody<Self::TurnResult, Self::Action>,
    ) -> Result<Vec<u8>, Self::Error>;
}

/// Shared authentication provider used for peer and game-level signatures.
pub trait ClientAuth: 'static {
    /// Error returned by signing or verification.
    type Error: Error + Send + Sync + 'static;

    /// The peer identity represented by this authentication provider.
    fn peer_id(&self) -> PeerId;

    /// Sign a canonical, domain-separated statement.
    ///
    /// # Errors
    ///
    /// Returns an error if the signature cannot be produced.
    fn sign(&self, statement: &[u8]) -> Result<Vec<u8>, Self::Error>;

    /// Verify a signature against a peer identity.
    ///
    /// # Errors
    ///
    /// Returns an error if verification itself fails. An invalid signature
    /// should return `Ok(false)`.
    fn verify(&self, peer: PeerId, statement: &[u8], signature: &[u8])
    -> Result<bool, Self::Error>;
}

/// Durable storage for one-vote-per-term leadership state.
pub trait LeadershipStore: 'static {
    /// Storage error.
    type Error: Error + Send + Sync + 'static;

    /// Load state for exactly one game and roster epoch.
    ///
    /// # Errors
    ///
    /// Returns an error if storage cannot be read.
    fn load(
        &self,
        game_id: &LeadershipGameId,
        roster_epoch: u64,
    ) -> Result<Option<leadership::PersistedState>, Self::Error>;

    /// Durably save a term and ballot before it is signed or broadcast.
    ///
    /// # Errors
    ///
    /// Returns an error if the write is not durable.
    fn save(&self, state: &leadership::PersistedState) -> Result<(), Self::Error>;
}

/// In-memory leadership storage, suitable for tests and non-persistent demos.
#[derive(Debug, Default)]
pub struct MemoryLeadershipStore {
    states: Mutex<BTreeMap<(Vec<u8>, u64), leadership::PersistedState>>,
}

impl LeadershipStore for MemoryLeadershipStore {
    type Error = std::convert::Infallible;

    fn load(
        &self,
        game_id: &LeadershipGameId,
        roster_epoch: u64,
    ) -> Result<Option<leadership::PersistedState>, Self::Error> {
        let states = self
            .states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(states
            .get(&(game_id.as_bytes().to_vec(), roster_epoch))
            .cloned())
    }

    fn save(&self, state: &leadership::PersistedState) -> Result<(), Self::Error> {
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        states.insert(
            (state.game_id().as_bytes().to_vec(), state.roster_epoch()),
            state.clone(),
        );
        Ok(())
    }
}

/// Error from a client command or runtime.
#[derive(Debug)]
pub struct ClientError(Box<dyn Error + Send + Sync + 'static>);

impl ClientError {
    pub(crate) fn new(error: impl Error + Send + Sync + 'static) -> Self {
        Self(Box::new(error))
    }

    pub(crate) fn message(message: &'static str) -> Self {
        Self(std::io::Error::other(message).into())
    }

    pub(crate) fn message_owned(message: String) -> Self {
        Self(std::io::Error::other(message).into())
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Error for ClientError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.0.as_ref())
    }
}

/// An observable occurrence in a client session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent<A, N, R> {
    /// The mesh joined the configured room.
    NetworkJoined {
        /// Local peer identity.
        local_peer: PeerId,
        /// Other peers present in the room at join time.
        peers: Vec<PeerId>,
    },
    /// The client left its network room.
    NetworkLeft,
    /// Reachability for a peer changed.
    PeerStatusChanged {
        /// Peer whose status changed.
        peer: PeerId,
        /// New status, or `None` when the peer is no longer known.
        status: Option<PeerStatus>,
    },
    /// The local topology view changed.
    TopologyChanged(NetworkGraph),
    /// The game leadership state changed.
    LeadershipChanged(LeadershipState),
    /// A peer nominated itself in an election.
    CandidateNominated {
        /// Election term.
        term: u64,
        /// Self-nominated candidate.
        candidate: PeerId,
    },
    /// A strict-majority election certificate was verified.
    ElectionCertified(ElectionCertificate),
    /// Every roster member voted, but no candidate reached strict majority.
    ElectionSplit {
        /// Election term that ended in a split vote.
        term: u64,
    },
    /// The initial game roster was established.
    RosterChanged(Roster),
    /// The current turn state changed.
    TurnChanged(Option<TurnStatus>),
    /// The referee closed action entry for the current turn.
    TurnClosing {
        /// Turn that was closed.
        context: TurnContext,
        /// Why the referee closed it.
        reason: turnstate::TurnClosingReason,
    },
    /// The application must resolve all collected turn logs and return a result.
    TurnResolutionRequested {
        /// Turn being resolved.
        context: TurnContext,
        /// Ordered logs and their source attribution.
        logs: Vec<AttributedLog<A>>,
    },
    /// The referee needs application-generated logs for seats that missed
    /// the final-log deadline.
    AiLogsRequested {
        /// Turn context.
        context: TurnContext,
        /// Seats needing a referee-generated log.
        seats: Vec<SeatId>,
    },
    /// A signed action batch was received from a roster member.
    SignedActionsReceived(SignedActionBatch<A>),
    /// A non-logged application event was received.
    NonLoggedEventReceived {
        /// Peer that sent the event.
        from: PeerId,
        /// Application-defined transient event.
        event: N,
    },
    /// A turn was resolved and certified.
    TurnResolved {
        /// Completed turn context.
        context: TurnContext,
        /// Application-defined result.
        result: R,
    },
}

pub(crate) type ClientEventResult<C> = Result<
    ClientEvent<
        <C as ClientCodec>::Action,
        <C as ClientCodec>::NonLoggedEvent,
        <C as ClientCodec>::TurnResult,
    >,
    ClientError,
>;

/// Ordered event stream for a client.
pub type ClientEvents<C> = mpsc::Receiver<ClientEventResult<C>>;

/// A handle to a running client runtime.
///
/// Create it with [`ClientBuilder::join_network`], run the returned
/// [`ClientTask`] on the platform executor, and keep the handle for commands
/// and read-only state queries.
pub struct Client<C: ClientCodec> {
    pub(crate) commands: mpsc::Sender<Command<C>>,
    events: Option<ClientEvents<C>>,
    pub(crate) view: Arc<Mutex<ClientView>>,
    _codec: PhantomData<C>,
}

impl<C: ClientCodec> fmt::Debug for Client<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("events_available", &self.events.is_some())
            .finish_non_exhaustive()
    }
}

impl<C: ClientCodec> Client<C> {
    /// Take the single-consumer event stream.
    ///
    /// The stream is ordered and bounded. Keep it polled while connected;
    /// event backpressure pauses runtime processing rather than dropping
    /// events. This method returns `None` after the stream was taken once.
    pub fn take_events(&mut self) -> Option<ClientEvents<C>> {
        self.events.take()
    }

    /// Return the local peer identity.
    #[must_use]
    pub fn local_peer(&self) -> PeerId {
        self.read_view().local_peer
    }

    /// Return the local mesh graph, if connected.
    #[must_use]
    pub fn network_graph(&self) -> Option<NetworkGraph> {
        self.read_view().graph.clone()
    }

    /// Return the immutable roster for the current game, if one is active.
    #[must_use]
    pub fn roster(&self) -> Option<Roster> {
        self.read_view().roster.clone()
    }

    /// Return the current leadership state, if a game is active.
    #[must_use]
    pub fn leadership(&self) -> Option<LeadershipState> {
        self.read_view().leadership.clone()
    }

    /// Return the current referee, including while leadership is paused.
    #[must_use]
    pub fn leader(&self) -> Option<PeerId> {
        match self.read_view().leadership.as_ref()? {
            LeadershipState::Active { referee, .. }
            | LeadershipState::Paused { referee, .. }
            | LeadershipState::ElectedAwaitingActivation { referee, .. }
            | LeadershipState::Voting {
                previous_referee: Some(referee),
                ..
            } => Some(*referee),
            LeadershipState::AwaitingInitialElection
            | LeadershipState::Voting {
                previous_referee: None,
                ..
            } => None,
        }
    }

    /// Return the current turn phase and readiness, if a turn is active.
    #[must_use]
    pub fn current_turn(&self) -> Option<TurnStatus> {
        self.read_view().turn.clone()
    }

    /// Lock currently connected peers into a new roster and self-nominate for
    /// the initial election.
    ///
    /// # Errors
    ///
    /// Returns an error if a game is already active, the roster is invalid, or
    /// the runtime cannot announce the game or start the election.
    pub async fn start_game(&self, game_id: LeadershipGameId) -> Result<Roster, ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::StartGame { game_id, reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Confirm that application state is ready for an elected or returning
    /// local referee to resume authority.
    ///
    /// # Errors
    ///
    /// Returns an error if this peer is not awaiting referee activation or
    /// restoration, or if the leadership transition fails.
    pub async fn confirm_state_restored(&self) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::ConfirmStateRestored { reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Sign an ordered action batch locally for the current turn.
    ///
    /// # Errors
    ///
    /// Returns an error if the batch does not belong to the local seat or
    /// current open turn, or if signing fails.
    pub async fn sign_action_batch(
        &self,
        batch: ActionBatch<C::Action>,
    ) -> Result<SignedActionBatch<C::Action>, ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::SignActionBatch { batch, reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Submit a signed batch to the referee for verification and collection.
    ///
    /// # Errors
    ///
    /// Returns an error if the batch is invalid, the referee cannot be reached,
    /// or the batch is rejected.
    pub async fn broadcast_signed_actions(
        &self,
        batch: SignedActionBatch<C::Action>,
    ) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::BroadcastSignedActions { batch, reply })
            .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Mark the local seat ready or unready for the current turn.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no active turn/referee or the update
    /// cannot be sent.
    pub async fn set_ready(&self, ready: bool) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::SetReady { ready, reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Close action entry when the application's turn timer expires.
    ///
    /// Only the active referee may close the turn this way. The resulting
    /// close notification is relayed to the roster through the event loop.
    ///
    /// # Errors
    ///
    /// Returns an error if this peer is not the active referee or the turn
    /// cannot be closed.
    pub async fn expire_turn_timer(&self) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::ExpireTurnTimer { reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Notify the turn reducer that final-log collection has expired.
    ///
    /// Any seats that did not submit a signed batch are reported through
    /// [`ClientEvent::AiLogsRequested`].
    ///
    /// # Errors
    ///
    /// Returns an error if this peer is not the active referee or the deadline
    /// cannot be processed.
    pub async fn expire_log_collection(&self) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::ExpireLogCollection { reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Submit an application-generated replacement log for a missing seat.
    ///
    /// The batch context must match the active turn. The turn reducer checks
    /// that the seat is currently awaiting a referee-generated log.
    ///
    /// # Errors
    ///
    /// Returns an error if this peer is not the active referee or the log is
    /// not valid for the current turn.
    pub async fn submit_ai_log(&self, batch: ActionBatch<C::Action>) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::SubmitAiLog { batch, reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Return the application-defined resolution of the current turn.
    ///
    /// # Errors
    ///
    /// Returns an error if this peer is not the active referee or the
    /// resolution contains an unsubmitted action.
    pub async fn resolve_turn(
        &self,
        resolution: TurnResolution<C::TurnResult, C::Action>,
    ) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::ResolveTurn { resolution, reply })
            .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Broadcast an application event outside the authoritative turn log.
    ///
    /// # Errors
    ///
    /// Returns an error if encoding fails or any mesh send fails.
    pub async fn broadcast_non_logged(&self, event: C::NonLoggedEvent) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::BroadcastNonLogged { event, reply })
            .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Send an application event outside the authoritative turn log to one
    /// peer.
    ///
    /// # Errors
    ///
    /// Returns an error if encoding fails or the peer cannot be reached.
    pub async fn send_non_logged(
        &self,
        peer: PeerId,
        event: C::NonLoggedEvent,
    ) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::SendNonLogged { peer, event, reply })
            .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Self-nominate in the current election.
    ///
    /// # Errors
    ///
    /// Returns an error if the current leadership state does not allow
    /// nomination or the vote cannot be persisted.
    pub async fn nominate_self(&self) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::NominateSelf { reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Vote for a candidate that has self-nominated in the current term.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no election, the candidate is invalid, or
    /// persistence/signing fails.
    pub async fn vote_for(&self, candidate: PeerId) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::VoteFor { candidate, reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Restart a split or expired election and self-nominate in a new term.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no election to restart or the new vote
    /// cannot be persisted.
    pub async fn restart_election(&self) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::RestartElection { reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Leave the room and stop the client task.
    ///
    /// # Errors
    ///
    /// Returns an error if the mesh cannot leave or the runtime has stopped.
    pub async fn leave_network(&self) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::LeaveNetwork { reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    async fn send(&self, command: Command<C>) -> Result<(), ClientError> {
        let mut sender = self.commands.clone();
        sender
            .send(command)
            .await
            .map_err(|_| ClientError::message("client task is no longer running"))
    }

    fn read_view(&self) -> std::sync::MutexGuard<'_, ClientView> {
        self.view
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(crate) struct ClientView {
    pub(crate) local_peer: PeerId,
    pub(crate) graph: Option<NetworkGraph>,
    pub(crate) roster: Option<Roster>,
    pub(crate) leadership: Option<LeadershipState>,
    pub(crate) turn: Option<TurnStatus>,
}

pub(crate) enum Command<C: ClientCodec> {
    StartGame {
        game_id: LeadershipGameId,
        reply: oneshot::Sender<Result<Roster, ClientError>>,
    },
    ConfirmStateRestored {
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    SignActionBatch {
        batch: ActionBatch<C::Action>,
        reply: oneshot::Sender<Result<SignedActionBatch<C::Action>, ClientError>>,
    },
    BroadcastSignedActions {
        batch: SignedActionBatch<C::Action>,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    SetReady {
        ready: bool,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    ExpireTurnTimer {
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    ExpireLogCollection {
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    SubmitAiLog {
        batch: ActionBatch<C::Action>,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    ResolveTurn {
        resolution: TurnResolution<C::TurnResult, C::Action>,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    BroadcastNonLogged {
        event: C::NonLoggedEvent,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    SendNonLogged {
        peer: PeerId,
        event: C::NonLoggedEvent,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    NominateSelf {
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    VoteFor {
        candidate: PeerId,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    RestartElection {
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    LeaveNetwork {
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_scopes_votes_by_game_and_roster_epoch() {
        let store = MemoryLeadershipStore::default();
        let game_id = LeadershipGameId::new([1, 2, 3]).expect("valid game id");
        let state = leadership::PersistedState::new(game_id.clone(), 4, 7, None);

        store.save(&state).expect("save state");

        assert_eq!(store.load(&game_id, 4).expect("load state"), Some(state));
        assert_eq!(store.load(&game_id, 5).expect("other epoch"), None);
        assert_eq!(
            store
                .load(&LeadershipGameId::new([4, 5, 6]).expect("valid game id"), 4)
                .expect("other game"),
            None
        );
    }

    #[test]
    fn generic_turn_actions_preserve_custom_values() {
        let custom = Action::Custom(String::from("build"));
        let entry = turnstate::LogEntry { action: custom };

        assert_eq!(entry.action, Action::Custom(String::from("build")));
    }
}
