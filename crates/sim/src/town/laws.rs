//! The lasting laws of a kingdom ([`Law`]). There is room for few of them, people take to one over
//! many days, and one that was made cannot be taken back soon. Each changes how the whole realm
//! works, pleases some towns and annoys others ([`super::loyalty::Reason::Laws`]): which ones
//! follows from what a town is good at and where it lies, and can be known beforehand
//! ([`County::for_law`]).
//!
//! They hold for as long as there is a crown.

use serde::{Deserialize, Serialize};

pub use super::balance::laws::*;
use super::county::County;
use super::loyalty::NEAR_M;
use super::palace::Grade;
use super::region::{Calling, so_far};
use super::{BuildingKind, Good, Job};
use crate::ecs::{Fnv, Permille, StateHash};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Law {
    /// People without work go from an unhappy town to a happy one with beds to spare.
    FreeMovement,
    /// Every town puts grain by while it has plenty, where none goes bad, and lives on it when it
    /// is short of food.
    GrainReserve,
    /// Workshops make more, and all others less.
    GuildRights,
    /// Every region lives by its own ways. They pay less, and are calmer.
    LocalCustoms,
}

/// Why a law was not made, or not taken back. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LawError {
    NoCrown,
    /// There is room for no more than this.
    TooMany {
        most: usize,
    },
    Stands,
    DoesNotStand,
    /// It was made not long ago.
    TooSoon {
        days: u32,
    },
}

/// A law that was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    pub law: Law,
    /// The day it was made on.
    pub since: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Laws {
    made: Vec<Made>,
    /// The grain that each town has put by.
    reserve: Vec<(usize, u32)>,
}

impl Law {
    pub const ALL: [Self; 4] = [
        Self::FreeMovement,
        Self::GrainReserve,
        Self::GuildRights,
        Self::LocalCustoms,
    ];
}

/// Percent of the usual that a job makes, for how far people have taken to the rights of guilds.
pub(super) fn guilds_make(job: Job, taken: Permille) -> u32 {
    let percent = if is_in_guild(job) {
        GUILDS_MAKE
    } else {
        OTHERS_MAKE
    };
    so_far(percent, taken)
}

/// The same of the dues of a town, for local customs.
pub(super) fn customs_pay(taken: Permille) -> u32 {
    so_far(CUSTOMS_DUES, taken)
}

/// Whether somebody with that job makes food.
fn feeds(job: Job) -> bool {
    let makes = job.workplace().and_then(BuildingKind::makes);
    makes.is_some_and(|g| Good::FOOD.contains(&g))
}

const fn is_in_guild(job: Job) -> bool {
    matches!(job, Job::Crafter | Job::Smith)
}

impl County {
    /// The laws that were made, the oldest first.
    #[must_use]
    pub fn laws(&self) -> &[Made] {
        &self.laws.made
    }

    /// How many laws there is room for: one more with a palace.
    #[must_use]
    pub fn most_laws(&self) -> usize {
        MOST_LAWS + usize::from(self.court() == Some(Grade::Palace))
    }

    /// How far people have taken to a law. Not at all if it was not made.
    #[must_use]
    pub fn taken_to(&self, law: Law) -> Permille {
        let made = self.laws.made.iter().find(|m| m.law == law);
        made.map_or(Permille::ZERO, |m| {
            let days = self.today().saturating_sub(m.since);
            Permille::ratio(u32::try_from(days).unwrap_or(u32::MAX), LAW_TAKES_DAYS)
        })
    }

    /// Whether a law could be made now.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_make(&self, law: Law) -> Result<(), LawError> {
        if self.crown().is_none() {
            return Err(LawError::NoCrown);
        }
        if self.laws.made.iter().any(|m| m.law == law) {
            return Err(LawError::Stands);
        }
        let most = self.most_laws();
        if self.laws.made.len() >= most {
            return Err(LawError::TooMany { most });
        }
        Ok(())
    }

    /// Makes a law. People take to it over [`LAW_TAKES_DAYS`].
    ///
    /// # Errors
    /// As [`County::can_make`]; the state is then unchanged.
    pub fn make_law(&mut self, law: Law) -> Result<(), LawError> {
        self.can_make(law)?;
        let since = self.today();
        self.laws.made.push(Made { law, since });
        self.pass_word();
        Ok(())
    }

    /// Whether a law could be taken back now.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_unmake(&self, law: Law) -> Result<(), LawError> {
        let made = self.laws.made.iter().find(|m| m.law == law);
        let until = made.ok_or(LawError::DoesNotStand)?.since + LAW_STANDS_DAYS;
        let days = u32::try_from(until.saturating_sub(self.today())).unwrap_or(u32::MAX);
        if days > 0 {
            return Err(LawError::TooSoon { days });
        }
        Ok(())
    }

    /// Takes a law back. It is over at once.
    ///
    /// # Errors
    /// As [`County::can_unmake`]; the state is then unchanged.
    pub fn unmake_law(&mut self, law: Law) -> Result<(), LawError> {
        self.can_unmake(law)?;
        self.laws.made.retain(|m| m.law != law);
        if law == Law::GrainReserve {
            self.open_reserves();
        }
        self.pass_word();
        Ok(())
    }

    /// The grain that a town has put by under the law.
    #[must_use]
    pub fn reserve(&self, town: usize) -> u32 {
        let of = self.laws.reserve.iter().find(|r| r.0 == town);
        of.map_or(0, |r| r.1)
    }

    fn open_reserves(&mut self) {
        for (town, grain) in std::mem::take(&mut self.laws.reserve) {
            self.towns[town].add_stock(Good::Grain, grain);
        }
    }

    /// Whether more of its people do such work than elsewhere in the realm.
    fn has_more_who(&self, town: usize, does: impl Fn(Job) -> bool) -> bool {
        let share = |towns: &[usize]| {
            let of = towns.iter().map(|k| &self.towns[*k]);
            let (some, all) = of.fold((0, 0), |(some, all), t| {
                let some_here = t.people(|k| k.job.is_some_and(&does));
                (some + some_here, all + t.population())
            });
            Permille::ratio(some, all.max(1))
        };
        let own = share(&[town]);
        own > Permille::ZERO && own > share(&self.share_with(self.seat()))
    }

    /// What a town thinks, or would think, of a law that everybody has taken to, in thousandths.
    #[must_use]
    pub fn for_law(&self, town: usize, law: Law) -> i32 {
        let t = &self.towns[town];
        let calling = self
            .region_of(town)
            .and_then(super::region::Region::calling);
        match law {
            Law::FreeMovement => {
                let (own, all) = (t.happiness().get(), self.own_happiness().get());
                if calling == Some(Calling::Market) || own >= all {
                    MOVEMENT_PLEASES
                } else if own + LESS_HAPPY < all {
                    -MOVEMENT_ANNOYS
                } else {
                    0
                }
            }
            Law::GrainReserve => {
                if calling == Some(Calling::Breadbasket) || self.has_more_who(town, feeds) {
                    -RESERVE_ANNOYS
                } else {
                    RESERVE_PLEASES
                }
            }
            Law::GuildRights => {
                if calling == Some(Calling::Forge) || self.has_more_who(town, is_in_guild) {
                    GUILDS_PLEASE
                } else {
                    -GUILDS_ANNOY
                }
            }
            Law::LocalCustoms => {
                let far = self.way(self.seat(), town).is_none_or(|w| w.1 > NEAR_M);
                if far { CUSTOMS_PLEASE } else { -CUSTOMS_ANNOY }
            }
        }
    }

    /// What a town thinks of all that hold, as far as people have taken to them.
    pub(super) fn for_laws(&self, town: usize) -> i32 {
        let all = self.laws.made.iter().map(|m| {
            let taken = i32::from(self.taken_to(m.law).get());
            self.for_law(town, m.law) * taken / 1000
        });
        all.sum()
    }

    /// How much calmer regions are in a day, once people keep their own customs.
    pub(super) fn customs_calm(&self) -> i32 {
        if self.taken_to(Law::LocalCustoms) == Permille::ONE {
            CUSTOMS_CALM
        } else {
            0
        }
    }

    /// A day under the laws.
    pub(super) fn abide(&mut self) {
        if self.crown().is_none() {
            self.open_reserves();
            self.laws.made.clear();
            return;
        }
        if self.today().is_multiple_of(MOVES_EVERY_DAYS)
            && self.taken_to(Law::FreeMovement) >= Permille::new(500)
        {
            self.go_where_it_is_better();
        }
        if self.laws.made.iter().any(|m| m.law == Law::GrainReserve) {
            self.keep_reserves();
        }
    }

    /// Some people without work go from the least happy town to the happiest that has room.
    fn go_where_it_is_better(&mut self) {
        let own = self.share_with(self.seat());
        let happy = |k: &usize| (self.towns[*k].happiness(), *k);
        let could_go = own.iter().copied().filter(|k| {
            let t = &self.towns[*k];
            t.idle() >= MOVE_AT_ONCE && t.population() >= MOVES_FROM
        });
        let has_room = own.iter().copied().filter(|k| {
            let t = &self.towns[*k];
            t.population() > 0 && t.beds() >= t.population() + MOVE_AT_ONCE
        });
        let (Some(from), Some(to)) = (could_go.min_by_key(happy), has_room.max_by_key(happy))
        else {
            return;
        };
        let better = self.towns[from].happiness().get() + LESS_HAPPY;
        if from == to || self.towns[to].happiness().get() < better {
            return;
        }
        if let Ok([a, b]) = self.towns.get_disjoint_mut([from, to]) {
            a.move_idle(b, MOVE_AT_ONCE);
        }
    }

    fn keep_reserves(&mut self) {
        // What a town takes along when it leaves is its own.
        let gone: Vec<(usize, u32)> = {
            let ours: Vec<usize> = self.share_with(self.seat());
            let left = |r: &mut (usize, u32)| !ours.contains(&r.0);
            self.laws.reserve.extract_if(.., left).collect()
        };
        for (town, grain) in gone {
            self.towns[town].add_stock(Good::Grain, grain);
        }
        for k in self.share_with(self.seat()) {
            let (people, has) = (self.towns[k].population(), self.reserve(k));
            let after = if self.is_hungry(k) {
                let opened = has.min(people * RESERVE_GIVES_DAYS);
                self.towns[k].add_stock(Good::Grain, opened);
                has - opened
            } else {
                let grain = self.towns[k].stock().get(Good::Grain);
                let over = grain.saturating_sub(people * RESERVE_LEAVES_DAYS);
                let room = (people * RESERVE_HOLDS_DAYS).saturating_sub(has);
                let more = over.min(people.div_ceil(RESERVE_TAKES)).min(room);
                if self.towns[k].take_stock(Good::Grain, more) {
                    has + more
                } else {
                    has
                }
            };
            self.laws.reserve.retain(|r| r.0 != k);
            if after > 0 {
                self.laws.reserve.push((k, after));
            }
        }
    }
}

impl StateHash for Laws {
    fn hash_into(&self, h: &mut Fnv) {
        for m in &self.made {
            h.write_u8(m.law as u8);
            h.write_u64(m.since);
        }
        for (town, grain) in &self.reserve {
            h.write_u64(*town as u64);
            h.write_u32(*grain);
        }
    }
}

#[cfg(test)]
mod tests;
