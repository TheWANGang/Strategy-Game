//! A small seeded random number generator, for deterministic randomness.

use crate::region::GameState;

/// `SplitMix64`: a small, fast, fully integer generator with a 64-bit state.
///
/// The state lives in [`GameState`], so the same game seed draws the same
/// numbers on every machine. Rules that need randomness take it from here;
/// they never use a platform generator or the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rng(u64);

impl Rng {
    /// A generator starting from `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 random bits, advancing the state.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// The raw state, for the canonical encoding.
    pub(crate) const fn state(self) -> u64 {
        self.0
    }
}

impl GameState {
    /// The generator's current state.
    #[must_use]
    pub fn rng(&self) -> Rng {
        self.rng
    }

    /// Draws 64 random bits and advances the generator.
    pub fn next_random(&mut self) -> u64 {
        self.rng.next_u64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{parcels, row_world};

    #[test]
    fn same_seed_same_sequence() {
        let mut a = GameState::with_seed(parcels(), 42);
        let mut b = GameState::with_seed(parcels(), 42);
        let mut c = GameState::with_seed(parcels(), 43);
        let a_seq: Vec<u64> = (0..4).map(|_| a.next_random()).collect();
        let b_seq: Vec<u64> = (0..4).map(|_| b.next_random()).collect();
        let c_seq: Vec<u64> = (0..4).map(|_| c.next_random()).collect();
        assert_eq!(a_seq, b_seq);
        assert_ne!(a_seq, c_seq);
        assert_ne!(a_seq[0], a_seq[1]);
    }

    #[test]
    fn draws_advance_the_recorded_state() {
        let mut expected = Rng::new(0);
        let first = expected.next_u64();
        let mut state = row_world();
        let before = state.rng();
        assert_eq!(state.next_random(), first);
        assert_ne!(state.rng(), before);
    }
}
