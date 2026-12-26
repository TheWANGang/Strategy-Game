//! How goods get from village to village: by the quickest way there is, over roads and
//! [lanes](super::lanes), and no more in a day than the way carries. What does not fit takes the
//! next quickest, if that is not much longer. The rest waits in the village that sends it, first
//! come first served, and goes on the next days.
//!
//! Merchants carry their own goods, and never so many that a road could not take them.

use serde::{Deserialize, Serialize};

use super::Good;
use super::county::{County, Shipment};
use super::lanes::Aboard;
use super::roads::{BOAT_CARRIES, BOAT_LOADS_DAYS, NO_LONGER_THAN, Road, RoadKind};
use crate::ecs::{Fnv, StateHash};

/// Nobody looks further ahead than this for when goods would be there (days).
const LOOKS_AHEAD: u32 = 400;

/// Goods that wait for room on the road.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Load {
    /// The numbers of the villages, as for a [`Shipment`]. They are still in the first.
    pub from: usize,
    pub to: usize,
    pub good: Good,
    pub amount: u32,
    /// What a neighbour has put by for all of it.
    pub pays: u32,
    /// It is for a great work and not for the village ([`super::works`]).
    #[serde(default)]
    pub for_works: bool,
}

impl Load {
    /// Takes `n` off it, with their share of what it pays.
    fn split(&mut self, n: u32) -> Self {
        let n = n.min(self.amount);
        let share = u64::from(self.pays) * u64::from(n) / u64::from(self.amount.max(1));
        let pays = u32::try_from(share).unwrap_or(self.pays);
        self.amount -= n;
        self.pays -= pays;
        Self {
            amount: n,
            pays,
            ..*self
        }
    }

    pub(super) fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.from as u64);
        h.write_u64(self.to as u64);
        h.write_u8(self.good as u8);
        h.write_u32(self.amount);
        h.write_u32(self.pays);
        self.for_works.hash_into(h);
    }
}

/// A village that has been reached, how long the way to it is, and the road and the village it was
/// come to by.
type Reached = (usize, u32, Option<(usize, usize)>);

/// The quickest way from one village to another, as the numbers of the roads on it, and how long it
/// is as metres of track. Of ways that are as quick, always the same one.
fn quickest(roads: &[Road], from: usize, to: usize) -> Option<(Vec<usize>, u32)> {
    quickest_by(roads, from, to, |r, _| r.is_open())
}

/// The same, over those roads that `may` be taken from a village.
pub(super) fn quickest_by(
    roads: &[Road],
    from: usize,
    to: usize,
    may: impl Fn(&Road, usize) -> bool,
) -> Option<(Vec<usize>, u32)> {
    let mut far: Vec<Reached> = vec![(from, 0, None)];
    let mut done: Vec<usize> = Vec::new();
    loop {
        let open = far.iter().filter(|f| !done.contains(&f.0));
        let &(at, metres, _) = open.min_by_key(|f| (f.1, f.0))?;
        if at == to {
            break;
        }
        done.push(at);
        for (k, r) in roads.iter().enumerate() {
            let Some(next) = r.other_end(at).filter(|_| may(r, at)) else {
                continue;
            };
            let there = metres.saturating_add(r.as_track());
            match far.iter_mut().find(|f| f.0 == next) {
                Some(f) if there < f.1 => *f = (next, there, Some((k, at))),
                Some(_) => {}
                None => far.push((next, there, Some((k, at)))),
            }
        }
    }
    let of = |town: usize| far.iter().find(|f| f.0 == town);
    let metres = of(to)?.1;
    let (mut way, mut at) = (Vec::new(), to);
    while let Some((road, before)) = of(at)?.2 {
        way.push(road);
        at = before;
    }
    way.reverse();
    Some((way, metres))
}

/// Finds room for `amount` goods today: on the quickest way, and what is too much for that on the
/// next, unless that is far longer.
fn spread(roads: &mut [Road], from: usize, to: usize, amount: u32) -> Vec<Part> {
    let mut parts = Vec::new();
    let Some((_, best)) = quickest(roads, from, to).filter(|_| from != to) else {
        return parts;
    };
    let mut left = amount;
    while left > 0 {
        let way = quickest_by(roads, from, to, |r, at| r.is_open() && r.takes_from(at));
        let Some((way, metres)) = way else { break };
        if metres > best.saturating_mul(NO_LONGER_THAN) {
            break;
        }
        let Some(part) = book(roads, from, way, left) else {
            break;
        };
        left -= part.amount;
        parts.push(part);
    }
    parts
}

/// Goods that set out together by one way.
struct Part {
    amount: u32,
    way: Vec<usize>,
    /// Until they are there.
    days: u32,
    aboard: Vec<Aboard>,
}

/// Takes the room for as many of `amount` goods as a way has today, in one boat on each lane.
/// None if a boat on it would be gone before they are at the dock.
fn book(roads: &mut [Road], from: usize, way: Vec<usize>, amount: u32) -> Option<Part> {
    let (mut at, mut n) = (from, amount);
    // The day on which they are at the last dock, and how far they have come from there.
    let (mut days, mut metres) = (0, 0u32);
    let mut boats = Vec::new();
    for &k in &way {
        let r = &roads[k];
        if r.kind == RoadKind::Lane {
            let there = days + metres.div_ceil(super::county::METRES_A_DAY);
            let boat = r.boat_for(at, there)?;
            let b = r.fleet()[boat];
            let sails = if b.waits > 0 {
                b.waits
            } else {
                there + BOAT_LOADS_DAYS
            };
            n = n.min(BOAT_CARRIES - b.load);
            boats.push((
                Aboard {
                    lane: k,
                    boat,
                    trip: b.trips,
                },
                sails,
            ));
            (days, metres) = (sails + r.at_sea(), 0);
        } else {
            n = n.min(r.room());
            metres = metres.saturating_add(r.as_track());
        }
        at = r.other_end(at)?;
    }
    if n == 0 {
        return None;
    }
    for &k in &way {
        if roads[k].kind != RoadKind::Lane {
            roads[k].used += n;
        }
    }
    for (a, sails) in &boats {
        let b = &mut roads[a.lane].fleet[a.boat];
        b.waits = *sails;
        b.load += n;
    }
    Some(Part {
        amount: n,
        way,
        days: (days + metres.div_ceil(super::county::METRES_A_DAY)).max(1),
        aboard: boats.into_iter().map(|b| b.0).collect(),
    })
}

/// Has boats come for what is left behind.
fn call_boats(roads: &mut [Road], from: usize, to: usize, goods: u32) {
    let (way, _) = quickest(roads, from, to).unwrap_or_default();
    let mut at = from;
    for k in way {
        if roads[k].kind == RoadKind::Lane {
            roads[k].call_boats(at, goods);
        }
        at = roads[k].other_end(at).unwrap_or(at);
    }
}

fn next_morning(roads: &mut [Road]) {
    for r in roads {
        r.used = 0;
        r.sail();
    }
}

/// Lets as much of what waits go as the roads and boats still take today. Returns what goes, and
/// how. Loads of which nothing is left stay where they were.
fn let_go(roads: &mut [Road], waiting: &mut [Load]) -> Vec<(Load, Part)> {
    let mut gone = Vec::new();
    for load in waiting.iter_mut() {
        for part in spread(roads, load.from, load.to, load.amount) {
            gone.push((load.split(part.amount), part));
        }
        if load.amount > 0 {
            call_boats(roads, load.from, load.to, load.amount);
        }
    }
    gone
}

const fn days_over(metres: u32) -> u32 {
    let days = metres.div_ceil(super::county::METRES_A_DAY);
    if days == 0 { 1 } else { days }
}

impl County {
    /// The villages on the quickest way from one to another, both included, and how long it is in
    /// metres.
    #[must_use]
    pub fn way(&self, from: usize, to: usize) -> Option<(Vec<usize>, u32)> {
        let (roads, _) = quickest(&self.roads, from, to)?;
        let (mut towns, mut metres) = (vec![from], 0u32);
        for k in roads {
            let r = self.roads.get(k)?;
            towns.push(r.other_end(*towns.last()?)?);
            metres = metres.saturating_add(r.metres);
        }
        Some((towns, metres))
    }

    /// The roads and lanes on that way, by their numbers in [`County::roads`].
    #[must_use]
    pub fn way_by(&self, from: usize, to: usize) -> Option<Vec<usize>> {
        quickest(&self.roads, from, to).map(|w| w.0)
    }

    /// How far one village is from another by what the way takes, as metres of track.
    #[must_use]
    pub fn away(&self, from: usize, to: usize) -> Option<u32> {
        quickest(&self.roads, from, to).map(|w| w.1)
    }

    /// Days that goods are on their way from one village to another, once they have left.
    #[must_use]
    pub fn days(&self, from: usize, to: usize) -> Option<u32> {
        self.away(from, to).map(days_over)
    }

    /// How much can go from one village to another in a day, one with another, if nothing else is
    /// on the roads.
    #[must_use]
    pub fn carries(&self, from: usize, to: usize) -> Option<u32> {
        let mut roads = self.roads.clone();
        for r in &mut roads {
            r.used = 0;
        }
        let best = self.away(from, to)?;
        let mut all = 0;
        while let Some((way, metres)) =
            quickest_by(&roads, from, to, |r, _| r.is_open() && r.room() > 0)
        {
            let n = way.iter().map(|k| roads[*k].room()).min().unwrap_or(0);
            if n == 0 || metres > best.saturating_mul(NO_LONGER_THAN) {
                break;
            }
            for k in &way {
                roads[*k].used += n;
            }
            all += n;
        }
        Some(all)
    }

    /// How much more can go from one village to another today.
    pub(super) fn room_today(&self, from: usize, to: usize) -> Option<u32> {
        self.away(from, to)?;
        let parts = spread(&mut self.roads.clone(), from, to, u32::MAX);
        Some(parts.iter().map(|p| p.amount).sum())
    }

    /// There are more goods to go than there was room for today.
    pub(super) fn call_boats(&mut self, from: usize, to: usize) {
        call_boats(&mut self.roads, from, to, 1);
    }

    /// Days until all of `amount` would be there if it was sent now, with what has to wait.
    /// Nothing if there is no way, or it would take more than a year or so.
    #[must_use]
    pub fn days_for(&self, from: usize, to: usize, amount: u32) -> Option<u32> {
        self.away(from, to)?;
        let (mut roads, mut waiting) = (self.roads.clone(), self.waiting.clone());
        waiting.push(Load {
            from,
            to,
            good: Good::Grain,
            amount,
            pays: 0,
            for_works: false,
        });
        let mut there = 0;
        for day in 0..LOOKS_AHEAD {
            let was = waiting.last().map_or(0, |l| l.amount);
            let gone = let_go(&mut roads, &mut waiting);
            let left = waiting.last().map_or(0, |l| l.amount);
            // What went of the last is at the end of all that went.
            let mut n = was - left;
            for (l, part) in gone.iter().rev() {
                if n == 0 {
                    break;
                }
                n = n.saturating_sub(l.amount);
                there = there.max(day + part.days);
            }
            if left == 0 {
                return Some(there);
            }
            next_morning(&mut roads);
        }
        None
    }

    /// What waits for room on the road, the longest first.
    #[must_use]
    pub fn waiting(&self) -> &[Load] {
        &self.waiting
    }

    /// Puts goods that were taken out of a village's stock on their way, or as many as there is
    /// room for today.
    pub(super) fn dispatch(&mut self, load: Load) {
        let same = |l: &&mut Load| {
            let of = |l: &Load| (l.from, l.to, l.good, l.for_works);
            of(l) == of(&load)
        };
        match self.waiting.last_mut().filter(same) {
            Some(last) => {
                last.amount += load.amount;
                last.pays += load.pays;
            }
            None => self.waiting.push(load),
        }
        self.load_up();
    }

    /// The roads are free again in the morning, and the boats are a day further.
    pub(super) fn new_day_on_roads(&mut self) {
        next_morning(&mut self.roads);
        self.load_up();
    }

    fn load_up(&mut self) {
        let gone = let_go(&mut self.roads, &mut self.waiting);
        self.waiting.retain(|l| l.amount > 0);
        for (l, part) in gone {
            self.shipments.push(Shipment {
                from: l.from,
                to: l.to,
                good: l.good,
                amount: l.amount,
                days: part.days,
                left: part.days,
                pays: l.pays,
                way: part.way,
                aboard: part.aboard,
                for_works: l.for_works,
            });
        }
    }

    /// The player thinks better of something that still waits in one of their villages. It goes
    /// back to the stock. Whether there was such a load.
    pub fn call_off(&mut self, load: usize) -> bool {
        let theirs = self
            .waiting
            .get(load)
            .is_some_and(|l| self.is_players(l.from));
        if theirs {
            let l = self.waiting.remove(load);
            self.unload(l);
        }
        theirs
    }

    /// A village is no longer the player's, or is again: what waits to go to it or from it stays.
    pub(super) fn call_all_off(&mut self, town: usize) {
        let all = std::mem::take(&mut self.waiting);
        let (off, on): (Vec<Load>, _) = all
            .into_iter()
            .partition(|l| l.from == town || l.to == town);
        self.waiting = on;
        for l in off {
            self.unload(l);
        }
    }

    fn unload(&mut self, l: Load) {
        self.towns[l.from].add_stock(l.good, l.amount);
        if l.pays > 0 {
            self.towns[l.to].trades_with_merchant(l.pays, 0);
            self.share_treasury(l.to);
        }
    }
}

#[cfg(test)]
pub(in crate::town) mod tests;
