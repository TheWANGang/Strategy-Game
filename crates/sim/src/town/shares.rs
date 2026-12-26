//! Shares: how much of a good a kind of workplace gets in a day, where the player has said so
//! ([`Share`]). Grain can be eaten, baked, brewed or fed to animals.
//!
//! What the player has not set goes as it always did: people put by what they need
//! ([`super::KEPT_DAYS`]), and workshops take turns at the rest. What they have set comes before
//! that, out of all there is. So a village can brew its last grain if it is told to.

use serde::{Deserialize, Serialize};

use super::{BuildingKind, Command, CommandError, Good, Job, Stock, Town};
use crate::ecs::{Entity, Fnv, StateHash};

/// What the player set for one kind of workplace and one good it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    pub kind: BuildingKind,
    pub good: Good,
    /// At most this many a day, and as many if there are hands and goods for it.
    pub a_day: u32,
}

impl StateHash for Share {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(self.kind as u8);
        h.write_u8(self.good as u8);
        h.write_u32(self.a_day);
    }
}

/// Where a good goes in a day ([`Town::split`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Split {
    /// What people eat, drink, burn or have in their homes.
    pub people: u32,
    /// What animals in the pens behind houses eat.
    pub pens: u32,
    /// Tools worn out.
    pub worn: u32,
    /// What goes bad.
    pub spoilt: u32,
    /// What each kind of workplace that is there takes, and could if it had all it asks for.
    pub work: Vec<Takes>,
}

/// What a kind of workplace takes of a good in a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Takes {
    pub kind: BuildingKind,
    pub job: Job,
    pub now: u32,
    /// What the hands there are could work up.
    pub could: u32,
    /// What they could with every place taken.
    pub most: u32,
    /// What the player set, if they did.
    pub set: Option<u32>,
}

impl Split {
    /// All that goes in a day.
    #[must_use]
    pub fn sum(&self) -> u32 {
        let work: u32 = self.work.iter().map(|t| t.now).sum();
        self.people + self.pens + self.worn + self.spoilt + work
    }
}

impl Town {
    /// What the player set for a kind of workplace and a good, if they did.
    #[must_use]
    pub fn share(&self, kind: BuildingKind, good: Good) -> Option<u32> {
        let mut all = self.shares.iter().map(|(_, s)| s);
        all.find(|s| (s.kind, s.good) == (kind, good))
            .map(|s| s.a_day)
    }

    /// Whether the player set anything for whoever does a job.
    pub(super) fn is_set(&self, job: Job) -> bool {
        let kind = job.workplace();
        self.shares.iter().any(|(_, s)| Some(s.kind) == kind)
    }

    pub(super) fn set_share(
        &mut self,
        kind: BuildingKind,
        good: Good,
        a_day: Option<u32>,
    ) -> Result<(), CommandError> {
        if !kind.uses().iter().any(|(g, _)| *g == good) {
            return Err(CommandError::NoUseFor { kind, good });
        }
        let is_it = |s: &Share| (s.kind, s.good) == (kind, good);
        let old: Option<Entity> = self.shares.iter().find(|(_, s)| is_it(s)).map(|(e, _)| e);
        if let Some(e) = old {
            self.despawn(e);
        }
        if let Some(a_day) = a_day {
            let e = self.spawn();
            self.shares.insert(e, Share { kind, good, a_day });
        }
        Ok(())
    }

    /// How much of a good in `stock` a kind of workplace may take today.
    pub(super) fn may_take(&self, stock: &Stock, kind: BuildingKind, good: Good) -> u32 {
        match self.share(kind, good) {
            Some(a_day) => a_day.min(stock.get(good)),
            None => self.spare(stock, good),
        }
    }

    /// Where a good goes in a day, as things are.
    #[must_use]
    pub fn split(&self, good: Good) -> Split {
        let day = self.day();
        let takers = Job::ALL.into_iter().filter_map(|job| {
            let kind = job.workplace()?;
            let (_, n) = *kind.uses().iter().find(|(g, _)| *g == good)?;
            let places = self.places(job).filter(|p| *p > 0)?;
            let of = |made: u32| (made * n).div_ceil(kind.lot());
            let (hands, could) = (self.workers(job).min(places), of(self.makes(job)));
            Some(Takes {
                kind,
                job,
                now: of(day.made[job as usize]),
                could,
                most: match hands {
                    // Nobody is there to go by: at the usual speed.
                    0 => {
                        let each = kind.places().map_or(1, |(_, n)| n);
                        of(kind.output() * places / each.max(1))
                    }
                    _ => could * places / hands,
                },
                set: self.share(kind, good),
            })
        });
        let takers: Vec<Takes> = takers.collect();
        let worn = match good {
            Good::Tools => Job::ALL.into_iter().map(|j| self.wears_out(j).0).sum(),
            _ => 0,
        };
        let taken: u32 = takers.iter().map(|t| t.now).sum();
        Split {
            people: self.buys(&day.stock, good),
            pens: day.used.get(good).saturating_sub(taken + worn),
            worn,
            spoilt: self.spoils(good) / 1000,
            work: takers,
        }
    }

    /// The village as it would be with that share, to see what comes of it before it is set.
    #[must_use]
    pub fn if_shared(&self, kind: BuildingKind, good: Good, a_day: Option<u32>) -> Self {
        let mut t = self.clone();
        let _ = t.apply(&Command::SetShare { kind, good, a_day });
        t
    }
}

#[cfg(test)]
mod tests;
