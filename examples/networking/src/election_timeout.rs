use leadership::LeadershipState;

pub(crate) const REPLACEMENT_ELECTION_TIMEOUT_SECONDS: u64 = 15;
const REPLACEMENT_ELECTION_TIMEOUT_MS: u64 = REPLACEMENT_ELECTION_TIMEOUT_SECONDS * 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ReplacementElectionTimer {
    active: Option<(u64, u64)>,
}

impl ReplacementElectionTimer {
    pub(crate) fn cancel(&mut self) {
        self.active = None;
    }

    pub(crate) fn sync(&mut self, state: &LeadershipState, now_ms: u64) {
        let term = match state {
            LeadershipState::Voting {
                term,
                previous_referee: Some(_),
            } => Some(*term),
            _ => None,
        };
        match (self.active, term) {
            (Some((active_term, _)), Some(term)) if active_term == term => {}
            (_, Some(term)) => {
                self.active = Some((term, now_ms.saturating_add(REPLACEMENT_ELECTION_TIMEOUT_MS)));
            }
            (_, None) => self.active = None,
        }
    }

    pub(crate) fn is_waiting(self) -> bool {
        self.active.is_some()
    }

    pub(crate) fn remaining_seconds(self, term: u64, now_ms: u64) -> Option<u64> {
        let (active_term, deadline_ms) = self.active?;
        if active_term != term {
            return None;
        }
        let remaining_ms = deadline_ms.saturating_sub(now_ms);
        Some(remaining_ms.saturating_add(999) / 1_000)
    }

    pub(crate) fn expire(&mut self, now_ms: u64) -> Option<u64> {
        let (term, deadline_ms) = self.active?;
        if now_ms < deadline_ms {
            return None;
        }
        self.active = None;
        Some(term)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mesh::PeerId;

    #[test]
    fn replacement_election_timeout_is_term_scoped_and_expires_once() {
        let referee = PeerId::from([1; 32]);
        let mut timer = ReplacementElectionTimer::default();
        let voting = LeadershipState::Voting {
            term: 5,
            previous_referee: Some(referee),
        };
        timer.sync(&voting, 1_000);
        assert_eq!(timer.remaining_seconds(5, 1_000), Some(15));

        timer.sync(&voting, 5_000);
        assert_eq!(timer.remaining_seconds(5, 5_000), Some(11));
        assert_eq!(timer.expire(15_999), None);
        assert_eq!(timer.expire(16_000), Some(5));
        assert_eq!(timer.expire(16_001), None);
        assert!(!timer.is_waiting());
    }

    #[test]
    fn initial_election_and_non_voting_states_do_not_start_timeout() {
        let mut timer = ReplacementElectionTimer::default();
        timer.sync(
            &LeadershipState::Voting {
                term: 1,
                previous_referee: None,
            },
            0,
        );
        assert!(!timer.is_waiting());
        timer.sync(
            &LeadershipState::Paused {
                referee: PeerId::from([2; 32]),
                term: 1,
            },
            0,
        );
        assert!(!timer.is_waiting());
    }

    #[test]
    fn cancel_clears_an_active_timeout() {
        let mut timer = ReplacementElectionTimer::default();
        timer.sync(
            &LeadershipState::Voting {
                term: 2,
                previous_referee: Some(PeerId::from([1; 32])),
            },
            0,
        );
        timer.cancel();
        assert!(!timer.is_waiting());
    }
}
