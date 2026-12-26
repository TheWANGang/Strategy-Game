//! Regions. From [`REGIONS`] towns on a kingdom is too large to be ruled from one hall. Each
//! governor's town but the capital is then a regional capital, and it and the towns given to it are
//! a region ([`super::governor`]). What is left is ruled from the capital.
//!
//! A region is nearer to its towns than the crown is, and thinks of itself. Its unrest grows and
//! falls every day for reasons that can be seen ([`County::why_unrest`]). First it stirs, then it
//! demands to rule itself ([`super::council::Matter::HomeRule`]), and when it boils over it rises:
//! the regional capital and every town of it that is not loyal leave together. They are villages of
//! nobody's then, as any that leave, and can be won back one by one. A rising makes the other
//! regions restless too.
//!
//! Each region can have a [`Calling`], and no two have the same: it then makes more of some goods and
//! less of the rest, so that it needs the others and they need it.
//!
//! The crown chooses how closely it rules a region ([`Rule`]), can visit it, and can move its
//! capital to another mayor. Whatever else puts down or stirs up a region, such as a battle, does so
//! through [`County::stir_region`].

use serde::{Deserialize, Serialize};

pub use super::balance::region::*;
use super::county::County;
use super::crown::LONGEST_NAME;
use super::governor::GovernError;
use super::hall::Person;
use super::palace::Grade;
use super::wishes::LED;
use super::{Good, Job};
use crate::ecs::{Fnv, Permille, StateHash};

/// How closely the crown rules a region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rule {
    /// The crown's men see to everything. The towns mind, and find it hard to rise.
    Close,
    #[default]
    Shared,
    /// It rules itself, and pays only [`HOME_DUES`] percent. The towns like it, but if it rises all of them go.
    Home,
}

impl Rule {
    pub const ALL: [Self; 3] = [Self::Close, Self::Shared, Self::Home];
}

/// What a region does for the whole realm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Calling {
    /// More food and drink, and less of all that is dug, forged and crafted.
    Breadbasket,
    /// The other way round.
    Forge,
    /// It pays more dues, and makes less of everything.
    Market,
}

impl Calling {
    pub const ALL: [Self; 3] = [Self::Breadbasket, Self::Forge, Self::Market];

    /// Percent of the usual that a job makes, once people have taken to it.
    #[must_use]
    pub fn makes(self, job: Job) -> u32 {
        let Some(good) = job.workplace().and_then(super::BuildingKind::makes) else {
            return 100;
        };
        // Wood is wanted everywhere.
        if good == Good::Wood {
            return 100;
        }
        let feeds = Good::FOOD.contains(&good) || Good::DRINKS.contains(&good);
        match self {
            Self::Breadbasket if feeds => BASKET_FEEDS,
            Self::Breadbasket => BASKET_FORGES,
            Self::Forge if feeds => FORGE_FEEDS,
            Self::Forge => FORGE_FORGES,
            Self::Market => MARKET_MAKES,
        }
    }

    /// The same of the dues that it pays.
    #[must_use]
    pub const fn dues(self) -> u32 {
        match self {
            Self::Market => MARKET_DUES,
            _ => 100,
        }
    }
}

/// `percent` of the usual, once people have wholly taken to it, for how far they have.
pub(super) fn so_far(percent: u32, taken: Permille) -> u32 {
    let taken = u32::from(taken.get());
    (100 * (1000 - taken) + percent * taken) / 1000
}

/// Something that makes a region more or less restless.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// What its towns think of the player.
    Loyalty,
    /// How many of the kingdom's people live there.
    Size,
    /// How far its capital is from the kingdom's.
    Distance,
    Rule,
    /// It knows how much the others need it.
    Calling,
    /// Its governor was refused what they wanted ([`super::wishes`]).
    Governor,
    /// It lives by its own customs ([`super::laws`]).
    Laws,
    /// The crown's own hall.
    Court,
    /// Another has risen lately.
    Rising,
    /// People forget.
    Time,
}

/// What a region has come to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stir {
    /// It stirs, or no longer does. By its capital.
    Stirs(usize),
    Calms(usize),
    /// These have left together, the regional capital first. The name is what the player had given
    /// the region.
    Rose {
        name: String,
        towns: Vec<usize>,
        calling: Option<Calling>,
        /// The governor, if they led it.
        led: Option<Person>,
    },
}

/// Why something was not done with regions. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionError {
    TooFewTowns {
        needs: usize,
    },
    /// No town but the capital has a mayor to rule one, with a town beside it to be ruled.
    NoMayors,
    /// There is no such region, or the town is not in it.
    NoRegion,
    /// It was done there not long ago.
    TooSoon {
        days: u32,
    },
    CannotPay {
        needs: u32,
    },
    Govern(GovernError),
}

/// What there is to know of a region, besides its towns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    /// The regional capital.
    pub seat: usize,
    /// Empty until the player has given it one.
    pub name: String,
    pub rule: Rule,
    pub unrest: Permille,
    /// Days since it began to stir, if it does.
    stirs: Option<u32>,
    /// From when on the crown can visit it, and move its capital, to any good.
    visited: u64,
    moved: u64,
    /// What it does for the realm, and since when.
    #[serde(default)]
    calling: Option<(Calling, u64)>,
}

impl Region {
    #[must_use]
    pub const fn is_stirring(&self) -> bool {
        self.stirs.is_some()
    }

    #[must_use]
    pub fn calling(&self) -> Option<Calling> {
        self.calling.map(|c| c.0)
    }
}

/// The regions, and whether there are any.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Regions {
    on: bool,
    all: Vec<Region>,
    /// The day on which one last rose.
    risen: Option<u64>,
}

fn to_permille(n: i32) -> Permille {
    Permille::new(u16::try_from(n.clamp(0, 1000)).unwrap_or(0))
}

impl County {
    /// Whether the kingdom is large enough for regions.
    #[must_use]
    pub const fn has_regions(&self) -> bool {
        self.regions.on && self.crown.is_some()
    }

    /// The regions there are, by the number of their capital.
    #[must_use]
    pub fn regions(&self) -> &[Region] {
        if self.has_regions() {
            &self.regions.all
        } else {
            &[]
        }
    }

    #[must_use]
    pub fn region(&self, seat: usize) -> Option<&Region> {
        self.regions().iter().find(|r| r.seat == seat)
    }

    /// The region a town is in, by its capital. None for those ruled from the kingdom's.
    #[must_use]
    pub fn region_of(&self, town: usize) -> Option<&Region> {
        self.region(town)
            .or_else(|| self.region(self.given_to(town)?))
    }

    /// The towns of a region, its capital first.
    #[must_use]
    pub fn region_towns(&self, seat: usize) -> Vec<usize> {
        let given = self.given.iter().filter(|g| g.1 == seat).map(|g| g.0);
        std::iter::once(seat).chain(given).collect()
    }

    fn region_mut(&mut self, seat: usize) -> Option<&mut Region> {
        let on = self.has_regions();
        let mut all = self.regions.all.iter_mut();
        all.find(|r| on && r.seat == seat)
    }

    /// Whether the player could have regions drawn up.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_draw_regions(&self) -> Result<(), RegionError> {
        if !self.has_regions() {
            return Err(RegionError::TooFewTowns { needs: REGIONS });
        }
        if self.could_rule().is_empty() {
            return Err(RegionError::NoMayors);
        }
        Ok(())
    }

    /// The towns with a mayor, but for the capital.
    fn could_rule(&self) -> Vec<usize> {
        let own = self.share_with(self.seat()).into_iter();
        own.filter(|k| *k != self.seat() && self.has_mayor(*k))
            .collect()
    }

    /// Draws up regions anew: the mayors who are furthest from the capital and from each other rule
    /// one each, about [`TOWNS_EACH`] towns to a region, and every town goes to the nearest. The
    /// player can still give any town to another governor. Returns how many there are.
    ///
    /// # Errors
    /// As [`County::can_draw_regions`]; the state is then unchanged.
    pub fn draw_regions(&mut self) -> Result<usize, RegionError> {
        self.can_draw_regions()?;
        let capital = self.seat();
        let far = |a: usize, b: usize| self.way(a, b).map_or(u32::MAX, |w| w.1);
        let own = self.share_with(capital);
        let mut left = self.could_rule();
        let most = (own.len() / TOWNS_EACH).clamp(1, own.len().saturating_sub(1).max(2) / 2);
        let mut seats = vec![capital];
        while seats.len() <= most {
            let away = |k: usize| seats.iter().map(|s| far(*s, k)).min();
            let next = (0..left.len()).max_by_key(|n| (away(left[*n]), std::cmp::Reverse(*n)));
            let Some(next) = next else { break };
            seats.push(left.swap_remove(next));
            left.sort_unstable();
        }
        let nearest = |k: usize| {
            let by = seats.iter().copied().min_by_key(|s| (far(*s, k), *s));
            by.unwrap_or(capital)
        };
        let others = own.iter().copied().filter(|k| !seats.contains(k));
        let mut to: Vec<(usize, usize)> = others.map(|k| (k, nearest(k))).collect();
        // Nobody rules a region of one town.
        for s in seats.iter().copied().skip(1) {
            if to.iter().any(|t| t.1 == s) {
                continue;
            }
            let many = |of: usize| of == capital || to.iter().filter(|t| t.1 == of).count() > 1;
            let could = to.iter().enumerate().filter(|(_, t)| many(t.1));
            let take = could.min_by_key(|(_, t)| (far(s, t.0), t.0)).map(|c| c.0);
            if let Some(n) = take {
                to[n].1 = s;
            }
        }
        self.given.retain(|g| !own.contains(&g.0));
        for (town, seat) in to {
            // A town where nobody could keep the hall is ruled from the capital for now.
            _ = self.give(town, seat);
        }
        self.keep_regions();
        Ok(self.regions.all.len())
    }

    /// Calls a region something. False, and nothing changed, if there is none or the name is no good.
    pub fn name_region(&mut self, seat: usize, name: &str) -> bool {
        let name = name.trim();
        let fits = !name.is_empty() && name.chars().count() <= LONGEST_NAME;
        let r = self.region_mut(seat).filter(|_| fits);
        r.map(|r| r.name = name.into()).is_some()
    }

    /// False if there is no such region.
    pub fn rule_region(&mut self, seat: usize, rule: Rule) -> bool {
        let done = self.region_mut(seat).map(|r| r.rule = rule).is_some();
        self.pass_word();
        done
    }

    /// Has a region do this for the realm, or nothing in particular. Whichever did it before no
    /// longer does. People take to it over [`TAKES_DAYS`]. False, and nothing changed, if there is
    /// no such region or it is so already.
    pub fn call_region(&mut self, seat: usize, to: Option<Calling>) -> bool {
        if self.region(seat).is_none_or(|r| r.calling() == to) {
            return false;
        }
        let today = self.today();
        for r in &mut self.regions.all {
            if r.seat == seat {
                r.calling = to.map(|c| (c, today));
            } else if to.is_some() && r.calling() == to {
                r.calling = None;
            }
        }
        self.pass_word();
        true
    }

    /// What the region that a town is in does for the realm, and how far people there have taken
    /// to it.
    #[must_use]
    pub fn calling_of(&self, town: usize) -> Option<(Calling, Permille)> {
        let (calling, since) = self.region_of(town)?.calling?;
        let days = u32::try_from(self.today().saturating_sub(since)).unwrap_or(u32::MAX);
        Some((calling, Permille::ratio(days, TAKES_DAYS)))
    }

    /// Makes a region more or less restless at once, by so many thousandths. False if there is none.
    pub fn stir_region(&mut self, seat: usize, by: i32) -> bool {
        let r = self.region_mut(seat);
        r.map(|r| r.unrest = to_permille(i32::from(r.unrest.get()) + by))
            .is_some()
    }

    /// What a visit of the crown to a region costs.
    #[must_use]
    pub fn visit_costs(&self, seat: usize) -> u32 {
        let towns = self.region_towns(seat).into_iter();
        let people: u32 = towns.map(|k| self.towns[k].population()).sum();
        people * VISIT_EACH
    }

    /// Whether the crown could visit a region now.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_visit(&self, seat: usize) -> Result<(), RegionError> {
        let r = self.region(seat).ok_or(RegionError::NoRegion)?;
        self.is_time(r.visited)?;
        let needs = self.visit_costs(seat);
        if self.towns[self.seat()].treasury() < needs {
            return Err(RegionError::CannotPay { needs });
        }
        Ok(())
    }

    /// The crown visits a region, with a feast in every town of it.
    ///
    /// # Errors
    /// As [`County::can_visit`]; the state is then unchanged.
    pub fn visit(&mut self, seat: usize) -> Result<(), RegionError> {
        self.can_visit(seat)?;
        let (capital, coins) = (self.seat(), self.visit_costs(seat));
        let left = self.towns[capital].treasury() - coins;
        self.towns[capital].set_treasury(left);
        self.share_treasury(capital);
        for k in self.region_towns(seat) {
            let part = self.towns[k].population() * VISIT_EACH;
            self.towns[k].gives_out(part);
            self.minds_council(k, VISITED);
        }
        self.stir_region(seat, -VISIT_CALMS);
        let until = self.today() + REGION_AGAIN_DAYS;
        if let Some(r) = self.region_mut(seat) {
            r.visited = until;
        }
        Ok(())
    }

    /// Whether another town of a region could be its capital.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_move_capital(&self, seat: usize, to: usize) -> Result<(), RegionError> {
        let r = self.region(seat).ok_or(RegionError::NoRegion)?;
        if to == seat || !self.region_towns(seat).contains(&to) {
            return Err(RegionError::NoRegion);
        }
        self.is_time(r.moved)?;
        if !self.has_mayor(to) {
            return Err(RegionError::Govern(GovernError::NoMayor));
        }
        Ok(())
    }

    /// Makes another town of a region its capital. Whoever led the unrest has no say any more, and
    /// their town minds.
    ///
    /// # Errors
    /// As [`County::can_move_capital`]; the state is then unchanged.
    pub fn move_capital(&mut self, seat: usize, to: usize) -> Result<(), RegionError> {
        self.can_move_capital(seat, to)?;
        let towns = self.region_towns(seat);
        self.given.retain(|g| g.1 != seat);
        let until = self.today() + REGION_AGAIN_DAYS;
        if let Some(r) = self.region_mut(seat) {
            (r.seat, r.moved) = (to, until);
        }
        for k in towns.into_iter().filter(|k| *k != to) {
            self.given.push((k, to));
        }
        self.regions.all.sort_by_key(|r| r.seat);
        self.stir_region(to, -MOVE_CALMS);
        self.minds_council(seat, -DEPOSED);
        self.pass_word();
        Ok(())
    }

    fn is_time(&self, from: u64) -> Result<(), RegionError> {
        let days = u32::try_from(from.saturating_sub(self.today())).unwrap_or(u32::MAX);
        if days > 0 {
            Err(RegionError::TooSoon { days })
        } else {
            Ok(())
        }
    }

    /// What makes a region more restless every day, and less, in thousandths, the most first.
    #[must_use]
    pub fn why_unrest(&self, seat: usize) -> Vec<(Cause, i32)> {
        let Some(r) = self.region(seat) else {
            return Vec::new();
        };
        let towns = self.region_towns(seat);
        let people = |k: usize| self.towns[k].population();
        let all: u32 = towns.iter().map(|k| people(*k)).sum();
        let thinks = |k: usize| u32::from(self.loyalty(k).map_or(1000, Permille::get));
        let mean = towns.iter().map(|k| thinks(*k) * people(*k)).sum::<u32>();
        let mean = i32::try_from(mean.checked_div(all).unwrap_or(0)).unwrap_or(0);
        let whole = self.share_with(self.seat()).into_iter().map(people).sum();
        let share = i32::from(Permille::ratio(all, whole).get());
        let metres = self.way(self.seat(), seat).map_or(0, |w| w.1);
        let far = metres.saturating_sub(super::loyalty::NEAR_M) / PER_METRES;
        let lately = self.regions.risen;
        let lately = lately.is_some_and(|d| self.today() < d + RIPPLES_DAYS);
        let mut why = vec![
            (
                Cause::Loyalty,
                ((CONTENT_WITH - mean) / PER_LOYALTY).clamp(-MOST_LOYALTY, MOST_LOYALTY),
            ),
            (
                Cause::Size,
                ((share - FAIR_SHARE) / PER_SHARE).clamp(0, MOST_SIZE),
            ),
            (
                Cause::Distance,
                i32::try_from(far).unwrap_or(MOST_FAR).min(MOST_FAR),
            ),
            (
                Cause::Rule,
                match r.rule {
                    Rule::Close => -CLOSE_CALMS,
                    Rule::Shared => 0,
                    Rule::Home => HOME_STIRS,
                },
            ),
            (
                Cause::Calling,
                if r.calling.is_some() {
                    CALLING_STIRS
                } else {
                    0
                },
            ),
            (Cause::Governor, self.grudge_stirs(seat)),
            (Cause::Laws, -self.customs_calm()),
            (
                Cause::Court,
                match self.court() {
                    None => 0,
                    Some(Grade::Royal) => -ROYAL_CALMS,
                    Some(Grade::Palace) => -PALACE_CALMS,
                },
            ),
            (Cause::Rising, if lately { RIPPLES } else { 0 }),
            (Cause::Time, -FORGETS),
        ];
        why.retain(|(_, by)| *by != 0);
        why.sort_by_key(|(_, by)| std::cmp::Reverse(by.abs()));
        why
    }

    /// How a region would change in a day, in thousandths.
    #[must_use]
    pub fn unrest_grows(&self, seat: usize) -> i32 {
        self.why_unrest(seat).into_iter().map(|w| w.1).sum()
    }

    /// In how many days a region rises if things go on as they are.
    #[must_use]
    pub fn rises_in(&self, seat: usize) -> Option<u32> {
        let r = self.region(seat)?;
        let by = u32::try_from(self.unrest_grows(seat))
            .ok()
            .filter(|b| *b > 0)?;
        let left = u32::from(1000 - r.unrest.get()).div_ceil(by);
        let warned = self.warning_days().saturating_sub(r.stirs.unwrap_or(0));
        Some(left.max(warned))
    }

    /// The towns that would leave if a region rose today, its capital first.
    #[must_use]
    pub fn would_rise(&self, seat: usize) -> Vec<usize> {
        let Some(r) = self.region(seat) else {
            return Vec::new();
        };
        let stays = if self.would_lead(seat) { LED } else { STAYS };
        let goes = |k: &usize| {
            *k == seat || r.rule == Rule::Home || self.loyalty(*k).is_some_and(|l| l < stays)
        };
        let all = self.region_towns(seat).into_iter();
        all.filter(goes).collect()
    }

    /// What a town thinks of how closely it is ruled.
    pub(super) fn for_rule(&self, town: usize) -> i32 {
        match self.region_of(town).map_or(Rule::Shared, |r| r.rule) {
            Rule::Close => -FOR_CLOSE,
            Rule::Shared => 0,
            Rule::Home => FOR_HOME,
        }
    }

    pub(super) fn has_home_rule(&self, town: usize) -> bool {
        self.region_of(town).is_some_and(|r| r.rule == Rule::Home)
    }

    /// Whether a region is restless enough to demand to rule itself.
    pub(super) fn demands(&self, seat: usize) -> bool {
        let r = self.region(seat);
        r.is_some_and(|r| r.rule != Rule::Home && r.unrest >= DEMANDS)
    }

    /// Regions follow from who governs what.
    fn keep_regions(&mut self) {
        let least = if self.regions.on {
            KEEPS_REGIONS
        } else {
            REGIONS
        };
        self.regions.on = self.crown.is_some() && self.lived_in() >= least;
        if !self.regions.on {
            self.regions.all.clear();
            return;
        }
        let capital = self.seat();
        let mut seats: Vec<usize> = self.given.iter().map(|g| g.1).collect();
        seats.retain(|k| *k != capital);
        seats.sort_unstable();
        seats.dedup();
        self.regions.all.retain(|r| seats.contains(&r.seat));
        for seat in seats {
            if self.regions.all.iter().all(|r| r.seat != seat) {
                self.regions.all.push(Region {
                    seat,
                    name: String::new(),
                    rule: Rule::default(),
                    unrest: Permille::ZERO,
                    stirs: None,
                    visited: 0,
                    moved: 0,
                    calling: None,
                });
            }
        }
        self.regions.all.sort_by_key(|r| r.seat);
    }

    /// A day in every region.
    pub(super) fn seethe(&mut self) -> Vec<Stir> {
        self.keep_regions();
        let mut out = Vec::new();
        let seats: Vec<usize> = self.regions().iter().map(|r| r.seat).collect();
        let warning = self.warning_days();
        for seat in seats {
            let by = self.unrest_grows(seat).min(MOST_A_DAY);
            self.stir_region(seat, by);
            let Some(r) = self.region_mut(seat) else {
                continue;
            };
            match r.stirs {
                None if r.unrest >= STIRS => {
                    r.stirs = Some(0);
                    out.push(Stir::Stirs(seat));
                }
                Some(_) if r.unrest < CALMS => {
                    r.stirs = None;
                    out.push(Stir::Calms(seat));
                }
                Some(days) => r.stirs = Some(days.saturating_add(1)),
                None => {}
            }
            let ripe = r.unrest == Permille::ONE && r.stirs.is_some_and(|d| d >= warning);
            if ripe {
                let (name, calling) = (r.name.clone(), r.calling());
                let led = self.towns[seat].keeper().copied();
                let led = led.filter(|_| self.would_lead(seat));
                let towns = self.rise(seat);
                out.push(Stir::Rose {
                    name,
                    towns,
                    calling,
                    led,
                });
            }
        }
        out
    }

    fn rise(&mut self, seat: usize) -> Vec<usize> {
        let mut gone = self.would_rise(seat);
        gone.retain(|k| self.let_go(*k));
        for k in &gone {
            let over = self.loyalty(*k).map_or(0, |l| i32::from(l.get())) - ONCE_RISEN;
            self.stir(*k, -over.max(0));
        }
        self.regions.risen = Some(self.today());
        self.keep_regions();
        gone
    }
}

impl StateHash for Regions {
    fn hash_into(&self, h: &mut Fnv) {
        self.on.hash_into(h);
        self.risen.hash_into(h);
        for r in &self.all {
            h.write_u64(r.seat as u64);
            r.name.hash_into(h);
            h.write_u8(r.rule as u8);
            r.unrest.hash_into(h);
            r.stirs.hash_into(h);
            h.write_u64(r.visited);
            h.write_u64(r.moved);
            if let Some((c, since)) = r.calling {
                h.write_u8(c as u8 + 1);
                h.write_u64(since);
            }
        }
    }
}

#[cfg(test)]
pub(in crate::town) mod tests;
