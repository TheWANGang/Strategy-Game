//! Fishing: boats go out from a dock to a stretch of water that the player, or whoever keeps the
//! hall, sends them to. A dock on its own brings nothing in.
//!
//! Which waters there are, and how far off, comes from outside ([`Town::set_waters`]), as plots do.

use serde::{Deserialize, Serialize};

use super::{BuildingKind, CommandError, Town};
use crate::ecs::{Fnv, Permille, StateHash};

pub use super::balance::fishing::*;

/// A water's number in whatever laid out the world. The sim never looks behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WaterId(pub u32);

/// Water with fish in it that boats from here can get to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Water {
    pub id: WaterId,
    /// How far boats go to it.
    pub metres: u32,
}

impl Water {
    /// How much of a full catch is brought in from there: the longer the way, the less time is
    /// left to fish.
    #[must_use]
    pub fn catch(self) -> Permille {
        let past = u64::from(self.metres.clamp(NEAR_M, FAR_M) - NEAR_M);
        let less = u64::from(LOST_FAR.get()) * past / u64::from(FAR_M - NEAR_M);
        Permille::ONE.saturating_sub(Permille::new(u16::try_from(less).unwrap_or(1000)))
    }
}

impl StateHash for Water {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(self.id.0);
        h.write_u32(self.metres);
    }
}

impl Town {
    /// Tells the village what waters there are for its boats, once, when it is laid out. Those
    /// further off than [`FAR_M`] are left out.
    pub fn set_waters(&mut self, waters: impl IntoIterator<Item = Water>) {
        for w in waters.into_iter().filter(|w| w.metres <= FAR_M) {
            let e = self.spawn();
            self.waters.insert(e, w);
        }
    }

    /// The waters its boats could fish, the nearest first.
    #[must_use]
    pub fn fishing_waters(&self) -> Vec<Water> {
        let mut all: Vec<Water> = self.waters.iter().map(|(_, w)| *w).collect();
        all.sort_by_key(|w| (w.metres, w.id));
        all
    }

    /// Where its boats are sent to fish, if anywhere.
    #[must_use]
    pub fn fishes(&self) -> Option<Water> {
        let id = self.village.iter().next()?.1.fishes?;
        self.waters.iter().map(|(_, w)| *w).find(|w| w.id == id)
    }

    /// Whether there is a dock that boats could go out to fish from, and nobody has sent them.
    #[must_use]
    pub fn boats_lie_idle(&self) -> bool {
        self.fishes().is_none() && self.finished(BuildingKind::Dock).next().is_some()
    }

    pub(super) fn send_to_fish(&mut self, water: Option<WaterId>) -> Result<(), CommandError> {
        if let Some(id) = water {
            if self.finished(BuildingKind::Dock).next().is_none() {
                return Err(CommandError::NoDock);
            }
            if !self.waters.iter().any(|(_, w)| w.id == id) {
                return Err(CommandError::OutOfReach(id));
            }
        }
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.fishes = water;
        }
        Ok(())
    }
}
