//! Internal game, roster-transition, and admission state.

use super::{
    BTreeMap, ClientCodec, ClientError, LeadershipGameId, LeadershipMachine, LeadershipTerm,
    PeerId, Roster, SeatId, SignedActionBatch, SignedCertificate, TurnContext, TurnCoordinator,
    TurnId,
};

/// The local leadership, roster, and turn state for one active game.
pub(super) struct Game<K: ClientCodec> {
    /// Opaque identifier of the active game.
    pub(super) id: LeadershipGameId,
    /// Current fixed roster and membership epoch.
    pub(super) roster: Roster,
    /// Stable peer-to-seat assignments for the active roster.
    pub(super) seats: BTreeMap<PeerId, SeatId>,
    /// Leadership reducer for this game.
    pub(super) machine: LeadershipMachine,
    /// Identifier of the next turn to be played.
    pub(super) turn_id: u64,
    /// Most recently completed turn, if one exists.
    pub(super) previous_turn: Option<TurnId>,
    /// Reducer for the active turn, when leadership is active.
    pub(super) coordinator: Option<TurnCoordinator<K::TurnResult, K::Action>>,
    /// Latest readiness revision emitted by this peer.
    pub(super) local_ready_revision: u64,
    /// Most recently applied signed turn certificate.
    pub(super) last_certificate: Option<SignedCertificate<K::TurnResult, K::Action>>,
    /// Verified player batches collected for the active turn.
    pub(super) signed_batches: BTreeMap<SeatId, SignedActionBatch<K::Action>>,
    /// Term in which this peer has already voted locally.
    pub(super) local_voted_term: Option<u64>,
    /// Clock deadline before replacement voting is allowed.
    pub(super) reconnect_grace_deadline: Option<u64>,
    /// Term and deadline for retrying a stalled replacement election.
    pub(super) replacement_election_deadline: Option<(u64, u64)>,
    /// Next replacement-election term awaiting its deterministic candidate.
    pub(super) pending_restart_term: Option<u64>,
    /// Roster transition currently collecting approvals or awaiting activation.
    pub(super) pending_roster_change: Option<PendingRosterChange>,
}

/// An in-progress roster proposal and its collected approvals.
#[derive(Debug, Clone)]
pub(super) struct PendingRosterChange {
    /// Exact roster transition being approved.
    pub(super) proposal: crate::RosterChangeProposal,
    /// Verified old-roster approval signatures keyed by voter.
    pub(super) approvals: BTreeMap<PeerId, Vec<u8>>,
    /// Quorum certificate once enough approvals have arrived.
    pub(super) certificate: Option<crate::CommittedRosterChange>,
}

/// A committed admission awaiting its turn boundary and state restore.
#[derive(Debug, Clone)]
pub(super) struct PendingAdmission {
    /// Quorum-certified roster transition to activate.
    pub(super) committed: crate::CommittedRosterChange,
    /// Progress of the new peer's restore and boundary acknowledgments.
    pub(super) progress: AdmissionProgress,
}

/// The application restore and turn-boundary acknowledgments for admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct AdmissionProgress {
    /// Completed turn boundary advertised by the active referee.
    pub(super) boundary: Option<u64>,
    /// Whether the application confirmed restoration through the boundary.
    pub(super) state_restored: bool,
}

impl AdmissionProgress {
    /// Record the one signed completed-turn boundary for this admission.
    pub(super) fn record_boundary(&mut self, turn_id: u64) -> Result<bool, ClientError> {
        match self.boundary {
            Some(previous) if previous == turn_id => Ok(false),
            Some(_) => Err(ClientError::message(
                "admission received conflicting turn boundaries",
            )),
            None => {
                self.boundary = Some(turn_id);
                Ok(true)
            }
        }
    }

    /// Record application restoration after the boundary has been received.
    pub(super) fn confirm_state_restored(&mut self) -> Result<bool, ClientError> {
        if self.boundary.is_none() {
            return Err(ClientError::message(
                "the signed admission turn boundary has not been received",
            ));
        }
        self.state_restored = true;
        Ok(true)
    }
}

impl<K: ClientCodec> Game<K> {
    /// Build this game's current turn context for a leadership term.
    pub(super) fn context(&self, term: u64) -> TurnContext {
        TurnContext {
            game_id: turnstate::GameId::new(self.id.as_bytes().to_vec()),
            turn_id: TurnId(self.turn_id),
            leadership_term: LeadershipTerm(term),
        }
    }

    /// Look up the stable seat assigned to a peer.
    pub(super) fn seat(&self, peer: PeerId) -> Option<SeatId> {
        self.seats.get(&peer).copied()
    }

    /// Find the roster peer assigned to a stable seat.
    pub(super) fn peer_for_seat(&self, seat: SeatId) -> Option<PeerId> {
        self.seats
            .iter()
            .find_map(|(peer, known_seat)| (*known_seat == seat).then_some(*peer))
    }
}
