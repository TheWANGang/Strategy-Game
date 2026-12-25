//! Boats that carry goods between the docks of two villages (`sim::town::lanes`), as many as the
//! player has had built.
//!
//! The goods of the game go far faster than any boat sails: a day is over in seconds. So a boat
//! does not follow them. It goes to and fro between the two docks at its own pace for ever, and has
//! goods aboard if any have been sent in its direction since it last left. Where it is follows from the
//! clock alone, as with the fishing boats (boats.rs), whose hull and sail it has, but larger.

use std::f64::consts::PI;

use glam::{DVec2, DVec3};

use super::boats::{HOIST_S, Now, Rig, SEEN_PX_M, smooth};
use super::citizens::{Crowd, mix};
use super::config::FloatingOrigin;
use super::river_level::GroundHeights;
use super::ships::ShipInst;
use crate::waters::Waters;

/// Drawn size over true size: half as large again as a boat that fishes.
const SIZE: f64 = 3.0;
/// They sail no slower and no faster than this (m/s, as drawn), and else cross in `CROSSING_S`.
const SPEED: [f64; 2] = [6.0, 24.0];
const CROSSING_S: f64 = 120.0;
/// At a dock, where they are unloaded and turn round.
const MOORED_S: f64 = 25.0;
/// From the middle of a landing stage to that of a boat beside it (m).
const BESIDE_M: f64 = 8.5;
/// It comes in the other way round and turns about as wide as there is room for (m), at
/// this pace (m/s). Then it goes on straight for a little, or, where there is no water behind the
/// stage, it has turned so far out and comes in astern (m).
const TURNS_M: [f64; 4] = [18.0, 14.0, 10.0, 6.0];
const PAST_M: [f64; 5] = [-20.0, 32.0, 48.0, 64.0, 80.0];
/// How far from the middle of the stage it may lie, as the stage goes (m).
const SLID_M: [f64; 4] = [2.0, 7.0, 12.0, 17.0];
const TURN_SPEED: f64 = 3.0;
/// To get under way, to slow down for the turn, and to stop or start again in it (s).
const EASE_S: [f64; 3] = [9.0, 14.0, 4.0];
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
    /// Whether there are goods on their way from the first to the second, and back.
    pub laden: [bool; 2],
}

/// Where a boat lies beside a landing stage, and how it comes there.
#[derive(Clone, Debug)]
pub struct Berth {
    at: DVec2,
    /// Which way it lies, as the stage goes.
    along: DVec2,
    /// From where it begins to turn, coming the other way, to where it lies.
    turn: Vec<DVec2>,
    /// How much of the end of that it goes astern (m).
    astern: f64,
}

impl Berth {
    /// Beside a stage (its middle, and which way it goes), where all of it and its turn are over
    /// water, or as much as can be. Rather it lies on the side of the water boats go out by, with
    /// its head the way they go `on` from there, and rather it need not go astern.
    pub fn beside((at, yaw): (DVec2, f64), water: DVec2, on: DVec2, floats: impl Fn(DVec2, f64) -> bool) -> Self {
        let line = DVec2::from_angle(yaw);
        let to = |d: DVec2, p: DVec2| if (p - at).dot(d) < 0.0 { -d } else { d };
        let (along, off) = (to(line, on), to(line.perp(), water));
        let sides = [(along, off), (along, -off), (-along, off), (-along, -off)];
        let all = PAST_M.iter().flat_map(|past| TURNS_M.iter().flat_map(move |r| sides.into_iter().flat_map(move |s| SLID_M.iter().map(move |slid| (*past, *r, s, *slid)))));
        let laid = all.map(|(past, r, (along, off), slid)| Self::new(at + off * BESIDE_M + along * slid, along, off, past, r));
        laid.min_by_key(|b| b.aground(&floats)).expect("there are some to try")
    }

    /// `past`: how far past its place it is when it has turned, by a turn `r` wide.
    fn new(at: DVec2, along: DVec2, off: DVec2, past: f64, r: f64) -> Self {
        let astern = past.max(0.0);
        // It is straight again before it stops to go astern.
        let from = at + along * if past > 0.0 { past - HALF_M } else { past };
        let on = |k: u32| DVec2::from_angle(PI * f64::from(k) / 16.0);
        let mut turn: Vec<DVec2> = (0..=16).map(on).map(|a| from + off * r * (1.0 + a.x) - along * r * a.y).collect();
        if past > 0.0 {
            turn.push(at + along * past);
        }
        turn.push(at);
        Self { at, along, turn, astern }
    }

    /// Where it comes from to its turn.
    fn before(&self) -> DVec2 {
        self.turn[0] + self.along * 2.0 * HALF_M
    }

    /// At how many places its stem, middle or stern would be aground.
    fn aground(&self, floats: impl Fn(DVec2, f64) -> bool) -> usize {
        let line = [&[self.before()], &self.turn[..], &[self.at + self.along * 2.0 * HALF_M]].concat();
        let hull = line.windows(2).flat_map(|w| {
            let ahead = (w[1] - w[0]).normalize_or_zero() * HALF_M;
            [w[1] - ahead, w[1], w[1] + ahead]
        });
        hull.filter(|p| !floats(*p, 0.0)).count()
    }
}

/// From one dock to the other: the points and how far along each is, where it begins to turn, and
/// from where it goes astern.
#[derive(Clone, Debug)]
pub struct Way {
    line: Vec<DVec2>,
    at: Vec<f64>,
    turns: f64,
    stops: f64,
}

/// The ways there and back between two berths, by a lane from the first to the second.
pub fn ways([a, b]: [Berth; 2], lane: &[DVec2], floats: impl Fn(DVec2, f64) -> bool) -> [Way; 2] {
    let one = |a: &Berth, b: &Berth, lane: Vec<DVec2>| {
        let from = [a.at, a.at + a.along * 2.0 * HALF_M];
        let to = [b.before(), b.turn[0]];
        // The lane's ends are the nearest places to the docks, which may be behind.
        let mid = &lane[1.min(lane.len())..lane.len().max(2) - 1];
        let line = [&from, mid, &to].concat();
        Way::new(Waters::course(&line, ROOM_M, 1, &floats), b)
    };
    let back = lane.iter().rev().copied().collect();
    [one(&a, &b, lane.to_vec()), one(&b, &a, back)]
}

impl Way {
    fn new(mut line: Vec<DVec2>, to: &Berth) -> Self {
        let long = |l: &[DVec2]| l.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
        let turns = long(&line);
        line.extend(&to.turn[1..]);
        line.dedup_by(|a, b| a.distance(*b) < 0.1);
        let mut at = vec![0.0];
        for w in line.windows(2) {
            at.push(at[at.len() - 1] + w[0].distance(w[1]));
        }
        let stops = at[at.len() - 1] - to.astern;
        Self { line, at, turns, stops }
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
        // Astern it keeps its heading.
        let head = s.min(self.stops);
        let (a, b) = (self.on((head - HALF_M).max(0.0)), self.on((head + HALF_M).min(self.stops)));
        let ahead = (b - a).normalize_or(DVec2::X);
        (self.on(s) + ahead.perp() * ASIDE_M * smooth(s.min(self.turns - s) / ASIDE_AFTER_M), ahead)
    }

    /// How fast it goes on the open water, and each stretch of the way: how long it takes, and the
    /// speeds it begins and ends with.
    fn pace(&self) -> (f64, [(f64, f64, f64); 8]) {
        let [up, down, stop] = EASE_S;
        let most = (self.turns - TURN_SPEED * down * 0.5) / ((up + down) * 0.5);
        let speed = (self.turns / CROSSING_S).clamp(SPEED[0], SPEED[1]).min(most).max(TURN_SPEED);
        let open = self.turns - speed * up * 0.5 - (speed + TURN_SPEED) * down * 0.5;
        let slow = TURN_SPEED;
        let turn = (self.stops - self.turns) / slow - stop * 0.5;
        let astern = self.long() - self.stops;
        let (ease, on) = if astern > 0.0 { (stop, (astern / slow - stop).max(0.0)) } else { (0.0, 0.0) };
        let stretches = [
            (up, 0.0, speed),
            (open.max(0.0) / speed, speed, speed),
            (down, speed, slow),
            (turn.max(0.0), slow, slow),
            (stop, slow, 0.0),
            (ease, 0.0, slow),
            (on, slow, slow),
            (ease, slow, 0.0),
        ];
        (speed, stretches)
    }

    /// How long it takes from dock to dock.
    fn takes_s(&self) -> f64 {
        self.pace().1.iter().map(|s| s.0).sum()
    }

    /// When it has slowed down to turn.
    fn slow_s(&self) -> f64 {
        self.pace().1[..3].iter().map(|s| s.0).sum()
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

/// What a boat has aboard, and whether any goods have been sent each way since it last left that end.
#[derive(Clone, Copy, Debug, Default)]
struct Hold {
    full: bool,
    sent: [bool; 2],
}

struct Course {
    ferry: Ferry,
    /// There and back. None if there is no way.
    ways: Option<[Way; 2]>,
    holds: Vec<Hold>,
}

#[derive(Default)]
pub struct CargoBoats {
    courses: Vec<Course>,
}

impl CargoBoats {
    /// Loads and unloads the boats, every frame.
    pub fn load(&mut self, time_s: f64) {
        self.courses.iter_mut().for_each(|c| c.load(time_s));
    }

    /// Says what boats there are. `way` finds the ways between two docks, once for
    /// each two.
    pub fn set(&mut self, all: &[Ferry], mut way: impl FnMut([(usize, usize); 2]) -> Option<[Way; 2]>) {
        let mut before = std::mem::take(&mut self.courses);
        for ferry in all {
            let known = before.iter().position(|c| c.ferry.docks == ferry.docks);
            let course = known.map(|k| before.swap_remove(k)).unwrap_or_else(|| Course { ferry: ferry.clone(), ways: way(ferry.docks), holds: Vec::new() });
            self.courses.push(Course { ferry: ferry.clone(), ..course });
        }
    }

    fn boats(&self) -> impl Iterator<Item = (&Course, u32)> {
        self.courses.iter().filter(|c| c.ways.is_some()).flat_map(|c| (0..c.ferry.boats).map(move |k| (c, k)))
    }

    /// Where the `n`-th boat is, for the headless tools.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn site(&self, n: usize, time_s: f64) -> Option<DVec2> {
        self.boats().nth(n).and_then(|(c, k)| Some(c.now(k, time_s)?.0.at))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, ground: &GroundHeights, target: DVec3, reach_m: f64, px: f32, time_s: f64, origin: &FloatingOrigin, out: &mut Vec<ShipInst>) {
        if px > SEEN_PX_M {
            return;
        }
        for (c, k) in self.boats() {
            let Some((now, _)) = c.now(k, time_s) else { continue };
            if now.at.distance(DVec2::new(target.x, target.z)) < reach_m + 80.0
                && let Some(rig) = c.rig(k, ground, now.at)
            {
                rig.draw(&now, time_s, px / SIZE as f32, origin, out);
            }
        }
    }

    pub fn people(&self, ground: &GroundHeights, crowd: &mut Crowd) {
        for (c, k) in self.boats() {
            let Some((now, _)) = c.now(k, crowd.time_s) else { continue };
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
    fn load(&mut self, time_s: f64) {
        let mut holds = std::mem::take(&mut self.holds);
        holds.resize(self.ferry.boats as usize, Hold::default());
        for (k, h) in (0..).zip(&mut holds) {
            for (sent, laden) in h.sent.iter_mut().zip(self.ferry.laden) {
                *sent |= laden;
            }
            let Some((_, at_dock)) = self.now(k, time_s) else { continue };
            match at_dock {
                Some((_, false)) => h.full = false,
                Some((dock, true)) => h.full = h.sent[dock],
                None => {}
            }
            // What is aboard is not sent again.
            if let Some((dock, false)) = at_dock {
                h.sent[1 - dock] = false;
            }
        }
        self.holds = holds;
    }

    /// What its `k`-th boat is about, and at which dock it lies, if it does, and whether it is
    /// loading there. At first it is unloaded.
    fn now(&self, k: u32, time_s: f64) -> Option<(Now, Option<(usize, bool)>)> {
        let ways = self.ways.as_ref()?;
        let takes = [0, 1].map(|b| MOORED_S + CAST_OFF_S + ways[b].takes_s());
        let all = takes[0] + takes[1];
        let t = (time_s + all * f64::from(k) / f64::from(self.ferry.boats.max(1))).rem_euclid(all);
        let (back, t) = if t < takes[0] { (0, t) } else { (1, t - takes[0]) };
        let way = &ways[back];
        let out = t - MOORED_S - CAST_OFF_S;
        let (gone, pace) = way.gone(out);
        let (at, ahead) = way.sail(gone);
        // The sail comes down as it slows for the turn.
        let slow = way.slow_s();
        let hoisted = smooth((out + CAST_OFF_S) / HOIST_S).min(smooth((slow - out) / HOIST_S));
        // No wake over the bank it has just left.
        let go = pace * smooth(gone / WAKE_AFTER_M);
        let at_dock = (t < MOORED_S).then_some((back, t > MOORED_S * 0.4));
        Some((Now { at, ahead, curve: 0.0, run: gone, go, hoisted, net: 0.0, hauls: 0.0, anchored: false }, at_dock))
    }

    fn rig(&self, k: u32, ground: &GroundHeights, at: DVec2) -> Option<Rig> {
        let seed = mix(mix(0xCA60, (self.ferry.docks[0].0 * 64 + self.ferry.docks[1].0) as u32), k);
        let full = self.holds.get(k as usize).is_some_and(|h| h.full);
        Some(Rig { seed, size: SIZE, water_y: ground.at(at)?, cargo: Some(full) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boats(n: u32) -> CargoBoats {
        let mut b = CargoBoats::default();
        let ferry = Ferry { docks: [(0, 3), (1, 5)], boats: n, laden: [false; 2] };
        let mut asked = 0;
        for _ in 0..2 {
            b.set(std::slice::from_ref(&ferry), |_| {
                asked += 1;
                let ends = [DVec2::ZERO, DVec2::new(900.0, 500.0)];
                // It has to go astern at the second.
                let berths = [Berth::new(ends[0], DVec2::X, DVec2::Y, PAST_M[0], 14.0), Berth::new(ends[1], DVec2::NEG_X, DVec2::Y, PAST_M[1], 14.0)];
                Some(ways(berths, &[ends[0], DVec2::new(600.0, 0.0), ends[1]], |_, _| true))
            });
        }
        assert_eq!(asked, 1, "the way is found once");
        b
    }

    #[test]
    fn a_boat_goes_to_and_fro_and_never_jumps() {
        let b = boats(1);
        let c = &b.courses[0];
        let mut last = c.now(0, 0.0).unwrap().0;
        let mut ends = [f64::MAX; 2];
        for k in 1..12_000 {
            let (n, _) = c.now(0, f64::from(k) * 0.05).unwrap();
            let moved = n.at.distance(last.at);
            assert!(moved < SPEED[1] * 0.06, "jump at {k}");
            assert!(n.ahead.dot(last.ahead) > 0.9995, "spun at {k}");
            // It does not turn on the spot, nor go sideways.
            assert!(moved > 1e-4 || n.ahead.dot(last.ahead) > 0.999_999, "pivots at {k}");
            assert!(moved < 0.05 || (n.at - last.at).normalize().dot(n.ahead).abs() > 0.85, "drifts at {k}");
            ends = [ends[0].min(n.at.distance(DVec2::ZERO)), ends[1].min(n.at.distance(DVec2::new(900.0, 500.0)))];
            last = n;
        }
        assert!(ends.iter().all(|m| *m < 1.0), "{ends:?}");
    }

    #[test]
    fn goods_are_loaded_and_unloaded_at_docks_only() {
        let mut b = boats(1);
        let docks = [(0, 3), (1, 5)];
        let mut was = false;
        let mut seen = [false; 2];
        for k in 0..12_000 {
            let t = f64::from(k) * 0.05;
            // Sent for a moment while the boat is out.
            let laden = [k % 4_000 == 1_500, false];
            b.set(&[Ferry { docks, boats: 1, laden }], |_| None);
            b.load(t);
            let c = &b.courses[0];
            let (n, at_dock) = c.now(0, t).unwrap();
            let full = c.holds[0].full;
            assert!(full == was || at_dock.is_some(), "at sea at {k}");
            if n.go > 0.9 && full {
                seen[usize::from(n.ahead.x < 0.0)] = true;
            }
            was = full;
        }
        assert_eq!(seen, [true, false], "goods go one way only");
    }

    #[test]
    fn a_boat_lies_along_its_landing_stage_on_the_water_side() {
        for water in [DVec2::new(60.0, 90.0), DVec2::new(-60.0, -90.0)] {
            let b = Berth::beside((DVec2::ZERO, 0.0), water, DVec2::new(-200.0, 0.0), |_, _| true);
            assert!(b.at.y * water.y > 0.0 && b.at.y.abs() > 8.0, "{b:?}");
            assert!(b.along.x < -0.98 && b.astern == 0.0, "{b:?}");
        }
    }

    #[test]
    fn off_a_stage_that_juts_out_a_boat_turns_at_sea() {
        // The shore is just behind the middle of the stage.
        let sea = |p: DVec2, _: f64| p.x > -8.0;
        for on in [DVec2::new(200.0, 0.0), DVec2::new(-200.0, 0.0)] {
            let b = Berth::beside((DVec2::ZERO, 0.0), DVec2::new(60.0, 90.0), on, sea);
            assert_eq!(b.aground(sea), 0, "{b:?}");
            assert!(b.along.x > 0.98 && b.astern > 0.0, "{b:?}");
        }
    }

    #[test]
    fn there_are_as_many_as_were_built_and_they_keep_apart() {
        let b = boats(3);
        assert_eq!(b.boats().count(), 3);
        for t in 0..2_000 {
            let at: Vec<DVec2> = (0..3).filter_map(|k| b.site(k, f64::from(t) * 0.5)).collect();
            assert!((0..3).all(|i| (0..i).all(|j| at[i].distance(at[j]) > 6.0)), "at {t}: {at:?}");
        }
    }
}
