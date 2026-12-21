//! Deterministic turn lifecycle reducer.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::model::{
    ActionOrigin, AttributedLog, CertificateBody, ReadyUpdate, SeatId, SignedCertificate,
    TurnContext, TurnId, TurnLog, TurnResolution,
};

/// Observable phase of one turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnPhase {
    /// Players may add actions and change readiness.
    Open,
    /// The referee has closed action entry and is collecting final logs.
    CollectingLogs,
    /// The log deadline passed and referee-generated logs are requested.
    WaitingForAiLogs,
    /// All logs are collected and the caller must validate and resolve them.
    AwaitingResolution,
    /// The caller must sign the prepared certificate body.
    AwaitingSignature,
    /// The signed certificate has been handed to the caller for gossip.
    Certified,
}

/// Input handled by [`TurnCoordinator`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input<R, A = std::convert::Infallible> {
    /// A participant's latest ready or unready vote.
    Ready(ReadyUpdate),
    /// The caller reports that the referee's turn timer expired.
    TurnTimerExpired(TurnContext),
    /// The caller reports that the referee closed action entry.
    TurnClosed {
        /// Turn that was closed.
        context: TurnContext,
        /// Why the referee closed it.
        reason: TurnClosingReason,
    },
    /// A player's final log for the closed turn.
    FinalLog(TurnLog<A>),
    /// The caller reports that the final-log collection deadline expired.
    LogCollectionDeadline(TurnContext),
    /// A referee-generated log for a seat missing its final log.
    AiLog(TurnLog<A>),
    /// The caller's rule-checked result for all collected logs.
    Resolved(TurnResolution<R, A>),
    /// Signature bytes returned by the caller's signing adapter.
    CertificateSigned(Vec<u8>),
}

/// Side effect for the caller to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect<R, A = std::convert::Infallible> {
    /// Broadcast that players must stop adding actions and submit final logs.
    TurnClosing {
        /// Turn being closed.
        context: TurnContext,
        /// Why the turn was closed.
        reason: TurnClosingReason,
    },
    /// Request referee-generated logs for seats that missed the deadline.
    RequestAiLogs {
        /// Context of the turn.
        context: TurnContext,
        /// Seats for which the caller must supply AI logs.
        seats: BTreeSet<SeatId>,
    },
    /// Ask the caller to validate and resolve the ordered collected logs.
    ResolveTurn {
        /// Context of the turn.
        context: TurnContext,
        /// Collected logs in seat order, with their source attribution.
        logs: Vec<AttributedLog<A>>,
    },
    /// Ask the caller to sign the whole-turn certificate body.
    SignCertificate(CertificateBody<R, A>),
    /// Gossip the signed certificate to authorized participants.
    GossipCertificate(SignedCertificate<R, A>),
}

/// Why the referee closed action entry for a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnClosingReason {
    /// Every participant's latest vote was ready.
    AllReady,
    /// The referee's turn timer expired.
    TimerExpired,
}

/// Error returned when a turn input violates the current protocol state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnstateError {
    /// A turn must have at least one participant.
    EmptyParticipants,
    /// A participant appeared more than once in the roster.
    DuplicateParticipant(SeatId),
    /// An input belongs to a different game, turn, or leadership term.
    WrongContext,
    /// An input names a seat outside the turn roster.
    UnknownSeat(SeatId),
    /// An input is not valid in the current turn phase.
    UnexpectedPhase {
        /// Phase required by the input.
        expected: TurnPhase,
        /// Current phase.
        actual: TurnPhase,
    },
    /// A participant sent a different final log after one was already stored.
    ConflictingLog(SeatId),
    /// The referee supplied an AI log for a seat that was not awaiting one.
    UnexpectedAiLog(SeatId),
    /// A resolved action was not present in the attributed submitted logs.
    UnsubmittedAction(SeatId),
    /// The coordinator entered signing without a pending certificate body.
    MissingPendingCertificate,
    /// A checkpoint contains state that is inconsistent with its phase or
    /// participant roster.
    InvalidCheckpoint,
}

impl fmt::Display for TurnstateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyParticipants => f.write_str("a turn requires at least one participant"),
            Self::DuplicateParticipant(seat) => {
                write!(f, "participant seat {} appears more than once", seat.0)
            }
            Self::WrongContext => f.write_str("input belongs to a different turn context"),
            Self::UnknownSeat(seat) => {
                write!(f, "seat {} is not a participant in this turn", seat.0)
            }
            Self::UnexpectedPhase { expected, actual } => {
                write!(
                    f,
                    "input requires phase {expected:?}, current phase is {actual:?}"
                )
            }
            Self::ConflictingLog(seat) => {
                write!(f, "seat {} submitted conflicting final logs", seat.0)
            }
            Self::UnexpectedAiLog(seat) => {
                write!(f, "seat {} is not awaiting a referee-generated log", seat.0)
            }
            Self::UnsubmittedAction(seat) => {
                write!(f, "resolved action for seat {} was not submitted", seat.0)
            }
            Self::MissingPendingCertificate => {
                f.write_str("no certificate body is pending signature")
            }
            Self::InvalidCheckpoint => f.write_str("turn coordinator checkpoint is inconsistent"),
        }
    }
}

impl std::error::Error for TurnstateError {}

/// Deterministic reducer for readiness, log collection, and certificate flow.
///
/// The caller owns the timer, event loop, action validation, resolution,
/// signing, and network effects.
#[derive(Debug)]
pub struct TurnCoordinator<R, A = std::convert::Infallible> {
    context: TurnContext,
    previous_turn: Option<TurnId>,
    participants: BTreeSet<SeatId>,
    ready: BTreeMap<SeatId, (u64, bool)>,
    logs: BTreeMap<SeatId, AttributedLog<A>>,
    missing_ai_logs: BTreeSet<SeatId>,
    phase: TurnPhase,
    pending_certificate: Option<CertificateBody<R, A>>,
}

/// Complete reducer state needed to resume a turn coordinator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnCoordinatorCheckpoint<R, A = std::convert::Infallible> {
    /// Game, turn, and leadership context.
    pub context: TurnContext,
    /// Previous completed turn.
    pub previous_turn: Option<TurnId>,
    /// Fixed participant seats.
    pub participants: Vec<SeatId>,
    /// Latest readiness revision and value per seat.
    pub readiness: Vec<(SeatId, u64, bool)>,
    /// Accepted player/referee logs collected for this turn.
    pub logs: Vec<AttributedLog<A>>,
    /// Seats still awaiting referee-generated logs.
    pub missing_ai_logs: Vec<SeatId>,
    /// Current reducer phase.
    pub phase: TurnPhase,
    /// Certificate body waiting for its signature, if any.
    pub pending_certificate: Option<CertificateBody<R, A>>,
}

impl<R, A> TurnCoordinator<R, A> {
    /// Create a coordinator for one turn and its fixed participant set.
    ///
    /// # Errors
    /// Returns [`TurnstateError::EmptyParticipants`] for an empty roster or
    /// [`TurnstateError::DuplicateParticipant`] if a seat appears more than
    /// once.
    pub fn new(
        context: TurnContext,
        previous_turn: Option<TurnId>,
        participants: impl IntoIterator<Item = SeatId>,
    ) -> Result<Self, TurnstateError> {
        let mut participant_set = BTreeSet::new();
        for seat in participants {
            if !participant_set.insert(seat) {
                return Err(TurnstateError::DuplicateParticipant(seat));
            }
        }
        if participant_set.is_empty() {
            return Err(TurnstateError::EmptyParticipants);
        }

        Ok(Self {
            context,
            previous_turn,
            participants: participant_set,
            ready: BTreeMap::new(),
            logs: BTreeMap::new(),
            missing_ai_logs: BTreeSet::new(),
            phase: TurnPhase::Open,
            pending_certificate: None,
        })
    }

    /// Context for the turn managed by this coordinator.
    #[must_use]
    pub const fn context(&self) -> &TurnContext {
        &self.context
    }

    /// Current turn phase.
    #[must_use]
    pub const fn phase(&self) -> TurnPhase {
        self.phase
    }

    /// Seats included in this turn's fixed participant set.
    #[must_use]
    pub const fn participants(&self) -> &BTreeSet<SeatId> {
        &self.participants
    }

    /// Capture the complete current reducer state.
    #[must_use]
    pub fn checkpoint(&self) -> TurnCoordinatorCheckpoint<R, A>
    where
        R: Clone,
        A: Clone,
    {
        TurnCoordinatorCheckpoint {
            context: self.context.clone(),
            previous_turn: self.previous_turn,
            participants: self.participants.iter().copied().collect(),
            readiness: self
                .ready
                .iter()
                .map(|(seat, (revision, ready))| (*seat, *revision, *ready))
                .collect(),
            logs: self.logs.values().cloned().collect(),
            missing_ai_logs: self.missing_ai_logs.iter().copied().collect(),
            phase: self.phase,
            pending_certificate: self.pending_certificate.clone(),
        }
    }

    /// Return any caller effects that remain pending after restoring this
    /// coordinator from a checkpoint.
    ///
    /// # Errors
    /// Returns [`TurnstateError::MissingPendingCertificate`] if the
    /// coordinator is awaiting a signature without its certificate body.
    pub fn resume_effects(&self) -> Result<Vec<Effect<R, A>>, TurnstateError>
    where
        R: Clone,
        A: Clone,
    {
        let effects = match self.phase {
            TurnPhase::AwaitingResolution => {
                let logs = self
                    .participants
                    .iter()
                    .filter_map(|seat| self.logs.get(seat).cloned())
                    .collect();
                vec![Effect::ResolveTurn {
                    context: self.context.clone(),
                    logs,
                }]
            }
            TurnPhase::WaitingForAiLogs => vec![Effect::RequestAiLogs {
                context: self.context.clone(),
                seats: self.missing_ai_logs.clone(),
            }],
            TurnPhase::AwaitingSignature => vec![Effect::SignCertificate(
                self.pending_certificate
                    .clone()
                    .ok_or(TurnstateError::MissingPendingCertificate)?,
            )],
            TurnPhase::Open | TurnPhase::CollectingLogs | TurnPhase::Certified => Vec::new(),
        };
        Ok(effects)
    }

    /// Restore a coordinator from a validated checkpoint.
    ///
    /// # Errors
    /// Returns [`TurnstateError::InvalidCheckpoint`] when the checkpoint's
    /// phase, participant set, logs, readiness, or pending certificate are
    /// inconsistent.
    pub fn restore(checkpoint: TurnCoordinatorCheckpoint<R, A>) -> Result<Self, TurnstateError> {
        let participants: BTreeSet<_> = checkpoint.participants.iter().copied().collect();
        if participants.is_empty() || participants.len() != checkpoint.participants.len() {
            return Err(TurnstateError::InvalidCheckpoint);
        }

        let mut ready = BTreeMap::new();
        for (seat, revision, is_ready) in checkpoint.readiness {
            if !participants.contains(&seat) || ready.insert(seat, (revision, is_ready)).is_some() {
                return Err(TurnstateError::InvalidCheckpoint);
            }
        }

        let mut logs = BTreeMap::new();
        for log in checkpoint.logs {
            if !participants.contains(&log.seat) || logs.insert(log.seat, log).is_some() {
                return Err(TurnstateError::InvalidCheckpoint);
            }
        }

        let missing_ai_logs: BTreeSet<_> = checkpoint.missing_ai_logs.iter().copied().collect();
        if missing_ai_logs.len() != checkpoint.missing_ai_logs.len()
            || !missing_ai_logs
                .iter()
                .all(|seat| participants.contains(seat) && !logs.contains_key(seat))
        {
            return Err(TurnstateError::InvalidCheckpoint);
        }

        let logs_are_complete = logs.len() == participants.len();
        let expected_missing: BTreeSet<_> = participants
            .difference(&logs.keys().copied().collect())
            .copied()
            .collect();
        let pending_certificate_matches =
            checkpoint
                .pending_certificate
                .as_ref()
                .is_some_and(|certificate| {
                    certificate.context == checkpoint.context
                        && certificate.previous_turn == checkpoint.previous_turn
                });
        let phase_is_valid = match checkpoint.phase {
            TurnPhase::Open => {
                logs.is_empty()
                    && missing_ai_logs.is_empty()
                    && checkpoint.pending_certificate.is_none()
            }
            TurnPhase::CollectingLogs => {
                !logs_are_complete
                    && missing_ai_logs.is_empty()
                    && checkpoint.pending_certificate.is_none()
            }
            TurnPhase::WaitingForAiLogs => {
                !missing_ai_logs.is_empty()
                    && missing_ai_logs == expected_missing
                    && checkpoint.pending_certificate.is_none()
            }
            TurnPhase::AwaitingResolution | TurnPhase::Certified => {
                logs_are_complete
                    && missing_ai_logs.is_empty()
                    && checkpoint.pending_certificate.is_none()
            }
            TurnPhase::AwaitingSignature => {
                logs_are_complete && missing_ai_logs.is_empty() && pending_certificate_matches
            }
        };
        if !phase_is_valid {
            return Err(TurnstateError::InvalidCheckpoint);
        }

        Ok(Self {
            context: checkpoint.context,
            previous_turn: checkpoint.previous_turn,
            participants,
            ready,
            logs,
            missing_ai_logs,
            phase: checkpoint.phase,
            pending_certificate: checkpoint.pending_certificate,
        })
    }

    /// Apply one input and return effects for the caller to execute.
    ///
    /// Stale readiness revisions and timer/deadline events delivered after
    /// their phase has ended are ignored. Invalid logs, contexts, and
    /// resolutions return an error without advancing the state.
    ///
    /// # Errors
    /// Returns an error for a wrong context, unknown seat, unexpected phase,
    /// conflicting log, unexpected AI log, or a resolution that contains an
    /// action absent from the submitted logs.
    pub fn handle(&mut self, input: Input<R, A>) -> Result<Vec<Effect<R, A>>, TurnstateError>
    where
        R: Clone,
        A: Clone + Ord,
    {
        match input {
            Input::Ready(update) => self.handle_ready(&update),
            Input::TurnTimerExpired(context) => {
                self.check_context(&context)?;
                self.handle_turn_closed(&context, TurnClosingReason::TimerExpired)
            }
            Input::TurnClosed { context, reason } => self.handle_turn_closed(&context, reason),
            Input::FinalLog(log) => self.handle_log(log, ActionOrigin::Player),
            Input::LogCollectionDeadline(context) => self.handle_collection_deadline(&context),
            Input::AiLog(log) => self.handle_ai_log(log),
            Input::Resolved(resolution) => self.handle_resolution(resolution),
            Input::CertificateSigned(signature) => self.handle_signed_certificate(signature),
        }
    }

    fn handle_turn_closed(
        &mut self,
        context: &TurnContext,
        reason: TurnClosingReason,
    ) -> Result<Vec<Effect<R, A>>, TurnstateError> {
        self.check_context(context)?;
        if self.phase == TurnPhase::Open {
            Ok(self.close_turn(reason))
        } else {
            Ok(Vec::new())
        }
    }

    fn handle_ready(&mut self, update: &ReadyUpdate) -> Result<Vec<Effect<R, A>>, TurnstateError> {
        self.check_context(&update.context)?;
        self.check_seat(update.seat)?;
        if self.phase != TurnPhase::Open {
            return Ok(Vec::new());
        }
        if self
            .ready
            .get(&update.seat)
            .is_some_and(|(revision, _)| update.revision <= *revision)
        {
            return Ok(Vec::new());
        }

        self.ready
            .insert(update.seat, (update.revision, update.ready));
        if self
            .participants
            .iter()
            .all(|seat| self.ready.get(seat).is_some_and(|(_, is_ready)| *is_ready))
        {
            Ok(self.close_turn(TurnClosingReason::AllReady))
        } else {
            Ok(Vec::new())
        }
    }

    fn close_turn(&mut self, reason: TurnClosingReason) -> Vec<Effect<R, A>> {
        self.phase = TurnPhase::CollectingLogs;
        vec![Effect::TurnClosing {
            context: self.context.clone(),
            reason,
        }]
    }

    fn handle_log(
        &mut self,
        log: TurnLog<A>,
        origin: ActionOrigin,
    ) -> Result<Vec<Effect<R, A>>, TurnstateError>
    where
        R: Clone,
        A: Clone + PartialEq,
    {
        self.check_context(&log.context)?;
        self.check_seat(log.seat)?;
        if let Some(previous) = self.logs.get(&log.seat) {
            if previous.origin == origin
                && previous.entries == log.entries
                && previous.seat == log.seat
            {
                return Ok(Vec::new());
            }
            return Err(TurnstateError::ConflictingLog(log.seat));
        }

        if origin == ActionOrigin::Player && self.phase != TurnPhase::CollectingLogs {
            return Err(TurnstateError::UnexpectedPhase {
                expected: TurnPhase::CollectingLogs,
                actual: self.phase,
            });
        }
        if origin == ActionOrigin::RefereeAi
            && (self.phase != TurnPhase::WaitingForAiLogs
                || !self.missing_ai_logs.contains(&log.seat))
        {
            return Err(TurnstateError::UnexpectedAiLog(log.seat));
        }

        let seat = log.seat;
        self.logs
            .insert(seat, AttributedLog::from_turn_log(log, origin));
        if origin == ActionOrigin::RefereeAi {
            self.missing_ai_logs.remove(&seat);
            if self.missing_ai_logs.is_empty() {
                return Ok(self.begin_resolution());
            }
        } else if self.logs.len() == self.participants.len() {
            return Ok(self.begin_resolution());
        }
        Ok(Vec::new())
    }

    fn handle_collection_deadline(
        &mut self,
        context: &TurnContext,
    ) -> Result<Vec<Effect<R, A>>, TurnstateError>
    where
        R: Clone,
        A: Clone,
    {
        self.check_context(context)?;
        if self.phase != TurnPhase::CollectingLogs {
            return Ok(Vec::new());
        }

        self.missing_ai_logs = self
            .participants
            .difference(&self.logs.keys().copied().collect())
            .copied()
            .collect();
        if self.missing_ai_logs.is_empty() {
            return Ok(self.begin_resolution());
        }

        self.phase = TurnPhase::WaitingForAiLogs;
        Ok(vec![Effect::RequestAiLogs {
            context: self.context.clone(),
            seats: self.missing_ai_logs.clone(),
        }])
    }

    fn handle_ai_log(&mut self, log: TurnLog<A>) -> Result<Vec<Effect<R, A>>, TurnstateError>
    where
        R: Clone,
        A: Clone + PartialEq,
    {
        self.check_context(&log.context)?;
        self.check_seat(log.seat)?;
        if let Some(previous) = self.logs.get(&log.seat) {
            if previous.origin == ActionOrigin::RefereeAi
                && previous.entries == log.entries
                && previous.seat == log.seat
            {
                return Ok(Vec::new());
            }
            return Err(TurnstateError::ConflictingLog(log.seat));
        }
        self.handle_log(log, ActionOrigin::RefereeAi)
    }

    fn begin_resolution(&mut self) -> Vec<Effect<R, A>>
    where
        A: Clone,
    {
        self.phase = TurnPhase::AwaitingResolution;
        let logs = self
            .participants
            .iter()
            .filter_map(|seat| self.logs.get(seat).cloned())
            .collect();
        vec![Effect::ResolveTurn {
            context: self.context.clone(),
            logs,
        }]
    }

    fn handle_resolution(
        &mut self,
        resolution: TurnResolution<R, A>,
    ) -> Result<Vec<Effect<R, A>>, TurnstateError>
    where
        R: Clone,
        A: Clone + Ord,
    {
        self.check_context(&resolution.context)?;
        if self.phase != TurnPhase::AwaitingResolution {
            return Err(TurnstateError::UnexpectedPhase {
                expected: TurnPhase::AwaitingResolution,
                actual: self.phase,
            });
        }

        let mut available = BTreeMap::new();
        for log in self.logs.values() {
            for entry in &log.entries {
                *available
                    .entry((log.seat, log.origin, entry.action.clone()))
                    .or_insert(0_usize) += 1;
            }
        }
        for action in &resolution.accepted_actions {
            let Some(count) =
                available.get_mut(&(action.seat, action.origin, action.action.clone()))
            else {
                return Err(TurnstateError::UnsubmittedAction(action.seat));
            };
            if *count == 0 {
                return Err(TurnstateError::UnsubmittedAction(action.seat));
            }
            *count -= 1;
        }

        let body = CertificateBody {
            context: self.context.clone(),
            previous_turn: self.previous_turn,
            accepted_actions: resolution.accepted_actions,
            result: resolution.result,
        };
        self.pending_certificate = Some(body.clone());
        self.phase = TurnPhase::AwaitingSignature;
        Ok(vec![Effect::SignCertificate(body)])
    }

    fn handle_signed_certificate(
        &mut self,
        signature: Vec<u8>,
    ) -> Result<Vec<Effect<R, A>>, TurnstateError> {
        if self.phase != TurnPhase::AwaitingSignature {
            return Err(TurnstateError::UnexpectedPhase {
                expected: TurnPhase::AwaitingSignature,
                actual: self.phase,
            });
        }
        let Some(body) = self.pending_certificate.take() else {
            return Err(TurnstateError::MissingPendingCertificate);
        };
        self.phase = TurnPhase::Certified;
        Ok(vec![Effect::GossipCertificate(SignedCertificate {
            body,
            signature,
        })])
    }

    fn check_context(&self, context: &TurnContext) -> Result<(), TurnstateError> {
        if context == &self.context {
            Ok(())
        } else {
            Err(TurnstateError::WrongContext)
        }
    }

    fn check_seat(&self, seat: SeatId) -> Result<(), TurnstateError> {
        if self.participants.contains(&seat) {
            Ok(())
        } else {
            Err(TurnstateError::UnknownSeat(seat))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Action, GameId, LeadershipTerm, LocationId, LogEntry, ResolvedAction, SeatId,
        StructureTypeId, TurnId, UnitId, UnitTypeId,
    };

    const A: SeatId = SeatId(1);
    const B: SeatId = SeatId(2);

    fn context(turn: u64) -> TurnContext {
        TurnContext {
            game_id: GameId::new([1, 2, 3]),
            turn_id: TurnId(turn),
            leadership_term: LeadershipTerm(4),
        }
    }

    fn coordinator() -> TurnCoordinator<u32> {
        TurnCoordinator::new(context(8), Some(TurnId(7)), [A, B]).expect("valid roster")
    }

    fn ready(seat: SeatId, revision: u64, is_ready: bool) -> Input<u32> {
        Input::Ready(ReadyUpdate {
            context: context(8),
            seat,
            revision,
            ready: is_ready,
        })
    }

    fn final_log(seat: SeatId, actions: Vec<Action>) -> Input<u32> {
        Input::FinalLog(TurnLog {
            context: context(8),
            seat,
            entries: actions
                .into_iter()
                .map(|action| LogEntry { action })
                .collect(),
        })
    }

    fn move_unit(unit: u64, to: u64) -> Action {
        Action::MoveUnit {
            unit: UnitId(unit),
            to: LocationId(to),
        }
    }

    fn open_collection(machine: &mut TurnCoordinator<u32>) {
        machine
            .handle(Input::TurnTimerExpired(context(8)))
            .expect("timer event");
    }

    fn assert_checkpoint_restores(machine: &TurnCoordinator<u32>) {
        let checkpoint = machine.checkpoint();
        let restored = TurnCoordinator::restore(checkpoint.clone()).expect("valid checkpoint");
        assert_eq!(restored.checkpoint(), checkpoint);
    }

    #[test]
    fn latest_ready_revision_controls_all_ready_close() {
        let mut machine = coordinator();
        assert!(machine.handle(ready(A, 1, true)).expect("ready").is_empty());
        assert!(
            machine
                .handle(ready(A, 2, false))
                .expect("retract")
                .is_empty()
        );
        assert!(machine.handle(ready(B, 1, true)).expect("ready").is_empty());
        assert!(
            machine
                .handle(ready(A, 1, true))
                .expect("stale revision")
                .is_empty()
        );
        assert_eq!(machine.phase(), TurnPhase::Open);

        assert_eq!(
            machine.handle(ready(A, 3, true)).expect("ready"),
            vec![Effect::TurnClosing {
                context: context(8),
                reason: TurnClosingReason::AllReady,
            }]
        );
        assert_eq!(machine.phase(), TurnPhase::CollectingLogs);
    }

    #[test]
    fn timer_closes_and_late_readiness_does_not_reopen_turn() {
        let mut machine = coordinator();
        assert_eq!(
            machine
                .handle(Input::TurnTimerExpired(context(8)))
                .expect("timer"),
            vec![Effect::TurnClosing {
                context: context(8),
                reason: TurnClosingReason::TimerExpired,
            }]
        );
        assert!(
            machine
                .handle(ready(A, 1, true))
                .expect("late ready")
                .is_empty()
        );
        assert_eq!(machine.phase(), TurnPhase::CollectingLogs);
    }

    #[test]
    fn all_player_logs_are_resolved_in_seat_order() {
        let mut machine = coordinator();
        open_collection(&mut machine);
        assert!(
            machine
                .handle(final_log(B, vec![move_unit(2, 5)]))
                .expect("B log")
                .is_empty()
        );
        assert_eq!(
            machine
                .handle(final_log(A, vec![move_unit(1, 4)]))
                .expect("A log"),
            vec![Effect::ResolveTurn {
                context: context(8),
                logs: vec![
                    AttributedLog {
                        seat: A,
                        origin: ActionOrigin::Player,
                        entries: vec![LogEntry {
                            action: move_unit(1, 4),
                        }],
                    },
                    AttributedLog {
                        seat: B,
                        origin: ActionOrigin::Player,
                        entries: vec![LogEntry {
                            action: move_unit(2, 5),
                        }],
                    },
                ],
            }]
        );
        assert_eq!(machine.phase(), TurnPhase::AwaitingResolution);
    }

    #[test]
    fn application_actions_flow_through_logs_and_certificates() {
        let context = context(9);
        let action = Action::Custom(String::from("build"));
        let mut machine =
            TurnCoordinator::<u32, String>::new(context.clone(), Some(TurnId(8)), [A])
                .expect("valid participants");

        assert_eq!(
            machine
                .handle(Input::TurnClosed {
                    context: context.clone(),
                    reason: TurnClosingReason::TimerExpired,
                })
                .expect("close turn"),
            vec![Effect::TurnClosing {
                context: context.clone(),
                reason: TurnClosingReason::TimerExpired,
            }]
        );
        assert_eq!(
            machine
                .handle(Input::FinalLog(TurnLog::new(
                    context.clone(),
                    A,
                    [action.clone()],
                )))
                .expect("final log"),
            vec![Effect::ResolveTurn {
                context: context.clone(),
                logs: vec![AttributedLog {
                    seat: A,
                    origin: ActionOrigin::Player,
                    entries: vec![LogEntry {
                        action: action.clone(),
                    }],
                }],
            }]
        );
        assert_eq!(
            machine
                .handle(Input::Resolved(TurnResolution {
                    context: context.clone(),
                    accepted_actions: vec![ResolvedAction {
                        seat: A,
                        origin: ActionOrigin::Player,
                        action: action.clone(),
                    }],
                    result: 42,
                }))
                .expect("resolution"),
            vec![Effect::SignCertificate(CertificateBody {
                context,
                previous_turn: Some(TurnId(8)),
                accepted_actions: vec![ResolvedAction {
                    seat: A,
                    origin: ActionOrigin::Player,
                    action,
                }],
                result: 42,
            })]
        );
    }

    #[test]
    fn collection_deadline_requests_ai_logs_and_waits_for_them() {
        let mut machine = coordinator();
        open_collection(&mut machine);
        machine
            .handle(final_log(A, vec![move_unit(1, 4)]))
            .expect("A log");
        assert_eq!(
            machine
                .handle(Input::LogCollectionDeadline(context(8)))
                .expect("deadline"),
            vec![Effect::RequestAiLogs {
                context: context(8),
                seats: BTreeSet::from([B]),
            }]
        );
        assert_eq!(machine.phase(), TurnPhase::WaitingForAiLogs);

        let ai_action = Action::Construct {
            structure: StructureTypeId(2),
            at: LocationId(9),
        };
        let ai_log = TurnLog::new(context(8), B, [ai_action.clone()]);
        assert_eq!(
            machine.handle(Input::AiLog(ai_log)).expect("AI log"),
            vec![Effect::ResolveTurn {
                context: context(8),
                logs: vec![
                    AttributedLog {
                        seat: A,
                        origin: ActionOrigin::Player,
                        entries: vec![LogEntry {
                            action: move_unit(1, 4),
                        }],
                    },
                    AttributedLog {
                        seat: B,
                        origin: ActionOrigin::RefereeAi,
                        entries: vec![LogEntry {
                            action: Action::Construct {
                                structure: StructureTypeId(2),
                                at: LocationId(9),
                            },
                        }],
                    },
                ],
            }]
        );
        assert_eq!(machine.phase(), TurnPhase::AwaitingResolution);

        assert_eq!(
            machine
                .handle(Input::Resolved(TurnResolution {
                    context: context(8),
                    accepted_actions: vec![ResolvedAction {
                        seat: B,
                        origin: ActionOrigin::RefereeAi,
                        action: ai_action.clone(),
                    }],
                    result: 42,
                }))
                .expect("AI resolution"),
            vec![Effect::SignCertificate(CertificateBody {
                context: context(8),
                previous_turn: Some(TurnId(7)),
                accepted_actions: vec![ResolvedAction {
                    seat: B,
                    origin: ActionOrigin::RefereeAi,
                    action: ai_action,
                }],
                result: 42,
            })]
        );
    }

    #[test]
    fn resolution_is_signed_then_gossiped_as_one_certificate() {
        let mut machine = coordinator();
        open_collection(&mut machine);
        let action = Action::CreateUnit {
            unit_type: UnitTypeId(3),
            at: LocationId(6),
        };
        machine
            .handle(final_log(A, vec![action.clone()]))
            .expect("A log");
        let effects = machine
            .handle(final_log(B, vec![move_unit(2, 5)]))
            .expect("B log");
        assert!(matches!(effects.as_slice(), [Effect::ResolveTurn { .. }]));

        let resolution = TurnResolution {
            context: context(8),
            accepted_actions: vec![ResolvedAction {
                seat: A,
                origin: ActionOrigin::Player,
                action: action.clone(),
            }],
            result: 99,
        };
        assert_eq!(
            machine
                .handle(Input::Resolved(resolution))
                .expect("resolution"),
            vec![Effect::SignCertificate(CertificateBody {
                context: context(8),
                previous_turn: Some(TurnId(7)),
                accepted_actions: vec![ResolvedAction {
                    seat: A,
                    origin: ActionOrigin::Player,
                    action,
                }],
                result: 99,
            })]
        );
        assert_eq!(machine.phase(), TurnPhase::AwaitingSignature);

        assert_eq!(
            machine
                .handle(Input::CertificateSigned(vec![7, 8]))
                .expect("signed"),
            vec![Effect::GossipCertificate(SignedCertificate {
                body: CertificateBody {
                    context: context(8),
                    previous_turn: Some(TurnId(7)),
                    accepted_actions: vec![ResolvedAction {
                        seat: A,
                        origin: ActionOrigin::Player,
                        action: Action::CreateUnit {
                            unit_type: UnitTypeId(3),
                            at: LocationId(6),
                        },
                    }],
                    result: 99,
                },
                signature: vec![7, 8],
            })]
        );
        assert_eq!(machine.phase(), TurnPhase::Certified);
    }

    #[test]
    fn resolution_cannot_certify_an_unsubmitted_action() {
        let mut machine = coordinator();
        open_collection(&mut machine);
        machine
            .handle(final_log(A, vec![move_unit(1, 4)]))
            .expect("A log");
        machine
            .handle(final_log(B, vec![move_unit(2, 5)]))
            .expect("B log");

        let error = machine
            .handle(Input::Resolved(TurnResolution {
                context: context(8),
                accepted_actions: vec![ResolvedAction {
                    seat: A,
                    origin: ActionOrigin::Player,
                    action: Action::Construct {
                        structure: StructureTypeId(9),
                        at: LocationId(1),
                    },
                }],
                result: 0,
            }))
            .expect_err("unsubmitted action must not enter the certificate");
        assert_eq!(error, TurnstateError::UnsubmittedAction(A));
        assert_eq!(machine.phase(), TurnPhase::AwaitingResolution);
    }

    #[test]
    fn duplicate_logs_are_idempotent_but_conflicting_logs_fail() {
        let mut machine = coordinator();
        open_collection(&mut machine);
        let first = final_log(A, vec![move_unit(1, 4)]);
        assert!(machine.handle(first.clone()).expect("first").is_empty());
        assert!(machine.handle(first).expect("duplicate").is_empty());
        assert_eq!(
            machine
                .handle(final_log(A, vec![move_unit(1, 5)]))
                .expect_err("conflicting duplicate"),
            TurnstateError::ConflictingLog(A)
        );
    }

    #[test]
    fn checkpoints_restore_every_turn_phase_and_its_state() {
        let mut machine = coordinator();
        machine.handle(ready(A, 3, true)).expect("ready update");
        assert_checkpoint_restores(&machine);

        open_collection(&mut machine);
        assert_checkpoint_restores(&machine);
        machine.handle(final_log(A, vec![])).expect("A final log");
        machine
            .handle(Input::LogCollectionDeadline(context(8)))
            .expect("collection deadline");
        assert_checkpoint_restores(&machine);

        machine
            .handle(Input::AiLog(TurnLog::new(context(8), B, [])))
            .expect("B AI log");
        assert_checkpoint_restores(&machine);
        machine
            .handle(Input::Resolved(TurnResolution {
                context: context(8),
                accepted_actions: vec![],
                result: 42,
            }))
            .expect("resolution");
        assert_checkpoint_restores(&machine);
        machine
            .handle(Input::CertificateSigned(vec![1, 2, 3]))
            .expect("certificate signature");
        assert_checkpoint_restores(&machine);
    }

    #[test]
    fn restored_coordinator_reemits_pending_resolution_and_signature_work() {
        let mut machine = coordinator();
        open_collection(&mut machine);
        machine.handle(final_log(A, vec![])).expect("A final log");
        let ai_log_effects = machine
            .handle(Input::LogCollectionDeadline(context(8)))
            .expect("log collection deadline");
        let restored =
            TurnCoordinator::restore(machine.checkpoint()).expect("valid AI-log checkpoint");
        assert_eq!(
            restored.resume_effects().expect("resume AI-log request"),
            ai_log_effects
        );

        let mut machine = coordinator();
        open_collection(&mut machine);
        machine.handle(final_log(A, vec![])).expect("A final log");
        let resolution_effects = machine.handle(final_log(B, vec![])).expect("B final log");
        let restored =
            TurnCoordinator::restore(machine.checkpoint()).expect("valid resolution checkpoint");
        assert_eq!(
            restored.resume_effects().expect("resume resolution"),
            resolution_effects
        );

        let mut machine = restored;
        let signature_effects = machine
            .handle(Input::Resolved(TurnResolution {
                context: context(8),
                accepted_actions: vec![],
                result: 42,
            }))
            .expect("resolution");
        let restored =
            TurnCoordinator::restore(machine.checkpoint()).expect("valid signature checkpoint");
        assert_eq!(
            restored.resume_effects().expect("resume signature"),
            signature_effects
        );
    }

    #[test]
    fn restore_rejects_phase_inconsistent_checkpoints() {
        let mut checkpoint = coordinator().checkpoint();
        checkpoint.phase = TurnPhase::AwaitingSignature;
        assert_eq!(
            TurnCoordinator::restore(checkpoint).expect_err("missing certificate is invalid"),
            TurnstateError::InvalidCheckpoint
        );
    }
}
