//! Lanes over water, from a dock to a dock. Boats sail them, which the player has built, for wood.
//! In the [network](super::transport) a lane is a way like a road: the quickest there is, if a boat lies
//! at this end of it. A boat takes a lot at a time, but has to come back for more.
//!
//! Each boat is somewhere. It lies at a dock until there are goods for it, is loaded for a day,
//! sails for some days and is then at the other end. It stays there until there is something to
//! bring back, or goods wait where it came from: then it comes empty. All of it goes by days, and
//! so it is the same however fast they pass and whether or not they are played in turns.
//!
//! Where there is a way for boats, and how long it is, comes from outside
//! ([`County::add_lane`]), as roads do.

use serde::{Deserialize, Serialize};

use super::county::{County, Shipment};
use super::roads::{
    BOAT_CARRIES, BOAT_DAYS, BOAT_LOADS_DAYS, BOAT_WOOD, BOATS_GO_FURTHER, LEAST_AT_SEA_DAYS,
    MADE_A_DAY, MOST_BOATS, Road, RoadKind,
};
use super::{BuildingKind, Good, PlotId, Town};
use crate::ecs::Fnv;

/// A boat on a lane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Boat {
    /// Which end of the lane it lies at, or has sailed from: 0 or 1 ([`Road::ends`]).
    pub from: usize,
    /// Days until it sails, if goods are to be loaded.
    pub waits: u32,
    /// Days until it is at the other end, and how many the crossing takes. None left in a dock.
    pub left: u32,
    pub of: u32,
    /// How many goods are aboard, or are to be.
    pub load: u32,
    /// How many crossings it has made.
    pub trips: u32,
}

impl Boat {
    pub(super) const NEW: Self = Self {
        from: 0,
        waits: 0,
        left: 0,
        of: 0,
        load: 0,
        trips: 0,
    };

    const fn is_idle(&self) -> bool {
        self.waits == 0 && self.left == 0
    }

    const fn sails(&mut self, days: u32) {
        (self.left, self.of) = (days, days);
    }

    pub(super) fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.from as u64);
        for n in [self.waits, self.left, self.of, self.load, self.trips] {
            h.write_u32(n);
        }
    }
}

/// Which boat takes some goods: the lane, by its number in [`County::roads`], the boat's place in
/// [`Road::fleet`], and on which of its crossings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aboard {
    pub lane: usize,
    pub boat: usize,
    pub trip: u32,
}

impl Aboard {
    pub(super) fn hash_into(self, h: &mut Fnv) {
        h.write_u64(self.lane as u64);
        h.write_u64(self.boat as u64);
        h.write_u32(self.trip);
    }
}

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
        let trip = (BOAT_LOADS_DAYS + self.at_sea()) * 2;
        self.boats * BOAT_CARRIES / trip
    }

    /// How many days a boat is at sea from one end of a lane to the other.
    #[must_use]
    pub const fn at_sea(&self) -> u32 {
        let days = self
            .metres
            .div_ceil(BOATS_GO_FURTHER * super::county::METRES_A_DAY);
        if days < LEAST_AT_SEA_DAYS {
            LEAST_AT_SEA_DAYS
        } else {
            days
        }
    }

    /// The boats that sail it, and where they are.
    #[must_use]
    pub fn fleet(&self) -> &[Boat] {
        &self.fleet[..self.boats as usize]
    }

    fn end(&self, town: usize) -> usize {
        usize::from(self.ends[0] != town)
    }

    /// The boat that would take goods that are at the dock of `town` in so many days: one that is
    /// being loaded and sails later than that, or one that lies there.
    pub(super) fn boat_for(&self, town: usize, days: u32) -> Option<usize> {
        let end = self.end(town);
        let fits = |b: &Boat| b.from == end && b.left == 0 && b.load < BOAT_CARRIES;
        let find = |loads: bool| {
            let mut all = self.fleet().iter();
            all.position(|b| fits(b) && (b.waits > days && loads || b.is_idle() && !loads))
        };
        find(true).or_else(|| find(false))
    }

    /// Whether goods can leave `town` by it today.
    pub(super) fn takes_from(&self, town: usize) -> bool {
        match self.kind {
            RoadKind::Lane => self.open && self.boat_for(town, 0).is_some(),
            _ => self.room() > 0,
        }
    }

    /// Boats come empty from the other end if there are too few at the dock of `town`, or on
    /// their way to it, for so many goods.
    pub(super) fn call_boats(&mut self, town: usize, goods: u32) {
        let (end, days) = (self.end(town), self.at_sea());
        let room = |b: &Boat| match (b.from == end, b.left > 0) {
            (true, false) => BOAT_CARRIES - b.load,
            (false, false) if b.is_idle() => 0,
            (true, true) => 0,
            (false, _) => BOAT_CARRIES,
        };
        let mut comes: u32 = self.fleet().iter().map(room).sum();
        for b in &mut self.fleet[..self.boats as usize] {
            if comes < goods && b.is_idle() && b.from != end {
                b.sails(days);
                comes += BOAT_CARRIES;
            }
        }
    }

    /// A day for all its boats.
    pub(super) fn sail(&mut self) {
        let days = self.at_sea();
        for b in &mut self.fleet[..self.boats as usize] {
            if b.waits > 0 {
                b.waits -= 1;
                if b.waits == 0 {
                    b.sails(days);
                }
            } else if b.left > 0 {
                b.left -= 1;
                if b.left == 0 {
                    (b.from, b.load, b.trips) = (1 - b.from, 0, b.trips + 1);
                }
            }
        }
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

    /// What a boat has aboard, or is being loaded with: its lane by its number in
    /// [`County::roads`], and its place in [`Road::fleet`].
    #[must_use]
    pub fn aboard(&self, lane: usize, boat: usize) -> Vec<(&Shipment, u32)> {
        let Some(b) = self.roads.get(lane).and_then(|r| r.fleet().get(boat)) else {
            return Vec::new();
        };
        let trip = b.trips;
        let on = |s: &&Shipment| s.aboard.contains(&Aboard { lane, boat, trip });
        let all = self.shipments.iter().filter(on);
        all.map(|s| (s, s.amount)).collect()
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
            // It is launched where it was built.
            r.fleet[r.boats as usize].from = r.end(from);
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
pub(in crate::town) mod tests;
