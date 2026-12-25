//! Roads between villages. One is laid as a track when a village is founded: goods go along it on
//! people's backs. The player can have it made into a cart road, for wood and stone by its length.
//! That takes some days, in which goods go on as before; afterwards they go by ox cart, further
//! in a day and many more of them ([`super::transport`]).

use serde::{Deserialize, Serialize};

use super::Good;
pub use super::balance::roads::*;
use super::county::{County, METRES_A_DAY};
use super::lanes::Boat;
use super::saved::row;
use crate::ecs::{Fnv, StateHash};

/// What a road is made for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadKind {
    #[default]
    Track,
    CartRoad,
    /// Paved from the capital, as a great work ([`super::works`]).
    GreatRoad,
    /// Over water, from dock to dock ([`super::lanes`]).
    Lane,
}

/// A road, from the village that founded another to that one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default = "Road::plain")]
pub struct Road {
    /// The numbers of the villages it joins.
    pub ends: [usize; 2],
    pub metres: u32,
    pub kind: RoadKind,
    /// Metres that are still to be made into a cart road, while work is going on.
    pub left: u32,
    /// How many goods have gone out on it today.
    pub used: u32,
    /// How many boats sail it, if it is a lane.
    pub boats: u32,
    /// Where each of them is. The rest of the places are for boats still to be built.
    #[serde(with = "row")]
    pub(super) fleet: [Boat; MOST_BOATS as usize],
    /// Whether both ends of a lane have a dock. Roads are always open.
    pub open: bool,
}

/// Why a road was not made into a cart road. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImproveError {
    /// The village is not the player's.
    NotYours,
    /// No road goes straight from one to the other.
    NoRoad,
    /// It is one already, or is being made into one.
    Done,
    NotEnough {
        good: Good,
        needs: u32,
    },
}

impl Road {
    /// What a save says nothing of is as in a track.
    const fn plain() -> Self {
        Self::new([0, 0], 0)
    }

    pub(super) const fn new(ends: [usize; 2], metres: u32) -> Self {
        Self {
            ends,
            metres,
            kind: RoadKind::Track,
            left: 0,
            used: 0,
            boats: 0,
            fleet: [Boat::NEW; MOST_BOATS as usize],
            open: true,
        }
    }

    /// The village at its other end, if it comes to this one.
    #[must_use]
    pub const fn other_end(&self, town: usize) -> Option<usize> {
        match self.ends {
            [a, b] if a == town => Some(b),
            [a, b] if b == town => Some(a),
            _ => None,
        }
    }

    /// How long goods take over it, as metres of track.
    #[must_use]
    pub const fn as_track(&self) -> u32 {
        match self.kind {
            RoadKind::Track => self.metres,
            RoadKind::CartRoad => self.metres.div_ceil(CARTS_GO_FURTHER),
            RoadKind::GreatRoad => self.metres.div_ceil(GREAT_ROADS_GO_FURTHER),
            RoadKind::Lane => (BOAT_LOADS_DAYS + self.at_sea()) * METRES_A_DAY,
        }
    }

    /// How many goods it carries in a day, both ways together.
    #[must_use]
    pub const fn carries(&self) -> u32 {
        match self.kind {
            RoadKind::Track => TRACK_CARRIES,
            RoadKind::CartRoad => CART_ROAD_CARRIES,
            RoadKind::GreatRoad => GREAT_ROAD_CARRIES,
            RoadKind::Lane => self.boats_carry(),
        }
    }

    /// How many more can go today.
    #[must_use]
    pub const fn room(&self) -> u32 {
        self.carries().saturating_sub(self.used)
    }

    /// What it takes to make it into a cart road.
    #[must_use]
    pub fn costs(&self) -> [(Good, u32); 2] {
        let hundreds = self.metres.div_ceil(100);
        CART_ROAD_100_M.map(|(good, n)| (good, n * hundreds))
    }

    /// Days until it is a cart road, if work is going on.
    #[must_use]
    pub const fn days_left(&self) -> u32 {
        self.left.div_ceil(MADE_A_DAY)
    }

    /// How many days the work takes in all.
    #[must_use]
    pub const fn days_to_make(&self) -> u32 {
        self.metres.div_ceil(MADE_A_DAY)
    }

    /// A day's work. True on the day it is done.
    pub(super) fn work(&mut self) -> bool {
        let was = self.left;
        self.left = was.saturating_sub(MADE_A_DAY);
        let done = was > 0 && self.left == 0;
        match self.kind {
            RoadKind::Lane if done => self.boats += 1,
            _ if done => self.kind = RoadKind::CartRoad,
            _ => {}
        }
        done
    }

    pub(super) fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.ends[0] as u64);
        h.write_u64(self.ends[1] as u64);
        h.write_u32(self.metres);
        h.write_u8(self.kind as u8);
        h.write_u32(self.left);
        h.write_u32(self.used);
        h.write_u32(self.boats);
        self.fleet.iter().for_each(|b| b.hash_into(h));
        self.open.hash_into(h);
    }
}

impl County {
    /// All ways: a road to each village but the first, and the lanes between docks.
    #[must_use]
    pub fn roads(&self) -> &[Road] {
        &self.roads
    }

    /// The road that goes straight from one village to another.
    #[must_use]
    pub fn road(&self, from: usize, to: usize) -> Option<&Road> {
        self.roads
            .iter()
            .find(|r| r.kind != RoadKind::Lane && r.other_end(from) == Some(to))
    }

    /// Whether village `from` can have its road to `to` made into a cart road now.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_improve(&self, from: usize, to: usize) -> Result<(), ImproveError> {
        if !self.is_players(from) {
            return Err(ImproveError::NotYours);
        }
        let road = self.road(from, to).ok_or(ImproveError::NoRoad)?;
        if road.kind != RoadKind::Track || road.left > 0 {
            return Err(ImproveError::Done);
        }
        for (good, needs) in road.costs() {
            if self.towns[from].stock().get(good) < needs {
                return Err(ImproveError::NotEnough { good, needs });
            }
        }
        Ok(())
    }

    /// Village `from` pays for its road to `to` to be made into a cart road, and work begins. What
    /// is on the road already takes as long as it would have.
    ///
    /// # Errors
    /// As [`County::can_improve`]; the state is then unchanged.
    pub fn improve(&mut self, from: usize, to: usize) -> Result<(), ImproveError> {
        self.can_improve(from, to)?;
        let town = &mut self.towns[from];
        let road = self
            .roads
            .iter_mut()
            .find(|r| r.kind != RoadKind::Lane && r.other_end(from) == Some(to));
        let road = road.ok_or(ImproveError::NoRoad)?;
        for (good, n) in road.costs() {
            town.take_stock(good, n);
        }
        road.left = road.metres.max(1);
        Ok(())
    }

    /// A day's work on all roads and boats. Returns the ends of those that are done.
    pub(super) fn work_on_roads(&mut self) -> Vec<(RoadKind, [usize; 2])> {
        let roads = self.roads.iter_mut();
        roads
            .filter_map(|r| r.work().then_some((r.kind, r.ends)))
            .collect()
    }
}

#[cfg(test)]
mod tests;
