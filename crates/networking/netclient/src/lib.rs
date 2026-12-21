//! A transport-generic networking runtime for a game client.
//!
//! [`ClientBuilder::join_network`] joins the room and returns a client handle
//! plus a [`ClientTask`]. The application runs that task on its executor and
//! uses the handle for commands, queries, and the event stream. This keeps the
//! single mesh loop and reducer state inside the client while allowing browser
//! and native transport implementations. Game rules and game-specific client
//! state remain in the application or its client-logic crate.
#![warn(missing_docs)]

mod runtime;

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_channel::{mpsc, oneshot};
use futures_util::SinkExt;

pub use leadership::{
    ElectionCertificate, GameId as LeadershipGameId, LeadershipState, Roster, RosterChangeApproval,
    RosterChangeCertificate,
};
pub use mesh::transport::{IceServer, RtcConfig};
pub use mesh::{MeshConfig as NetworkConfig, PeerId, PeerStatus, PeerTopology};
pub use runtime::{ClientBuilder, ClientTask};
pub use turnstate::{
    Action, ActionOrigin, AttributedLog, ReadyUpdate, SeatId, TurnContext,
    TurnCoordinatorCheckpoint, TurnId, TurnPhase, TurnResolution,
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

/// One verified turn and any roster change committed at its boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredTurnRecord<A, R> {
    /// Referee-signed semantic record for this completed turn.
    pub certificate: turnstate::SignedCertificate<R, A>,
    /// Player-signed batches that contributed to this turn.
    pub signed_batches: Vec<SignedActionBatch<A>>,
    /// Quorum-approved roster addition activated at this boundary, if any.
    pub roster_change: Option<CommittedRosterChange>,
    /// Referee signature binding the roster change to this turn certificate.
    pub roster_change_signature: Option<Vec<u8>>,
    /// A quorum-signed activation proof when this turn began a new term.
    pub leadership_proof: Option<Vec<u8>>,
}

/// Authenticated game state needed to restore a client after a restart.
///
/// The application must authenticate the containing checkpoint before passing
/// it to [`Client::restore_game_state`]. The client verifies every turn,
/// action-batch, election, and roster-transition signature and checks the
/// history against the current roster and locally persisted election vote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredGameState<A, R> {
    /// Opaque game identifier.
    pub game_id: Vec<u8>,
    /// Initial electorate and membership epoch.
    pub initial_roster: Roster,
    /// Quorum-signed activation proof for the initial referee and term.
    pub initial_leadership_proof: Vec<u8>,
    /// Complete signed history from the initial roster through the last turn.
    pub history: Vec<RestoredTurnRecord<A, R>>,
    /// Current electorate and roster epoch.
    pub roster: Roster,
    /// Stable peer-to-seat assignments, covering every roster member once.
    pub seat_assignments: Vec<(PeerId, SeatId)>,
    /// Referee named by the signed leadership proof.
    pub referee: PeerId,
    /// Active leadership term.
    pub term: u64,
    /// Quorum-signed activation proof for the current term, if a new election
    /// has occurred since the last roster transition.
    pub current_leadership_proof: Option<Vec<u8>>,
    /// Identifier of the next turn to be played.
    pub turn_id: TurnId,
    /// Most recently completed turn, if one exists.
    pub previous_turn: Option<TurnId>,
    /// Player-signed batches already collected for the active turn.
    pub pending_signed_batches: Vec<SignedActionBatch<A>>,
    /// In-progress generic turn reducer, if the turn has started.
    pub turn_checkpoint: Option<TurnCoordinatorCheckpoint<R, A>>,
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

/// Timing policy for initial-leader recovery and replacement elections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElectionTiming {
    /// Delay after the mesh marks the active referee unreachable before
    /// replacement nominations and votes are accepted.
    pub reconnect_grace: Duration,
    /// Maximum duration of a replacement election before a retry is started.
    pub replacement_timeout: Duration,
    /// Interval between timing-status updates while a timer is active.
    pub status_interval: Duration,
}

impl Default for ElectionTiming {
    fn default() -> Self {
        Self {
            reconnect_grace: Duration::from_secs(10),
            replacement_timeout: Duration::from_secs(15),
            status_interval: Duration::from_secs(1),
        }
    }
}

/// Remaining durations for the local peer's election timers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ElectionTimingStatus {
    /// Time remaining before a replacement vote may be cast.
    pub reconnect_grace_remaining: Option<Duration>,
    /// Time remaining before this replacement election is retried.
    pub replacement_timeout_remaining: Option<Duration>,
    /// Election term awaiting a deterministic retry nomination, if any.
    pub retry_pending_for_term: Option<u64>,
}

/// Quorum-approved addition of one peer to the next roster epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterChangeProposal {
    /// Game whose roster is changing.
    pub game_id: Vec<u8>,
    /// Current referee proposing the change.
    pub proposer: PeerId,
    /// Mesh peer proposed for addition.
    pub added_peer: PeerId,
    /// Current electorate and epoch.
    pub old_roster: Roster,
    /// Expanded electorate at the immediately following epoch.
    pub new_roster: Roster,
    /// Stable peer-to-seat assignments, preserving all existing seats.
    pub seat_assignments: Vec<(PeerId, SeatId)>,
    /// Leadership term that authorized this proposal.
    pub leadership_term: u64,
    /// Proposer's signature over the game, roster, seat assignments, and term.
    pub proposer_signature: Vec<u8>,
}

/// A roster proposal accompanied by its old-roster quorum certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedRosterChange {
    /// Proposal certified by the current roster.
    pub proposal: RosterChangeProposal,
    /// Strict-majority approvals from the old roster.
    pub certificate: RosterChangeCertificate,
}

/// Typed client messages carried as opaque mesh application payloads.
///
/// The application codec defines its own wire representation and must reject
/// malformed messages.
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
    /// A mesh-only peer requests admission to an active game.
    JoinGameRequest {
        /// Target game identifier.
        game_id: Vec<u8>,
    },
    /// The referee proposes adding one peer to the next roster epoch.
    RosterChangeProposal(RosterChangeProposal),
    /// One old-roster member's signed approval of a proposal.
    RosterChangeApproval {
        /// Exact proposal being approved.
        proposal: RosterChangeProposal,
        /// Voter identity and signature.
        approval: RosterChangeApproval,
    },
    /// The old roster's strict-majority certificate for a proposed addition.
    RosterChangeCertificate(CommittedRosterChange),
    /// The active referee has restored its own state after reconnecting.
    RefereeRestored {
        /// Game whose referee resumed.
        game_id: Vec<u8>,
        /// Leadership term that resumed.
        term: u64,
        /// Referee's signature over the restoration statement.
        signature: Vec<u8>,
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
    /// A completed turn certificate, optionally activating an approved roster.
    TurnCertificate {
        /// Signed completed-turn record.
        certificate: turnstate::SignedCertificate<R, A>,
        /// Player-signed action batches accepted into this turn.
        signed_batches: Vec<SignedActionBatch<A>>,
        /// Roster transition committed at this turn boundary, if any.
        roster_change: Option<CommittedRosterChange>,
        /// Referee signature binding the roster transition to this turn
        /// certificate.
        roster_change_signature: Option<Vec<u8>>,
    },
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
/// from other signed statements. The client owns outer framing; the codec
/// owns the typed message body, including its versioning.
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

/// Durable storage for one-vote-per-term ballots and one roster approval per
/// game and old-roster epoch.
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

    /// Durably save a term and ballot before related leadership state is
    /// activated or a vote is signed/broadcast.
    ///
    /// # Errors
    ///
    /// Returns an error if the write is not durable.
    fn save(&self, state: &leadership::PersistedState) -> Result<(), Self::Error>;

    /// Load this peer's roster-change decision for one game and old epoch.
    ///
    /// At most one added peer may be approved in a given old-roster epoch.
    ///
    /// # Errors
    ///
    /// Returns an error if storage cannot be read.
    fn load_roster_approval(
        &self,
        game_id: &LeadershipGameId,
        old_roster_epoch: u64,
    ) -> Result<Option<(PeerId, Vec<u8>)>, Self::Error>;

    /// Durably record the one roster-change approval for a game and old epoch.
    ///
    /// Implementations must not replace an existing decision for another
    /// added peer or with different signature bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if the decision conflicts with a prior approval or
    /// cannot be durably stored.
    fn save_roster_approval(
        &self,
        game_id: &LeadershipGameId,
        old_roster_epoch: u64,
        added_peer: PeerId,
        signature: &[u8],
    ) -> Result<(), Self::Error>;
}

type RosterApprovalKey = (Vec<u8>, u64);
type StoredRosterApproval = (PeerId, Vec<u8>);

/// In-memory leadership storage, suitable for tests and non-persistent demos.
#[derive(Debug, Default)]
pub struct MemoryLeadershipStore {
    states: Mutex<BTreeMap<(Vec<u8>, u64), leadership::PersistedState>>,
    roster_approvals: Mutex<BTreeMap<RosterApprovalKey, StoredRosterApproval>>,
}

impl LeadershipStore for MemoryLeadershipStore {
    type Error = std::io::Error;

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

    fn load_roster_approval(
        &self,
        game_id: &LeadershipGameId,
        old_roster_epoch: u64,
    ) -> Result<Option<(PeerId, Vec<u8>)>, Self::Error> {
        let approvals = self
            .roster_approvals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(approvals
            .get(&(game_id.as_bytes().to_vec(), old_roster_epoch))
            .cloned())
    }

    fn save_roster_approval(
        &self,
        game_id: &LeadershipGameId,
        old_roster_epoch: u64,
        added_peer: PeerId,
        signature: &[u8],
    ) -> Result<(), Self::Error> {
        let mut approvals = self
            .roster_approvals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (game_id.as_bytes().to_vec(), old_roster_epoch);
        match approvals.get(&key) {
            Some(existing) if existing == &(added_peer, signature.to_vec()) => Ok(()),
            Some(_) => Err(std::io::Error::other(
                "conflicting roster approval already exists",
            )),
            None => {
                approvals.insert(key, (added_peer, signature.to_vec()));
                Ok(())
            }
        }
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
    /// Local reconnect-grace or replacement-election timer state changed.
    ElectionTimingChanged(ElectionTimingStatus),
    /// A peer asked the active game to consider admitting it.
    GameJoinRequested {
        /// Requesting mesh peer.
        peer: PeerId,
        /// Game the peer wants to join.
        game_id: Vec<u8>,
    },
    /// The application should prepare a snapshot for a proposed roster peer.
    RosterChangeProposed(RosterChangeProposal),
    /// A roster transition reached quorum and awaits a turn boundary.
    RosterChangeCommitted(CommittedRosterChange),
    /// One old-roster member approved the pending addition.
    RosterChangeApprovalReceived {
        /// Voter that approved the transition.
        voter: PeerId,
        /// Peer being added.
        added_peer: PeerId,
    },
    /// The roster changed at a signed turn boundary.
    RosterChangeActivated {
        /// Newly active roster.
        roster: Roster,
        /// Peer added in this transition.
        added_peer: PeerId,
    },
    /// A committed admission is awaiting application-owned state restoration.
    AdmissionStateRestoreRequested(CommittedRosterChange),
    /// The signed turn result that defines the admitted peer's starting state.
    AdmissionTurnBoundary {
        /// Signed completed-turn record.
        certificate: turnstate::SignedCertificate<R, A>,
        /// Player-signed batches accepted into this turn.
        signed_batches: Vec<SignedActionBatch<A>>,
        /// Roster transition activated at this boundary.
        roster_change: CommittedRosterChange,
        /// Referee signature binding the roster transition to the turn.
        roster_change_signature: Vec<u8>,
    },
    /// A mesh-only peer's admission became active after state restoration.
    AdmissionActivated {
        /// Newly active roster.
        roster: Roster,
        /// Restored turn after which the peer joined.
        next_turn: u64,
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
        /// Referee-signed record used to commit the turn.
        certificate: turnstate::SignedCertificate<R, A>,
        /// Player-signed batches accepted into this turn.
        signed_batches: Vec<SignedActionBatch<A>>,
        /// Roster transition activated at this turn boundary, if any.
        roster_change: Option<CommittedRosterChange>,
        /// Referee signature binding the roster transition to the certificate.
        roster_change_signature: Option<Vec<u8>>,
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

type TurnCheckpoint<C> =
    TurnCoordinatorCheckpoint<<C as ClientCodec>::TurnResult, <C as ClientCodec>::Action>;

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

    /// Return the stable peer-to-seat assignments of the current roster.
    #[must_use]
    pub fn seat_assignments(&self) -> Vec<(PeerId, SeatId)> {
        self.read_view().seat_assignments.clone()
    }

    /// Return the local peer's stable seat in the active roster, if any.
    #[must_use]
    pub fn local_seat(&self) -> Option<SeatId> {
        self.read_view().local_seat
    }

    /// Return the next turn identifier, including while leadership is paused.
    #[must_use]
    pub fn current_turn_id(&self) -> Option<TurnId> {
        self.read_view().turn_id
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

    /// Return the local reconnect-grace and replacement-election timer state.
    #[must_use]
    pub fn election_timing_status(&self) -> ElectionTimingStatus {
        self.read_view().election_timing
    }

    /// Return a complete snapshot of the active turn reducer, if one exists.
    ///
    /// Applications may persist this value in their own authenticated game
    /// checkpoint. For a full game restore, include it in
    /// [`RestoredGameState`] and call [`Self::restore_game_state`]. Use
    /// [`Self::restore_turn_checkpoint`] when leadership and the roster are
    /// already installed in this client.
    ///
    /// # Errors
    ///
    /// Returns an error if the client task has stopped.
    pub async fn turn_checkpoint(&self) -> Result<Option<TurnCheckpoint<C>>, ClientError>
    where
        C::Action: Clone,
        C::TurnResult: Clone,
    {
        let (reply, response) = oneshot::channel();
        self.send(Command::GetTurnCheckpoint { reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Restore the generic turn reducer from application-verified state.
    ///
    /// The application remains responsible for authenticating the checkpoint
    /// and restoring its game state. This method checks that the checkpoint
    /// belongs to the active game and roster, rebinds its leadership term to
    /// the current verified leadership state, and restores the reducer before
    /// resuming any pending reducer effects.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no game, leadership is in an election,
    /// the turn reducer has already advanced locally, the checkpoint does not
    /// match the game or roster, the checkpoint is internally invalid, or it
    /// represents a certified turn without the associated signed certificate.
    /// If the checkpoint contains player logs, use
    /// [`restore_turn_checkpoint_with_signed_batches`](Self::restore_turn_checkpoint_with_signed_batches).
    pub async fn restore_turn_checkpoint(
        &self,
        checkpoint: TurnCheckpoint<C>,
    ) -> Result<(), ClientError>
    where
        C::Action: Clone + Ord,
        C::TurnResult: Clone,
    {
        self.restore_turn_checkpoint_with_signed_batches(checkpoint, Vec::new())
            .await
    }

    /// Restore a turn reducer together with its already-collected signed batches.
    ///
    /// Use this during referee recovery when the reducer checkpoint contains
    /// player logs from an earlier leadership term.
    ///
    /// # Errors
    ///
    /// Returns an error if the checkpoint and signed batches do not match the
    /// active game, roster, or collected player logs.
    pub async fn restore_turn_checkpoint_with_signed_batches(
        &self,
        checkpoint: TurnCheckpoint<C>,
        signed_batches: Vec<SignedActionBatch<C::Action>>,
    ) -> Result<(), ClientError>
    where
        C::Action: Clone + Ord,
        C::TurnResult: Clone,
    {
        let (reply, response) = oneshot::channel();
        self.send(Command::RestoreTurnCheckpoint {
            checkpoint,
            signed_batches,
            reply,
        })
        .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Restore a complete game roster and leadership state from application-
    /// verified state, then restore its active turn reducer when supplied.
    ///
    /// The application must verify its checkpoint signature and history chain
    /// before calling this method. The client verifies the leadership proof,
    /// local membership, seat mapping, turn continuity, and persisted vote.
    ///
    /// # Errors
    ///
    /// Returns an error if the checkpoint conflicts with an active game, is
    /// inconsistent, fails leadership verification, or conflicts with the
    /// locally persisted election vote.
    pub async fn restore_game_state(
        &self,
        state: RestoredGameState<C::Action, C::TurnResult>,
    ) -> Result<(), ClientError>
    where
        C::Action: Clone + Ord,
        C::TurnResult: Clone,
    {
        let (reply, response) = oneshot::channel();
        self.send(Command::RestoreGameState {
            state: Box::new(state),
            reply,
        })
        .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Validate a signed game checkpoint without installing it.
    ///
    /// This is useful for applications receiving history for a peer that is
    /// not yet in the checkpoint's current roster, such as a late joiner.
    ///
    /// # Errors
    ///
    /// Returns an error if checkpoint identity, roster continuity, signatures,
    /// turn history, or pending action batches are invalid.
    pub async fn validate_game_state(
        &self,
        state: RestoredGameState<C::Action, C::TurnResult>,
    ) -> Result<(), ClientError>
    where
        C::Action: Clone + Ord,
        C::TurnResult: Clone,
    {
        let (reply, response) = oneshot::channel();
        self.send(Command::ValidateGameState {
            state: Box::new(state),
            reply,
        })
        .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Return the signed active-leadership proof, if this client has verified
    /// an active referee.
    ///
    /// # Errors
    ///
    /// Returns an error if the client task has stopped or the proof cannot be
    /// encoded.
    pub async fn leadership_proof(&self) -> Result<Option<Vec<u8>>, ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::GetLeadershipProof { reply }).await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Ask peers in the mesh to consider admitting this peer to an active game.
    ///
    /// # Errors
    ///
    /// Returns an error if encoding fails or any mesh send fails.
    pub async fn request_game_admission(
        &self,
        game_id: LeadershipGameId,
    ) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::RequestGameAdmission { game_id, reply })
            .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Propose that the current active referee add one mesh peer to the next
    /// roster epoch.
    ///
    /// # Errors
    ///
    /// Returns an error if this peer is not the active referee or the
    /// transition is invalid.
    pub async fn propose_roster_addition(&self, added_peer: PeerId) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::ProposeRosterAddition { added_peer, reply })
            .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Approve a proposed roster addition as a member of its old roster.
    ///
    /// Approval is durably recorded before its signature is broadcast.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid proposal, conflicting prior approval,
    /// persistence failure, or signing/send failure.
    pub async fn approve_roster_change(
        &self,
        proposal: RosterChangeProposal,
    ) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::ApproveRosterChange { proposal, reply })
            .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
    }

    /// Confirm that the application restored the snapshot through the signed
    /// admission turn boundary. The peer joins the active roster only after
    /// both this confirmation and the boundary certificate are received.
    ///
    /// # Errors
    ///
    /// Returns an error if no committed admission is awaiting restoration or
    /// its turn boundary has not yet been received.
    pub async fn confirm_admission_state_restored(&self) -> Result<(), ClientError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::ConfirmAdmissionStateRestored { reply })
            .await?;
        response
            .await
            .map_err(|_| ClientError::message("client task stopped"))?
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
    /// current turn, if the turn is outside its open/final-log-collection
    /// phases, or if signing fails.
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
    /// Peers that cannot currently receive application bytes are skipped, and
    /// a peer that disconnects during delivery does not prevent delivery to
    /// the remaining peers.
    ///
    /// # Errors
    ///
    /// Returns an error if encoding fails or a non-disconnect mesh send fails.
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
    pub(crate) seat_assignments: Vec<(PeerId, SeatId)>,
    pub(crate) local_seat: Option<SeatId>,
    pub(crate) leadership: Option<LeadershipState>,
    pub(crate) turn_id: Option<TurnId>,
    pub(crate) turn: Option<TurnStatus>,
    pub(crate) election_timing: ElectionTimingStatus,
}

pub(crate) enum Command<C: ClientCodec> {
    RequestGameAdmission {
        game_id: LeadershipGameId,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    ProposeRosterAddition {
        added_peer: PeerId,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    ApproveRosterChange {
        proposal: RosterChangeProposal,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    ConfirmAdmissionStateRestored {
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    StartGame {
        game_id: LeadershipGameId,
        reply: oneshot::Sender<Result<Roster, ClientError>>,
    },
    ConfirmStateRestored {
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    GetTurnCheckpoint {
        reply: oneshot::Sender<Result<Option<TurnCheckpoint<C>>, ClientError>>,
    },
    RestoreTurnCheckpoint {
        checkpoint: TurnCheckpoint<C>,
        signed_batches: Vec<SignedActionBatch<C::Action>>,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    RestoreGameState {
        state: Box<RestoredGameState<C::Action, C::TurnResult>>,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    ValidateGameState {
        state: Box<RestoredGameState<C::Action, C::TurnResult>>,
        reply: oneshot::Sender<Result<(), ClientError>>,
    },
    GetLeadershipProof {
        reply: oneshot::Sender<Result<Option<Vec<u8>>, ClientError>>,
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
    fn memory_store_rejects_conflicting_roster_approvals() {
        let store = MemoryLeadershipStore::default();
        let game_id = LeadershipGameId::new([1, 2, 3]).expect("valid game id");
        let added_peer = PeerId::from([9; 32]);
        let signature = [7, 8, 9];

        store
            .save_roster_approval(&game_id, 4, added_peer, &signature)
            .expect("save approval");
        assert_eq!(
            store
                .load_roster_approval(&game_id, 4)
                .expect("load approval"),
            Some((added_peer, signature.to_vec()))
        );
        store
            .save_roster_approval(&game_id, 4, added_peer, &signature)
            .expect("idempotent save");
        assert!(
            store
                .save_roster_approval(&game_id, 4, PeerId::from([8; 32]), &signature)
                .is_err()
        );
    }

    #[test]
    fn election_timing_defaults_match_the_networking_prototype() {
        let timing = ElectionTiming::default();
        assert_eq!(timing.reconnect_grace, Duration::from_secs(10));
        assert_eq!(timing.replacement_timeout, Duration::from_secs(15));
        assert_eq!(timing.status_interval, Duration::from_secs(1));
    }

    #[test]
    fn generic_turn_actions_preserve_custom_values() {
        let custom = Action::Custom(String::from("build"));
        let entry = turnstate::LogEntry { action: custom };

        assert_eq!(entry.action, Action::Custom(String::from("build")));
    }
}
