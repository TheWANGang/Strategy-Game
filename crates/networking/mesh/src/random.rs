//! Random numbers to spread peers out in time. They are not fit for secrets.

use std::time::Duration;

/// The generator `SplitMix64`. The same seed gives the same numbers, for tests.
pub(crate) struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    /// A time from `from` up to `to`.
    pub fn between(&mut self, from: Duration, to: Duration) -> Duration {
        let part = u32::try_from(self.next() % 1024).unwrap_or_default();
        from + to.saturating_sub(from) * part / 1024
    }
}
