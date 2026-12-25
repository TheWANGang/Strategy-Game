//! How goods get from village to village: by the quickest way there is, over roads and
//! [lanes](super::lanes), and no more in a day than the way carries. What does not fit takes the
//! next quickest, if that is not much longer. The rest waits in the village that sends it, first
//! come first served, and goes on the next days.
//!
//! Merchants carry their own goods, and never so many that a road could not take them.

use super::Good;
use super::county::{County, Shipment};
use super::roads::{NO_LONGER_THAN, Road};
use crate::ecs::Fnv;

/// Nobody looks further ahead than this for when goods would be there (days).
const LOOKS_AHEAD: u32 = 400;

/// Goods that wait for room on the road.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Load {
    /// The numbers of the villages, as for a [`Shipment`]. They are still in the first.
    pub from: usize,
    pub to: usize,
    pub good: Good,
    pub amount: u32,
    /// What a neighbour has put by for all of it.
    pub pays: u32,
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
    }
}

/// A village that has been reached, how long the way to it is, and the road and the village it was
/// come to by.
type Reached = (usize, u32, Option<(usize, usize)>);

/// The quickest way from one village to another, as the numbers of the roads on it, and how long it
/// is as metres of track. Of ways that are as quick, always the same one.
fn quickest(roads: &[Road], from: usize, to: usize) -> Option<(Vec<usize>, u32)> {
    quickest_by(roads, from, to, Road::is_open)
}

/// The same, over those roads that `may` be taken.
fn quickest_by(
    roads: &[Road],
    from: usize,
    to: usize,
    may: impl Fn(&Road) -> bool,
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
            let Some(next) = r.other_end(at).filter(|_| may(r)) else {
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
/// next, unless that is far longer. Returns how many go by which roads, and how long each way is
/// as metres of track.
fn spread(roads: &mut [Road], from: usize, to: usize, amount: u32) -> Vec<(u32, Vec<usize>, u32)> {
    let mut parts = Vec::new();
    let Some((_, best)) = quickest(roads, from, to).filter(|_| from != to) else {
        return parts;
    };
    let mut left = amount;
    while left > 0 {
        let way = quickest_by(roads, from, to, |r| r.is_open() && r.room() > 0);
        let Some((way, metres)) = way else { break };
        if metres > best.saturating_mul(NO_LONGER_THAN) {
            break;
        }
        let room = way.iter().map(|k| roads[*k].room()).min().unwrap_or(0);
        let n = room.min(left);
        if n == 0 {
            break;
        }
        for k in &way {
            roads[*k].used += n;
        }
        left -= n;
        parts.push((n, way, metres));
    }
    parts
}

/// Lets as much of what waits go as the roads still carry today. Returns what goes, by which roads
/// and how far. Loads of which nothing is left stay where they were.
fn let_go(roads: &mut [Road], waiting: &mut [Load]) -> Vec<(Load, Vec<usize>, u32)> {
    let mut gone = Vec::new();
    for load in waiting.iter_mut() {
        for (n, way, metres) in spread(roads, load.from, load.to, load.amount) {
            gone.push((load.split(n), way, metres));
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

    /// How much can go from one village to another in a day, if nothing else is on the roads.
    #[must_use]
    pub fn carries(&self, from: usize, to: usize) -> Option<u32> {
        let mut roads = self.roads.clone();
        for r in &mut roads {
            r.used = 0;
        }
        self.away(from, to)?;
        let parts = spread(&mut roads, from, to, u32::MAX);
        Some(parts.iter().map(|p| p.0).sum())
    }

    /// How much more can go from one village to another today.
    pub(super) fn room_today(&self, from: usize, to: usize) -> Option<u32> {
        self.away(from, to)?;
        let parts = spread(&mut self.roads.clone(), from, to, u32::MAX);
        Some(parts.iter().map(|p| p.0).sum())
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
        });
        let mut there = 0;
        for day in 0..LOOKS_AHEAD {
            let was = waiting.last().map_or(0, |l| l.amount);
            let gone = let_go(&mut roads, &mut waiting);
            let left = waiting.last().map_or(0, |l| l.amount);
            // What went of the last is at the end of all that went.
            let mut n = was - left;
            for (l, _, metres) in gone.iter().rev() {
                if n == 0 {
                    break;
                }
                n = n.saturating_sub(l.amount);
                there = there.max(day + days_over(*metres));
            }
            if left == 0 {
                return Some(there);
            }
            for r in &mut roads {
                r.used = 0;
            }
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
        let same = |l: &&mut Load| (l.from, l.to, l.good) == (load.from, load.to, load.good);
        match self.waiting.last_mut().filter(same) {
            Some(last) => {
                last.amount += load.amount;
                last.pays += load.pays;
            }
            None => self.waiting.push(load),
        }
        self.load_up();
    }

    /// The roads are free again in the morning.
    pub(super) fn new_day_on_roads(&mut self) {
        for r in &mut self.roads {
            r.used = 0;
        }
        self.load_up();
    }

    fn load_up(&mut self) {
        let gone = let_go(&mut self.roads, &mut self.waiting);
        self.waiting.retain(|l| l.amount > 0);
        for (l, way, metres) in gone {
            let days = days_over(metres);
            self.shipments.push(Shipment {
                from: l.from,
                to: l.to,
                good: l.good,
                amount: l.amount,
                days,
                left: days,
                pays: l.pays,
                way,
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
