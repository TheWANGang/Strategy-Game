//! The crown. With enough towns the player can raise one, and their confederation becomes a
//! kingdom, with a name, colours and a capital, whose hall is the council house from then on
//! ([`super::council`]). It lasts until too few towns are left.
//!
//! What a border is changes with it. In a confederation each town has a border of its own:
//! merchants from outside come and go as they like, and a town that leaves takes its land along.
//! A kingdom has one border round all its towns, which is the crown's ([`Border`]): what is brought
//! in can be tolled, or outside merchants kept out, and no town leaves before the council has heard
//! it.

use serde::{Deserialize, Serialize};

use super::Good;
pub use super::balance::crown::*;
use super::county::County;
use super::loyalty::Rank;
use crate::ecs::{Fnv, StateHash};

/// How the border of a kingdom stands to merchants from outside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Border {
    #[default]
    Open,
    /// The crown keeps [`TOLL`] of what is paid for goods brought in. Fewer are.
    Toll,
    /// Merchants take no goods over it, either way.
    Closed,
}

impl Border {
    pub const ALL: [Self; 3] = [Self::Open, Self::Toll, Self::Closed];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crown {
    pub border: Border,
    /// The tick it was raised on.
    pub since: u64,
}

/// Why no crown was raised. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrownError {
    HasCrown,
    /// People have to live in so many of the player's towns.
    TooFewTowns {
        needs: usize,
    },
    /// The capital is not one of them.
    NotYours,
    /// There is no finished hall there for the council to sit in.
    NoHall,
    /// The name is empty, or longer than [`LONGEST_NAME`] letters.
    BadName,
}

impl County {
    /// The town that never leaves: the capital, or before there was one, the first.
    #[must_use]
    pub const fn seat(&self) -> usize {
        self.seat
    }

    #[must_use]
    pub const fn crown(&self) -> Option<&Crown> {
        self.crown.as_ref()
    }

    /// Whether there are towns enough for a crown, and none yet.
    #[must_use]
    pub fn can_be_crowned(&self) -> bool {
        self.crown.is_none() && self.lived_in() >= KINGDOM
    }

    /// Whether a town could be the capital.
    #[must_use]
    pub fn can_be_capital(&self, town: usize) -> bool {
        self.is_players(town) && self.towns[town].hall().is_some()
    }

    /// Makes a kingdom of the player's towns. If the capital is not the town that was the seat, that
    /// one can have enough of the player from now on, as any other.
    ///
    /// # Errors
    /// Returns what is in the way; the state is then unchanged.
    pub fn raise_crown(
        &mut self,
        name: &str,
        colours: u8,
        capital: usize,
    ) -> Result<(), CrownError> {
        let name = name.trim();
        if self.crown.is_some() {
            return Err(CrownError::HasCrown);
        }
        if self.lived_in() < KINGDOM {
            return Err(CrownError::TooFewTowns { needs: KINGDOM });
        }
        if !self.is_players(capital) {
            return Err(CrownError::NotYours);
        }
        if !self.can_be_capital(capital) {
            return Err(CrownError::NoHall);
        }
        if name.is_empty() || name.chars().count() > LONGEST_NAME {
            return Err(CrownError::BadName);
        }
        let old = std::mem::replace(&mut self.seat, capital);
        self.ties.retain(|t| !t.is_of(capital));
        if old != capital {
            self.binds(old, OLD_SEATS_LOYALTY);
        }
        self.crown = Some(Crown {
            border: Border::Open,
            since: self.today(),
        });
        self.charter.name = name.into();
        self.charter.colours = Some(colours);
        Ok(())
    }

    /// Opens or closes the border. False if there is no crown to do so, or it is so already.
    pub fn set_border(&mut self, to: Border) -> bool {
        let border = self.crown.as_mut().map(|c| &mut c.border);
        border.is_some_and(|b| std::mem::replace(b, to) != to)
    }

    /// What holds at the border of the player's towns: only a crown can do anything but leave it
    /// open.
    #[must_use]
    pub fn border(&self) -> Border {
        self.crown.as_ref().map_or(Border::Open, |c| c.border)
    }

    /// The crown is gone once too few towns are left.
    pub(super) fn loses_crown(&mut self) {
        if self.crown.is_some() && self.lived_in() < KEEPS_CROWN {
            self.crown = None;
        }
    }

    /// How many of the player's towns people live in.
    #[must_use]
    pub fn lived_in(&self) -> usize {
        let own = self.share_with(self.seat).into_iter();
        own.filter(|k| self.towns[*k].population() > 0).count()
    }

    pub(super) fn today(&self) -> u64 {
        // Those of other players may be a day ahead.
        self.towns.get(self.seat).map_or(0, |t| t.tick)
    }

    /// Whether merchants go from one village to another at all. They leave those of other players alone.
    pub(super) fn lets_through(&self, from: usize, to: usize) -> bool {
        let is_friends = self.is_friends(from) || self.is_friends(to);
        !is_friends
            && (self.border() != Border::Closed || self.is_players(from) == self.is_players(to))
    }

    /// What a merchant gets for each of a good in a village, coming from another. None if they
    /// cannot take it there.
    pub(super) fn pays_after_toll(&self, from: usize, to: usize, good: Good) -> Option<u32> {
        let price = self.towns[to].price(good);
        let comes_in = self.is_players(to) && !self.is_players(from);
        let tolled = self.border() == Border::Toll && comes_in;
        let price = if tolled {
            (price - TOLL.of(price)).max(1)
        } else {
            price
        };
        self.lets_through(from, to).then_some(price)
    }

    pub(super) fn rank_now(&self) -> Rank {
        if self.crown.is_some() {
            Rank::Kingdom
        } else if self.lived_in() >= super::loyalty::CONFEDERATION {
            Rank::Confederation
        } else {
            Rank::Town
        }
    }
}

impl StateHash for Crown {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(self.border as u8);
        h.write_u64(self.since);
    }
}

#[cfg(test)]
pub(in crate::town) mod tests;
