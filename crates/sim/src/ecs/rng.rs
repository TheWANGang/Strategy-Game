use serde::{Deserialize, Serialize};

use super::{Fnv, Permille, StateHash};

/// The sim's seeded random generator (`SplitMix64`). It lives in the game state, so saving,
/// replaying and hashing include it.
///
/// Provisional: which generator to use is still an open question in the sim decisions. Swap
/// it here; nothing else depends on the algorithm.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rng {
    state: u64,
}

impl Rng {
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..n`, or 0 when `n` is 0.
    pub fn below(&mut self, n: u32) -> u32 {
        let r = (u128::from(self.next_u64()) * u128::from(n)) >> 64;
        u32::try_from(r).unwrap_or(0)
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: Permille) -> bool {
        self.below(1000) < u32::from(p.get())
    }
}

impl StateHash for Rng {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_sequence() {
        let (mut a, mut b) = (Rng::new(42), Rng::new(42));
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn below_stays_in_range() {
        let mut r = Rng::new(1);
        assert!((0..1000).all(|_| r.below(7) < 7));
        assert_eq!(r.below(0), 0);
    }
}
