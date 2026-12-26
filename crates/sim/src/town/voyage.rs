//! Settlers who go by sea. A town with a dock can found a village on any shore that boats get to,
//! whether or not a road could. It takes what any new village takes, and a boat besides: they build
//! it, sail for some days, and are a village when they land.
//!
//! No road goes back. The boat lies on the beach where they landed, and once they have a dock of
//! their own it sails between the two like any other ([`super::lanes`]). Until then the new village
//! has only what it brought, and to its people the player is far away ([`super::loyalty`]).
//!
//! The rules do not know the land. The presentation says how far it is by water, and lays the
//! village out when they [land](County::lands).

use serde::{Deserialize, Serialize};

use super::county::{County, FOUNDING_GOODS, FoundError};
use super::merchants::Merchant;
use super::roads::{BOAT_DAYS, BOAT_WOOD, Road, RoadKind};
use super::{FIRST_PEOPLE, Good, Plot, Resources, Stock, Town};
use crate::ecs::Fnv;

/// Settlers on their way over the water.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voyage {
    /// The number of the village they come from.
    pub from: usize,
    /// How far it is by water.
    pub metres: u32,
    /// Days until their boat is built and they sail.
    pub builds: u32,
    /// Days until they land, once they have sailed, and how many it takes in all.
    pub left: u32,
    pub of: u32,
    /// They and what they bring: a village without any land.
    folk: Town,
}

impl Voyage {
    /// How many are aboard.
    #[must_use]
    pub fn people(&self) -> u32 {
        self.folk.population()
    }

    /// Days until they land, from now.
    #[must_use]
    pub const fn days(&self) -> u32 {
        self.builds + self.left
    }

    fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.from as u64);
        for n in [self.metres, self.builds, self.left, self.of] {
            h.write_u32(n);
        }
        h.write_u64(self.folk.state_hash());
    }
}

/// How many days settlers are at sea who sail so many metres.
#[must_use]
pub const fn days_at_sea(metres: u32) -> u32 {
    Road::new([0, 1], metres).at_sea()
}

/// What settlers by sea take along or use for their boat.
#[must_use]
pub fn embarking_goods() -> [(Good, u32); 2] {
    FOUNDING_GOODS.map(|(g, n)| (g, n + if g == Good::Wood { BOAT_WOOD } else { 0 }))
}

impl County {
    /// Those on their way, the longest first.
    #[must_use]
    pub fn voyages(&self) -> &[Voyage] {
        &self.voyages
    }

    /// Whether settlers can go by sea from `from` now.
    ///
    /// # Errors
    /// Returns what is missing.
    pub fn can_embark(&self, from: usize) -> Result<(), FoundError> {
        self.can_found(from)?;
        let t = &self.towns[from];
        if !t.has_dock() {
            return Err(FoundError::NoDock);
        }
        for (good, needs) in embarking_goods() {
            if t.stock().get(good) < needs {
                return Err(FoundError::NotEnough { good, needs });
            }
        }
        Ok(())
    }

    /// Sends settlers from `from` to a shore `metres` off by water: the people and goods of
    /// [`County::found`], in a boat that they build first.
    ///
    /// # Errors
    /// As [`County::can_embark`]; the state is then unchanged.
    pub fn embark(&mut self, from: usize, seed: u64, metres: u32) -> Result<(), FoundError> {
        self.can_embark(from)?;
        let old = &mut self.towns[from];
        let mut stock = Stock::default();
        for (good, n) in FOUNDING_GOODS {
            old.take_stock(good, n);
            stock.add(good, n);
        }
        old.take_stock(Good::Wood, BOAT_WOOD);
        let mut folk = Town::with(seed, [], 0, stock);
        old.move_idle(&mut folk, FIRST_PEOPLE);
        old.players_placed();
        let days = days_at_sea(metres);
        self.voyages.push(Voyage {
            from,
            metres,
            builds: BOAT_DAYS,
            left: days,
            of: days,
            folk,
        });
        Ok(())
    }

    /// A day for all who are on their way.
    pub(super) fn sail_on(&mut self) {
        for v in &mut self.voyages {
            if v.builds > 0 {
                v.builds -= 1;
            } else {
                v.left = v.left.saturating_sub(1);
            }
        }
    }

    /// Which of those on their way have come to their shore. Answer with [`County::land`], or with
    /// [`County::turn_back`] if nobody can live there after all.
    #[must_use]
    pub fn lands(&self) -> Option<usize> {
        self.voyages.iter().position(|v| v.days() == 0)
    }

    /// Settlers go ashore, and their village is founded on `plots` (as for [`Town::found`]) in a
    /// parcel with `resources`. Returns its number, or none if nobody lands.
    pub fn land(
        &mut self,
        voyage: usize,
        seed: u64,
        plots: impl IntoIterator<Item = Plot>,
        resources: Resources,
    ) -> Option<usize> {
        self.voyages.get(voyage).filter(|v| v.days() == 0)?;
        let Voyage {
            from,
            metres,
            mut folk,
            ..
        } = self.voyages.remove(voyage);
        let mut new = Town::with(seed, plots, 0, folk.stock()).with_resources(resources);
        // The town they come from may be the player's no longer. They are.
        let seat = &self.towns[self.seat()];
        new.tick = seat.tick;
        new.same_terms(seat);
        new.reach(seat.stage());
        let all = folk.population();
        folk.move_idle(&mut new, all);
        self.towns.push(new);
        let to = self.towns.len() - 1;
        // Whoever trades for them has no way to anywhere yet.
        self.merchants.push(Merchant::new(to, to, 1));
        self.add_lane(from, to, metres);
        let theirs = |r: &&mut Road| r.kind == RoadKind::Lane && r.other_end(from) == Some(to);
        if let Some(r) = self.roads.iter_mut().find(theirs) {
            r.fleet[0].from = usize::from(r.ends[0] != to);
            r.boats = 1;
        }
        Some(to)
    }

    /// Settlers who found no land to live on come home with all they took, but for the boat.
    pub fn turn_back(&mut self, voyage: usize) {
        if voyage >= self.voyages.len() {
            return;
        }
        let mut v = self.voyages.remove(voyage);
        // If their town has left the player, those at the seat take them in.
        let home = if self.is_players(v.from) {
            v.from
        } else {
            self.seat()
        };
        let all = v.folk.population();
        let old = &mut self.towns[home];
        for g in Good::ALL {
            old.add_stock(g, v.folk.stock().get(g));
        }
        v.folk.move_idle(old, all);
    }

    pub(super) fn hash_voyages(&self, h: &mut Fnv) {
        for v in &self.voyages {
            v.hash_into(h);
        }
    }
}

#[cfg(test)]
mod tests;
