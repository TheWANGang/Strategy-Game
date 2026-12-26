//! The great works of a kingdom. The crown has one built at a time ([`Work`]): it pays the masters
//! at once, and the towns do the rest over some turns. Each sends what wood and stone it has to
//! spare over the roads, and some of its people, who are then missing at home. The player says how
//! much of that each town carries ([`Share`]). Towns mind a heavy load and like a work that is
//! theirs ([`super::loyalty::Reason::Works`]), and one with a heavy load may ask the council to be
//! let off ([`super::council::Matter::Burden`]).
//!
//! Work goes only as far as the goods that have come, so one that nobody has the stone for waits.
//! What is finished stays for as long as its town is the player's. A great road stays for good.

use serde::{Deserialize, Serialize};

pub use super::balance::works::*;
use super::county::{County, Shipment};
use super::roads::RoadKind;
use super::transport::{Load, quickest_by};
use super::{BuildingKind, Good, Town};
use crate::ecs::{Fnv, Permille, StateHash};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Work {
    /// From the capital to a town, over all the roads between them. Goods and merchants are faster
    /// on it, and towns along it feel nearer to the crown.
    GreatRoad,
    /// It is filled with grain that its town has too much of, where none goes bad, and sends some
    /// to any town that is short of food.
    Granary,
    /// Made out of a town's church. Many more find a place in it, and every town thinks more of
    /// the crown.
    Cathedral,
}

/// A work and the town that it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub work: Work,
    pub town: usize,
}

/// How much of a work a town carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Share {
    Nothing,
    #[default]
    Fair,
    Heavy,
}

/// What a work takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Costs {
    pub goods: Vec<(Good, u32)>,
    /// Days of one person's work.
    pub labour: u32,
    /// Paid at once.
    pub coins: u32,
}

/// Why a work was not begun. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorksError {
    NoCrown,
    /// There is one under way.
    Busy,
    /// Nobody of the player's lives there, or it is the capital that a road would go to.
    NoTown,
    /// No road goes there.
    NoRoad,
    NoChurch,
    /// It has one.
    Done,
    CannotPay {
        needs: u32,
    },
}

/// What happened to a work in a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrought {
    Finished(Project),
    /// Its town or the crown is gone, and nobody goes on with it.
    Lost(Project),
}

/// A work that is under way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub project: Project,
    /// What it takes of each good, and how much of that has come.
    goods: Vec<(Good, u32, u32)>,
    /// Thousandths of a day's work that it takes, and that have been done.
    labour: u32,
    done: u32,
    /// The day on which it was begun.
    since: u64,
}

impl Site {
    /// What it takes of each good, and how much of that has come.
    #[must_use]
    pub fn goods(&self) -> &[(Good, u32, u32)] {
        &self.goods
    }

    #[must_use]
    pub fn progress(&self) -> Permille {
        Permille::ratio(self.done, self.labour)
    }

    /// How far it can get with the goods that have come. The ground is broken without any.
    fn reaches(&self) -> u32 {
        let of = |(_, needs, has): &(Good, u32, u32)| {
            u64::from(self.labour) * u64::from(*has) / u64::from((*needs).max(1))
        };
        let least = self.goods.iter().map(of).min();
        let least = least.and_then(|n| u32::try_from(n).ok());
        least
            .unwrap_or(self.labour)
            .max(self.labour / BREAKS_GROUND)
    }

    /// Whether nobody can go on before more goods come.
    #[must_use]
    pub fn waits(&self) -> bool {
        self.done >= self.reaches()
    }

    fn lacks(&self, good: Good) -> u32 {
        let of = self.goods.iter().find(|g| g.0 == good);
        of.map_or(0, |(_, needs, has)| needs - has)
    }

    /// Takes as much of a good as it has use for. Returns what is left over.
    fn takes(&mut self, good: Good, amount: u32) -> u32 {
        let n = amount.min(self.lacks(good));
        if let Some(g) = self.goods.iter_mut().find(|g| g.0 == good) {
            g.2 += n;
        }
        amount - n
    }
}

/// A finished work, but for roads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Built {
    pub project: Project,
    /// What is in it, if it is a granary.
    pub grain: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Works {
    site: Option<Site>,
    built: Vec<Built>,
    /// What each town carries, where the player has said so.
    shares: Vec<(usize, Share)>,
}

impl Work {
    pub const ALL: [Self; 3] = [Self::GreatRoad, Self::Granary, Self::Cathedral];
}

impl Share {
    pub const ALL: [Self; 3] = [Self::Nothing, Self::Fair, Self::Heavy];

    /// How many of a town's people are away for it.
    #[must_use]
    pub const fn hands(self) -> Permille {
        match self {
            Self::Nothing => Permille::ZERO,
            Self::Fair => FAIR_HANDS,
            Self::Heavy => HEAVY_HANDS,
        }
    }

    /// How many goods a town sends at a time, and what it keeps of each for itself.
    const fn goods(self) -> (u32, u32) {
        match self {
            Self::Nothing => (0, 0),
            Self::Fair => FAIR_GOODS,
            Self::Heavy => HEAVY_GOODS,
        }
    }
}

impl Town {
    /// The share of the people here who are away at a great work of the crown.
    #[must_use]
    pub fn away(&self) -> Permille {
        let mut all = self.village.iter();
        all.next().map_or(Permille::ZERO, |(_, v)| v.away)
    }

    /// Whether the church here has been made into a cathedral.
    #[must_use]
    pub fn has_cathedral(&self) -> bool {
        self.village.iter().any(|(_, v)| v.cathedral)
    }

    fn set_works(&mut self, away: Permille, cathedral: bool) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            (v.away, v.cathedral) = (away, cathedral);
        }
    }

    fn has_church(&self) -> bool {
        self.finished(BuildingKind::Church).next().is_some()
    }
}

impl County {
    /// The work that is under way.
    #[must_use]
    pub const fn site(&self) -> Option<&Site> {
        self.works.site.as_ref()
    }

    /// The finished works, the oldest first. Roads are among the [roads](County::roads).
    #[must_use]
    pub fn built(&self) -> &[Built] {
        &self.works.built
    }

    fn has_work(&self, work: Work, town: usize) -> bool {
        let project = Project { work, town };
        self.works.built.iter().any(|b| b.project == project)
    }

    /// Whether there is nothing left to do of a work.
    pub(super) fn is_done(&self, p: Project) -> bool {
        match p.work {
            Work::GreatRoad => self.to_be_made(p.town).is_some_and(|left| left.is_empty()),
            _ => self.has_work(p.work, p.town),
        }
    }

    /// How much of the work under way, or of the next, a town carries.
    #[must_use]
    pub fn share(&self, town: usize) -> Share {
        let said = self.works.shares.iter().find(|s| s.0 == town);
        said.map_or(Share::default(), |s| s.1)
    }

    /// False, and nothing changed, if the town is not the player's.
    pub fn set_share(&mut self, town: usize, to: Share) -> bool {
        let own = self.is_players(town);
        if own {
            self.works.shares.retain(|s| s.0 != town);
            self.works.shares.push((town, to));
        }
        own
    }

    /// The roads from the capital to a town that are not great ones yet, by their numbers. None if
    /// it cannot be reached by road.
    #[must_use]
    pub fn to_be_made(&self, town: usize) -> Option<Vec<usize>> {
        let by_land = quickest_by(&self.roads, self.seat(), town, |r, _| {
            r.kind != RoadKind::Lane
        });
        let (mut way, _) = by_land?;
        way.retain(|k| self.roads[*k].kind != RoadKind::GreatRoad);
        Some(way)
    }

    /// What a work would take.
    #[must_use]
    pub fn costs_of(&self, p: Project) -> Costs {
        let (goods, labour, coins) = match p.work {
            Work::GreatRoad => {
                let roads = self.to_be_made(p.town).unwrap_or_default();
                let metres: u32 = roads.iter().map(|k| self.roads[*k].metres).sum();
                let n = metres.div_ceil(100);
                let goods = ROAD_100_M.map(|(g, each)| (g, each * n));
                (goods, ROAD_LABOUR_100_M * n, ROAD_COINS_100_M * n)
            }
            Work::Granary => (GRANARY_GOODS, GRANARY_LABOUR, GRANARY_COINS),
            Work::Cathedral => (CATHEDRAL_GOODS, CATHEDRAL_LABOUR, CATHEDRAL_COINS),
        };
        Costs {
            goods: goods.to_vec(),
            labour,
            coins,
        }
    }

    /// Whether a work can be begun now.
    ///
    /// # Errors
    /// Returns what is in the way.
    pub fn can_begin(&self, p: Project) -> Result<(), WorksError> {
        if self.crown().is_none() {
            return Err(WorksError::NoCrown);
        }
        if self.works.site.is_some() {
            return Err(WorksError::Busy);
        }
        let lived_in = self.is_players(p.town) && self.towns[p.town].population() > 0;
        if !lived_in || p.work == Work::GreatRoad && p.town == self.seat() {
            return Err(WorksError::NoTown);
        }
        if p.work == Work::GreatRoad && self.to_be_made(p.town).is_none() {
            return Err(WorksError::NoRoad);
        }
        if self.is_done(p) {
            return Err(WorksError::Done);
        }
        if p.work == Work::Cathedral && !self.towns[p.town].has_church() {
            return Err(WorksError::NoChurch);
        }
        let needs = self.costs_of(p).coins;
        if self.towns[self.seat()].treasury() < needs {
            return Err(WorksError::CannotPay { needs });
        }
        Ok(())
    }

    /// Has a work begun. The coins go to those who live where it is.
    ///
    /// # Errors
    /// As [`County::can_begin`]; the state is then unchanged.
    pub fn begin_work(&mut self, p: Project) -> Result<(), WorksError> {
        self.can_begin(p)?;
        let costs = self.costs_of(p);
        let seat = self.seat();
        let left = self.towns[seat].treasury() - costs.coins;
        self.towns[seat].set_treasury(left);
        self.share_treasury(seat);
        self.towns[p.town].gives_out(costs.coins);
        self.works.site = Some(Site {
            project: p,
            goods: costs.goods.into_iter().map(|(g, n)| (g, n, 0)).collect(),
            labour: costs.labour * 1000,
            done: 0,
            since: self.today(),
        });
        self.call_up();
        Ok(())
    }

    /// Gives up the work under way. What goods have come stay in its town, and the coins are gone.
    /// False if there is none.
    pub fn give_up_work(&mut self) -> bool {
        let Some(site) = self.works.site.take() else {
            return false;
        };
        for (good, _, has) in site.goods {
            self.towns[site.project.town].add_stock(good, has);
        }
        // Whoever keeps that town had been promised it. A granary is for everybody.
        if site.project.work != Work::Granary {
            self.slight(site.project.town, 1);
        }
        self.call_up();
        true
    }

    /// Days of one person's work, in thousandths, that the towns do in a day as they are told to.
    fn work_a_day(&self) -> u32 {
        let own = self.share_with(self.seat()).into_iter();
        let of = |k: usize| {
            let hands = u32::from(self.share(k).hands().get());
            self.towns[k].population() * hands
        };
        own.map(of).sum()
    }

    /// How many days a work would take, or still takes if it is the one under way, if no goods are
    /// waited for. None if nobody is to work on it.
    #[must_use]
    pub fn work_days(&self, p: Project) -> Option<u32> {
        let site = self.site().filter(|s| s.project == p);
        let left = site.map_or_else(|| self.costs_of(p).labour * 1000, |s| s.labour - s.done);
        let each = self.work_a_day();
        (each > 0).then(|| left.div_ceil(each).max(1))
    }

    /// How much of a good the towns could send now, with what each is to carry.
    #[must_use]
    pub fn could_send(&self, good: Good) -> u32 {
        let own = self.share_with(self.seat()).into_iter();
        own.map(|k| self.spares(k, good)).sum()
    }

    fn spares(&self, town: usize, good: Good) -> u32 {
        let t = &self.towns[town];
        let (_, keeps) = self.share(town).goods();
        match self.share(town) {
            Share::Nothing => 0,
            _ => t.spare(&t.stock(), good).saturating_sub(keeps),
        }
    }

    /// What is still to be found of a good for the work under way: it has not come, and is not on
    /// its way.
    #[must_use]
    pub fn still_lacks(&self, good: Good) -> u32 {
        let Some(site) = self.site() else { return 0 };
        let sent = self.shipments.iter().filter(|s| s.for_works);
        let sent = sent.map(|s| (s.to, s.good, s.amount));
        let waits = self.waiting.iter().filter(|l| l.for_works);
        let coming = sent.chain(waits.map(|l| (l.to, l.good, l.amount)));
        let coming = coming.filter(|c| (c.0, c.1) == (site.project.town, good));
        site.lacks(good).saturating_sub(coming.map(|c| c.2).sum())
    }

    /// Tells every town how many of its people are away. While goods are waited for all are home.
    pub(super) fn call_up(&mut self) {
        let works = self.site().is_some_and(|s| !s.waits());
        for k in 0..self.towns.len() {
            let own = self.is_players(k);
            let away = if own && works {
                self.share(k).hands()
            } else {
                Permille::ZERO
            };
            let cathedral = own && self.has_work(Work::Cathedral, k);
            self.towns[k].set_works(away, cathedral);
        }
    }

    /// Goods have come to the town of the work they were sent for. Returns those that it has no use
    /// for any more.
    pub(super) fn bring_to_site(&mut self, s: &Shipment) -> u32 {
        let site = self.works.site.as_mut();
        let site = site.filter(|w| s.for_works && w.project.town == s.to);
        site.map_or(s.amount, |w| w.takes(s.good, s.amount))
    }

    /// Each town sends what is wanted most of what it can spare.
    fn send_to_site(&mut self) {
        let Some(site) = self.site() else { return };
        let to = site.project.town;
        let goods: Vec<Good> = site.goods.iter().map(|g| g.0).collect();
        for from in self.share_with(self.seat()) {
            let (most, _) = self.share(from).goods();
            let could = goods.iter().copied().map(|g| {
                let n = self.still_lacks(g).min(self.spares(from, g)).min(most);
                (n, self.still_lacks(g), g)
            });
            let best = could.max_by_key(|(n, lacks, _)| (*n, *lacks));
            let Some((amount, _, good)) = best.filter(|b| b.0 > 0) else {
                continue;
            };
            let goes = from == to || self.away(from, to).is_some();
            if !goes || !self.towns[from].take_stock(good, amount) {
                continue;
            }
            if from == to {
                if let Some(w) = self.works.site.as_mut() {
                    w.takes(good, amount);
                }
                continue;
            }
            self.dispatch(Load {
                from,
                to,
                good,
                amount,
                pays: 0,
                for_works: true,
            });
        }
    }

    /// A day of the great works.
    pub(super) fn work_on_works(&mut self) -> Vec<Wrought> {
        let mut out = Vec::new();
        self.keep_granaries();
        if let Some(p) = self.site().map(|s| s.project) {
            let stands = self.crown().is_some()
                && self.is_players(p.town)
                && self.towns[p.town].population() > 0;
            if !stands {
                self.give_up_work();
                out.push(Wrought::Lost(p));
            }
        }
        let each = self.work_a_day();
        let today = self.today();
        if let Some(s) = self.works.site.as_mut() {
            s.done = s.done.saturating_add(each).min(s.reaches()).max(s.done);
            let (p, is_done) = (s.project, s.done >= s.labour);
            let sends = today.saturating_sub(s.since) % SENDS_EVERY == 1;
            if is_done {
                self.finish(p);
                out.push(Wrought::Finished(p));
            } else if sends {
                self.send_to_site();
            }
        }
        self.call_up();
        out
    }

    fn finish(&mut self, project: Project) {
        if project.work == Work::GreatRoad {
            for k in self.to_be_made(project.town).unwrap_or_default() {
                (self.roads[k].kind, self.roads[k].left) = (RoadKind::GreatRoad, 0);
            }
        } else {
            self.works.built.push(Built { project, grain: 0 });
        }
        self.works.site = None;
    }

    /// Whether a granary has something for towns that are short of food.
    pub(super) fn has_grain(&self) -> bool {
        let mut all = self.works.built.iter();
        all.any(|b| b.grain > 0 && self.is_players(b.project.town))
    }

    /// Granaries take in what their town has too much of, and send some to each town that is short
    /// of food. One that has some on its way waits for that.
    fn keep_granaries(&mut self) {
        for n in 0..self.works.built.len() {
            let Built { project: p, grain } = self.works.built[n];
            if p.work != Work::Granary || !self.is_players(p.town) {
                continue;
            }
            let t = &self.towns[p.town];
            let kept = t.population() * GRANARY_LEAVES_DAYS;
            let over = t.stock().get(Good::Grain).saturating_sub(kept);
            let more = over.min(GRANARY_TAKES).min(GRANARY_HOLDS - grain);
            if more > 0 && self.towns[p.town].take_stock(Good::Grain, more) {
                self.works.built[n].grain += more;
            }
        }
        for to in self.share_with(self.seat()) {
            let sent = self.shipments.iter().map(|s| (s.to, s.good));
            let waits = self.waiting.iter().map(|l| (l.to, l.good));
            let is_coming = sent.chain(waits).any(|(k, g)| k == to && g.is_food());
            if self.towns[to].population() == 0 || !self.is_hungry(to) || is_coming {
                continue;
            }
            let full = (0..self.works.built.len()).filter_map(|n| {
                let Built { project: p, grain } = self.works.built[n];
                let own = grain > 0 && self.is_players(p.town);
                Some((self.away(p.town, to).filter(|_| own)?, n))
            });
            let Some((_, n)) = full.min() else { continue };
            let from = self.works.built[n].project.town;
            let asks = self.towns[to].population() * GRANARY_SENDS_DAYS;
            let amount = asks.min(self.works.built[n].grain);
            self.works.built[n].grain -= amount;
            self.towns[from].add_stock(Good::Grain, amount);
            if from != to {
                self.haul(from, to, Good::Grain, amount);
            }
        }
    }

    /// What a town thinks of the works there are, and of what it carries of the next.
    pub(super) fn for_works(&self, town: usize) -> i32 {
        let load = match self.share(town) {
            _ if self.site().is_none() => 0,
            Share::Nothing => 0,
            Share::Fair => -FOR_FAIR,
            Share::Heavy => -FOR_HEAVY,
        };
        let is_for = self.site().is_some_and(|s| s.project.town == town);
        let of = |work: Work, all: i32, own: i32| {
            let of = self.works.built.iter().map(|b| b.project);
            let mut of = of.filter(|p| p.work == work && self.is_players(p.town));
            let any = of.next().map_or(0, |_| all);
            any + if self.has_work(work, town) { own } else { 0 }
        };
        load + if is_for { FOR_THEIRS } else { 0 }
            + of(Work::Granary, FOR_GRANARY, FOR_OWN)
            + of(Work::Cathedral, FOR_CATHEDRAL, FOR_OWN)
    }
}

impl StateHash for Project {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(self.work as u8);
        h.write_u64(self.town as u64);
    }
}

impl StateHash for Works {
    fn hash_into(&self, h: &mut Fnv) {
        if let Some(s) = &self.site {
            s.project.hash_into(h);
            for (good, needs, has) in &s.goods {
                h.write_u8(*good as u8);
                h.write_u32(*needs);
                h.write_u32(*has);
            }
            h.write_u32(s.labour);
            h.write_u32(s.done);
            h.write_u64(s.since);
        }
        for b in &self.built {
            b.project.hash_into(h);
            h.write_u32(b.grain);
        }
        for (town, share) in &self.shares {
            h.write_u64(*town as u64);
            h.write_u8(*share as u8);
        }
    }
}

#[cfg(test)]
mod tests;
