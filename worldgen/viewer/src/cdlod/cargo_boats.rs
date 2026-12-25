//! Boats that carry goods between the docks of two villages (`sim::town::lanes`), as many as the
//! player has had built.
//!
//! The goods of the game go far faster than any boat sails: a day is over in seconds. So a boat
//! does not follow them. It goes to and fro between the two docks at its own pace for ever, and has
//! goods aboard while there are any on their way in its direction. Where it is follows from the
//! clock alone, as with the fishing boats (boats.rs), whose hull and sail it has, but larger.

use std::f64::consts::PI;

use glam::{DVec2, DVec3};

use super::boats::{HOIST_S, Now, Rig, SEEN_PX_M, smooth};
use super::citizens::{Crowd, mix, stroll, walk_s};
use super::config::FloatingOrigin;
use super::river_level::GroundHeights;
use super::ships::ShipInst;

/// Drawn size over true size: half as large again as a boat that fishes.
const SIZE: f64 = 3.0;
/// They sail no slower and no faster than this (m/s, as drawn), and else cross in `CROSSING_S`.
const SPEED: [f64; 2] = [6.0, 24.0];
const CROSSING_S: f64 = 120.0;
/// At a dock, where they are unloaded and turn round.
const MOORED_S: f64 = 25.0;
/// From the middle of a landing stage to that of a boat beside it (m).
const BESIDE_M: f64 = 8.5;
/// How much further off it turns round (m).
const CLEAR_M: f64 = 9.0;
/// It has all of its wake this far from the dock (m).
const WAKE_AFTER_M: f64 = 120.0;
/// They keep this far to starboard (m), so that two can pass, but for this much of the way at
/// either end.
const ASIDE_M: f64 = 8.0;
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

/// Where a boat lies beside a landing stage.
#[derive(Clone, Copy, Debug)]
pub struct Berth {
    at: DVec2,
    /// A place ahead of it as the stage goes, so that it lies along that.
    ahead: DVec2,
    /// Away from the stage, over the water.
    off: DVec2,
}

impl Berth {
    /// Beside a stage (its middle, and which way it goes), on the side of the water boats go out by.
    pub fn beside((at, yaw): (DVec2, f64), water: DVec2) -> Self {
        let along = DVec2::from_angle(yaw);
        let to = |d: DVec2| if (water - at).dot(d) < 0.0 { -d } else { d };
        let (along, off) = (to(along), to(along.perp()));
        let lies = at + off * BESIDE_M + along * 2.0;
        Self { at: lies, ahead: lies + along * 22.0 + off * 3.0, off }
    }
}

struct Course {
    ferry: Ferry,
    /// From dock to dock, and how far along it each point is. Empty if there is no way.
    line: Vec<DVec2>,
    at: Vec<f64>,
    /// Away from the landing stage at each end.
    off: [DVec2; 2],
}

/// The berths at both ends, and the way between.
type Found = ([Berth; 2], Vec<DVec2>);

#[derive(Default)]
pub struct CargoBoats {
    courses: Vec<Course>,
}

impl CargoBoats {
    /// Says what boats there are. `way` finds the way between two docks, once for each two.
    pub fn set(&mut self, all: &[Ferry], mut way: impl FnMut([(usize, usize); 2]) -> Option<Found>) {
        let mut before = std::mem::take(&mut self.courses);
        for ferry in all {
            let known = before.iter().position(|c| c.ferry.docks == ferry.docks);
            let course = known.map(|k| before.swap_remove(k)).unwrap_or_else(|| Course::new(ferry, way(ferry.docks)));
            self.courses.push(Course { ferry: ferry.clone(), ..course });
        }
    }

    fn boats(&self) -> impl Iterator<Item = (&Course, u32)> {
        self.courses.iter().filter(|c| c.line.len() > 1).flat_map(|c| (0..c.ferry.boats).map(move |k| (c, k)))
    }

    /// Where the `n`-th boat is, for the headless tools.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn site(&self, n: usize, time_s: f64) -> Option<DVec2> {
        self.boats().nth(n).map(|(c, k)| c.now(k, time_s).0.at)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, ground: &GroundHeights, target: DVec3, reach_m: f64, px: f32, time_s: f64, origin: &FloatingOrigin, out: &mut Vec<ShipInst>) {
        if px > SEEN_PX_M {
            return;
        }
        for (c, k) in self.boats() {
            let (now, full) = c.now(k, time_s);
            if now.at.distance(DVec2::new(target.x, target.z)) < reach_m + 80.0
                && let Some(rig) = c.rig(k, full, ground, now.at)
            {
                rig.draw(&now, time_s, px / SIZE as f32, origin, out);
            }
        }
    }

    pub fn people(&self, ground: &GroundHeights, crowd: &mut Crowd) {
        for (c, k) in self.boats() {
            let (now, full) = c.now(k, crowd.time_s);
            if crowd.sees(now.at, 20.0)
                && let Some(rig) = c.rig(k, full, ground, now.at)
            {
                rig.people(&now, crowd);
            }
        }
    }
}

impl Course {
    fn new(ferry: &Ferry, found: Option<Found>) -> Self {
        let (off, mut line) = found.map_or(([DVec2::ZERO; 2], Vec::new()), |([a, b], way)| {
            ([a.off, b.off], [a.at, a.ahead].into_iter().chain(way).chain([b.ahead, b.at]).collect())
        });
        // The way is by the middles of cells: round off its corners.
        for _ in 0..4 {
            if line.len() < 3 {
                break;
            }
            let cut = line.windows(2).flat_map(|w| [w[0].lerp(w[1], 0.25), w[0].lerp(w[1], 0.75)]);
            line = [line[0]].into_iter().chain(cut).chain([line[line.len() - 1]]).collect();
        }
        line.dedup_by(|a, b| a.distance(*b) < 0.5);
        let mut at = vec![0.0];
        for w in line.windows(2) {
            at.push(at[at.len() - 1] + w[0].distance(w[1]));
        }
        Self { ferry: ferry.clone(), line, at, off }
    }

    fn long(&self) -> f64 {
        self.at[self.at.len() - 1]
    }

    /// Place and heading so far along, on the side it keeps to.
    fn sail(&self, s: f64, back: bool) -> (DVec2, DVec2) {
        let s = if back { self.long() - s } else { s };
        let on = |s: f64| {
            let k = self.at.partition_point(|l| *l <= s).clamp(1, self.line.len() - 1);
            let t = (s - self.at[k - 1]) / (self.at[k] - self.at[k - 1]).max(1e-9);
            self.line[k - 1].lerp(self.line[k], t.clamp(0.0, 1.0))
        };
        // Over its own length, so that it swings round.
        let (a, b) = (on((s - 9.0).max(0.0)), on((s + 9.0).min(self.long())));
        let ahead = (b - a).normalize_or(DVec2::X) * if back { -1.0 } else { 1.0 };
        let aside = ASIDE_M * smooth(s.min(self.long() - s) / ASIDE_AFTER_M);
        (on(s) + ahead.perp() * aside, ahead)
    }

    /// What its `k`-th boat is about, and whether it has goods aboard.
    fn now(&self, k: u32, time_s: f64) -> (Now, bool) {
        let long = self.long();
        let speed = (long / CROSSING_S).clamp(SPEED[0], SPEED[1]);
        let leg = walk_s(long, speed);
        // Moored, hoisting, sailing, taking in; and the same on the way back.
        let half = MOORED_S + 2.0 * HOIST_S + leg;
        let t = (time_s + 2.0 * half * f64::from(k) / f64::from(self.ferry.boats.max(1))).rem_euclid(2.0 * half);
        let (back, t) = (t >= half, t % half);
        let under_way = t - MOORED_S;
        let hoisted = smooth(under_way / HOIST_S).min(smooth((leg + 2.0 * HOIST_S - under_way) / HOIST_S));
        let (gone, pace) = stroll(under_way - HOIST_S, long, speed);
        // No wake over the bank it has just left.
        let go = pace * smooth(gone / WAKE_AFTER_M);
        let (mut at, mut ahead) = self.sail(gone, back);
        if under_way < 0.0 {
            // It came in the other way round.
            let turned = smooth((t / MOORED_S - 0.55) / 0.4);
            ahead = DVec2::from_angle(PI * (1.0 - turned)).rotate(ahead);
            // It is pushed off to swing clear of the stage.
            at += self.off[usize::from(back)] * CLEAR_M * (PI * turned).sin();
        }
        // Unloaded at first, and loaded again after that.
        let [there, home] = self.ferry.laden;
        let full = if (t < MOORED_S * 0.5) != back { home } else { there };
        (Now { at, ahead, curve: 0.0, run: gone, go, hoisted, net: 0.0, hauls: 0.0, anchored: false }, full)
    }

    fn rig(&self, k: u32, full: bool, ground: &GroundHeights, at: DVec2) -> Option<Rig> {
        let seed = mix(mix(0xCA60, (self.ferry.docks[0].0 * 64 + self.ferry.docks[1].0) as u32), k);
        Some(Rig { seed, size: SIZE, water_y: ground.at(at)?, cargo: Some(full) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boats(n: u32) -> CargoBoats {
        let mut b = CargoBoats::default();
        let ferry = Ferry { docks: [(0, 3), (1, 5)], boats: n, laden: [true, false] };
        let mut asked = 0;
        for _ in 0..2 {
            b.set(std::slice::from_ref(&ferry), |_| {
                asked += 1;
                let ends = [DVec2::ZERO, DVec2::new(900.0, 500.0)];
                let berth = |at: DVec2, x: f64| Berth { at, ahead: at + DVec2::new(x, 0.0), off: DVec2::Y };
                Some(([berth(ends[0], 20.0), berth(ends[1], -20.0)], vec![DVec2::new(600.0, 0.0)]))
            });
        }
        assert_eq!(asked, 1, "the way is found once");
        b
    }

    #[test]
    fn a_boat_goes_to_and_fro_and_never_jumps() {
        let b = boats(1);
        let c = &b.courses[0];
        let mut last = c.now(0, 0.0).0;
        let mut ends = [f64::MAX; 2];
        for k in 1..12_000 {
            let (n, full) = c.now(0, f64::from(k) * 0.05);
            assert!(n.at.distance(last.at) < SPEED[1] * 0.06, "jump at {k}");
            assert!(n.ahead.dot(last.ahead) > 0.99, "spun at {k}");
            assert!(n.go < 0.01 || n.hoisted > 0.99, "moves without a sail at {k}");
            if n.go > 0.5 {
                assert_eq!(full, n.ahead.x > 0.0, "goods go one way only");
            }
            ends = [ends[0].min(n.at.distance(DVec2::ZERO)), ends[1].min(n.at.distance(DVec2::new(900.0, 500.0)))];
            last = n;
        }
        assert!(ends.iter().all(|m| *m < 1.0), "{ends:?}");
    }

    #[test]
    fn a_boat_lies_along_its_landing_stage_on_the_water_side() {
        for water in [DVec2::new(60.0, 90.0), DVec2::new(-60.0, -90.0)] {
            let b = Berth::beside((DVec2::ZERO, 0.0), water);
            assert!(b.at.y * water.y > 0.0 && b.at.y.abs() > 8.0 && b.off.y * water.y > 0.0, "{b:?}");
            let ahead = b.ahead - b.at;
            assert!(ahead.x * water.x > 0.0 && ahead.normalize().x.abs() > 0.98, "{b:?}");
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
