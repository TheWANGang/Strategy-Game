//! What the player's towns have agreed on, from the day that they are a confederation: a name and
//! colours, what each pays into the treasury they share ([`Dues`]) and whether they help each other
//! out with food ([`Stores`]). Each choice pleases some and costs something, and can be changed at
//! any time. A kingdom can also have its council settle small matters by itself
//! ([`super::council`]). None of it holds while there is only one town.

use serde::{Deserialize, Serialize};

pub use super::balance::charter::*;
use super::county::County;
use super::crown::LONGEST_NAME;
use super::loyalty::Rank;
use crate::ecs::{Fnv, StateHash};

/// How much of its tax each town hands over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dues {
    /// Less comes in, and towns like it.
    Light,
    #[default]
    Usual,
    /// More comes in, and towns mind.
    Heavy,
}

impl Dues {
    pub const ALL: [Self; 3] = [Self::Light, Self::Usual, Self::Heavy];

    /// Percent of what the tax would bring otherwise.
    #[must_use]
    pub const fn percent(self) -> u32 {
        match self {
            Self::Light => LIGHT_DUES,
            Self::Usual => 100,
            Self::Heavy => HEAVY_DUES,
        }
    }
}

/// Whose food it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stores {
    /// Each town's own.
    #[default]
    Apart,
    /// Carts go by themselves from a town with plenty to one that is short of it.
    Shared,
}

impl Stores {
    pub const ALL: [Self; 2] = [Self::Apart, Self::Shared];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Charter {
    /// Empty until the player has given one.
    pub name: String,
    /// A number that the presentation has colours for.
    pub colours: Option<u8>,
    pub dues: Dues,
    pub stores: Stores,
    /// Whether the council of a kingdom settles small matters without the crown.
    pub council_settles: bool,
}

impl County {
    /// What was agreed on, whether it holds now or not.
    #[must_use]
    pub const fn charter(&self) -> &Charter {
        &self.charter
    }

    fn has_charter(&self) -> bool {
        self.rank() > Rank::Town
    }

    /// Calls the player's towns together something. False, and nothing changed, for a name that is
    /// empty or too long, or while there is only one town.
    pub fn name_realm(&mut self, name: &str) -> bool {
        let name = name.trim();
        let fits = !name.is_empty() && name.chars().count() <= LONGEST_NAME;
        let can = fits && self.has_charter();
        if can {
            self.charter.name = name.into();
        }
        can
    }

    /// False, and nothing changed, while there is only one town. So with all of these.
    pub fn set_colours(&mut self, to: u8) -> bool {
        let can = self.has_charter();
        if can {
            self.charter.colours = Some(to);
        }
        can
    }

    pub fn set_dues(&mut self, to: Dues) -> bool {
        let can = self.has_charter();
        if can {
            self.charter.dues = to;
        }
        can
    }

    pub fn set_stores(&mut self, to: Stores) -> bool {
        let can = self.has_charter();
        if can {
            self.charter.stores = to;
        }
        can
    }

    /// Has the council settle small matters, or brings them all before the crown. Only a kingdom
    /// can choose.
    pub fn let_council_settle(&mut self, on: bool) -> bool {
        let can = self.crown().is_some();
        if can {
            self.charter.council_settles = on;
        }
        can
    }

    /// The dues that hold today.
    pub(super) fn dues(&self) -> Dues {
        if self.has_charter() {
            self.charter.dues
        } else {
            Dues::Usual
        }
    }

    pub(super) fn shares_stores(&self) -> bool {
        self.has_charter() && self.charter.stores == Stores::Shared
    }

    pub(super) const fn council_settles(&self) -> bool {
        self.crown.is_some() && self.charter.council_settles
    }

    /// What a town thinks of the dues, and of common stores: those with plenty would keep it.
    pub(super) fn for_charter(&self, town: usize) -> (i32, i32) {
        let dues = match self.dues() {
            Dues::Light => FOR_LIGHT_DUES,
            Dues::Usual => 0,
            Dues::Heavy => -FOR_HEAVY_DUES,
        };
        let stores = match self.shares_stores() {
            false => 0,
            true if self.has_plenty(town) => -FOR_STORES,
            true => FOR_STORES,
        };
        (dues, stores)
    }

    /// Sends food to the towns that are short of it, if the stores are shared. One that has some
    /// on its way waits for that.
    pub(super) fn share_stores(&mut self) {
        if !self.shares_stores() {
            return;
        }
        let own = self.share_with(self.seat());
        for k in own.iter().copied() {
            let coming = self.shipments().iter();
            if self.towns[k].population() == 0
                || coming.into_iter().any(|s| s.to == k && s.good.is_food())
            {
                continue;
            }
            if let Some((from, good, amount)) = self.food_for(k, &own) {
                self.haul(from, k, good, amount);
            }
        }
    }
}

impl StateHash for Charter {
    fn hash_into(&self, h: &mut Fnv) {
        self.name.hash_into(h);
        self.colours.hash_into(h);
        h.write_u8(self.dues as u8);
        h.write_u8(self.stores as u8);
        self.council_settles.hash_into(h);
    }
}

#[cfg(test)]
mod tests;
