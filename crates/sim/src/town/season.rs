//! The seasons, and what they change: homes burn more wood in winter, and fields and orchards give
//! most in autumn and least in winter ([`Season::fires`], [`Season::grows`]). Over a year both come
//! to as much as if there were no seasons, so a town that puts by enough does as well as ever.
//!
//! Whoever plans here, such as keepers and merchants, goes by the days ahead and not by today
//! ([`Town::flow_ahead`]).

use super::balance::season::{FIRES, GROWS};
use super::{Good, SEASON_DAYS, Town, YEAR_DAYS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    /// In the order they come. A game begins in spring.
    pub const ALL: [Self; 4] = [Self::Spring, Self::Summer, Self::Autumn, Self::Winter];

    /// The season a day is in, counted from 0.
    #[must_use]
    pub const fn of(day: u64) -> Self {
        match day % YEAR_DAYS / SEASON_DAYS {
            0 => Self::Spring,
            1 => Self::Summer,
            2 => Self::Autumn,
            _ => Self::Winter,
        }
    }

    /// The wood a home burns in a day, in halves.
    #[must_use]
    pub const fn fires(self) -> u32 {
        FIRES[self as usize]
    }

    /// What fields, orchards and gardens give, in thousandths of what they do on average.
    #[must_use]
    pub const fn grows(self) -> u32 {
        GROWS[self as usize]
    }
}

/// Whether how much there is of a good follows the seasons.
const fn grows(g: Good) -> bool {
    matches!(g, Good::Grain | Good::Fruit)
}

/// What each of some days from `day` on has by its season, all together.
fn sum_over(day: u64, days: u32, of: fn(Season) -> u32) -> u64 {
    let ahead = (0..u64::from(days)).map(|n| u64::from(of(Season::of(day + n))));
    ahead.sum()
}

/// `n` as it is with `now` of something, made what it is with `sum` over `days`.
fn scaled(n: u32, sum: u64, now: u32, days: u32) -> u32 {
    let by = u64::from(now) * u64::from(days);
    let all = (u64::from(n) * sum).div_ceil(by.max(1));
    u32::try_from(all).unwrap_or(u32::MAX)
}

impl Town {
    #[must_use]
    pub const fn season(&self) -> Season {
        Season::of(self.tick)
    }

    /// The wood that so many homes burn in the next `days`, today being the first.
    #[must_use]
    pub fn wood_ahead(&self, homes: u32, days: u32) -> u32 {
        let halves = sum_over(self.tick, days, Season::fires);
        let all = (u64::from(homes) * halves).div_ceil(2);
        u32::try_from(all).unwrap_or(u32::MAX)
    }

    /// What people burn in a day on average over the next `days`, if they burn `today` now. Of
    /// any other good they use as much all year round.
    pub(super) fn burns_ahead(&self, g: Good, today: u32, days: u32) -> u32 {
        if g != Good::Wood || days == 0 {
            return today;
        }
        let halves = sum_over(self.tick, days, Season::fires);
        scaled(today, halves, self.season().fires(), days)
    }

    /// What a day gives of something that makes `n` thousandths when the season makes no
    /// difference.
    pub(super) fn in_season(&self, n: u32) -> u32 {
        let n = u64::from(n) * u64::from(self.season().grows()) / 1000;
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    /// What a good gains and loses in a day ([`Town::flow`]), on average over the next `days`: as
    /// things are, but for the seasons to come.
    #[must_use]
    pub fn flow_ahead(&self, g: Good, days: u32) -> (u32, u32) {
        let (made, burnt, used) = self.flow_parts(g);
        if days == 0 {
            return (made, burnt + used);
        }
        let made = if grows(g) {
            let sum = sum_over(self.tick, days, Season::grows);
            scaled(made, sum, self.season().grows(), days)
        } else {
            made
        };
        (made, self.burns_ahead(g, burnt, days) + used)
    }

    /// How many days what there is of some goods lasts, taken together, with the seasons to come:
    /// `None` if it is still there after `most`.
    #[must_use]
    pub fn lasts(&self, goods: &[Good], most: u32) -> Option<u32> {
        let has: u32 = goods.iter().map(|g| self.stock().get(*g)).sum();
        let mut left = i64::from(has);
        let parts: Vec<_> = goods.iter().map(|g| (*g, self.flow_parts(*g))).collect();
        let now = self.season();
        for day in 0..most {
            let then = Season::of(self.tick + u64::from(day));
            for (g, (made, burnt, used)) in &parts {
                let made = if grows(*g) {
                    made * then.grows() / now.grows()
                } else {
                    *made
                };
                let burnt = if *g == Good::Wood {
                    (burnt * then.fires()).div_ceil(now.fires())
                } else {
                    *burnt
                };
                left += i64::from(made) - i64::from(burnt + used);
            }
            if left < 0 {
                return Some(day);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
