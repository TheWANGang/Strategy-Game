use serde::{Deserialize, Serialize};

use super::{Fnv, StateHash};

/// A fraction from 0 to 1 in thousandths: the sim's stand-in for a float between 0 and 1.
/// Arithmetic saturates at both ends.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(from = "u16")]
pub struct Permille(u16);

/// However it is read, it is never more than 1.
impl From<u16> for Permille {
    fn from(n: u16) -> Self {
        Self::new(n)
    }
}

impl Permille {
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(1000);

    /// `n` thousandths, clamped to 1000.
    #[must_use]
    pub const fn new(n: u16) -> Self {
        Self(if n > 1000 { 1000 } else { n })
    }

    /// `part / whole`, rounded down. Zero when `whole` is zero.
    #[must_use]
    pub fn ratio(part: u32, whole: u32) -> Self {
        if whole == 0 {
            return Self::ZERO;
        }
        let r = u64::from(part.min(whole)) * 1000 / u64::from(whole);
        Self(u16::try_from(r).unwrap_or(1000))
    }

    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }

    #[must_use]
    pub fn saturating_add(self, other: Self) -> Self {
        Self::new(self.0.saturating_add(other.0))
    }

    #[must_use]
    pub fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }

    /// This fraction of `amount`, rounded down.
    #[must_use]
    pub fn of(self, amount: u32) -> u32 {
        let r = u64::from(amount) * u64::from(self.0) / 1000;
        u32::try_from(r).unwrap_or(u32::MAX)
    }
}

impl StateHash for Permille {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u16(self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_and_saturates() {
        assert_eq!(Permille::new(1500), Permille::ONE);
        assert_eq!(
            Permille::new(900).saturating_add(Permille::new(300)),
            Permille::ONE
        );
        assert_eq!(
            Permille::new(100).saturating_sub(Permille::new(300)),
            Permille::ZERO
        );
    }

    #[test]
    fn ratio_and_of() {
        assert_eq!(Permille::ratio(1, 4), Permille::new(250));
        assert_eq!(Permille::ratio(9, 0), Permille::ZERO);
        assert_eq!(Permille::new(250).of(41), 10);
    }
}
