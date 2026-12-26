//! Boats that carry goods between the docks of two villages. Where each is, and what it has aboard,
//! is up to the rules (`sim::town::lanes`): here it is only drawn. A boat goes by the days of the
//! game and not by the clock, so it is the same in real time and in turns: it stands still when
//! the days do. It has the hull and sail of the fishing boats (boats.rs).

use std::f64::consts::PI;
use std::rc::Rc;

use glam::{DVec2, DVec3};

use super::boats::{HOIST_S, Now, Rig, SEEN_PX_M, smooth};
use super::citizens::{Crowd, mix};
use super::config::FloatingOrigin;
use super::river_level::GroundHeights;
use super::ships::ShipInst;
use crate::waters::{Waters, dotted};

/// Drawn size over true size: that of the boats that fish. These are the small ones to begin with.
const SIZE: f64 = 2.0;
/// They sail no slower and no faster than this (m/s, as drawn), and else cross in `CROSSING_S`.
const SPEED: [f64; 2] = [6.0, 24.0];
const CROSSING_S: f64 = 120.0;
/// From the middle of a landing stage to that of a boat beside it, and from its head to that of a
/// boat lying across it (m).
const BESIDE_M: f64 = 6.5;
const ACROSS_M: f64 = 5.0;
/// Or further off its head, where the beach goes further out than the stage (m).
const OFF_BEACH_M: [f64; 6] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0];
/// How far from the middle of the stage it may lie, as the stage goes (m).
const SLID_M: [f64; 3] = [2.0, 8.0, 14.0];
/// It comes in and goes out by one bend, as gentle as there is room for (its radius, m), at this
/// pace (m/s), which is to or from a place on its way about so far off (m).
const BENDS_M: [f64; 7] = [70.0, 52.0, 40.0, 30.0, 23.0, 17.0, 12.0];
const BEND_SPEED: f64 = 4.5;
const BY_M: [f64; 5] = [220.0, 300.0, 150.0, 90.0, 60.0];
/// To get to the pace of the bend or stop from it, and to that of the open water or back (s).
const EASE_S: [f64; 2] = [6.0, 12.0];
/// Boats that sail together set out one after the other, by this part of a day.
const APART_DAYS: f64 = 0.2;
/// Boats at one dock lie side by side, so far apart (m), and are in line again so far out (m).
const RAFT_M: f64 = 11.0;
const RAFT_AFTER_M: f64 = 160.0;
/// Boats that meet begin to give way this far from each other, and by so much each (m).
const MEETS_M: f64 = 260.0;
const GIVES_WAY_M: f64 = 25.0;
/// It casts off when its sail is half up (s).
const CAST_OFF_S: f64 = HOIST_S * 0.5;
/// To the bank of a river (m), and half its length, over which it turns (m).
const ROOM_M: f64 = 5.0;
const HALF_M: f64 = 8.0;
/// It has all of its wake this far from the dock (m).
const WAKE_AFTER_M: f64 = 120.0;
/// They keep this far to starboard (m), so that two can pass, but for this much of the way at
/// either end.
const ASIDE_M: f64 = 15.0;
const ASIDE_AFTER_M: f64 = 90.0;
/// It does so only where there is as much water again beyond (m), looked at every so often (m).
const ASIDE_ROOM_M: f64 = 20.0;
const ASIDE_EACH_M: f64 = 10.0;
/// From one point of a course to the next, as it is drawn (m).
const POINTS_M: f64 = 5.0;

/// What a boat lies by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mooring {
    /// A dock, or a place for one: its settlement and parcel.
    Dock(usize, usize),
    /// A shore where nobody lives yet: the middle of the dock there would be, and which way that goes.
    Shore(DVec2, f64),
}

impl Mooring {
    fn seed(self) -> usize {
        match self {
            Self::Dock(settlement, _) => settlement,
            Self::Shore(at, _) => at.x.abs() as usize,
        }
    }
}

/// A boat as the rules have it.
#[derive(Debug, Clone, PartialEq)]
pub struct Voyage {
    /// The dock it lies at or has sailed from, 0 or 1.
    pub from: usize,
    /// What part of the way it has come, and how many days that takes in all. None in a dock.
    pub gone: Option<(f64, u32)>,
    /// The goods or people aboard, to be read on the map.
    pub aboard: Option<String>,
    /// How many settlers there are aboard, with the two who sail it.
    pub settlers: u32,
}

/// The boats between two docks, as told by the game each frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Ferry {
    pub docks: [Mooring; 2],
    pub boats: Vec<Voyage>,
}

/// How a boat goes from a berth out to the lane: one bend and then straight.
#[derive(Clone, Debug)]
struct Out {
    line: Vec<DVec2>,
    /// How much of it the bend is (m), and which point of the lane it comes to.
    bend: f64,
    joins: usize,
    /// The radius of the bend (m).
    r: f64,
    /// At how many places its stem, middle or stern would be aground.
    aground: usize,
}

impl Out {
    fn new(at: DVec2, ahead: DVec2, r: f64, left: f64, lane: &[DVec2], joins: usize, floats: &impl Fn(DVec2, f64) -> bool) -> Option<Self> {
        const STEP: f64 = 0.05;
        let to = lane[joins];
        // Its own half length straight on, so that it lies still in line.
        let from = at + ahead * HALF_M;
        let middle = from + ahead.perp() * r * left;
        let on = |k: u32| {
            let a = DVec2::from_angle(f64::from(k) * STEP * left);
            (middle + a.rotate(from - middle), a.rotate(ahead))
        };
        // Round until it heads for the lane.
        let n = (0..(PI * 1.5 / STEP) as u32).find(|k| {
            let ((p, way), (q, next)) = (on(*k), on(k + 1));
            let side = |p: DVec2, way: DVec2| way.perp_dot(to - p) * left;
            way.dot(to - p) > 0.0 && (side(p, way) >= 0.0 && side(q, next) < 0.0 || side(p, way).abs() < 1e-6)
        })?;
        let mut line: Vec<DVec2> = std::iter::once(at).chain((0..=n).map(|k| on(k).0)).collect();
        line.push(to);
        let hull = dotted(&line).windows(2).flat_map(|w| {
            let ahead = (w[1] - w[0]).normalize_or_zero() * HALF_M;
            // Well clear of the land once it is on its way.
            let aside = if w[0].distance(at) > 60.0 { ahead.perp() * 2.0 } else { DVec2::ZERO };
            [w[0] - ahead, w[0], w[0] + ahead, w[0] + aside, w[0] - aside]
        }).filter(|p| !floats(*p, 0.0)).count();
        Some(Self { line, bend: HALF_M + f64::from(n) * STEP * r, joins, r, aground: hull })
    }

    /// The best there is: afloat above all, and then as gentle as can be.
    fn best(at: DVec2, ahead: DVec2, lane: &[DVec2], floats: &impl Fn(DVec2, f64) -> bool) -> Option<Self> {
        let far = |m: f64| lane.iter().position(|p| p.distance(at) >= m).unwrap_or(lane.len() - 1);
        let all = BENDS_M.iter().flat_map(|r| BY_M.iter().flat_map(move |m| [1.0, -1.0].map(|left| (*r, *m, left))));
        // The way round that is shorter, of those that are as good.
        let found = all.filter_map(|(r, m, left)| Some((r, Self::new(at, ahead, r, left, lane, far(m), floats)?)));
        found.min_by_key(|(r, o)| (o.aground, (-r) as i64, o.bend as i64)).map(|f| f.1)
    }
}

/// Where a boat lies by a landing stage, and how it comes and goes: it lines up with its berth in
/// one bend, and leaves the way it is heading. So it never has to turn on the spot or go astern.
#[derive(Clone, Debug)]
pub struct Berth {
    at: DVec2,
    ahead: DVec2,
    /// Away from the stage: other boats lie on that side of it.
    off: DVec2,
    /// The way it goes out by, and the one it comes in by, from its end.
    out: Out,
    back: Out,
}

impl Berth {
    /// The water off the head of a stage.
    pub fn head((at, yaw, long): (DVec2, f64, f64)) -> DVec2 {
        at + DVec2::from_angle(yaw) * (long * 0.5 + ACROSS_M)
    }

    /// By a stage (its middle, which way it goes, and how long it is): beside it or across its head.
    /// `lane`: from there. `floats` says where a boat floats, with so much room to the bank.
    pub fn by((at, yaw, long): (DVec2, f64, f64), lane: &[DVec2], floats: impl Fn(DVec2, f64) -> bool) -> Option<Self> {
        if lane.is_empty() {
            return None;
        }
        let along = DVec2::from_angle(yaw);
        let beside = [along.perp(), -along.perp()].into_iter().flat_map(|off| SLID_M.map(|m| (at + off * BESIDE_M + along * m, along, off, 0.0)));
        let across = OFF_BEACH_M.map(|m| (at + along * (long * 0.5 + ACROSS_M + m), along.perp(), along, m));
        let all = beside.chain(across).flat_map(|(p, ahead, off, m)| [(p, ahead, off, m), (p, -ahead, off, m)]);
        let laid = all.filter_map(|(at, ahead, off, m)| Some((m, Self { at, ahead, off, out: Out::best(at, ahead, lane, &floats)?, back: Out::best(at, -ahead, lane, &floats)? })));
        // Afloat, by the stage if it can be, the gentlest, and to turn a little each time is better than to turn right round once.
        laid.min_by_key(|(m, b)| (b.out.aground + b.back.aground, *m as i64, -(b.out.r.min(b.back.r)) as i64, b.out.bend.max(b.back.bend) as i64)).map(|l| l.1)
    }
}

/// From one dock to the other: the points and how far along each is, and where the first bend ends
/// and the last begins.
#[derive(Clone, Debug)]
pub struct Way {
    line: Vec<DVec2>,
    at: Vec<f64>,
    bends: [f64; 2],
    /// How far to starboard it keeps, every `ASIDE_EACH_M` (m).
    aside: Vec<f64>,
    /// Which way the boats beside it lie at either end.
    off: [DVec2; 2],
    /// To be drawn: a point every `POINTS_M`.
    points: Rc<[DVec2]>,
}

/// The ways there and back between two berths, by a lane from the first to the second. Each is as
/// `Berth::by` gives it for the lane from there.
pub fn ways([a, b]: [Berth; 2], lane: &[DVec2], floats: impl Fn(DVec2, f64) -> bool) -> [Way; 2] {
    let back: Vec<DVec2> = lane.iter().rev().copied().collect();
    let ways = [Way::new(&a, &b, lane, &floats), Way::new(&b, &a, &back, &floats)];
    for w in &ways {
        let ashore: Vec<u32> = (0..(w.long() / 10.0) as u32).map(|k| k * 10).filter(|m| !floats(w.sail(f64::from(*m)).0, 0.0)).collect();
        log::info!("cdlod cargo boats: a way of {:.0} m, ashore after {ashore:?} m", w.long());
    }
    ways
}

impl Way {
    fn new(from: &Berth, to: &Berth, lane: &[DVec2], floats: &impl Fn(DVec2, f64) -> bool) -> Self {
        let (out, back) = (&from.out, &to.back);
        let bend = |o: &Out| o.line[..o.line.len() - 1].to_vec();
        let (first, mut last) = (bend(out), bend(back));
        last.reverse();
        // Between the bends, by the lane where they do not already pass each other on it.
        let end = lane.len() - 1 - back.joins;
        let by = if out.joins <= end { &lane[out.joins..=end] } else { &[] };
        let open = [&first[first.len() - 1..], by, &last[..1]].concat();
        let open = Waters::course(&open, ROOM_M, 1, floats);
        let mut line = [&first[..], &open[1..], &last[1..]].concat();
        line.dedup_by(|a, b| a.distance(*b) < 0.1);
        let mut at = vec![0.0];
        for w in line.windows(2) {
            at.push(at[at.len() - 1] + w[0].distance(w[1]));
        }
        let bends = [out.bend, at[at.len() - 1] - back.bend];
        let mut way = Self { line, at, bends, aside: Vec::new(), off: [from.off, to.off], points: Rc::default() };
        let n = (way.long() / ASIDE_EACH_M) as usize + 2;
        let clear: Vec<bool> = (0..n).map(|k| {
            let (p, ahead) = way.sail(k as f64 * ASIDE_EACH_M);
            [0.5, 1.0].iter().all(|m| floats(p + ahead.perp() * (ASIDE_M + ASIDE_ROOM_M) * *m, 0.0))
        }).collect();
        // It goes over to that side and back little by little.
        let near = |k: usize| clear.iter().enumerate().filter(|c| !c.1).map(|c| c.0.abs_diff(k)).min().unwrap_or(n);
        way.aside = (0..n).map(|k| ASIDE_M * smooth((near(k) as f64 * ASIDE_EACH_M - 20.0) / ASIDE_AFTER_M)).collect();
        way.points = (0..=(way.long() / POINTS_M) as u32).map(|n| way.sail(f64::from(n) * POINTS_M).0).collect();
        way
    }

    fn long(&self) -> f64 {
        self.at[self.at.len() - 1]
    }

    fn on(&self, s: f64) -> DVec2 {
        let k = self.at.partition_point(|l| *l <= s).clamp(1, self.line.len() - 1);
        let t = (s - self.at[k - 1]) / (self.at[k] - self.at[k - 1]).max(1e-9);
        self.line[k - 1].lerp(self.line[k], t.clamp(0.0, 1.0))
    }

    /// Place and heading so far along, on the side it keeps to.
    fn sail(&self, s: f64) -> (DVec2, DVec2) {
        let half = HALF_M.min(s).min(self.long() - s).max(1.0);
        let (a, b) = (self.on((s - half).max(0.0)), self.on((s + half).min(self.long())));
        let ahead = (b - a).normalize_or(DVec2::X);
        let k = (s / ASIDE_EACH_M).max(0.0);
        let aside = |n: usize| self.aside.get(n).copied().unwrap_or(0.0);
        let aside = aside(k as usize) + (aside(k as usize + 1) - aside(k as usize)) * k.fract();
        (self.on(s) + ahead.perp() * aside * smooth((s - self.bends[0]).min(self.bends[1] - s) / ASIDE_AFTER_M), ahead)
    }

    /// How fast it goes on the open water, and each stretch of the way: how long it takes, and the
    /// speeds it begins and ends with.
    fn pace(&self) -> (f64, [(f64, f64, f64); 7]) {
        let ([stop, ease], slow) = (EASE_S, BEND_SPEED);
        let open = self.bends[1] - self.bends[0];
        let speed = (open / CROSSING_S).clamp(SPEED[0], SPEED[1]).min(open / ease - slow).max(slow);
        // What is left of a bend at an even pace, and of the open water.
        let bend = |m: f64| (m / slow - stop * 0.5).max(0.0);
        let even = (open - (speed + slow) * ease).max(0.0) / speed;
        let stretches = [
            (stop, 0.0, slow),
            (bend(self.bends[0]), slow, slow),
            (ease, slow, speed),
            (even, speed, speed),
            (ease, speed, slow),
            (bend(self.long() - self.bends[1]), slow, slow),
            (stop, slow, 0.0),
        ];
        (speed, stretches)
    }

    /// How long it takes from dock to dock.
    fn takes_s(&self) -> f64 {
        self.pace().1.iter().map(|s| s.0).sum()
    }

    /// When it has slowed down for the last bend.
    fn slow_s(&self) -> f64 {
        self.pace().1[..5].iter().map(|s| s.0).sum()
    }

    /// How far along it a boat is after so long, and what part of its full speed it has.
    fn gone(&self, t: f64) -> (f64, f64) {
        let (speed, all) = self.pace();
        let (mut s, mut left, mut v) = (0.0, t.max(0.0), 0.0);
        for (long, from, to) in all {
            let on = left.min(long);
            v = from + (to - from) * if long > 0.0 { on / long } else { 1.0 };
            s += (from + v) * 0.5 * on;
            left -= on;
            if left <= 0.0 {
                break;
            }
        }
        (s.min(self.long()), if left > 0.0 { 0.0 } else { v / speed })
    }
}

struct Course {
    ferry: Ferry,
    /// There and back. None if there is no way.
    ways: Option<[Way; 2]>,
}

#[derive(Default)]
pub struct CargoBoats {
    courses: Vec<Course>,
}

impl CargoBoats {
    /// Says what boats there are and where, every frame. `way` finds the ways between two docks,
    /// once for each two.
    pub fn set(&mut self, all: &[Ferry], mut way: impl FnMut([Mooring; 2]) -> Option<[Way; 2]>) {
        let mut before = std::mem::take(&mut self.courses);
        for ferry in all {
            let known = before.iter().position(|c| c.ferry.docks == ferry.docks);
            let ways = known.map_or_else(|| way(ferry.docks), |k| before.swap_remove(k).ways);
            self.courses.push(Course { ferry: ferry.clone(), ways });
        }
    }

    fn boats(&self) -> impl Iterator<Item = (&Course, usize)> {
        self.courses.iter().filter(|c| c.ways.is_some()).flat_map(|c| (0..c.ferry.boats.len()).map(move |k| (c, k)))
    }

    /// The course each boat is on that sails or is about to, to be drawn: a point every so many metres, and how many of them
    /// it has passed.
    pub fn courses(&self) -> Vec<(Rc<[DVec2]>, usize)> {
        let of = |(c, k): (&Course, usize)| {
            let v = &c.ferry.boats[k];
            if v.gone.is_none() && v.aboard.is_none() {
                return None;
            }
            let (now, way) = (c.now(k)?, &c.ways.as_ref()?[v.from]);
            Some((way.points.clone(), (now.run / POINTS_M) as usize))
        };
        self.boats().filter_map(of).collect()
    }

    /// Where there are goods aboard, and what.
    pub fn goods(&self) -> Vec<(DVec2, String)> {
        let of = |(c, k): (&Course, usize)| Some((c.now(k)?.at, c.ferry.boats[k].aboard.clone()?));
        self.boats().filter_map(of).collect()
    }

    /// Where the `n`-th boat is, for the headless tools.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn site(&self, n: usize) -> Option<DVec2> {
        self.boats().nth(n).and_then(|(c, k)| Some(c.now(k)?.at))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, ground: &GroundHeights, target: DVec3, reach_m: f64, px: f32, time_s: f64, origin: &FloatingOrigin, out: &mut Vec<ShipInst>) {
        if px > SEEN_PX_M {
            return;
        }
        for (c, k) in self.boats() {
            let Some(now) = c.now(k) else { continue };
            if now.at.distance(DVec2::new(target.x, target.z)) < reach_m + 80.0
                && let Some(rig) = c.rig(k, ground, now.at)
            {
                rig.draw(&now, time_s, px / SIZE as f32, origin, out);
            }
        }
    }

    pub fn people(&self, ground: &GroundHeights, crowd: &mut Crowd) {
        for (c, k) in self.boats() {
            let Some(now) = c.now(k) else { continue };
            if crowd.sees(now.at, 20.0)
                && let Some(rig) = c.rig(k, ground, now.at)
            {
                rig.people(&now, crowd);
            }
        }
    }
}

impl Course {
    /// What its `k`-th boat is about. Boats that meet give way to starboard, both of them.
    fn now(&self, k: usize) -> Option<Now> {
        let mut now = self.alone(k)?;
        let from = self.ferry.boats[k].from;
        let others = (0..self.ferry.boats.len()).filter(|o| self.ferry.boats[*o].from != from).filter_map(|o| self.alone(o));
        let near = others.map(|o| smooth(1.0 - o.at.distance(now.at) / MEETS_M) * f64::from(o.go.min(now.go) > 0.0)).fold(0.0, f64::max);
        now.at += now.ahead.perp() * near * GIVES_WAY_M * smooth(now.go);
        Some(now)
    }

    /// The same, if there were no other boats about.
    fn alone(&self, k: usize) -> Option<Now> {
        let v = &self.ferry.boats[k];
        let way = &self.ways.as_ref()?[v.from];
        // It is there a little before the day is over, and unloads.
        let of = |(share, days): (f64, u32)| {
            let part = APART_DAYS / f64::from(days.max(1));
            ((share - part * k as f64) / (1.0 - part * 4.0)).clamp(0.0, 1.0)
        };
        let out = v.gone.map_or(0.0, of) * (CAST_OFF_S + way.takes_s()) - CAST_OFF_S;
        let (gone, pace) = way.gone(out);
        let (at, ahead) = way.sail(gone);
        let raft = |off: DVec2, s: f64| off * RAFT_M * k as f64 * (1.0 - smooth(s / RAFT_AFTER_M));
        let at = at + raft(way.off[0], gone) + raft(way.off[1], way.long() - gone);
        // The sail comes down as it slows for the bend.
        let slow = way.slow_s();
        let hoisted = smooth((out + CAST_OFF_S) / HOIST_S).min(smooth((slow - out) / HOIST_S));
        // No wake over the bank it has just left.
        let go = pace * smooth(gone / WAKE_AFTER_M);
        Some(Now { at, ahead, curve: 0.0, run: gone, go, hoisted, net: 0.0, hauls: 0.0, anchored: false })
    }

    fn rig(&self, k: usize, ground: &GroundHeights, at: DVec2) -> Option<Rig> {
        let seed = mix(mix(0xCA60, (self.ferry.docks[0].seed() * 64 + self.ferry.docks[1].seed()) as u32), k as u32);
        let v = &self.ferry.boats[k];
        let full = v.aboard.is_some() && v.settlers == 0;
        Some(Rig { seed, size: SIZE, water_y: ground.at(at)?, cargo: Some(full), settlers: v.settlers.saturating_sub(2) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boats(n: usize) -> CargoBoats {
        let mut b = CargoBoats::default();
        let ferry = Ferry { docks: [Mooring::Dock(0, 3), Mooring::Dock(1, 5)], boats: vec![Voyage { from: 0, gone: None, aboard: None, settlers: 0 }; n] };
        let mut asked = 0;
        for _ in 0..2 {
            b.set(std::slice::from_ref(&ferry), |_| {
                asked += 1;
                // From a stage along the shore to one that juts out from it.
                let sea = |p: DVec2, _: f64| p.y > 0.0 && p.x < 900.0;
                let lane = [DVec2::new(0.0, 60.0), DVec2::new(400.0, 300.0), DVec2::new(820.0, 500.0)];
                let back: Vec<DVec2> = lane.iter().rev().copied().collect();
                let a = Berth::by((DVec2::new(0.0, 6.0), 0.0, 25.0), &lane, sea)?;
                let b = Berth::by((DVec2::new(890.0, 500.0), PI, 25.0), &back, sea)?;
                for b in [&a, &b] {
                    assert_eq!((b.out.aground, b.back.aground), (0, 0), "{b:?}");
                }
                assert!(b.ahead.x.abs() < 0.01, "across the head: {b:?}");
                Some(ways([a, b], &lane, sea))
            });
        }
        assert_eq!(asked, 1, "the way is found once");
        b
    }

    /// There in four days, a day in the dock, back in four and a day there.
    fn at_day(day: f64) -> Voyage {
        let (n, day) = ((day / 5.0) as usize, day % 5.0);
        Voyage { from: n % 2, gone: (day >= 1.0).then(|| ((day - 1.0) / 4.0, 4)), aboard: (n % 2 == 0).then(|| "5 grain".into()), settlers: 0 }
    }

    #[test]
    fn a_boat_goes_to_and_fro_and_never_jumps() {
        // The second lies beside the first, further out.
        for k in 0..2 {
            let mut b = boats(2);
            let mut set = |day: f64| {
                b.courses[0].ferry.boats = vec![at_day(day); 2];
                b.courses[0].now(k).unwrap()
            };
            let mut last = set(0.0);
            let mut ends = [f64::MAX; 2];
            for n in 1..20_000 {
                let now = set(f64::from(n) * 0.001);
                let moved = now.at.distance(last.at);
                assert!(moved < 1.0, "jump at {n}");
                assert!(now.ahead.dot(last.ahead) > 0.9995, "spun at {n}");
                // It does not turn on the spot, nor go sideways or astern.
                assert!(moved > 1e-4 || now.ahead.dot(last.ahead) > 0.999_999, "pivots at {n}");
                assert!(moved < 0.05 || (now.at - last.at).normalize().dot(now.ahead) > 0.85, "drifts at {n}");
                ends = [ends[0].min(now.at.distance(DVec2::ZERO)), ends[1].min(now.at.distance(DVec2::new(890.0, 500.0)))];
                last = now;
            }
            assert!(ends.iter().all(|m| *m < 20.0 + RAFT_M * k as f64), "{ends:?}");
        }
    }

    #[test]
    fn it_is_drawn_where_the_rules_have_it() {
        let mut b = boats(1);
        let at = |b: &mut CargoBoats, v: Voyage| {
            b.courses[0].ferry.boats = vec![v];
            (b.site(0).unwrap(), b.goods(), b.courses().len())
        };
        let (lies, goods, courses) = at(&mut b, Voyage { from: 0, gone: None, aboard: None, settlers: 0 });
        assert_eq!((goods, courses), (vec![], 0), "nothing to do");
        let grain = Some("5 grain".to_string());
        assert_eq!(at(&mut b, Voyage { from: 0, gone: None, aboard: grain.clone(), settlers: 0 }), (lies, vec![(lies, "5 grain".into())], 1));
        assert_eq!(at(&mut b, Voyage { from: 0, gone: Some((0.0, 4)), aboard: grain.clone(), settlers: 0 }).0, lies);
        let (sea, goods, _) = at(&mut b, Voyage { from: 0, gone: Some((0.5, 4)), aboard: grain, settlers: 0 });
        assert!(goods[0].0 == sea && sea.distance(lies) > 200.0, "the label is on the boat");
        let came = at(&mut b, Voyage { from: 0, gone: Some((1.0, 4)), aboard: None, settlers: 0 }).0;
        assert!(came.distance(at(&mut b, Voyage { from: 1, gone: None, aboard: None, settlers: 0 }).0) < 0.01);
    }

    #[test]
    fn boats_keep_apart_at_the_dock_and_when_they_sail_together_or_pass() {
        let mut b = boats(4);
        // Wherever on the way they meet.
        for later in [5.0, 5.5, 6.0, 7.0, 8.0, 8.5] {
            for n in 0..10_000 {
                let day = f64::from(n) * 0.002;
                b.courses[0].ferry.boats = vec![at_day(day), at_day(day), at_day(day + later), at_day(day + later)];
                let at: Vec<DVec2> = (0..4).filter_map(|k| b.site(k)).collect();
                assert!((0..4).all(|i| (0..i).all(|j| at[i].distance(at[j]) > 6.0)), "{later} at {n}: {at:?}");
            }
        }
    }
}
