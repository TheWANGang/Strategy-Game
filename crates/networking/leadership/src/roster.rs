//! Fixed voter rosters and quorum calculation.

use std::collections::BTreeSet;

use mesh::PeerId;

use crate::error::{LeadershipError, Result};

/// Immutable electorate for one game membership epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roster {
    epoch: u64,
    members: BTreeSet<PeerId>,
}

impl Roster {
    /// Build a roster, rejecting an empty set or duplicate peer ids.
    ///
    /// Membership changes require a new roster epoch and are not performed by
    /// this type.
    ///
    /// # Errors
    /// Returns [`LeadershipError::EmptyRoster`] or
    /// [`LeadershipError::DuplicateMember`] for invalid membership.
    pub fn new(epoch: u64, members: impl IntoIterator<Item = PeerId>) -> Result<Self> {
        let mut set = BTreeSet::new();
        for member in members {
            if !set.insert(member) {
                return Err(LeadershipError::DuplicateMember(member));
            }
        }
        if set.is_empty() {
            return Err(LeadershipError::EmptyRoster);
        }
        Ok(Self {
            epoch,
            members: set,
        })
    }

    /// Membership epoch chosen by the game/lobby layer.
    #[must_use]
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Voter count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.members.len()
    }

    /// Whether this roster contains no voters.
    ///
    /// A constructed roster is never empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// Strict-majority quorum: `floor(N / 2) + 1`.
    #[must_use]
    pub fn quorum(&self) -> usize {
        self.members.len() / 2 + 1
    }

    /// Whether `peer` is a voter in this roster.
    #[must_use]
    pub fn contains(&self, peer: PeerId) -> bool {
        self.members.contains(&peer)
    }

    /// Voters in stable peer-id order.
    #[must_use]
    pub fn members(&self) -> impl ExactSizeIterator<Item = PeerId> + '_ {
        self.members.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(value: u8) -> PeerId {
        PeerId::from([value; 32])
    }

    #[test]
    fn rejects_empty_and_duplicate_rosters() {
        assert!(matches!(
            Roster::new(1, []),
            Err(LeadershipError::EmptyRoster)
        ));
        assert!(matches!(
            Roster::new(1, [peer(1), peer(1)]),
            Err(LeadershipError::DuplicateMember(member)) if member == peer(1)
        ));
    }

    #[test]
    fn calculates_strict_majority_for_odd_and_even_rosters() {
        for (size, quorum) in [(1, 1), (2, 2), (3, 2), (4, 3), (5, 3)] {
            let members =
                (0..size).map(|value| peer(u8::try_from(value).expect("test size fits u8")));
            let roster = Roster::new(7, members).expect("valid roster");
            assert_eq!(roster.quorum(), quorum);
            assert_eq!(roster.len(), size);
            assert!(!roster.is_empty());
        }
    }

    #[test]
    fn every_pair_of_strict_majorities_intersects() {
        for size in 1_u32..=8 {
            let quorum = size / 2 + 1;
            let majorities: Vec<_> = (1_u32..(1 << size))
                .filter(|subset| subset.count_ones() >= quorum)
                .collect();
            for (index, left) in majorities.iter().enumerate() {
                for right in &majorities[index..] {
                    assert_ne!(left & right, 0, "disjoint majorities at roster size {size}");
                }
            }
        }
    }
}
