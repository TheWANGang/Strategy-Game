//! Election commands, reconnect grace, and retry timers.

use super::{
    ClientAuth, ClientCodec, ClientError, ClientEvent, ClientTask, Clock, Duration,
    LeadershipInput, LeadershipState, LeadershipStore, PeerId, Roster, Transport,
};

impl<T, C, A, S, K> ClientTask<T, C, A, S, K>
where
    T: Transport + 'static,
    C: Clock + Clone + 'static,
    A: ClientAuth + Clone,
    S: LeadershipStore,
    K: ClientCodec,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as mesh::transport::PeerSession>::Channel: 'static,
{
    /// Choose the next election timer or status-refresh deadline.
    pub(super) fn next_timer_deadline(&mut self) -> Option<u64> {
        let mut deadline = self.game.as_ref().and_then(|game| {
            [
                game.reconnect_grace_deadline,
                game.replacement_election_deadline
                    .map(|(_, deadline)| deadline),
            ]
            .into_iter()
            .flatten()
            .min()
        });
        if deadline.is_some() && !self.election_timing.status_interval.is_zero() {
            let interval = duration_ms(self.election_timing.status_interval);
            let status_deadline = *self
                .status_refresh_deadline
                .get_or_insert_with(|| self.clock.now_ms().saturating_add(interval));
            deadline = Some(deadline.map_or(status_deadline, |timer| timer.min(status_deadline)));
        } else {
            self.status_refresh_deadline = None;
        }
        deadline
    }

    /// Advance any election timers that have reached their deadlines.
    pub(super) async fn handle_timers(&mut self) -> Result<(), ClientError> {
        let now = self.clock.now_ms();
        let (grace_expired, election_expired) = {
            let Some(game) = self.game.as_mut() else {
                return Ok(());
            };
            let grace_expired = game
                .reconnect_grace_deadline
                .is_some_and(|deadline| now >= deadline);
            if grace_expired {
                game.reconnect_grace_deadline = None;
            }
            let election_expired = game
                .replacement_election_deadline
                .is_some_and(|(_, deadline)| now >= deadline);
            if election_expired {
                game.replacement_election_deadline = None;
            }
            (grace_expired, election_expired)
        };

        if grace_expired {
            self.resume_replacement_election_after_grace().await?;
            if self
                .game
                .as_ref()
                .is_some_and(|game| game.pending_restart_term.is_some())
            {
                Box::pin(self.retry_replacement_election()).await?;
            }
        }
        if election_expired {
            self.retry_replacement_election().await?;
        }
        self.refresh_timing_status().await
    }

    /// Resume eligible replacement-election activity after reconnect grace.
    pub(super) async fn resume_replacement_election_after_grace(
        &mut self,
    ) -> Result<(), ClientError> {
        let local = self.mesh.local_id();
        if !self.election_timing.replacement_timeout.is_zero()
            && let Some(game) = &mut self.game
            && let LeadershipState::Voting {
                term,
                previous_referee: Some(_),
            } = game.machine.state()
            && game.replacement_election_deadline.is_none()
        {
            game.replacement_election_deadline = Some((
                *term,
                self.clock
                    .now_ms()
                    .saturating_add(duration_ms(self.election_timing.replacement_timeout)),
            ));
        }
        let action = self
            .game
            .as_ref()
            .and_then(|game| match game.machine.state() {
                LeadershipState::Paused { referee, .. } => game
                    .machine
                    .highest_term()
                    .checked_add(1)
                    .and_then(|term| retry_candidate(&game.roster, Some(*referee), term))
                    .filter(|candidate| *candidate == local)
                    .map(|_| LeadershipInput::StartElection { candidate: local }),
                LeadershipState::Voting {
                    term,
                    previous_referee: Some(referee),
                } if game.local_voted_term != Some(*term) => {
                    retry_candidate(&game.roster, Some(*referee), *term)
                        .filter(|candidate| *candidate == local)
                        .map(|_| LeadershipInput::CastVote {
                            term: *term,
                            candidate: local,
                        })
                }
                _ => None,
            });
        if let Some(input) = action {
            let voted_term = match &input {
                LeadershipInput::CastVote { term, .. } => Some(*term),
                _ => None,
            };
            self.handle_leadership_input(input).await?;
            if let Some(term) = voted_term
                && let Some(game) = &mut self.game
            {
                game.local_voted_term = Some(term);
            }
        }
        Ok(())
    }

    /// Schedule or start the deterministic next replacement-election attempt.
    pub(super) async fn retry_replacement_election(&mut self) -> Result<(), ClientError> {
        if self.reconnect_grace_active() {
            if let Some(game) = &mut self.game
                && let LeadershipState::Voting { term, .. } = game.machine.state()
            {
                game.pending_restart_term = term.checked_add(1);
            }
            return Ok(());
        }
        let local = self.mesh.local_id();
        let retry = self.game.as_ref().and_then(|game| {
            let LeadershipState::Voting {
                term,
                previous_referee: Some(referee),
            } = game.machine.state()
            else {
                return None;
            };
            let next_term = term.checked_add(1)?;
            let candidate = retry_candidate(&game.roster, Some(*referee), next_term)?;
            Some((*term, next_term, candidate))
        });
        if let Some((term, next_term, candidate)) = retry {
            if let Some(game) = &mut self.game {
                game.pending_restart_term = Some(next_term);
            }
            if candidate == local {
                self.handle_leadership_input(LeadershipInput::RestartElection {
                    term,
                    candidate: local,
                })
                .await?;
            }
        }
        Ok(())
    }

    /// Update and publish the remaining election timer state.
    pub(super) async fn refresh_timing_status(&mut self) -> Result<(), ClientError> {
        let now = self.clock.now_ms();
        let status = self
            .game
            .as_ref()
            .map_or_else(crate::ElectionTimingStatus::default, |game| {
                crate::ElectionTimingStatus {
                    reconnect_grace_remaining: game
                        .reconnect_grace_deadline
                        .map(|deadline| Duration::from_millis(deadline.saturating_sub(now))),
                    replacement_timeout_remaining: game
                        .replacement_election_deadline
                        .map(|(_, deadline)| Duration::from_millis(deadline.saturating_sub(now))),
                    retry_pending_for_term: game.pending_restart_term,
                }
            });
        let changed = {
            let mut view = self
                .view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if view.election_timing == status {
                false
            } else {
                view.election_timing = status;
                true
            }
        };
        if changed {
            self.emit(ClientEvent::ElectionTimingChanged(status))
                .await?;
        }
        let interval = duration_ms(self.election_timing.status_interval);
        self.status_refresh_deadline = (interval > 0
            && (status.reconnect_grace_remaining.is_some()
                || status.replacement_timeout_remaining.is_some()))
        .then(|| now.saturating_add(interval));
        Ok(())
    }

    /// Nominate this peer or cast its self-vote in the active election.
    pub(super) async fn nominate_self(&mut self) -> Result<(), ClientError> {
        if self.reconnect_grace_active() {
            return Err(ClientError::message(
                "replacement nominations are paused during reconnect grace",
            ));
        }
        let input = match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::AwaitingInitialElection | LeadershipState::Paused { .. }) => {
                LeadershipInput::StartElection {
                    candidate: self.mesh.local_id(),
                }
            }
            Some(LeadershipState::Voting { term, .. }) => LeadershipInput::CastVote {
                term: *term,
                candidate: self.mesh.local_id(),
            },
            _ => {
                return Err(ClientError::message(
                    "cannot nominate during this leadership state",
                ));
            }
        };
        let voted_term = match &input {
            LeadershipInput::CastVote { term, .. } => Some(*term),
            _ => None,
        };
        self.handle_leadership_input(input).await?;
        if let Some(term) = voted_term
            && let Some(game) = &mut self.game
        {
            game.local_voted_term = Some(term);
        }
        Ok(())
    }

    /// Cast the local peer's vote for a candidate in the current term.
    pub(super) async fn vote_for(&mut self, candidate: PeerId) -> Result<(), ClientError> {
        if self.reconnect_grace_active() {
            return Err(ClientError::message(
                "replacement votes are paused during reconnect grace",
            ));
        }
        let term = match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::Voting { term, .. }) => *term,
            _ => return Err(ClientError::message("there is no election in progress")),
        };
        self.handle_leadership_input(LeadershipInput::CastVote { term, candidate })
            .await?;
        if let Some(game) = &mut self.game {
            game.local_voted_term = Some(term);
        }
        Ok(())
    }

    /// Start a replacement election retry as the local candidate.
    pub(super) async fn restart_election(&mut self) -> Result<(), ClientError> {
        if self.reconnect_grace_active() {
            return Err(ClientError::message(
                "replacement elections are paused during reconnect grace",
            ));
        }
        let term = match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::Voting { term, .. }) => *term,
            _ => return Err(ClientError::message("there is no election to restart")),
        };
        self.handle_leadership_input(LeadershipInput::RestartElection {
            term,
            candidate: self.mesh.local_id(),
        })
        .await
    }

    /// Return the active referee or report that leadership is unavailable.
    pub(super) fn active_referee(&self) -> Result<PeerId, ClientError> {
        match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::Active { referee, .. }) => Ok(*referee),
            _ => Err(ClientError::message("there is no active referee")),
        }
    }

    /// Check whether replacement voting is still gated by reconnect grace.
    pub(super) fn reconnect_grace_active(&self) -> bool {
        self.game
            .as_ref()
            .and_then(|game| game.reconnect_grace_deadline)
            .is_some_and(|deadline| self.clock.now_ms() < deadline)
    }

    /// Start, clear, or retarget election deadlines after leadership changes.
    pub(super) fn update_timers_for_leadership(&mut self, state: &LeadershipState) {
        let Some(game) = &mut self.game else {
            return;
        };
        match state {
            LeadershipState::Active { .. } => {
                game.reconnect_grace_deadline = None;
                game.replacement_election_deadline = None;
                game.pending_restart_term = None;
                game.local_voted_term = None;
            }
            LeadershipState::Voting {
                term,
                previous_referee: Some(_),
            } => {
                if game.pending_restart_term == Some(*term) {
                    game.pending_restart_term = None;
                }
                if game
                    .replacement_election_deadline
                    .is_some_and(|(timer_term, _)| timer_term != *term)
                {
                    game.replacement_election_deadline = None;
                }
                if !self.election_timing.replacement_timeout.is_zero()
                    && game.reconnect_grace_deadline.is_none()
                    && game.replacement_election_deadline.is_none()
                {
                    game.replacement_election_deadline = Some((
                        *term,
                        self.clock
                            .now_ms()
                            .saturating_add(duration_ms(self.election_timing.replacement_timeout)),
                    ));
                }
            }
            LeadershipState::ElectedAwaitingActivation { .. } => {
                game.replacement_election_deadline = None;
            }
            LeadershipState::Paused { .. }
            | LeadershipState::AwaitingInitialElection
            | LeadershipState::Voting {
                previous_referee: None,
                ..
            } => {}
        }
    }
}

/// Convert a duration to saturating millisecond clock units.
pub(super) fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Select the deterministic candidate for a replacement-election term.
pub(super) fn retry_candidate(
    roster: &Roster,
    previous_referee: Option<PeerId>,
    term: u64,
) -> Option<PeerId> {
    let candidates: Vec<_> = roster
        .members()
        .filter(|candidate| Some(*candidate) != previous_referee)
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let count = u64::try_from(candidates.len()).ok()?;
    let index = usize::try_from(term % count).ok()?;
    candidates.get(index).copied()
}
