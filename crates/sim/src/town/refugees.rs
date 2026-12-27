//! People who have left their homes ([`Event::Left`](super::Event::Left)), and where they go. Those
//! who leave a town within a few days go on together, along the roads to the town where life looks
//! best. After a hard winter some come from beyond the map as well.
//!
//! A neighbour takes in as many as it has beds for. At a town of the player's they wait at the
//! gates for an answer ([`County::meet`]), unless there is a rule for all towns ([`Gates`]). If
//! nobody answers, the free beds are theirs. Whoever is not let in goes on to the next best town
//! that they have not asked, and when there is none, away for good.
//!
//! Nobody goes to another player's village ([`County::is_others`]): it is only a picture here.
//!
//! They keep their class, what they have learnt and their money. The player may take in more than
//! there are beds for; that is then a town without enough homes.

use serde::{Deserialize, Serialize};

pub use super::balance::refugees::*;
use super::county::County;
use super::{Education, Good, Group, Kind, Need, Town, YEAR_DAYS};
use crate::ecs::{Fnv, Permille, Rng, StateHash};

/// What becomes of those who come to the player's towns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gates {
    /// The player is asked.
    #[default]
    Ask,
    /// As many as there are free beds for may stay, at once.
    Beds,
    /// All are turned away.
    Shut,
}

/// What the player says to those at the gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Welcome {
    /// All may stay.
    TakeIn,
    /// They go on, with food for the way ([`FOOD_FOR_THE_WAY`]). Nobody thinks ill of that.
    Feed,
    TurnAway,
}

/// Why those at the gates were not answered. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefugeeError {
    /// They wait at no town of the player's, or no longer.
    NotThere,
    TooLittleFood {
        needs: u32,
    },
}

/// Where some of them are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Leg {
    /// Outside the town they have left, for so many more days, as others may join them.
    Gathering { at: usize, left: u32 },
    /// Days the whole way takes, and days still to go.
    Walking {
        from: usize,
        to: usize,
        days: u32,
        left: u32,
    },
    /// At the gates, for so many more days.
    Waiting { at: usize, left: u32 },
}

/// Some who go together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Party {
    /// No two ever have the same.
    pub id: u32,
    /// The town they have left. None if they are from beyond the map.
    pub from: Option<usize>,
    pub leg: Leg,
    folk: Vec<Group>,
    /// The towns they need not ask any more.
    asked: Vec<usize>,
}

/// What happened to some of them in a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trek {
    /// They are on their way to another town.
    SetOut { from: usize, to: usize, people: u32 },
    /// They wait at a town of the player's.
    AtGates {
        id: u32,
        at: usize,
        from: Option<usize>,
        people: u32,
    },
    /// So many live in this town now, and nobody was asked.
    Settled { at: usize, people: u32 },
    /// So many were turned away by the rule for all towns.
    Refused { at: usize, people: u32 },
    /// They have left for good, last from this town.
    Gone { from: usize, people: u32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Refuge {
    gates: Gates,
    parties: Vec<Party>,
    /// How many there have been.
    count: u32,
}

impl Party {
    #[must_use]
    pub fn people(&self) -> u32 {
        self.folk.iter().map(|g| g.amount).sum()
    }

    /// How many of them can read.
    #[must_use]
    pub fn educated(&self) -> u32 {
        let read = self.folk.iter().filter(|g| g.kind.is_educated());
        read.map(|g| g.amount).sum()
    }

    /// The town at whose gates they wait for an answer.
    #[must_use]
    pub fn waits_at(&self) -> Option<usize> {
        match self.leg {
            Leg::Waiting { at, .. } if !self.asked.contains(&at) => Some(at),
            _ => None,
        }
    }

    /// What they need to eat on their way.
    #[must_use]
    pub fn food_for_the_way(&self) -> u32 {
        self.people() * FOOD_FOR_THE_WAY
    }

    /// Takes up to `n` of them out, those who can do most first.
    fn take_out(&mut self, n: u32) -> Vec<Group> {
        self.folk.sort_by_key(|g| std::cmp::Reverse(g.kind));
        let (mut out, mut left) = (Vec::new(), n);
        for g in &mut self.folk {
            let mut some = *g;
            some.amount = left.min(g.amount);
            let purse = u64::from(g.purse) * u64::from(some.amount) / u64::from(g.amount.max(1));
            some.purse = u32::try_from(purse).unwrap_or(g.purse);
            g.amount -= some.amount;
            g.purse -= some.purse;
            left -= some.amount;
            out.push(some);
        }
        self.folk.retain(|g| g.amount > 0);
        out.retain(|g| g.amount > 0);
        out
    }
}

/// Somebody as they are once they have left.
fn on_the_road(mut g: Group) -> Group {
    g.kind.job = None;
    g.misery = 0;
    for n in Need::ALL {
        let has = if n.is_basic() { WEARY } else { Permille::ZERO };
        g.set_need(n, has);
    }
    g
}

impl Town {
    /// Beds in finished houses that nobody sleeps in.
    #[must_use]
    pub fn free_beds(&self) -> u32 {
        self.beds().saturating_sub(self.population())
    }

    fn food_in_store(&self) -> u32 {
        Good::FOOD.iter().map(|g| self.stock().get(*g)).sum()
    }

    fn take_in(&mut self, folk: Vec<Group>) {
        for g in folk {
            self.join(g);
        }
    }

    /// Whoever left today.
    fn who_left(&mut self) -> Option<Group> {
        self.village.iter_mut().next()?.1.left.take()
    }
}

impl County {
    /// Those who have left their homes and have no other yet, the longest first.
    #[must_use]
    pub fn refugees(&self) -> &[Party] {
        &self.refuge.parties
    }

    /// Whether there have ever been any.
    #[must_use]
    pub const fn knows_refugees(&self) -> bool {
        self.refuge.count > 0
    }

    /// The rule for all towns.
    #[must_use]
    pub const fn gates(&self) -> Gates {
        self.refuge.gates
    }

    /// Sets the rule for all towns. Those at the gates are still to be answered. False if it is so already.
    pub fn set_gates(&mut self, to: Gates) -> bool {
        std::mem::replace(&mut self.refuge.gates, to) != to
    }

    /// Whether those at the gates could be answered so.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_meet(&self, party: u32, welcome: Welcome) -> Result<(), RefugeeError> {
        let p = self.refuge.parties.iter().find(|p| p.id == party);
        let there = p.and_then(|p| Some((p, p.waits_at()?)));
        let there = there.filter(|(_, at)| self.is_players(*at));
        let (p, at) = there.ok_or(RefugeeError::NotThere)?;
        let needs = p.food_for_the_way();
        if welcome == Welcome::Feed && self.towns[at].food_in_store() < needs {
            return Err(RefugeeError::TooLittleFood { needs });
        }
        Ok(())
    }

    /// Answers some at the gates. Those who may not stay go on the same day.
    ///
    /// # Errors
    /// As [`County::can_meet`]; the state is then unchanged.
    pub fn meet(&mut self, party: u32, welcome: Welcome) -> Result<(), RefugeeError> {
        self.can_meet(party, welcome)?;
        let found = self.refuge.parties.iter().position(|p| p.id == party);
        let k = found.ok_or(RefugeeError::NotThere)?;
        let at = self.refuge.parties[k]
            .waits_at()
            .ok_or(RefugeeError::NotThere)?;
        match welcome {
            Welcome::TakeIn => {
                let mut p = self.refuge.parties.remove(k);
                self.towns[at].take_in(p.take_out(u32::MAX));
                return Ok(());
            }
            Welcome::Feed => {
                let mut left = self.refuge.parties[k].food_for_the_way();
                for good in Good::FOOD {
                    let n = left.min(self.towns[at].stock().get(good));
                    self.towns[at].take_stock(good, n);
                    left -= n;
                }
            }
            Welcome::TurnAway => self.word_of_refusal(self.refuge.parties[k].from),
        }
        // What becomes of them is told with the day.
        if let Leg::Waiting { left, .. } = &mut self.refuge.parties[k].leg {
            *left = 0;
        }
        self.refuge.parties[k].asked.push(at);
        Ok(())
    }

    /// People were turned away, and all towns hear of it.
    fn word_of_refusal(&mut self, from: Option<usize>) {
        for k in self.share_with(self.seat()) {
            let by = if from == Some(k) {
                OWN_TURNED_AWAY
            } else {
                TURNED_AWAY
            };
            self.stir(k, -by);
        }
    }

    /// The town where life looks best to some who are `at` a town, or come from afar, and how many
    /// days it is. Nobody goes where nobody would move to, to a neighbour that is full, or to another player.
    fn haven(&self, at: Option<usize>, asked: &[usize]) -> Option<(usize, u32)> {
        let good = |k: usize| {
            let t = &self.towns[k];
            let own = self.is_players(k);
            t.newcomer_every().filter(|_| t.population() > 0)?;
            // Nobody comes from afar to where the player would not see them.
            if asked.contains(&k) || !own && (at.is_none() || t.free_beds() == 0) {
                return None;
            }
            let days = at.map_or(Some(0), |at| self.days(at, k))?;
            let room = t.free_beds().min(MOST_BEDS) * PER_BED;
            let worth = u32::from(t.happiness().get()) + room;
            let against = days.saturating_mul(PER_DAY);
            Some((
                i64::from(worth) - i64::from(against),
                std::cmp::Reverse(k),
                days,
            ))
        };
        let here = (0..self.towns.len()).filter(|k| !self.is_others(*k));
        let best = here.filter_map(good).max()?;
        Some((best.1.0, best.2.max(1)))
    }

    /// Whoever left a town today joins those outside it.
    fn gather(&mut self) {
        for k in 0..self.towns.len() {
            if self.is_others(k) {
                continue;
            }
            let Some(who) = self.towns[k].who_left().map(on_the_road) else {
                continue;
            };
            let outside = |p: &&mut Party| matches!(p.leg, Leg::Gathering { at, .. } if at == k);
            if let Some(p) = self.refuge.parties.iter_mut().find(outside) {
                match p.folk.iter_mut().find(|g| g.kind == who.kind) {
                    Some(g) => g.mix(&who),
                    None => p.folk.push(who),
                }
                continue;
            }
            let leg = Leg::Gathering {
                at: k,
                left: GATHER_DAYS,
            };
            self.start(Some(k), leg, vec![who]);
        }
    }

    fn start(&mut self, from: Option<usize>, leg: Leg, folk: Vec<Group>) -> u32 {
        self.refuge.count = self.refuge.count.wrapping_add(1);
        let id = self.refuge.count;
        self.refuge.parties.push(Party {
            id,
            from,
            leg,
            folk,
            asked: from.into_iter().collect(),
        });
        id
    }

    /// Some may come from afar on the first day of a year. Depends on nothing but the game's seed, so
    /// that every copy has the same.
    fn people_from_afar(&mut self, news: &mut Vec<Trek>) {
        let day = self.today();
        let year = day / YEAR_DAYS;
        if !day.is_multiple_of(YEAR_DAYS) || year < FIRST_FROM_AFAR {
            return;
        }
        let mut rng = Rng::new(self.towns[0].rng.clone().next_u64() ^ day);
        let to = self.haven(None, &[]);
        let Some((to, _)) = to.filter(|_| rng.chance(HARD_WINTER)) else {
            return;
        };
        let later = u32::try_from(year - FIRST_FROM_AFAR).unwrap_or(u32::MAX);
        let people = FEW_FROM_AFAR
            .saturating_add(later)
            .saturating_add(rng.below(4))
            .min(MOST_FROM_AFAR);
        let educated = rng.below(3);
        let of = |education, n| {
            let kind = Kind {
                education,
                ..Kind::default()
            };
            let mut g = on_the_road(Group::new(kind, n, WEARY));
            g.purse = n * THEIR_POCKET;
            g
        };
        let mut folk = vec![
            of(Education::Basic, educated),
            of(Education::default(), people - educated),
        ];
        folk.retain(|g| g.amount > 0);
        let leg = Leg::Waiting {
            at: to,
            left: WAITS_AT_GATE_DAYS,
        };
        let id = self.start(None, leg, folk);
        self.come_to(to, id, news);
    }

    /// Some have come to a town. They stay, wait, or are to go on.
    fn come_to(&mut self, at: usize, id: u32, news: &mut Vec<Trek>) {
        // Another player may have taken it over while they were on their way.
        if self.is_others(at) {
            if let Some(p) = self.refuge.parties.iter_mut().find(|p| p.id == id) {
                p.leg = Leg::Waiting { at, left: 0 };
                p.asked.push(at);
            }
            return;
        }
        let gates = if self.is_players(at) {
            self.gates()
        } else {
            Gates::Beds
        };
        let Some(k) = self.refuge.parties.iter().position(|p| p.id == id) else {
            return;
        };
        let (from, people) = {
            let p = &mut self.refuge.parties[k];
            let left = if gates == Gates::Ask {
                WAITS_AT_GATE_DAYS
            } else {
                0
            };
            p.leg = Leg::Waiting { at, left };
            (p.from, p.people())
        };
        match gates {
            Gates::Ask => news.push(Trek::AtGates {
                id,
                at,
                from,
                people,
            }),
            Gates::Beds => self.fill_beds(at, k, news),
            Gates::Shut => {
                self.word_of_refusal(from);
                news.push(Trek::Refused { at, people });
                self.refuge.parties[k].asked.push(at);
            }
        }
    }

    /// As many of a party as there are beds for stay in a town, and the rest are to go on.
    fn fill_beds(&mut self, at: usize, party: usize, news: &mut Vec<Trek>) {
        let folk = self.refuge.parties[party].take_out(self.towns[at].free_beds());
        let people = folk.iter().map(|g| g.amount).sum();
        self.towns[at].take_in(folk);
        self.refuge.parties[party].asked.push(at);
        if people > 0 {
            news.push(Trek::Settled { at, people });
        }
    }

    /// A day for all of them.
    pub(super) fn refugees_go_on(&mut self) -> Vec<Trek> {
        let mut news = Vec::new();
        for p in &mut self.refuge.parties {
            let (Leg::Gathering { left, .. }
            | Leg::Walking { left, .. }
            | Leg::Waiting { left, .. }) = &mut p.leg;
            *left = left.saturating_sub(1);
        }
        self.gather();
        self.people_from_afar(&mut news);
        let ids: Vec<u32> = self.refuge.parties.iter().map(|p| p.id).collect();
        for id in ids {
            let find = |c: &Self| c.refuge.parties.iter().position(|p| p.id == id);
            let Some(k) = find(self) else { continue };
            if let Leg::Walking { to, left: 0, .. } = self.refuge.parties[k].leg {
                self.come_to(to, id, &mut news);
            }
            let at = match self.refuge.parties[k].leg {
                Leg::Gathering { at, left: 0 } => at,
                Leg::Waiting { at, left } => {
                    let is_done = self.refuge.parties[k].asked.contains(&at);
                    // A town may have left the player while they waited.
                    let is_asked = self.is_players(at);
                    if !is_done && (left == 0 || !is_asked) {
                        self.fill_beds(at, k, &mut news);
                    } else if !is_done {
                        continue;
                    }
                    at
                }
                _ => continue,
            };
            let p = &self.refuge.parties[k];
            let people = p.people();
            let next = self.haven(Some(at), &p.asked).filter(|_| people > 0);
            if let Some((to, days)) = next {
                self.refuge.parties[k].leg = Leg::Walking {
                    from: at,
                    to,
                    days,
                    left: days,
                };
                news.push(Trek::SetOut {
                    from: at,
                    to,
                    people,
                });
            } else {
                self.refuge.parties.remove(k);
                if people > 0 {
                    news.push(Trek::Gone { from: at, people });
                }
            }
        }
        news
    }
}

impl StateHash for Refuge {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(self.gates as u8);
        h.write_u32(self.count);
        for p in &self.parties {
            h.write_u32(p.id);
            h.write_u64(p.from.map_or(0, |k| k as u64 + 1));
            let (kind, towns, days) = match p.leg {
                Leg::Gathering { at, left } => (0, [at, at], [left, left]),
                Leg::Walking {
                    from,
                    to,
                    days,
                    left,
                } => (1, [from, to], [days, left]),
                Leg::Waiting { at, left } => (2, [at, at], [left, left]),
            };
            h.write_u8(kind);
            for k in towns.iter().chain(&p.asked) {
                h.write_u64(*k as u64);
            }
            for n in days {
                h.write_u32(n);
            }
            p.folk.hash_into(h);
        }
    }
}

#[cfg(test)]
mod tests;
