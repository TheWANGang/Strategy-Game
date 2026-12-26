//! The council of a kingdom. Governors and mayors sit on it, and each turn may bring a matter of
//! their towns before the crown ([`Matter`]). Every matter comes out of how things are, and every
//! [`Answer`] pleases somebody or costs something, which can be known beforehand
//! ([`County::outcome`]). What was decided counts in the towns concerned
//! ([`super::loyalty::Reason::Council`]) and is forgotten little by little. What is not answered in
//! time is held against the crown by all whom it concerned.

use serde::{Deserialize, Serialize};

pub use super::balance::council::*;
use super::county::County;
use super::crown::Border;
use super::hall::Title;
use super::loyalty::{FAIR_TAX, Faith};
use super::region::Rule;
use super::wishes::{COVETED, Wish};
use super::works::Share;
use super::{Good, Town};
use crate::ecs::{Fnv, StateHash};

/// Something for the crown to decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Matter {
    /// Two towns are at odds over the road between them.
    Road([usize; 2]),
    /// A town short of food asks for some of another's.
    Food {
        town: usize,
        from: usize,
        good: Good,
        amount: u32,
    },
    /// A town that is taxed heavily asks for some of it back.
    Relief(usize),
    /// A happy town would hold a fair, if the crown pays.
    Fair(usize),
    /// A town asks for the border to be so.
    Border { town: usize, to: Border },
    /// A town's warning is over, and it asks to be let go.
    Leave(usize),
    /// A restless region demands to rule itself ([`super::region`]). By its capital.
    HomeRule(usize),
    /// A town that carries a heavy load of a great work asks for a fair one ([`super::works`]).
    Burden(usize),
    /// A governor or mayor asks for something for themselves ([`super::wishes`]). By their own town.
    Wish { seat: usize, wish: Wish },
}

/// What the crown can say to a matter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// As they ask. Of a road: for the first of the two.
    Yes,
    /// Not so. Of a road: for the second.
    No,
    /// Of a road: the crown pays for it, and both have what they want. Of a region: it is given
    /// coins, and is ruled as before. Of a wish: a gift instead, and they go on wanting it.
    Pay,
}

/// What an answer does, but for what was asked for itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// How much more or less some towns think of the crown, in thousandths.
    pub minds: Vec<(usize, i32)>,
    /// What the treasury pays.
    pub coins: u32,
    /// How much more or less restless a region gets, in thousandths.
    pub unrest: i32,
    /// Who at the court has so many grudges more against the crown, or less.
    pub grudges: Vec<(usize, i32)>,
}

/// Why a matter was not decided. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CouncilError {
    /// It is not before the council.
    NotWaiting,
    /// It cannot be answered so.
    NoAnswer,
    CannotPay {
        needs: u32,
    },
}

/// A matter before the council.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brought {
    pub matter: Matter,
    /// The town whose governor or mayor speaks for it, if there is one.
    pub by: Option<usize>,
    /// The day from which it is too late to answer.
    pub until: u64,
}

/// What happened in the council in a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Brought(Matter),
    /// Nobody answered it in time.
    Lapsed(Matter),
    /// The council settled it without the crown ([`County::let_council_settle`]).
    Settled(Matter, Answer),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Council {
    waiting: Vec<Brought>,
    /// The day it last sat.
    sat: u64,
    /// What was brought before, and when, so that the same is not brought again soon.
    past: Vec<(Matter, u64)>,
}

impl Matter {
    /// Whether the council can settle it by itself. The border is the crown's,
    /// and so is who stays, who rules and who carries what.
    #[must_use]
    pub const fn is_small(self) -> bool {
        !matches!(
            self,
            Self::Border { .. }
                | Self::Leave(_)
                | Self::HomeRule(_)
                | Self::Burden(_)
                | Self::Wish { .. }
        )
    }

    /// The towns it is about.
    #[must_use]
    pub fn towns(self) -> Vec<usize> {
        match self {
            Self::Road(both) => both.to_vec(),
            Self::Food { town, from, .. } => vec![town, from],
            Self::Relief(town)
            | Self::Fair(town)
            | Self::Burden(town)
            | Self::Border { town, .. }
            | Self::HomeRule(town)
            | Self::Wish { seat: town, .. }
            | Self::Leave(town) => vec![town],
        }
    }

    #[must_use]
    pub const fn answers(self) -> &'static [Answer] {
        match self {
            Self::Road(_) | Self::HomeRule(_) | Self::Wish { .. } => {
                &[Answer::Yes, Answer::No, Answer::Pay]
            }
            _ => &[Answer::Yes, Answer::No],
        }
    }

    const fn code(self) -> u8 {
        match self {
            Self::Road(_) => 0,
            Self::Food { .. } => 1,
            Self::Relief(_) => 2,
            Self::Fair(_) => 3,
            Self::Border { .. } => 4,
            Self::Leave(_) => 5,
            Self::HomeRule(_) => 6,
            Self::Burden(_) => 7,
            Self::Wish { .. } => 8,
        }
    }

    /// For how many days nothing like it is brought again.
    const fn again_days(self) -> u64 {
        match self {
            Self::Fair(_) => FAIR_AGAIN_DAYS,
            Self::Wish { .. } => WISH_AGAIN_DAYS,
            _ => AGAIN_DAYS,
        }
    }

    /// Whether one was heard so lately that the other has to wait. The border is everybody's,
    /// and one fair or dispute over a road is enough for a while.
    fn is_like(self, other: Self) -> bool {
        let same = match self {
            Self::Border { .. } | Self::Fair(_) | Self::Road(_) => true,
            Self::Food { town, .. } => other.towns().first() == Some(&town),
            _ => self.towns() == other.towns(),
        };
        self.code() == other.code() && same
    }
}

impl Town {
    /// So many coins are given to the people here, to each group by how many they are.
    pub(super) fn gives_out(&mut self, coins: u32) {
        let all = u64::from(self.population().max(1));
        for (_, g) in self.groups.iter_mut() {
            let part = u64::from(coins) * u64::from(g.amount) / all;
            let part = u32::try_from(part).unwrap_or(0);
            g.purse = g.purse.saturating_add(part);
        }
    }
}

impl County {
    /// What waits for the crown to decide, the longest first.
    #[must_use]
    pub fn matters(&self) -> &[Brought] {
        &self.council.waiting
    }

    /// Whether there is a crown, and a house for its council.
    #[must_use]
    pub fn has_council(&self) -> bool {
        let house = self.towns.get(self.seat()).and_then(Town::hall);
        self.crown().is_some() && house.is_some()
    }

    /// What an answer would do.
    #[must_use]
    pub fn outcome(&self, m: Matter, a: Answer) -> Outcome {
        let people = |town: usize| self.towns.get(town).map_or(0, Town::population);
        let (minds, coins) = match (m, a) {
            (Matter::Road([a, b]), Answer::Yes) => (vec![(a, SIDED), (b, -SLIGHTED)], 0),
            (Matter::Road([a, b]), Answer::No) => (vec![(b, SIDED), (a, -SLIGHTED)], 0),
            (Matter::Road([a, b]), Answer::Pay) => {
                let metres = self.way(a, b).map_or(0, |w| w.1);
                let coins = (metres / 1000).max(1).saturating_mul(ROAD_PER_KM);
                (vec![(a, SHARED), (b, SHARED)], coins)
            }
            (Matter::Food { town, from, .. }, Answer::Yes) => {
                (vec![(town, HELPED), (from, -SHARES)], 0)
            }
            (Matter::Relief(town), Answer::Yes) => {
                (vec![(town, HELPED)], people(town) * RELIEF_EACH)
            }
            (Matter::Fair(town), Answer::Yes) => (vec![(town, FEASTED)], people(town) * FAIR_EACH),
            (Matter::Border { town, .. } | Matter::Burden(town), Answer::Yes) => {
                (vec![(town, HELPED)], 0)
            }
            (Matter::Wish { seat, wish }, Answer::Yes) => {
                let mut minds = vec![(seat, HELPED)];
                match wish {
                    Wish::Work(_) => {}
                    Wish::Title => {
                        let others = self.courtiers().iter().filter(|c| c.seat != seat);
                        minds.extend(others.map(|c| (c.seat, -JEALOUS)));
                    }
                    Wish::Town(town) => {
                        minds.extend(self.rival(town).map(|k| (k, -SLIGHTED)));
                    }
                }
                (minds, self.wish_costs(seat, wish))
            }
            (Matter::Wish { seat, .. }, Answer::Pay) => {
                let gifts = self.courtier(seat).map_or(0, |c| c.gifts);
                (Vec::new(), people(seat) * GIFT_EACH * (gifts + 1))
            }
            (Matter::Fair(town), _) => (vec![(town, -SLIGHTED / 2)], 0),
            (Matter::Leave(_) | Matter::HomeRule(_), Answer::Yes) => (Vec::new(), 0),
            (Matter::HomeRule(seat), Answer::Pay) => {
                let towns = self.region_towns(seat).into_iter();
                (Vec::new(), towns.map(people).sum::<u32>() * BRIBE_EACH)
            }
            (Matter::HomeRule(seat), _) => {
                let towns = self.region_towns(seat).into_iter();
                (towns.map(|k| (k, -REFUSED / 2)).collect(), 0)
            }
            (Matter::Leave(town), _) => {
                let others = self.share_with(self.seat()).into_iter();
                let others = others.filter(|k| *k != town);
                (others.map(|k| (k, -HELD_BACK)).collect(), 0)
            }
            (
                Matter::Food { town, .. }
                | Matter::Relief(town)
                | Matter::Border { town, .. }
                | Matter::Burden(town)
                | Matter::Wish { seat: town, .. },
                _,
            ) => (vec![(town, -REFUSED)], 0),
        };
        let mut minds = minds;
        // The capital thinks what the crown does.
        minds.retain(|(k, _)| self.loyalty(*k).is_some());
        let unrest = match (m, a) {
            (Matter::HomeRule(_), Answer::Yes) => -GRANTED,
            (Matter::HomeRule(_), Answer::Pay) => -BRIBED,
            (Matter::HomeRule(_), Answer::No) => DENIED,
            _ => 0,
        };
        let grudges = match (m, a) {
            (Matter::Wish { seat, wish }, Answer::Yes) => {
                let had = self.courtier(seat).map_or(0, |c| c.grudge.cast_signed());
                let rival = match wish {
                    Wish::Town(town) => self.rival(town).filter(|k| self.courtier(*k).is_some()),
                    _ => None,
                };
                let rival = rival.map(|k| (k, COVETED));
                std::iter::once((seat, -had)).chain(rival).collect()
            }
            (Matter::Wish { seat, .. }, Answer::No) => vec![(seat, 1)],
            _ => Vec::new(),
        };
        Outcome {
            minds,
            coins,
            unrest,
            grudges,
        }
    }

    /// Decides a matter that waits.
    ///
    /// # Errors
    /// Returns why it cannot be decided so; the state is then unchanged.
    pub fn answer(&mut self, m: Matter, a: Answer) -> Result<(), CouncilError> {
        let at = self.council.waiting.iter().position(|b| b.matter == m);
        let at = at.ok_or(CouncilError::NotWaiting)?;
        if !m.answers().contains(&a) {
            return Err(CouncilError::NoAnswer);
        }
        let Outcome {
            minds,
            coins,
            unrest,
            grudges,
        } = self.outcome(m, a);
        let seat = self.seat();
        let has = self.towns[seat].treasury();
        if coins > has {
            return Err(CouncilError::CannotPay { needs: coins });
        }
        self.council.waiting.remove(at);
        for (who, by) in grudges {
            self.slight(who, by);
        }
        if let (Matter::Wish { seat, wish }, Answer::Yes) = (m, a) {
            // A great work takes its coins itself.
            for (town, by) in minds {
                self.minds_council(town, by);
            }
            self.grant(seat, wish);
            return Ok(());
        }
        if let (Matter::Wish { seat, .. }, Answer::Pay) = (m, a) {
            self.had_gift(seat);
        }
        self.towns[seat].set_treasury(has - coins);
        self.share_treasury(seat);
        for (town, by) in minds {
            self.minds_council(town, by);
        }
        if let Matter::HomeRule(seat) = m {
            self.stir_region(seat, unrest);
        }
        match (m, a) {
            (Matter::HomeRule(seat), Answer::Yes) => _ = self.rule_region(seat, Rule::Home),
            (Matter::HomeRule(seat), Answer::Pay) => {
                for town in self.region_towns(seat) {
                    let part = self.towns[town].population() * BRIBE_EACH;
                    self.towns[town].gives_out(part);
                }
            }
            (Matter::Relief(town) | Matter::Fair(town), Answer::Yes)
            | (Matter::Wish { seat: town, .. }, Answer::Pay) => {
                self.towns[town].gives_out(coins);
            }
            (Matter::Road(both), Answer::Pay) => {
                for town in both {
                    self.towns[town].gives_out(coins / 2);
                }
            }
            (Matter::Border { to, .. }, Answer::Yes) => _ = self.set_border(to),
            (
                Matter::Food {
                    town,
                    from,
                    good,
                    amount,
                },
                Answer::Yes,
            ) => self.haul(from, town, good, amount),
            (Matter::Leave(town), Answer::Yes) => _ = self.let_go(town),
            (Matter::Burden(town), Answer::Yes) => _ = self.set_share(town, Share::Fair),
            (Matter::Leave(town), Answer::No) => self.hold(town),
            _ => {}
        }
        Ok(())
    }

    /// A day of the council, for a town whose warning is over to be heard at once, and otherwise
    /// once a turn. Returns what was brought and what nobody answered, and the towns that left
    /// because of that.
    pub(super) fn sit(&mut self, would_leave: &[usize]) -> (Vec<Heard>, Vec<usize>) {
        let (mut out, mut left) = (Vec::new(), Vec::new());
        let today = self.today();
        self.aspire();
        if !self.has_council() {
            for town in would_leave {
                if self.let_go(*town) {
                    left.push(*town);
                }
            }
            self.council = Council::default();
            return (out, left);
        }
        let waiting = std::mem::take(&mut self.council.waiting);
        for b in waiting {
            if !self.still_stands(b.matter) {
                continue;
            }
            if today < b.until {
                self.council.waiting.push(b);
                continue;
            }
            out.push(Heard::Lapsed(b.matter));
            if let Matter::Leave(town) = b.matter {
                if self.let_go(town) {
                    left.push(town);
                }
            } else {
                for town in b.matter.towns() {
                    self.minds_council(town, -UNHEARD);
                }
                if let Matter::HomeRule(seat) = b.matter {
                    self.stir_region(seat, DENIED);
                }
                if let Matter::Wish { seat, .. } = b.matter {
                    self.slight(seat, 1);
                }
            }
        }
        // One that left may have been in another matter.
        let waiting = std::mem::take(&mut self.council.waiting);
        let stands = waiting.into_iter().filter(|b| self.still_stands(b.matter));
        self.council.waiting = stands.collect();
        for town in would_leave {
            let m = Matter::Leave(*town);
            let known = self.council.waiting.iter().any(|b| b.matter == m);
            if !known && self.still_stands(m) {
                out.push(self.bring(m));
            }
        }
        let each = u64::from(self.turn_days.max(LEAST_DAYS));
        if today >= self.council.sat + each {
            self.council.sat = today;
            self.council
                .past
                .retain(|(m, day)| today < day + m.again_days());
            for m in self.troubles() {
                if self.council.waiting.len() >= MOST_WAITING {
                    break;
                }
                let is_new = !self.council.past.iter().any(|(p, _)| m.is_like(*p));
                let mut busy = self.council.waiting.iter().map(|b| b.matter.towns());
                if is_new && !busy.any(|b| m.towns().iter().any(|t| b.contains(t))) {
                    out.push(self.bring(m));
                }
            }
        }
        self.settle_small(&mut out);
        (out, left)
    }

    /// Settles what is small, if the council may. It gives what is asked for where that costs
    /// little, and has the crown pay for a road rather than take sides.
    pub(super) fn settle_small(&mut self, out: &mut Vec<Heard>) {
        if !self.council_settles() {
            return;
        }
        let small = self.council.waiting.iter().map(|b| b.matter);
        let small: Vec<Matter> = small.filter(|m| m.is_small()).collect();
        for m in small {
            let most = self.towns[self.seat()].treasury() / SPENDS;
            let ways = [Answer::Pay, Answer::Yes, Answer::No].into_iter();
            let mut ways = ways.filter(|a| m.answers().contains(a));
            let Some(a) = ways.find(|a| self.outcome(m, *a).coins <= most) else {
                continue;
            };
            if self.answer(m, a).is_ok() {
                out.retain(|h| *h != Heard::Brought(m));
                out.push(Heard::Settled(m, a));
            }
        }
    }

    pub(super) fn bring(&mut self, matter: Matter) -> Heard {
        let days = self
            .turn_days
            .saturating_mul(ANSWER_TURNS)
            .max(LEAST_ANSWER_DAYS);
        let today = self.today();
        self.council.waiting.push(Brought {
            matter,
            by: matter.towns().first().and_then(|t| self.speaks_for(*t)),
            until: today + u64::from(days),
        });
        self.council.past.push((matter, today));
        Heard::Brought(matter)
    }

    /// The town whose governor or mayor speaks for this one in the council.
    fn speaks_for(&self, town: usize) -> Option<usize> {
        let sits = |k: &usize| self.title(*k) >= Some(Title::Mayor);
        self.governed_from(town).or_else(|| Some(town).filter(sits))
    }

    /// Whether a matter is still what it was: the towns are the player's, and one that wants to
    /// leave has not thought better of it.
    fn still_stands(&self, m: Matter) -> bool {
        let lives = |k: &usize| self.is_players(*k) && self.towns[*k].population() > 0;
        m.towns().iter().all(lives)
            && match m {
                Matter::Leave(town) => self.faith(town) == Faith::Leaving,
                Matter::Border { to, .. } => self.border() != to,
                Matter::Burden(town) => self.is_burdened(town),
                Matter::Wish { seat, wish } => {
                    let wants = self.courtier(seat).and_then(|c| c.wish);
                    wants == Some(wish) && self.could_grant(seat, wish)
                }
                Matter::HomeRule(seat) => {
                    let r = self.region(seat);
                    r.is_some_and(|r| r.rule != Rule::Home && r.is_stirring())
                }
                _ => true,
            }
    }

    /// Everything that somebody could bring now, the kinds that were not heard for longest first,
    /// and then what matters most.
    fn troubles(&self) -> Vec<Matter> {
        let own = self.share_with(self.seat());
        let own: Vec<usize> = own
            .into_iter()
            .filter(|k| self.towns[*k].population() > 0)
            .collect();
        let spoken: Vec<usize> = own
            .iter()
            .copied()
            .filter(|k| self.speaks_for(*k).is_some())
            .collect();
        let mut all = Vec::new();
        for k in spoken.iter().copied() {
            // Common stores and granaries see to it without being asked.
            if !self.shares_stores() && !self.has_grain() {
                all.extend(self.asks_for_food(k, &own));
            }
        }
        for k in spoken.iter().copied().filter(|k| *k != self.seat()) {
            let t = &self.towns[k];
            if i32::from(t.usual_tax().get()) >= FAIR_TAX + TAXED {
                all.push(Matter::Relief(k));
            }
            if self.is_burdened(k) {
                all.push(Matter::Burden(k));
            }
            all.extend(self.asks_for_border(k));
        }
        all.extend(self.quarrel(&spoken));
        for c in self.courtiers() {
            let wish = c.wish.filter(|w| self.could_grant(c.seat, *w));
            all.extend(wish.map(|wish| Matter::Wish { seat: c.seat, wish }));
        }
        let last = |m: &Matter| {
            let same = self.council.past.iter().filter(|p| p.0.code() == m.code());
            same.map(|p| p.1).max()
        };
        all.sort_by_key(last);
        // Nothing is more pressing than a region that is about to rise.
        let seats = self.regions().iter().map(|r| r.seat);
        let regions = seats.filter(|k| self.demands(*k)).map(Matter::HomeRule);
        // A fair can wait until there is nothing else.
        let merry = |k: &usize| {
            let happy = self.towns[*k].happiness() >= FESTIVE;
            *k != self.seat() && happy && self.faith(*k) == Faith::Steady
        };
        let merriest = spoken.iter().copied().filter(merry);
        let merriest = merriest.max_by_key(|k| self.towns[*k].happiness());
        let fair = merriest.map(Matter::Fair);
        regions.chain(all).chain(fair).collect()
    }

    fn asks_for_food(&self, town: usize, own: &[usize]) -> Option<Matter> {
        let (from, good, amount) = self.food_for(town, own)?;
        Some(Matter::Food {
            town,
            from,
            good,
            amount,
        })
    }

    fn food_days(&self, town: usize) -> u32 {
        let t = &self.towns[town];
        let has: u32 = Good::FOOD.iter().map(|g| t.stock().get(*g)).sum();
        has / t.population().max(1)
    }

    pub(super) fn is_hungry(&self, town: usize) -> bool {
        self.food_days(town) < HUNGRY_DAYS
    }

    fn is_burdened(&self, town: usize) -> bool {
        self.site().is_some() && self.share(town) == Share::Heavy
    }

    pub(super) fn has_plenty(&self, town: usize) -> bool {
        self.food_days(town) >= PLENTY_DAYS
    }

    /// From where food could come for a town that is short of it, and what and how much.
    pub(super) fn food_for(&self, town: usize, own: &[usize]) -> Option<(usize, Good, u32)> {
        let days = |k: usize| self.food_days(k);
        if days(town) >= HUNGRY_DAYS {
            return None;
        }
        let from = own.iter().copied().filter(|k| *k != town);
        let from = from.max_by_key(|k| (days(*k), std::cmp::Reverse(*k)))?;
        let good = Good::FOOD
            .into_iter()
            .max_by_key(|g| self.towns[from].stock().get(*g))?;
        let asks = self.towns[town].population() * ASKS_DAYS;
        let amount = asks.min(self.towns[from].stock().get(good) / 2);
        (self.has_plenty(from) && amount > 0).then_some((from, good, amount))
    }

    /// Where crafts and tools are made they would have a toll, and where there is only a trading
    /// post no toll at all.
    fn asks_for_border(&self, town: usize) -> Option<Matter> {
        let outside = (0..self.towns.len()).any(|k| !self.is_players(k));
        let t = &self.towns[town];
        let makes = [Good::Crafts, Good::Tools].iter().any(|g| t.flow(*g).0 > 0);
        let to = match self.border() {
            Border::Open if makes => Border::Toll,
            Border::Toll | Border::Closed if !makes && self.trades(town) => Border::Open,
            _ => return None,
        };
        outside.then_some(Matter::Border { town, to })
    }

    /// The two towns with the shortest way between them that have not been at odds lately. The
    /// capital is at odds with nobody.
    fn quarrel(&self, spoken: &[usize]) -> Option<Matter> {
        let mut pairs = Vec::new();
        for (n, a) in spoken.iter().enumerate() {
            for b in &spoken[n + 1..] {
                let m = Matter::Road([*a, *b]);
                let known = self.council.past.iter().any(|(p, _)| m.is_like(*p));
                if [*a, *b].contains(&self.seat()) || known {
                    continue;
                }
                pairs.push((self.way(*a, *b)?.1, *a, *b));
            }
        }
        let (_, a, b) = pairs.into_iter().min()?;
        Some(Matter::Road([a, b]))
    }
}

impl StateHash for Matter {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(self.code());
        for t in self.towns() {
            h.write_u64(t as u64);
        }
        match self {
            Self::Food { good, amount, .. } => {
                h.write_u8(*good as u8);
                h.write_u32(*amount);
            }
            Self::Border { to, .. } => h.write_u8(*to as u8),
            Self::Wish { wish, .. } => wish.hash_into(h),
            _ => {}
        }
    }
}

impl StateHash for Council {
    fn hash_into(&self, h: &mut Fnv) {
        for b in &self.waiting {
            b.matter.hash_into(h);
            h.write_u64(b.by.map_or(u64::MAX, |k| k as u64));
            h.write_u64(b.until);
        }
        h.write_u64(self.sat);
        for (m, day) in &self.past {
            m.hash_into(h);
            h.write_u64(*day);
        }
    }
}

#[cfg(test)]
mod tests;
