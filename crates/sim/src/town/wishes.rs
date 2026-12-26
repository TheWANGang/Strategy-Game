//! What governors want for themselves. Every governor of a kingdom, and every mayor who is under
//! none, wants something ([`Wish`]), and what it is follows from what they are like. They bring it
//! to the council ([`super::council::Matter::Wish`]), and bring it again when they were refused.
//!
//! Each refusal is a grudge. A governor's towns side with them ([`super::loyalty::Reason::Grudge`]),
//! and their region gets more restless for it. An able one with grudges enough leads the region when
//! it rises ([`County::would_lead`]), and towns follow that would have stayed. Grudges end when a
//! wish comes true, whether in the council or not, and otherwise wear off one by one.

use serde::{Deserialize, Serialize};

use super::Town;
pub use super::balance::wishes::*;
use super::county::County;
use super::hall::{Person, Title, Trait};
use super::works::{Project, Work, WorksError};
use crate::ecs::{Fnv, Permille, StateHash};

/// Something that a governor wants of the crown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wish {
    /// A great work of the crown for their own town: a road to it, or a cathedral in it.
    Work(Work),
    /// To be a warden of the realm. The others are jealous, and people listen to a warden.
    Title,
    /// To govern this town, which is another's now or its own.
    Town(usize),
}

/// A governor or mayor at the court of the crown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Courtier {
    /// The town that they are mayor of.
    pub seat: usize,
    pub who: Person,
    pub wish: Option<Wish>,
    /// How often they were slighted, up to [`MOST_GRUDGES`].
    pub grudge: u32,
    /// Whether they are a warden of the realm.
    pub warden: bool,
    /// How often they were given something else instead. Each time it takes more.
    pub gifts: u32,
    /// What they had last.
    had: Option<Wish>,
    /// The day from which they want something again, and that of the last change of the grudge.
    rests: u64,
    soured: u64,
}

impl Wish {
    /// What somebody like that wants first.
    const fn of(t: Trait) -> Self {
        match t {
            Trait::Mason | Trait::Devout => Self::Work(Work::Cathedral),
            Trait::Trader | Trait::Woods => Self::Work(Work::GreatRoad),
            Trait::Thrifty | Trait::Restless => Self::Town(0),
            Trait::OpenHanded => Self::Title,
        }
    }

    fn is_like(self, other: Self) -> bool {
        match (self, other) {
            (Self::Town(_), Self::Town(_)) => true,
            _ => self == other,
        }
    }
}

impl Courtier {
    fn slight(&mut self, by: i32, today: u64) {
        let now = self.grudge.saturating_add_signed(by).min(MOST_GRUDGES);
        (self.grudge, self.soured) = (now, today);
    }

    fn has_it(&mut self, today: u64) {
        self.had = self.wish.take();
        (self.grudge, self.gifts, self.soured) = (0, 0, today);
        self.rests = today + RESTS_DAYS;
    }
}

impl County {
    /// The governors and mayors at the court, each with what they want.
    #[must_use]
    pub fn courtiers(&self) -> &[Courtier] {
        &self.courtiers
    }

    #[must_use]
    pub fn courtier(&self, seat: usize) -> Option<&Courtier> {
        self.courtiers.iter().find(|c| c.seat == seat)
    }

    fn courtier_mut(&mut self, seat: usize) -> Option<&mut Courtier> {
        self.courtiers.iter_mut().find(|c| c.seat == seat)
    }

    /// Whether people would follow a governor: a warden, one who has governed for long enough, or
    /// one who learned it from the keeper before them.
    #[must_use]
    pub fn is_able(&self, seat: usize) -> bool {
        let hall = self.towns.get(seat).and_then(Town::hall);
        let learned = hall.is_some_and(|h| h.wing() == Permille::ONE || h.line() > 1);
        learned || self.courtier(seat).is_some_and(|c| c.warden)
    }

    /// Whether a governor would lead their region if it rose now.
    #[must_use]
    pub fn would_lead(&self, seat: usize) -> bool {
        self.is_able(seat) && self.courtier(seat).is_some_and(|c| c.grudge >= LEADS)
    }

    /// How much more restless a region gets in a day for the grudges of its governor.
    pub(super) fn grudge_stirs(&self, seat: usize) -> i32 {
        let grudge = self.courtier(seat).map_or(0, |c| c.grudge.cast_signed());
        let each = if self.is_able(seat) { ABLE_STIRS } else { 1 };
        grudge * each
    }

    /// What a town thinks of the crown for how its governor was treated.
    pub(super) fn for_grudge(&self, town: usize) -> i32 {
        let seat = self.governed_from(town).unwrap_or(town);
        let grudge = self.courtier(seat).map_or(0, |c| c.grudge.cast_signed());
        -grudge * GRUDGE_EACH
    }

    /// Slights somebody at the court so many times more, or less. Nobody minds if there is no such
    /// governor.
    pub(super) fn slight(&mut self, seat: usize, by: i32) {
        let today = self.today();
        if let Some(c) = self.courtier_mut(seat) {
            c.slight(by, today);
        }
    }

    pub(super) fn had_gift(&mut self, seat: usize) {
        if let Some(c) = self.courtier_mut(seat) {
            c.gifts += 1;
        }
    }

    /// Whom it would slight if a town were given to another: its governor, or its mayor.
    pub(super) fn rival(&self, town: usize) -> Option<usize> {
        let of = self.governed_from(town).unwrap_or(town);
        (of != self.seat()).then_some(of)
    }

    /// What it costs the crown to grant a wish.
    pub(super) fn wish_costs(&self, seat: usize, w: Wish) -> u32 {
        match w {
            Wish::Work(work) => self.costs_of(Project { work, town: seat }).coins,
            Wish::Title | Wish::Town(_) => 0,
        }
    }

    /// Whether the crown could grant it now, if it had the coins.
    pub(super) fn could_grant(&self, seat: usize, w: Wish) -> bool {
        match w {
            Wish::Work(work) => matches!(
                self.can_begin(Project { work, town: seat }),
                Ok(()) | Err(WorksError::CannotPay { .. })
            ),
            Wish::Title => self.courtier(seat).is_some_and(|c| !c.warden),
            Wish::Town(town) => self.could_have(town, seat),
        }
    }

    /// Whether a town could be given to a governor. A region is not broken up for it.
    fn could_have(&self, town: usize, seat: usize) -> bool {
        let spares = match self.given_to(town) {
            Some(from) if from == seat => false,
            Some(from) if from != self.seat() => self.region_towns(from).len() > 2,
            _ => true,
        };
        let lived_in = self.is_players(town) && self.towns[town].population() > 0;
        spares && lived_in && town != self.seat() && self.can_give(town, seat).is_ok()
    }

    pub(super) fn grant(&mut self, seat: usize, w: Wish) {
        match w {
            Wish::Work(work) => _ = self.begin_work(Project { work, town: seat }),
            Wish::Title => {
                if let Some(c) = self.courtier_mut(seat) {
                    c.warden = true;
                }
            }
            Wish::Town(town) => _ = self.give(town, seat),
        }
        let today = self.today();
        if let Some(c) = self.courtier_mut(seat) {
            c.has_it(today);
        }
    }

    /// Whether what somebody wants has come about.
    fn is_granted(&self, seat: usize, w: Wish) -> bool {
        match w {
            Wish::Work(work) => {
                let p = Project { work, town: seat };
                self.site().is_some_and(|s| s.project == p) || self.is_done(p)
            }
            Wish::Title => self.courtier(seat).is_some_and(|c| c.warden),
            Wish::Town(town) => self.given_to(town) == Some(seat),
        }
    }

    /// Whether somebody could still want it. A work that has to wait for another can be wanted.
    fn can_want(&self, seat: usize, w: Wish) -> bool {
        match w {
            Wish::Work(work) => matches!(
                self.can_begin(Project { work, town: seat }),
                Ok(()) | Err(WorksError::CannotPay { .. } | WorksError::Busy)
            ),
            _ => self.could_grant(seat, w),
        }
    }

    /// What somebody wants next: what they are like comes first, and what they had last comes last.
    fn next_wish(&self, c: &Courtier) -> Option<Wish> {
        let usual = [
            Wish::Title,
            Wish::Town(0),
            Wish::Work(Work::GreatRoad),
            Wish::Work(Work::Cathedral),
        ];
        let all = c.who.traits.map(Wish::of).into_iter().chain(usual);
        let named = |w: Wish| match w {
            Wish::Town(_) => {
                let all = (0..self.towns.len()).filter(|k| self.could_have(*k, c.seat));
                let far = |k: &usize| (self.way(*k, c.seat).map_or(u32::MAX, |w| w.1), *k);
                all.min_by_key(far).map(Wish::Town)
            }
            _ => self.can_want(c.seat, w).then_some(w),
        };
        let mut all: Vec<Wish> = all.filter_map(named).collect();
        all.sort_by_key(|w| c.had.is_some_and(|had| w.is_like(had)));
        all.into_iter().next()
    }

    /// A day at the court: who is there, and what they want.
    pub(super) fn aspire(&mut self) {
        let today = self.today();
        let capital = self.seat();
        let sits = |c: &County, k: usize| {
            c.is_players(k)
                && k != capital
                && c.governed_from(k).is_none()
                && c.title(k) >= Some(Title::Mayor)
        };
        let mut all = std::mem::take(&mut self.courtiers);
        if !self.has_council() {
            return;
        }
        let name = |c: &County, k: usize| c.towns[k].keeper().map(|p| p.name);
        all.retain(|c| sits(self, c.seat) && name(self, c.seat) == Some(c.who.name));
        for seat in (0..self.towns.len()).filter(|k| sits(self, *k)) {
            let Some(who) = self.towns[seat].keeper().copied() else {
                continue;
            };
            if all.iter().all(|c| c.seat != seat) {
                all.push(Courtier {
                    seat,
                    who,
                    wish: None,
                    grudge: 0,
                    warden: false,
                    gifts: 0,
                    had: None,
                    rests: today + SETTLES_DAYS,
                    soured: today,
                });
            }
        }
        all.sort_by_key(|c| c.seat);
        self.courtiers = all;
        for n in 0..self.courtiers.len() {
            let mut c = self.courtiers[n];
            if c.wish.is_some_and(|w| self.is_granted(c.seat, w)) {
                c.has_it(today);
            } else if c.wish.is_some_and(|w| !self.can_want(c.seat, w)) {
                c.wish = None;
            }
            if c.wish.is_none() && today >= c.rests {
                c.wish = self.next_wish(&c);
            }
            if c.grudge > 0 && today >= c.soured + FORGIVES_DAYS {
                c.slight(-1, today);
            }
            self.courtiers[n] = c;
        }
    }
}

impl StateHash for Courtier {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.seat as u64);
        h.write_u32(self.who.name);
        for w in [self.wish, self.had] {
            match w {
                None => h.write_u8(0),
                Some(w) => w.hash_into(h),
            }
        }
        h.write_u32(self.grudge);
        self.warden.hash_into(h);
        h.write_u32(self.gifts);
        h.write_u64(self.rests);
        h.write_u64(self.soured);
    }
}

impl StateHash for Wish {
    fn hash_into(&self, h: &mut Fnv) {
        match self {
            Self::Work(work) => h.write_u8(1 + *work as u8),
            Self::Title => h.write_u8(10),
            Self::Town(town) => {
                h.write_u8(11);
                h.write_u64(*town as u64);
            }
        }
    }
}

#[cfg(test)]
mod tests;
