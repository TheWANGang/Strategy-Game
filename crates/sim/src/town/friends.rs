//! Playing together: a village that was a neighbour's is another player's.
//!
//! Each player has a [`County`] of their own, with the same villages under the same numbers. Their
//! own towns go by the rules there. Those of the others are pictures of them, which the presentation
//! puts in anew every day ([`County::picture`]). So nobody can touch another player's towns, and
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

    /// The neighbour that somebody who joins would take over: the last there is with people in it, and never one that
    /// was the player's.
    #[must_use]
    pub fn for_a_friend(&self) -> Option<usize> {
        let free = |k: &usize| {
            !self.is_players(*k)
                && !self.is_friends(*k)
                && !self.has_left(*k)
                && self.towns[*k].population() > 0
        };
        (0..self.towns.len()).rev().find(free)
    }

    /// Another player takes over a neighbour's village. Its merchant stops going round, as what
    /// they buy and sell would have to be the same in both counties. False if it cannot be had.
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

    /// The county as the player has it who takes over `town`: all other villages are somebody
    /// else's, and nothing is on its way yet. None if there is no such village.
    #[must_use]
    pub fn seen_from(&self, town: usize) -> Option<Self> {
        let mut c = Self::new(self.towns.get(town)?.clone());
        c.towns.clone_from(&self.towns);
        c.roads.clone_from(&self.roads);
        c.turn_days = self.turn_days;
        c.seat = town;
        let others: Vec<usize> = (0..self.towns.len()).filter(|k| *k != town).collect();
        c.neighbours.clone_from(&others);
        c.friends = others;
        Some(c)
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
