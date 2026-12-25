//! Lanes over water, from a dock to a dock. Boats sail them, which the player has built, for wood.
//! In the [network](super::transport) a lane is a way like a road: the quickest there is, if there
//! are boats enough. A boat takes a lot at a time, but has to come back for more.
//!
//! Where there is a way for boats, and how long it is, comes from outside
//! ([`County::add_lane`]), as roads do.

use super::county::County;
use super::roads::{
    BOAT_CARRIES, BOAT_DAYS, BOAT_WOOD, BOATS_GO_FURTHER, MADE_A_DAY, MOST_BOATS, Road, RoadKind,
};
use super::{BuildingKind, Good, PlotId, Town};

/// Why no boat is built. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoatError {
    /// The village is not the player's.
    NotYours,
    /// No lane goes straight from one to the other.
    NoLane,
    /// One of the two has no finished dock now.
    NoDock,
    /// One is being built.
    Busy,
    /// [`MOST_BOATS`] sail it already.
    Enough,
    NotEnough {
        good: Good,
        needs: u32,
    },
}

impl Road {
    /// What the boats on a lane bring over in a day, one with another: each a full load there or
    /// back in the days that a trip and the way home take.
    pub(super) const fn boats_carry(&self) -> u32 {
        if !self.open {
            return 0;
        }
        let days = self
            .metres
            .div_ceil(BOATS_GO_FURTHER)
            .div_ceil(super::county::METRES_A_DAY);
        let trip = if days == 0 { 2 } else { days * 2 };
        self.boats * BOAT_CARRIES / trip
    }

    /// Whether goods can go by it at all.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open && (!matches!(self.kind, RoadKind::Lane) || self.boats > 0)
    }
}

impl Town {
    /// Where its boats come to: the plot of a finished dock.
    #[must_use]
    pub fn harbour(&self) -> Option<PlotId> {
        let (_, dock) = self.finished(BuildingKind::Dock).next()?;
        self.plots.get(dock.plot).map(|p| p.id)
    }

    pub(super) fn has_dock(&self) -> bool {
        self.harbour().is_some()
    }
}

impl County {
    /// Tells the county of a way for boats between the docks of two villages. There can be one.
    pub fn add_lane(&mut self, from: usize, to: usize, metres: u32) {
        let there = from.max(to) < self.towns.len() && from != to;
        if !there || self.lane(from, to).is_some() {
            return;
        }
        let mut lane = Road::new([from, to], metres.max(1));
        lane.kind = RoadKind::Lane;
        self.roads.push(lane);
        self.see_to_docks();
    }

    /// The lane that goes straight from one village to another.
    #[must_use]
    pub fn lane(&self, from: usize, to: usize) -> Option<&Road> {
        let mut lanes = self.roads.iter().filter(|r| r.kind == RoadKind::Lane);
        lanes.find(|r| r.other_end(from) == Some(to))
    }

    /// Whether village `from` can have a boat built for its lane to `to` now.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_build_boat(&self, from: usize, to: usize) -> Result<(), BoatError> {
        if !self.is_players(from) {
            return Err(BoatError::NotYours);
        }
        let lane = self.lane(from, to).ok_or(BoatError::NoLane)?;
        if !self.towns[from].has_dock() || !self.towns[to].has_dock() {
            return Err(BoatError::NoDock);
        }
        if lane.left > 0 {
            return Err(BoatError::Busy);
        }
        if lane.boats >= MOST_BOATS {
            return Err(BoatError::Enough);
        }
        let (good, needs) = (Good::Wood, BOAT_WOOD);
        if self.towns[from].stock().get(good) < needs {
            return Err(BoatError::NotEnough { good, needs });
        }
        Ok(())
    }

    /// Village `from` pays for a boat for its lane to `to`, and work begins.
    ///
    /// # Errors
    /// As [`County::can_build_boat`]; the state is then unchanged.
    pub fn build_boat(&mut self, from: usize, to: usize) -> Result<(), BoatError> {
        self.can_build_boat(from, to)?;
        self.towns[from].take_stock(Good::Wood, BOAT_WOOD);
        let lane = |r: &&mut Road| r.kind == RoadKind::Lane && r.other_end(from) == Some(to);
        if let Some(r) = self.roads.iter_mut().find(lane) {
            r.left = BOAT_DAYS * MADE_A_DAY;
        }
        Ok(())
    }

    /// A lane is open as long as there is a dock at both its ends.
    pub(super) fn see_to_docks(&mut self) {
        for r in &mut self.roads {
            if r.kind == RoadKind::Lane {
                r.open = r.ends.iter().all(|k| self.towns[*k].has_dock());
            }
        }
    }
}

#[cfg(test)]
mod tests;
