//! Decrees: what the player wants of all their towns at once ([`Decree`]). Whoever keeps a page
//! carries out what is about it, in their own way: how soon, and with what in store, is up to
//! their traits, or to those of their [governor](super::governor).
//!
//! What counts more comes first: what the player has set by hand, then what they asked of that one
//! town ([`super::hall::Aim`]), then a decree, and only then what a keeper would do by habit. A
//! page that the player has kept is not touched by a decree.

use serde::{Deserialize, Serialize};

pub use super::balance::decrees::*;
use super::charter::Dues;
use super::county::County;
use super::hall::{Duty, Pace, Person, Trait};
use super::laws::{Law, customs_pay, guilds_make};
use super::loyalty::Faith;
use super::region::{Calling, HOME_DUES, so_far};
use super::{BuildingKind, Class, Event, Good, Job, Town};
use crate::ecs::{Fnv, Permille, StateHash};

/// What the player wants of all towns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decree {
    /// So much food in store as people eat in [`FOOD_DAYS`].
    Food,
    /// So much firewood as they burn in [`FIREWOOD_DAYS`].
    Firewood,
    /// So many more houses in all towns together. It ends when they stand.
    Houses(u32),
    /// One of these in each town. See [`Decree::EACH`].
    Each(BuildingKind),
    /// The same tax on savings everywhere.
    Tax(Permille),
    /// No lanes are laid through fields.
    KeepFields,
    /// No mayor sends settlers.
    StayHome,
}

impl Decree {
    /// What there can be a decree about having in each town.
    pub const EACH: [BuildingKind; 3] = [
        BuildingKind::Church,
        BuildingKind::TradingPost,
        BuildingKind::Schoolhouse,
    ];

    const fn code(self) -> (u8, u32) {
        match self {
            Self::Food => (0, 0),
            Self::Firewood => (1, 0),
            Self::Houses(n) => (2, n),
            Self::Each(k) => (3, k as u32),
            Self::Tax(rate) => (4, rate.get() as u32),
            Self::KeepFields => (5, 0),
            Self::StayHome => (6, 0),
        }
    }

    /// Whether both are about the same thing, so that one takes the place of the other.
    #[must_use]
    pub fn is_about(self, other: Self) -> bool {
        match (self, other) {
            (Self::Each(a), Self::Each(b)) => a == b,
            _ => self.code().0 == other.code().0,
        }
    }

    /// How many days' worth it asks people to have in store.
    pub(super) const fn days(self) -> u32 {
        match self {
            Self::Food => FOOD_DAYS,
            Self::Firewood => FIREWOOD_DAYS,
            _ => 0,
        }
    }

    /// What it asks people to have in store.
    pub(super) fn stores(self) -> &'static [Good] {
        match self {
            Self::Food => &Good::FOOD,
            Self::Firewood => &[Good::Wood],
            _ => &[],
        }
    }
}

/// Why a decree was refused. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecreeError {
    /// [`MOST_DECREES`] stand already.
    TooMany,
    /// This very one does.
    Stands,
    /// It makes no sense: no houses, too many, or a building not in [`Decree::EACH`].
    Senseless,
}

/// A decree that stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    pub decree: Decree,
    /// The tick it was made on.
    pub since: u64,
    /// How many houses have been finished since.
    built: u32,
}

/// What a town has been told, on the entity of the village. The county says it anew every day.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Word {
    decrees: Vec<Decree>,
    /// What whoever governs it is like, and whether their hall has a wing.
    governor: Option<([Trait; 2], bool)>,
    /// Whether it is this town's turn to build one of the houses that were decreed.
    may_house: bool,
    /// Whether the town drags its feet ([`super::loyalty`]).
    drags: bool,
    /// What it pays into the treasury of all.
    dues: Dues,
    /// Whether its region rules itself.
    home_rule: bool,
    /// What its region does for the realm, and how far people have taken to it.
    calling: Option<(Calling, Permille)>,
    /// How far people have taken to the rights of guilds, and to their own customs.
    guilds: Permille,
    customs: Permille,
}

impl Town {
    fn word(&self) -> Option<&Word> {
        self.words.iter().next().map(|(_, w)| w)
    }

    pub(super) fn decrees(&self) -> &[Decree] {
        self.word().map_or(&[], |w| &w.decrees)
    }

    pub(super) fn is_decreed(&self, d: Decree) -> bool {
        self.decrees().contains(&d)
    }

    pub(super) fn may_house(&self) -> bool {
        self.word().is_some_and(|w| w.may_house)
    }

    /// The keeper, with the character by which the town is run: a governor's, if it has one.
    pub(super) fn runs_it(&self) -> Option<Person> {
        let own = *self.keeper()?;
        let governor = self.word().and_then(|w| w.governor);
        let traits = governor.map_or(own.traits, |g| g.0);
        Some(Person { traits, ..own })
    }

    /// Percent of its tax that it hands over.
    pub(super) fn hands_over(&self) -> u32 {
        self.word().map_or(100, |w| {
            let own = if w.home_rule { HOME_DUES } else { 100 };
            let calling = w.calling.map_or(100, |(c, taken)| so_far(c.dues(), taken));
            w.dues.percent() * own * calling / 10_000 * customs_pay(w.customs) / 100
        })
    }

    /// Percent of the usual that a job makes here, for what the region does and for the laws.
    #[must_use]
    pub fn called_to(&self, job: Job) -> u32 {
        self.word().map_or(100, |w| {
            let calling = w.calling;
            let calling = calling.map_or(100, |(c, taken)| so_far(c.makes(job), taken));
            calling * guilds_make(job, w.guilds) / 100
        })
    }

    pub(super) fn drags(&self) -> bool {
        self.word().is_some_and(|w| w.drags)
    }

    /// How soon whoever keeps the hall gets things done. A governor with a wing to theirs sees to
    /// it, as long as the town listens.
    pub(super) fn pace(&self) -> Pace {
        let governor = self.word().and_then(|w| w.governor);
        match governor {
            _ if self.drags() => Pace::Slow,
            Some((_, true)) => Pace::Quick,
            _ => Pace::Usual,
        }
    }

    /// Days' worth of some goods that a keeper works towards because of a decree. The thrifty put
    /// by half as much again.
    pub(super) fn decreed_days(&self, goods: &[Good], who: Person) -> Option<u32> {
        let mut all = self.decrees().iter();
        let days = all
            .find(|d| goods.iter().any(|g| d.stores().contains(g)))?
            .days();
        let more = if who.is(Trait::Thrifty) { days / 2 } else { 0 };
        Some(days + more + TO_SPARE_DAYS)
    }

    /// The tax that is decreed, as somebody takes it.
    pub(super) fn decreed_tax(&self, who: Person) -> Option<(u16, Decree)> {
        self.decrees().iter().find_map(|d| {
            let Decree::Tax(rate) = *d else { return None };
            let mut rate = rate.get();
            if who.is(Trait::Thrifty) {
                rate = (rate + OWN_MIND).min(1000);
            }
            if who.is(Trait::OpenHanded) {
                rate = rate.saturating_sub(OWN_MIND);
            }
            Some((rate, *d))
        })
    }

    fn has_building(&self, kind: BuildingKind) -> bool {
        self.finished(kind).next().is_some()
    }

    /// Whether what a decree asks for is so here, if that is something to be reached.
    pub(super) fn does(&self, d: Decree) -> Option<bool> {
        match d {
            Decree::Food | Decree::Firewood => {
                let goods = d.stores();
                let has: u32 = goods.iter().map(|g| self.stock().get(*g)).sum();
                let used: u32 = goods.iter().map(|g| self.flow_ahead(*g, d.days()).1).sum();
                Some(has >= used * d.days())
            }
            Decree::Each(kind) => Some(self.has_building(kind)),
            Decree::Tax(rate) => {
                let near = |c: &Class| self.tax(*c).get().abs_diff(rate.get()) <= OWN_MIND;
                let mut lived = Class::ALL.into_iter().filter(|c| self.of_class(*c) > 0);
                Some(lived.all(|c| near(&c)))
            }
            Decree::Houses(_) | Decree::KeepFields | Decree::StayHome => None,
        }
    }
}

impl County {
    /// The decrees that stand, the oldest first.
    #[must_use]
    pub fn decrees(&self) -> &[Standing] {
        &self.decrees
    }

    /// Makes a decree. It takes the place of one about the same thing.
    ///
    /// # Errors
    /// Returns why it cannot be; the state is then unchanged.
    pub fn decree(&mut self, decree: Decree) -> Result<(), DecreeError> {
        let sense = match decree {
            Decree::Houses(n) => (1..=MOST_HOUSES).contains(&n),
            Decree::Each(kind) => Decree::EACH.contains(&kind),
            _ => true,
        };
        if !sense {
            return Err(DecreeError::Senseless);
        }
        if self.decrees.iter().any(|s| s.decree == decree) {
            return Err(DecreeError::Stands);
        }
        let new = Standing {
            decree,
            since: self.today(),
            built: 0,
        };
        let same = |s: &&mut Standing| s.decree.is_about(decree);
        if let Some(old) = self.decrees.iter_mut().find(same) {
            *old = new;
        } else if self.decrees.len() < MOST_DECREES {
            self.decrees.push(new);
        } else {
            return Err(DecreeError::TooMany);
        }
        self.pass_word();
        Ok(())
    }

    /// Takes a decree back. What was done stays. False if it does not stand.
    pub fn repeal(&mut self, decree: Decree) -> bool {
        let had = self.decrees.len();
        self.decrees.retain(|s| s.decree != decree);
        self.pass_word();
        self.decrees.len() < had
    }

    /// How far a decree has been carried out, if that can be counted: in how many of the player's
    /// towns, or how many of the houses.
    #[must_use]
    pub fn carried_out(&self, s: &Standing) -> Option<(u32, u32)> {
        if let Decree::Houses(n) = s.decree {
            return Some((s.built, n));
        }
        let own = self.share_with(self.seat());
        let all = own.iter().map(|k| self.towns[*k].does(s.decree));
        let all: Option<Vec<bool>> = all.collect();
        all.map(|all| {
            let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            (count(all.iter().filter(|d| **d).count()), count(all.len()))
        })
    }

    /// The houses of a decree that nobody has begun or means to.
    fn houses_left(&self) -> u32 {
        let left = self.decrees.iter().find_map(|s| match s.decree {
            Decree::Houses(n) => Some(n.saturating_sub(s.built)),
            _ => None,
        });
        let coming = self.share_with(self.seat()).into_iter().map(|k| {
            let t = &self.towns[k];
            let house = BuildingKind::House;
            let sites = t.buildings.iter().map(|(_, b)| b);
            let sites = sites.filter(|b| b.kind == house && t.is_going_up(b));
            let planned = t.hall().is_some_and(|h| h.means_to_build(house));
            u32::try_from(sites.count()).unwrap_or(u32::MAX) + u32::from(planned)
        });
        left.map_or(0, |n| n.saturating_sub(coming.sum()))
    }

    /// Tells every town what holds there today.
    pub(super) fn pass_word(&mut self) {
        let decrees: Vec<Decree> = self.decrees.iter().map(|s| s.decree).collect();
        let own = self.share_with(self.seat());
        let mut left = self.houses_left();
        // Each town is the first to be asked in turn, as one may have the room and not the wood.
        let day = self.today();
        let n = own.len().max(1);
        let first = usize::try_from(day % n as u64).unwrap_or(0);
        let mut house = vec![false; self.towns.len()];
        for k in own.iter().cycle().skip(first).take(own.len()) {
            let t = &self.towns[*k];
            let ready = t.hall().is_some_and(|h| h.is_ready(Duty::Building, t.tick));
            let heeds = self.faith(*k) == Faith::Steady;
            if left > 0 && ready && heeds && t.best_plot(BuildingKind::House).is_some() {
                (house[*k], left) = (true, left - 1);
            }
        }
        let dues = self.dues();
        let [guilds, customs] = [Law::GuildRights, Law::LocalCustoms].map(|l| self.taken_to(l));
        for k in own {
            let seat = self.governed_from(k);
            let governor = seat.and_then(|seat| {
                let h = self.towns[seat].hall()?;
                Some((h.keeper()?.traits, h.wing() == Permille::ONE))
            });
            let drags = self.faith(k) != Faith::Steady;
            let home_rule = self.has_home_rule(k);
            let calling = self.calling_of(k);
            self.towns[k].hears(Word {
                home_rule,
                calling,
                guilds,
                customs,
                decrees: if drags { Vec::new() } else { decrees.clone() },
                drags,
                governor,
                may_house: house[k],
                dues,
            });
        }
    }

    /// Counts the houses that were finished today. Returns the decrees that are done with.
    pub(super) fn count_houses(&mut self, events: &[(usize, Event)]) -> Vec<Decree> {
        let house = |e: &Event| {
            let kind = BuildingKind::House;
            matches!(e, Event::Finished { kind: k, .. } if *k == kind)
        };
        let new = events
            .iter()
            .filter(|(k, e)| self.is_players(*k) && house(e));
        let new = u32::try_from(new.count()).unwrap_or(u32::MAX);
        let mut done = Vec::new();
        self.decrees.retain_mut(|s| {
            let Decree::Houses(n) = s.decree else {
                return true;
            };
            s.built += new;
            if s.built >= n {
                done.push(s.decree);
            }
            s.built < n
        });
        done
    }
}

impl Town {
    pub(super) fn hears(&mut self, word: Word) {
        if self.word().map_or(word == Word::default(), |w| *w == word) {
            return;
        }
        let village = self.village.iter().next().map(|(e, _)| e);
        if let Some(e) = village {
            self.words.insert(e, word);
        }
    }
}

impl StateHash for Decree {
    fn hash_into(&self, h: &mut Fnv) {
        let (tag, n) = self.code();
        h.write_u8(tag);
        h.write_u32(n);
    }
}

impl StateHash for Standing {
    fn hash_into(&self, h: &mut Fnv) {
        self.decree.hash_into(h);
        h.write_u64(self.since);
        h.write_u32(self.built);
    }
}

impl StateHash for Word {
    fn hash_into(&self, h: &mut Fnv) {
        self.decrees.hash_into(h);
        for t in self.governor.iter().flat_map(|g| g.0) {
            h.write_u8(t as u8 + 1);
        }
        self.is_from_wing().hash_into(h);
        self.may_house.hash_into(h);
        self.drags.hash_into(h);
        h.write_u8(self.dues as u8);
        self.home_rule.hash_into(h);
        if let Some((c, taken)) = self.calling {
            h.write_u8(c as u8 + 1);
            taken.hash_into(h);
        }
        self.guilds.hash_into(h);
        self.customs.hash_into(h);
    }
}

impl Word {
    fn is_from_wing(&self) -> bool {
        self.governor.is_some_and(|g| g.1)
    }
}

#[cfg(test)]
mod tests;
