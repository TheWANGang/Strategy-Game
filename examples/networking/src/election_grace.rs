use leadership::LeadershipState;
use mesh::PeerId;

pub(crate) const ELECTION_GRACE_SECONDS: u64 = 10;
const ELECTION_GRACE_MS: u64 = ELECTION_GRACE_SECONDS * 1_000;
#[cfg(target_arch = "wasm32")]
pub(crate) const ELECTION_GRACE_UPDATE_MS: u64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ElectionGrace {
    #[default]
    NotStarted,
    Waiting {
        deadline_ms: u64,
    },
    Elapsed,
}

impl ElectionGrace {
    pub(crate) fn start(&mut self, now_ms: u64) -> bool {
        if *self != Self::NotStarted {
            return false;
        }
        *self = Self::Waiting {
            deadline_ms: now_ms.saturating_add(ELECTION_GRACE_MS),
        };
        true
    }

    pub(crate) fn start_for_unreachable_referee(
        &mut self,
        state: &LeadershipState,
        peer: PeerId,
        now_ms: u64,
    ) -> bool {
        let referee = match state {
            LeadershipState::Active { referee, .. } | LeadershipState::Paused { referee, .. } => {
                Some(*referee)
            }
            LeadershipState::Voting {
                previous_referee, ..
            } => *previous_referee,
            LeadershipState::AwaitingInitialElection
            | LeadershipState::ElectedAwaitingActivation { .. } => None,
        };
        referee == Some(peer) && self.start(now_ms)
    }

    pub(crate) fn cancel(&mut self) {
        *self = Self::NotStarted;
    }

    pub(crate) fn is_complete(self, now_ms: u64) -> bool {
        matches!(self, Self::Elapsed)
            || matches!(self, Self::Waiting { deadline_ms } if now_ms >= deadline_ms)
    }

    pub(crate) fn remaining_seconds(self, now_ms: u64) -> Option<u64> {
        match self {
            Self::Waiting { deadline_ms } => {
                let remaining_ms = deadline_ms.saturating_sub(now_ms);
                Some(remaining_ms.saturating_add(999) / 1_000)
            }
            Self::Elapsed => Some(0),
            Self::NotStarted => None,
        }
    }

    pub(crate) fn tick(&mut self, now_ms: u64) -> bool {
        if matches!(self, Self::Waiting { deadline_ms } if now_ms >= *deadline_ms) {
            *self = Self::Elapsed;
            true
        } else {
            false
        }
    }
}

pub(crate) fn can_nominate_self(
    state: &LeadershipState,
    local_voted_term: Option<u64>,
    grace: ElectionGrace,
    now_ms: u64,
) -> bool {
    match state {
        LeadershipState::AwaitingInitialElection => true,
        LeadershipState::Paused { .. } => grace.is_complete(now_ms),
        LeadershipState::Voting {
            term,
            previous_referee: None,
        } => local_voted_term != Some(*term),
        LeadershipState::Voting {
            term,
            previous_referee: Some(_),
        } => local_voted_term != Some(*term) && grace.is_complete(now_ms),
        LeadershipState::Active { .. } | LeadershipState::ElectedAwaitingActivation { .. } => false,
    }
}

pub(crate) fn can_select_candidate(
    state: &LeadershipState,
    local_voted_term: Option<u64>,
    grace: ElectionGrace,
    now_ms: u64,
) -> bool {
    match state {
        LeadershipState::Voting {
            term,
            previous_referee: None,
        } => local_voted_term != Some(*term),
        LeadershipState::Voting {
            term,
            previous_referee: Some(_),
        } => local_voted_term != Some(*term) && grace.is_complete(now_ms),
        _ => false,
    }
}

pub(crate) fn can_cast_vote(
    state: &LeadershipState,
    local_voted_term: Option<u64>,
    grace: ElectionGrace,
    now_ms: u64,
) -> bool {
    match state {
        LeadershipState::Voting {
            term,
            previous_referee: None,
        } => local_voted_term != Some(*term),
        LeadershipState::Voting {
            term,
            previous_referee: Some(_),
        } => local_voted_term != Some(*term) && grace.is_complete(now_ms),
        _ => false,
    }
}

pub(crate) fn retry_candidate_for_term(
    roster: &[PeerId],
    current_referee: Option<PeerId>,
    term: u64,
) -> Option<PeerId> {
    let mut candidates: Vec<_> = roster
        .iter()
        .copied()
        .filter(|candidate| Some(*candidate) != current_referee)
        .collect();
    candidates.sort_unstable();
    if candidates.is_empty() {
        return None;
    }
    let count = u64::try_from(candidates.len()).ok()?;
    let index = usize::try_from(term % count).ok()?;
    candidates.get(index).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_ten_seconds_then_exposes_completed_state() {
        let mut grace = ElectionGrace::default();
        assert!(grace.start(1_000));
        assert!(!grace.start(2_000));
        assert_eq!(grace.remaining_seconds(1_000), Some(10));
        assert_eq!(grace.remaining_seconds(10_001), Some(1));
        assert!(!grace.is_complete(10_999));
        assert!(grace.tick(11_000));
        assert!(grace.is_complete(11_000));
        assert_eq!(grace.remaining_seconds(11_000), Some(0));
    }

    #[test]
    fn cancellation_clears_the_pending_grace_period() {
        let mut grace = ElectionGrace::default();
        assert!(grace.start(42));
        grace.cancel();
        assert_eq!(grace, ElectionGrace::NotStarted);
        assert_eq!(grace.remaining_seconds(42), None);
        assert!(!grace.is_complete(42));
        assert!(grace.start(50));
        assert_eq!(grace.remaining_seconds(50), Some(10));
    }

    #[test]
    fn reconnect_grace_starts_only_when_mesh_marks_the_referee_unreachable() {
        let referee = PeerId::from([1; 32]);
        let other_peer = PeerId::from([2; 32]);
        let active = LeadershipState::Active { referee, term: 4 };
        let mut grace = ElectionGrace::default();

        assert!(!grace.start_for_unreachable_referee(&active, other_peer, 1_000));
        assert_eq!(grace, ElectionGrace::NotStarted);
        assert!(grace.start_for_unreachable_referee(&active, referee, 2_000));
        assert_eq!(grace.remaining_seconds(2_000), Some(10));
        assert!(!grace.start_for_unreachable_referee(&active, referee, 5_000));
        assert_eq!(grace.remaining_seconds(5_000), Some(7));
    }

    #[test]
    fn replacement_election_and_votes_wait_for_each_peer_grace() {
        let referee = PeerId::from([1; 32]);
        let paused = LeadershipState::Paused { referee, term: 4 };
        let voting = LeadershipState::Voting {
            term: 5,
            previous_referee: Some(referee),
        };
        assert!(!can_nominate_self(
            &voting,
            None,
            ElectionGrace::NotStarted,
            0
        ));
        assert!(!can_cast_vote(&voting, None, ElectionGrace::NotStarted, 0));
        let mut grace = ElectionGrace::default();
        assert!(grace.start(1_000));

        assert!(!can_nominate_self(&paused, None, grace, 10_999));
        assert!(!can_select_candidate(&voting, None, grace, 10_999));
        assert!(!can_cast_vote(&voting, None, grace, 10_999));

        assert!(grace.tick(11_000));
        assert!(can_nominate_self(&paused, None, grace, 11_000));
        assert!(can_select_candidate(&voting, None, grace, 11_000));
        assert!(can_cast_vote(&voting, None, grace, 11_000));
        assert!(!can_cast_vote(&voting, Some(5), grace, 11_000));
    }

    #[test]
    fn initial_election_does_not_wait_for_reconnect_grace() {
        let voting = LeadershipState::Voting {
            term: 1,
            previous_referee: None,
        };
        assert!(can_nominate_self(
            &LeadershipState::AwaitingInitialElection,
            None,
            ElectionGrace::NotStarted,
            0
        ));
        assert!(can_nominate_self(
            &voting,
            None,
            ElectionGrace::NotStarted,
            0
        ));
        assert!(!can_nominate_self(
            &voting,
            Some(1),
            ElectionGrace::NotStarted,
            0
        ));
        assert!(can_cast_vote(&voting, None, ElectionGrace::NotStarted, 0));
    }

    #[test]
    fn retry_candidate_rotates_deterministically_by_term() {
        let referee = PeerId::from([3; 32]);
        let first = PeerId::from([1; 32]);
        let second = PeerId::from([2; 32]);
        let roster = [second, referee, first];
        assert_eq!(
            retry_candidate_for_term(&roster, Some(referee), 0),
            Some(first)
        );
        assert_eq!(
            retry_candidate_for_term(&roster, Some(referee), 1),
            Some(second)
        );
        assert_eq!(
            retry_candidate_for_term(&roster, Some(referee), 2),
            Some(first)
        );
        assert_eq!(retry_candidate_for_term(&[referee], Some(referee), 0), None);
        assert_eq!(
            retry_candidate_for_term(&[second, first], None, 2),
            Some(first)
        );
    }
}
