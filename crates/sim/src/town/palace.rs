//! The hall of a capital. Once there is a crown the player can have the town hall there made into a
//! royal hall, and that into a palace when the kingdom has regions ([`Grade`]). Each takes goods and
//! coins at once and then some time. A finished one steadies every town and region, for as long as
//! the crown sits there.

use serde::{Deserialize, Serialize};

pub use super::balance::palace::*;
use super::county::County;
use super::hall::Hall;
use super::{Event, Good, Town};
use crate::ecs::Permille;

/// What a capital's hall can be made into, one after the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Grade {
    Royal,
    Palace,
}

impl Grade {
    pub const ALL: [Self; 2] = [Self::Royal, Self::Palace];

    #[must_use]
    pub const fn days(self) -> u32 {
        match self {
            Self::Royal => ROYAL_DAYS,
            Self::Palace => PALACE_DAYS,
        }
    }

    /// What the capital has to have in store, and in the treasury.
    #[must_use]
    pub const fn costs(self) -> ([(Good, u32); 2], u32) {
        match self {
            Self::Royal => (ROYAL_GOODS, ROYAL_COINS),
            Self::Palace => (PALACE_GOODS, PALACE_COINS),
        }
    }
}

/// Why the capital's hall is not made into more. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PalaceError {
    NoCrown,
    /// It has to be a town hall first.
    NoTownHall,
    /// It is being worked on.
    Busy,
    /// Only a kingdom with regions has a palace.
    NoRegions,
    /// It is a palace.
    Finished,
    NotEnough {
        good: Good,
        needs: u32,
    },
    CannotPay {
        needs: u32,
    },
}

/// How far a capital's hall has come, on that hall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Works {
    done: Option<Grade>,
    /// What it is being made into, and the days that has taken.
    under_way: Option<(Grade, u32)>,
}

impl Works {
    pub(super) fn code(self) -> [u32; 3] {
        let of = |g: Option<Grade>| g.map_or(0, |g| g as u32 + 1);
        let going = self.under_way;
        [
            of(self.done),
            of(going.map(|w| w.0)),
            going.map_or(0, |w| w.1),
        ]
    }
}

impl Hall {
    /// What it was made into while it was a capital's.
    #[must_use]
    pub const fn grade(&self) -> Option<Grade> {
        self.works.done
    }

    /// What it is being made into, and how far that has come.
    #[must_use]
    pub fn grade_under_way(&self) -> Option<(Grade, Permille)> {
        let going = self.works.under_way;
        going.map(|(g, days)| (g, Permille::ratio(days, g.days())))
    }
}

impl County {
    /// What the capital's hall can be made into now.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_raise_hall(&self) -> Result<Grade, PalaceError> {
        if self.crown().is_none() {
            return Err(PalaceError::NoCrown);
        }
        let t = &self.towns[self.seat()];
        let hall = t.hall().filter(|h| h.is_town_hall());
        let works = hall.ok_or(PalaceError::NoTownHall)?.works;
        if works.under_way.is_some() {
            return Err(PalaceError::Busy);
        }
        let next = match works.done {
            None => Grade::Royal,
            Some(Grade::Royal) if self.has_regions() => Grade::Palace,
            Some(Grade::Royal) => return Err(PalaceError::NoRegions),
            Some(Grade::Palace) => return Err(PalaceError::Finished),
        };
        let (goods, coins) = next.costs();
        for (good, needs) in goods {
            if t.stock().get(good) < needs {
                return Err(PalaceError::NotEnough { good, needs });
            }
        }
        if t.treasury() < coins {
            return Err(PalaceError::CannotPay { needs: coins });
        }
        Ok(next)
    }

    /// Has the capital's hall made into the next grade.
    ///
    /// # Errors
    /// As [`County::can_raise_hall`]; the state is then unchanged.
    pub fn raise_hall(&mut self) -> Result<Grade, PalaceError> {
        let next = self.can_raise_hall()?;
        let (goods, coins) = next.costs();
        let seat = self.seat();
        let t = &mut self.towns[seat];
        for (good, n) in goods {
            t.take_stock(good, n);
        }
        // Those who build it are paid.
        t.set_treasury(t.treasury() - coins);
        t.gives_out(coins);
        if let Some(h) = t.hall_mut() {
            h.works.under_way = Some((next, 0));
        }
        self.share_treasury(seat);
        Ok(next)
    }

    /// The hall from which the crown rules now, if it is more than a town hall.
    #[must_use]
    pub fn court(&self) -> Option<Grade> {
        let hall = self.towns.get(self.seat()).and_then(Town::hall);
        hall.filter(|_| self.crown().is_some())?.grade()
    }

    /// A day of work on the capital's hall.
    pub(super) fn build_court(&mut self) -> Option<(usize, Event)> {
        let seat = self.seat();
        if self.crown().is_none() || self.towns[seat].population() == 0 {
            return None;
        }
        let works = &mut self.towns[seat].hall_mut()?.works;
        let (grade, days) = works.under_way?;
        works.under_way = Some((grade, days + 1));
        if days + 1 < grade.days() {
            return None;
        }
        (works.done, works.under_way) = (Some(grade), None);
        Some((seat, Event::HallRaised { grade }))
    }

    pub(super) fn for_court(&self) -> i32 {
        self.court().map_or(0, |g| match g {
            Grade::Royal => FOR_ROYAL,
            Grade::Palace => FOR_PALACE,
        })
    }
}
