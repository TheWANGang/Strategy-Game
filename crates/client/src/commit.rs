//! Commitments to sealed order sets.
//!
//! This is the in-process stand-in for the commitment the networked protocol will
//! use: FNV-1a over the canonical encoding. It catches a submission whose order set
//! does not match its commitment (equivocation), not a determined forger.

use sim::OrderSet;

/// FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// A deterministic commitment to one order set.
///
/// The value is FNV-1a over [`OrderSet::encode`], the same canonical bytes every
/// peer sees. It is stable across platforms and runs, but it is not cryptographic
/// yet: it detects mismatches, it does not stop someone from constructing a pair
/// that matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Commitment(u64);

impl Commitment {
    /// The commitment to `orders`.
    #[must_use]
    pub fn of(orders: &OrderSet) -> Self {
        let mut bytes = Vec::new();
        orders.encode(&mut bytes);
        Self(fnv1a(&bytes))
    }

    /// The raw 64-bit value, for display or comparison.
    #[must_use]
    pub fn value(self) -> u64 {
        self.0
    }
}

/// FNV-1a over `bytes`: the same bytes give the same value on every platform.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use sim::{Action, OrderSet, ParcelId, PlayerId, RegionId};

    use super::*;

    fn set(orders: Vec<Action>) -> OrderSet {
        OrderSet {
            player: PlayerId(1),
            turn: 2,
            orders,
        }
    }

    #[test]
    fn fnv_matches_the_reference_vector() {
        assert_eq!(fnv1a(b"hello"), 0xa430_d846_80aa_bd0b);
    }

    #[test]
    fn the_same_set_commits_the_same_and_a_different_set_does_not() {
        let grow = set(vec![Action::Grow {
            region: RegionId(1),
            from: ParcelId(2),
            via: 3,
        }]);
        assert_eq!(Commitment::of(&grow), Commitment::of(&grow.clone()));
        assert_eq!(
            Commitment::of(&grow).value(),
            fnv1a(&{
                let mut bytes = Vec::new();
                grow.encode(&mut bytes);
                bytes
            })
        );

        let shrink = set(vec![Action::Shrink {
            region: RegionId(1),
            parcel: ParcelId(2),
        }]);
        assert_ne!(Commitment::of(&grow), Commitment::of(&shrink));
    }
}
