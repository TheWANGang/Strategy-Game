//! Playing together: some villages in the world are another player's.
//!
//! Each player has a [`County`] of their own, with the villages they founded and the neighbours that
//! came with them, and these go by the rules there. Those of the other's county are pictures here,
//! which the presentation puts in anew every day ([`County::picture`]). So nobody can touch another player's towns, and
//! only what is sent goes from one county to the other: it leaves here as to any neighbour, and
//! once it is there, the presentation hands it over ([`County::arrives`]).
//!
//! When a player goes away, the village looks after itself again, as a neighbour does.

use super::county::{County, SendError};
use super::merchants::Merchant;
use super::{Good, Town};

impl County {
    /// Whether a village is another player's.
    #[must_use]
    pub fn is_friends(&self, town: usize) -> bool {
        self.friends.contains(&town)
    }

    /// Whether anybody else plays along.
    #[must_use]
    pub fn is_shared(&self) -> bool {
        !self.friends.is_empty()
    }

    /// What there is of another player's county for somebody who has no village yet: one that is
    /// theirs, and nothing here goes by the rules.
    #[must_use]
    pub fn of_a_friend(town: Town) -> Self {
        let mut c = Self::new(town);
        c.neighbours.push(0);
        c.friends.push(0);
        c
    }

    /// A village that another player has: at the end of a new road of so many metres from a village
    /// there is, or without one. Boats can get there once there is a lane ([`County::add_lane`]).
    /// Returns its number.
    pub fn add_friends(&mut self, town: Town, road: Option<(usize, u32)>) -> usize {
        self.towns.push(town);
        let new = self.towns.len() - 1;
        self.neighbours.push(new);
        self.friends.push(new);
        if let Some((from, metres)) = road.filter(|r| r.0 < new) {
            self.join(from, new, metres);
        }
        new
    }

    /// The player of a village that has looked after itself is back. Its merchant stops going round,
    /// as what they buy and sell would have to be the same in both counties. False if it is not one
    /// that can be theirs.
    pub fn hand_over(&mut self, town: usize) -> bool {
        let is_neighbours = town < self.towns.len() && !self.is_players(town);
        if !is_neighbours || self.is_friends(town) || self.has_left(town) {
            return false;
        }
        self.friends.push(town);
        self.merchants.retain(|m| m.from != town && m.to != town);
        self.requests.retain(|r| r.village != town);
        true
    }

    /// The other player has gone, and their village looks after itself.
    pub fn take_back(&mut self, town: usize) -> bool {
        let was = self.is_friends(town);
        if was {
            self.friends.retain(|k| *k != town);
            self.merchants.push(Merchant::new(town, town, 1));
        }
        was
    }

    /// How another player's town is now. False if it is not one of theirs.
    pub fn picture(&mut self, town: usize, is: Town) -> bool {
        let theirs = self.is_friends(town);
        if theirs {
            self.towns[town] = is;
        }
        theirs
    }

    /// Goods from another player come to one of the towns here, which pays `costs` for them as far
    /// as it can.
    ///
    /// # Errors
    /// Returns why nobody takes them; the state is then unchanged.
    pub fn arrives(
        &mut self,
        to: usize,
        good: Good,
        amount: u32,
        costs: u32,
    ) -> Result<(), SendError> {
        if to >= self.towns.len() || self.is_friends(to) {
            return Err(SendError::NowhereToSend);
        }
        self.towns[to].add_stock(good, amount);
        self.has_come(to, good, amount);
        let costs = costs.min(self.towns[to].treasury());
        self.towns[to].trades_with_merchant(0, costs);
        self.share_treasury(to);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
