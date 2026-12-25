//! Boats that carry goods between the docks of two villages (`sim::town::lanes`), as many as the
//! player has had built.
//!
//! They go by the days of the game and not by the clock: a boat sails while a turn is
//! played, and stands still where it is while the player plans. It has goods aboard if any have been sent in its direction since it last left. Where
//! it is follows from the day alone, as with the fishing boats (boats.rs), whose hull and sail it has, but larger.

use std::f64::consts::PI;

use glam::{DVec2, DVec3};

use super::boats::{HOIST_S, Now, Rig, SEEN_PX_M, smooth};
use super::citizens::{Crowd, mix};
use super::config::FloatingOrigin;
use super::river_level::GroundHeights;
use super::ships::ShipInst;
use crate::waters::{Waters, dotted};

/// Drawn size over true size: half as large again as a boat that fishes.
const SIZE: f64 = 3.0;
/// They sail no slower and no faster than this (m/s, as drawn), and else cross in `CROSSING_S`.
const SPEED: [f64; 2] = [6.0, 24.0];
const CROSSING_S: f64 = 120.0;
/// At a dock, where they are unloaded and turn round.
const MOORED_S: f64 = 25.0;
/// From the middle of a landing stage to that of a boat beside it, and from its head to that of a
/// boat lying across it (m).
const BESIDE_M: f64 = 8.5;
const ACROSS_M: f64 = 6.5;
/// How far from the middle of the stage it may lie, as the stage goes (m).
const SLID_M: [f64; 3] = [2.0, 8.0, 14.0];
/// It comes in and goes out by one bend, as gentle as there is room for (its radius, m), at this
/// pace (m/s), which is to or from a place on its way about so far off (m).
const BENDS_M: [f64; 6] = [70.0, 52.0, 40.0, 30.0, 23.0, 17.0];
const BEND_SPEED: f64 = 4.5;
const BY_M: [f64; 4] = [220.0, 300.0, 150.0, 90.0];
/// To get to the pace of the bend or stop from it, and to that of the open water or back (s).
const EASE_S: [f64; 2] = [6.0, 12.0];
/// In a day it goes no further than this (m), and it takes no less than so many days to cross.
const MOST_A_DAY_M: f64 = 250.0;
const LEAST_DAYS: f64 = 12.0;
/// It casts off when its sail is half up (s).
const CAST_OFF_S: f64 = HOIST_S * 0.5;
/// To the bank of a river (m), and half its length, over which it turns (m).
const ROOM_M: f64 = 7.0;
const HALF_M: f64 = 12.0;
/// It has all of its wake this far from the dock (m).
const WAKE_AFTER_M: f64 = 120.0;
/// They keep this far to starboard (m), so that two can pass, but for this much of the way at
/// either end.
const ASIDE_M: f64 = 15.0;
const ASIDE_AFTER_M: f64 = 90.0;

/// The boats between two docks, as told by the game each frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Ferry {
    /// Each dock by its settlement and parcel.
    pub docks: [(usize, usize); 2],
    pub boats: u32,
    /// What goods are on their way from the first to the second, and back, to be read on the map.
    pub goods: [Option<String>; 2],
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
    /// The way it goes out by, and the one it comes in by, from its end.
    out: Out,
    back: Out,
}

impl Berth {
    /// By a stage (its middle, which way it goes, and how long it is): beside it or across its head.
    /// `lane`: from there. `floats` says where a boat floats, with so much room to the bank.
    pub fn by((at, yaw, long): (DVec2, f64, f64), lane: &[DVec2], floats: impl Fn(DVec2, f64) -> bool) -> Option<Self> {
        if lane.is_empty() {
            return None;
        }
        let along = DVec2::from_angle(yaw);
        let beside = [along.perp(), -along.perp()].into_iter().flat_map(|off| SLID_M.map(|m| (at + off * BESIDE_M + along * m, along)));
        let across = (at + along * (long * 0.5 + ACROSS_M), along.perp());
        let all = beside.chain([across]).flat_map(|(p, ahead)| [(p, ahead), (p, -ahead)]);
        let laid = all.filter_map(|(at, ahead)| Some(Self { at, ahead, out: Out::best(at, ahead, lane, &floats)?, back: Out::best(at, -ahead, lane, &floats)? }));
        // The gentlest, and to turn a little each time is better than to turn right round once.
        laid.min_by_key(|b| (b.out.aground + b.back.aground, -(b.out.r.min(b.back.r)) as i64, b.out.bend.max(b.back.bend) as i64))
    }
}

/// From one dock to the other: the points and how far along each is, and where the first bend ends
/// and the last begins.
#[derive(Clone, Debug)]
pub struct Way {
    line: Vec<DVec2>,
    at: Vec<f64>,
    bends: [f64; 2],
}

/// The ways there and back between two berths, by a lane from the first to the second. Each is as
/// `Berth::by` gives it for the lane from there.
pub fn ways([a, b]: [Berth; 2], lane: &[DVec2], floats: impl Fn(DVec2, f64) -> bool) -> [Way; 2] {
    let back: Vec<DVec2> = lane.iter().rev().copied().collect();
    let ways = [Way::new(&a, &b, lane, &floats), Way::new(&b, &a, &back, &floats)];
    for w in &ways {
        let ashore = (0..(w.long() / 10.0) as u32).filter(|k| !floats(w.sail(f64::from(*k) * 10.0).0, 0.0)).count();
        log::info!("cdlod cargo boats: a way of {:.0} m, {} m of it ashore", w.long(), ashore * 10);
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
        Self { line, at, bends }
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
        (self.on(s) + ahead.perp() * ASIDE_M * smooth((s - self.bends[0]).min(self.bends[1] - s) / ASIDE_AFTER_M), ahead)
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

/// What a boat has aboard, and what goods have last been sent each way since it left that end.
#[derive(Clone, Debug, Default)]
struct Hold {
    /// Which crossing it is on, by number.
    trip: u64,
    aboard: Option<String>,
    sent: [Option<String>; 2],
}

struct Course {
    ferry: Ferry,
    /// There and back. None if there is no way.
    ways: Option<[Way; 2]>,
    holds: Vec<Hold>,
    /// How many days of the game have passed.
    days: f64,
}

/// Where a boat is on its rounds: its number of crossings so far, from which dock this one goes,
/// and whether it lies there still, and is loading.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Trip {
    number: u64,
    from: usize,
    at_dock: bool,
    loads: bool,
}

#[derive(Default)]
pub struct CargoBoats {
    courses: Vec<Course>,
}

impl CargoBoats {
    /// Says what boats there are and what day it is, every frame, and loads and unloads them. `way` finds the ways between two docks, once for
    /// each two.
    pub fn set(&mut self, all: &[Ferry], days: f64, mut way: impl FnMut([(usize, usize); 2]) -> Option<[Way; 2]>) {
        let mut before = std::mem::take(&mut self.courses);
        for ferry in all {
            let known = before.iter().position(|c| c.ferry.docks == ferry.docks);
            let course = known.map(|k| before.swap_remove(k)).unwrap_or_else(|| Course { ferry: ferry.clone(), ways: way(ferry.docks), holds: Vec::new(), days });
            let mut course = Course { ferry: ferry.clone(), days, ..course };
            course.load();
            self.courses.push(course);
        }
    }

    fn boats(&self) -> impl Iterator<Item = (&Course, u32)> {
        self.courses.iter().filter(|c| c.ways.is_some()).flat_map(|c| (0..c.ferry.boats).map(move |k| (c, k)))
    }

    /// The course each boat is on, to be drawn: a point every so many metres, and how many of them
    /// it has passed.
    pub fn courses(&self) -> Vec<(Vec<DVec2>, usize)> {
        const STEP_M: f64 = 20.0;
        let of = |(c, k): (&Course, u32)| {
            let (now, trip) = c.now(k)?;
            let way = &c.ways.as_ref()?[trip.from];
            let points = (0..=(way.long() / STEP_M) as u32).map(|n| way.sail(f64::from(n) * STEP_M).0).collect();
            Some((points, (now.run / STEP_M) as usize))
        };
        self.boats().filter_map(of).collect()
    }

    /// Where there are goods aboard, and what.
    pub fn goods(&self) -> Vec<(DVec2, String)> {
        let of = |(c, k): (&Course, u32)| Some((c.now(k)?.0.at, c.holds.get(k as usize)?.aboard.clone()?));
        self.boats().filter_map(of).collect()
    }

    /// Where the `n`-th boat is, for the headless tools.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn site(&self, n: usize) -> Option<DVec2> {
        self.boats().nth(n).and_then(|(c, k)| Some(c.now(k)?.0.at))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, ground: &GroundHeights, target: DVec3, reach_m: f64, px: f32, time_s: f64, origin: &FloatingOrigin, out: &mut Vec<ShipInst>) {
        if px > SEEN_PX_M {
            return;
        }
        for (c, k) in self.boats() {
            let Some((now, _)) = c.now(k) else { continue };
            if now.at.distance(DVec2::new(target.x, target.z)) < reach_m + 80.0
                && let Some(rig) = c.rig(k, ground, now.at)
            {
                rig.draw(&now, time_s, px / SIZE as f32, origin, out);
            }
        }
    }

    pub fn people(&self, ground: &GroundHeights, crowd: &mut Crowd) {
        for (c, k) in self.boats() {
            let Some((now, _)) = c.now(k) else { continue };
            if crowd.sees(now.at, 20.0)
                && let Some(rig) = c.rig(k, ground, now.at)
            {
                rig.people(&now, crowd);
            }
        }
    }
}

impl Course {
    /// Loads and unloads those that lie at a dock.
    fn load(&mut self) {
        let mut holds = std::mem::take(&mut self.holds);
        holds.resize(self.ferry.boats as usize, Hold::default());
        for (k, h) in (0..).zip(&mut holds) {
            for (sent, laden) in h.sent.iter_mut().zip(&self.ferry.goods) {
                if laden.is_some() {
                    sent.clone_from(laden);
                }
            }
            let Some((_, trip)) = self.now(k) else { continue };
            // Days may go by so fast that it is not seen at the dock.
            if h.trip != trip.number {
                h.trip = trip.number;
                h.aboard = None;
                // What it brought is not sent again.
                h.sent[1 - trip.from] = None;
                if !trip.at_dock {
                    h.aboard.clone_from(&h.sent[trip.from]);
                }
            }
            if trip.loads {
                h.aboard.clone_from(&h.sent[trip.from]);
            }
        }
        self.holds = holds;
    }

    /// What its `k`-th boat is about. At a dock it is unloaded first.
    fn now(&self, k: u32) -> Option<(Now, Trip)> {
        let ways = self.ways.as_ref()?;
        let takes = (ways[0].long() / MOST_A_DAY_M).max(LEAST_DAYS);
        let trips = self.days / takes + 2.0 * f64::from(k) / f64::from(self.ferry.boats.max(1));
        let number = trips.floor().max(0.0) as u64;
        let back = (number % 2) as usize;
        let way = &ways[back];
        let t = trips.fract() * (MOORED_S + CAST_OFF_S + way.takes_s());
        let out = t - MOORED_S - CAST_OFF_S;
        let (gone, pace) = way.gone(out);
        let (at, ahead) = way.sail(gone);
        // The sail comes down as it slows for the turn.
        let slow = way.slow_s();
        let hoisted = smooth((out + CAST_OFF_S) / HOIST_S).min(smooth((slow - out) / HOIST_S));
        // No wake over the bank it has just left.
        let go = pace * smooth(gone / WAKE_AFTER_M);
        let at_dock = t < MOORED_S;
        let trip = Trip { number, from: back, at_dock, loads: at_dock && t > MOORED_S * 0.4 };
        Some((Now { at, ahead, curve: 0.0, run: gone, go, hoisted, net: 0.0, hauls: 0.0, anchored: false }, trip))
    }

    fn rig(&self, k: u32, ground: &GroundHeights, at: DVec2) -> Option<Rig> {
        let seed = mix(mix(0xCA60, (self.ferry.docks[0].0 * 64 + self.ferry.docks[1].0) as u32), k);
        let full = self.holds.get(k as usize).is_some_and(|h| h.aboard.is_some());
        Some(Rig { seed, size: SIZE, water_y: ground.at(at)?, cargo: Some(full) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boats(n: u32) -> CargoBoats {
        let mut b = CargoBoats::default();
        let ferry = Ferry { docks: [(0, 3), (1, 5)], boats: n, goods: [None, None] };
        let mut asked = 0;
        for _ in 0..2 {
            b.set(std::slice::from_ref(&ferry), 0.0, |_| {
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

    #[test]
    fn a_boat_goes_to_and_fro_and_never_jumps() {
        let b = boats(1);
        let mut b = b;
        let c = &mut b.courses[0];
        let mut last = c.now(0).unwrap().0;
        let mut ends = [f64::MAX; 2];
        for k in 1..12_000 {
            c.days = f64::from(k) * 0.004;
            let (n, _) = c.now(0).unwrap();
            let moved = n.at.distance(last.at);
            assert!(moved < SPEED[1] * 0.06, "jump at {k}");
            assert!(n.ahead.dot(last.ahead) > 0.9995, "spun at {k}");
            // It does not turn on the spot, nor go sideways or astern.
            assert!(moved > 1e-4 || n.ahead.dot(last.ahead) > 0.999_999, "pivots at {k}");
            assert!(moved < 0.05 || (n.at - last.at).normalize().dot(n.ahead) > 0.85, "drifts at {k}");
            ends = [ends[0].min(n.at.distance(DVec2::ZERO)), ends[1].min(n.at.distance(DVec2::new(890.0, 500.0)))];
            last = n;
        }
        assert!(ends.iter().all(|m| *m < 20.0), "{ends:?}");
    }

    #[test]
    fn goods_are_loaded_and_unloaded_at_docks_only() {
        let mut b = boats(1);
        let docks = [(0, 3), (1, 5)];
        let mut was = false;
        let mut seen = [false; 2];
        for k in 0..12_000 {
            // Sent for a moment while the boat is out.
            let goods = [(k % 4_000 == 1_500).then(|| "5 grain".to_string()), None];
            b.set(&[Ferry { docks, boats: 1, goods }], f64::from(k) * 0.004, |_| None);
            let c = &b.courses[0];
            let (n, trip) = c.now(0).unwrap();
            let full = c.holds[0].aboard.is_some();
            assert_eq!(b.goods().first().map(|g| g.0), full.then_some(n.at), "the label is on the boat");
            assert!(full == was || trip.at_dock, "at sea at {k}");
            if n.go > 0.9 && full {
                seen[usize::from(n.ahead.x < 0.0)] = true;
            }
            was = full;
        }
        assert_eq!(seen, [true, false], "goods go one way only");
    }

    #[test]
    fn there_are_as_many_as_were_built_and_they_keep_apart() {
        let mut b = boats(3);
        assert_eq!(b.boats().count(), 3);
        for t in 0..2_000 {
            b.courses[0].days = f64::from(t) * 0.04;
            let at: Vec<DVec2> = (0..3).filter_map(|k| b.site(k)).collect();
            assert!((0..3).all(|i| (0..i).all(|j| at[i].distance(at[j]) > 6.0)), "at {t}: {at:?}");
        }
    }
}
