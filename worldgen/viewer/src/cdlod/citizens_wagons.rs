//! Travelling wagons (citizens.rs, art/wagons.wgsl): carriers who ply the roads between villages.
//!
//! Each road with room for it has a round: out along one side, a loop on open ground short of
//! the village, back along the other side, and a loop at that end. A wagon rests on each loop.
//! A team is a wagon, two oxen abreast before it, whoever leads them and somebody walking
//! behind, all set on the same line at their own distance along it, so on a bend the oxen turn
//! first and the wagon follows its pole. As with everybody else, where they are follows from the
//! clock alone.

use glam::DVec2;

use super::citizens::{Act, Citizen, Crowd, Deck, Dress, Footing, Load, Route, WAGON_M, mix, share, stroll, walk_s};
use super::citizens_village::deck;
use super::roads::Road;
use super::settlement::{Land, MIN_STREAM_HALF_M, Settlement, hash_at};
use crate::world::World;

use super::RiverSegment;

/// An ox's pace (m/s): people on foot overtake them.
const SPEED: f64 = 1.9;
/// Time spent on each loop (s), and between one wagon and the next on a round, at the least.
const REST_S: f64 = 75.0;
const APART_S: f64 = 420.0;
/// Their side of the road, clear of people on foot (m), and the same on a bridge.
const LANE_M: f64 = 3.1;
const BRIDGE_LANE_M: f64 = 1.5;
/// From the wagon's middle (m): its axles (`WAGON_AXLE` in art/wagons.wgsl), the oxen, their
/// yoke (`POLE` there), who leads and who follows.
const AXLE_M: f64 = 0.3 * WAGON_M;
const OXEN_M: f64 = 5.3;
const YOKE_M: f64 = 1.03 * WAGON_M;
const LEADER_M: f64 = 9.6;
const FOLLOWER_M: f64 = -6.0;
/// Each ox from the pole (m).
const ABREAST_M: f64 = 0.95;
/// The loop: its middle beyond where it leaves the road, and its radius (m).
const LOOP_FAR_M: f64 = 30.0;
const LOOP_M: f64 = 13.0;
/// Steepest ground a loop is laid on.
const LOOP_GRADE: f64 = 0.12;
/// More than the length of a team: the line is carried on by this at both ends (m).
const LEAD_M: f64 = 40.0;

pub struct Round {
    seed: u32,
    /// From the first resting place all the way round, with `LEAD_M` more at either end.
    line: Route,
    length: f64,
    /// How far round the other resting place is.
    half_m: f64,
    decks: Vec<Deck>,
    /// The trodden loops at its ends, from the road and back to it.
    turnings: [Vec<DVec2>; 2],
    wagons: u32,
}

/// The loop off a road at `p` for somebody coming along `ahead` on its right, back to its other
/// side. The second point is where they rest.
fn turning(p: DVec2, ahead: DVec2) -> Vec<DVec2> {
    let at = |x: f64, right: f64| p + ahead * x + ahead.perp() * right;
    let round = [130.0_f64, 90.0, 50.0, 15.0, -15.0, -50.0, -90.0, -130.0];
    let on = |a: &f64| at(LOOP_FAR_M + LOOP_M * a.to_radians().cos(), LOOP_M * a.to_radians().sin());
    round.iter().map(on).collect()
}

/// Cuts the corners of a closed line.
fn rounded(line: &[DVec2]) -> Vec<DVec2> {
    let next = line.iter().cycle().skip(1);
    line.iter().zip(next).flat_map(|(a, b)| [a.lerp(*b, 0.25), a.lerp(*b, 0.75)]).collect()
}

impl Round {
    /// Along `road` between the places `from` and `to` along it (m), where its loops leave it.
    fn new(road: &Route, decks: Vec<Deck>, from: f64, to: f64, seed: u32) -> Self {
        let n = ((to - from) / 8.0).ceil() as u32;
        let steps: Vec<(DVec2, DVec2)> = (0..=n)
            .map(|k| {
                let s = from + (to - from) * f64::from(k) / f64::from(n);
                let (p, ahead) = road.walk(s, 0.0);
                // Over to the middle for a bridge, in good time.
                let off = decks.iter().map(|d| p.distance(d.pos) - d.length * 0.5).fold(f64::INFINITY, f64::min);
                let t = ((off - 10.0) / 25.0).clamp(0.0, 1.0);
                (p, ahead.perp() * (BRIDGE_LANE_M + (LANE_M - BRIDGE_LANE_M) * t * t * (3.0 - 2.0 * t)))
            })
            .collect();
        let loops = [(from, -1.0), (to, 1.0)].map(|(s, way)| {
            let (p, ahead) = road.walk(s, 0.0);
            turning(p, ahead * way)
        });
        let mut line: Vec<DVec2> = loops[0].clone();
        line.extend(steps.iter().map(|(p, right)| *p + *right));
        line.extend(&loops[1]);
        line.extend(steps.iter().rev().map(|(p, right)| *p - *right));
        let mut line = (0..3).fold(line, |l, _| rounded(&l));
        // From the first resting place.
        let nearest = |line: &[DVec2], p: DVec2| {
            (0..line.len()).min_by(|a, b| line[*a].distance(p).total_cmp(&line[*b].distance(p))).unwrap_or(0)
        };
        let first = nearest(&line, loops[0][1]);
        line.rotate_left(first);
        let other = nearest(&line, loops[1][1]);
        line.push(line[0]);
        let length = Route::new(line.clone()).length();
        let half_m = Route::new(line[..=other].to_vec()).length();
        // Both ends go on over the start of the next round and the end of the last.
        let ring = Route::new(line.clone());
        let lead = LEAD_M as u32;
        let before = (0..lead).map(|k| ring.point(length - LEAD_M + f64::from(k)));
        let after = (1..=lead).map(|k| ring.point(f64::from(k)));
        let line = Route::new(before.chain(line).chain(after).collect());
        let turnings = [(from, &loops[0]), (to, &loops[1])].map(|(s, l)| {
            let off = road.point(s);
            std::iter::once(off).chain(l.iter().copied()).chain([off]).collect()
        });
        let mut round = Self { seed, line, length, half_m, decks, turnings, wagons: 1 };
        round.wagons = (round.period_s() / APART_S).floor().max(1.0) as u32;
        round
    }

    fn period_s(&self) -> f64 {
        walk_s(self.half_m, SPEED) + walk_s(self.length - self.half_m, SPEED) + 2.0 * REST_S
    }

    /// How far round the `k`-th wagon is, and how full its pace.
    fn along(&self, k: u32, time_s: f64) -> (f64, f64) {
        let period = self.period_s();
        let t = time_s + (share(self.seed, 1) + f64::from(k) / f64::from(self.wagons)) * period;
        let t = t.rem_euclid(period);
        let out_s = walk_s(self.half_m, SPEED);
        if t < out_s + REST_S {
            return stroll(t, self.half_m, SPEED);
        }
        let (s, pace) = stroll(t - out_s - REST_S, self.length - self.half_m, SPEED);
        (self.half_m + s, pace)
    }

    /// The line `s` metres round (`s` up to `LEAD_M` beyond either end).
    fn walk(&self, s: f64) -> (DVec2, DVec2) {
        // (`Route::walk` is on the line where it ends, but no team comes so far.)
        self.line.walk(s + LEAD_M, 0.0)
    }

    /// The `k`-th team: the wagon first.
    fn team(&self, k: u32, time_s: f64) -> [Citizen; 5] {
        let (s, pace) = self.along(k, time_s);
        let id = mix(self.seed, 100 + k);
        let (front, back) = (self.walk(s + AXLE_M).0, self.walk(s - AXLE_M).0);
        let ahead = (front - back).normalize_or(DVec2::X);
        let pole = self.walk(s + YOKE_M).0 - front;
        let base = Citizen {
            id,
            pos: (front + back) * 0.5,
            ahead,
            footing: Footing::Ground,
            act: Act::Walk,
            load: Load::None,
            dress: Dress::Wagon,
            child: false,
            walked: s,
            // Of a wagon this says how far its pole is turned.
            pace: ahead.angle_to(pole),
        };
        // Both oxen are of one breed, red or Highland for the most part.
        let breed = [0, 0, 2, 2, 1][(share(id, 2) * 4.999) as usize];
        let ox = |n: u32, side: f64| {
            let (p, ahead) = self.walk(s + OXEN_M);
            let own = share(id, 5 + n) * 1.4; // they do not keep step
            Citizen { id: mix(id, n) & !3 | breed, pos: p + ahead.perp() * side * ABREAST_M, ahead, dress: Dress::Bull, walked: s + own, pace, ..base }
        };
        let on_foot = |n: u32, off: f64, side: f64, dress: Dress, load: Load| {
            let (p, ahead) = self.walk(s + off);
            Citizen { id: mix(id, n), pos: p + ahead.perp() * side, ahead, dress, load, pace, ..base }
        };
        let leader = on_foot(3, LEADER_M, 0.0, Dress::Farmer, Load::Staff);
        let follower = on_foot(4, FOLLOWER_M, 0.5, Dress::Village, if share(id, 4) < 0.5 { Load::Basket } else { Load::None });
        [base, ox(1, -1.0), ox(2, 1.0), leader, follower].map(|c| {
            let on = self.decks.iter().find(|d| d.holds(c.pos));
            Citizen { footing: on.map_or(Footing::Ground, |d| Footing::Bridge(*d)), ..c }
        })
    }

    pub fn wagons(&self, crowd: &mut Crowd) {
        for k in 0..self.wagons {
            if crowd.sees(self.walk(self.along(k, crowd.time_s).0).0, 15.0) {
                self.team(k, crowd.time_s).iter().for_each(|c| crowd.add(c));
            }
        }
    }

    pub fn turnings(&self) -> &[Vec<DVec2>; 2] {
        &self.turnings
    }
}

/// Where the `n`-th wagon of all is, for the headless tools.
#[cfg(not(target_arch = "wasm32"))]
pub fn site(rounds: &[Round], n: usize, time_s: f64) -> Option<DVec2> {
    let (round, k) = rounds.iter().flat_map(|r| (0..r.wagons).map(move |k| (r, k))).nth(n)?;
    let at = |s: f64| round.team(k, s)[0].pos;
    let next = |there: &dyn Fn(f64) -> bool| (0..round.period_s() as u32).map(|i| time_s + f64::from(i)).find(|s| there(*s)).unwrap_or(-1.0);
    log::info!(
        "wagon {n} at {:.0}, rests at {:.0}, on a bridge at {:.0}",
        at(time_s), next(&|s| round.along(k, s).1 == 0.0), next(&|s| round.decks.iter().any(|d| d.holds(at(s))))
    );
    Some(at(time_s))
}

/// A round for each road that has dry, open and level ground for a loop near both ends.
pub fn rounds(world: &World, cell_m: f64, rivers: &[RiverSegment], roads: &[Road], towns: &[Settlement]) -> Vec<Round> {
    roads.iter().filter_map(|r| round(world, cell_m, rivers, r, towns)).collect()
}

fn round(world: &World, cell_m: f64, rivers: &[RiverSegment], road: &Road, towns: &[Settlement]) -> Option<Round> {
    const STEP_M: f64 = 10.0;
    let way = Route::new(road.points.clone());
    let decks: Vec<Deck> = road.bridges.iter().map(deck).collect();
    let free = |p: DVec2, land: &Land| {
        land.freeboard(p) > 0.6
            && land.streams.iter().all(|c| c.hw < MIN_STREAM_HALF_M || c.edge(p) > 5.0)
            && towns.iter().flat_map(Settlement::parcels).all(|q| q.distance(p) > 3.0)
    };
    // The nearest place to an end of the road that will do; `way_in` is 1 at the far end.
    let place = |way_in: f64| {
        let l = way.length();
        let most = (l * 0.4).min(500.0);
        let from_end = |d: f64| if way_in > 0.0 { l - d } else { d };
        let ends: Vec<DVec2> = [0.0, most].map(|d| way.point(from_end(d))).into();
        let room = LOOP_FAR_M + LOOP_M + most;
        let land = Land::within(world, cell_m, rivers, ends[0].min(ends[1]) - room, ends[0].max(ends[1]) + room);
        (0..(most / STEP_M) as u32).map(|k| 45.0 + f64::from(k) * STEP_M).take_while(|d| *d < most).map(from_end).find(|s| {
            let (p, ahead) = way.walk(*s, 0.0);
            let (ahead, middle) = (ahead * way_in, p + ahead * way_in * LOOP_FAR_M);
            let rim = |r: f64| (0..12).map(move |i| middle + DVec2::from_angle(f64::from(i) * std::f64::consts::TAU / 12.0) * r);
            let level = land.height(middle);
            rim(LOOP_M + 3.0).chain(rim(LOOP_M - 4.0)).chain([middle, p + ahead * 8.0]).all(|q| free(q, &land))
                && rim(LOOP_M).all(|q| (land.height(q) - level).abs() < LOOP_M * LOOP_GRADE)
                && decks.iter().all(|d| d.pos.distance(middle) > d.length * 0.5 + LOOP_FAR_M + 10.0)
        })
    };
    let (from, to) = (place(-1.0)?, place(1.0)?);
    (to - from > 150.0).then(|| Round::new(&way, decks, from, to, mix(hash_at(road.points[0]), 0xCA47)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Round> {
        let one = |i: u32| {
            let bend = f64::from(i) * 12.0;
            let way = Route::new((0..=90).map(|k| DVec2::new(f64::from(k) * 14.0, bend * (f64::from(k) * 0.11).sin())).collect());
            let (p, ahead) = way.walk(600.0, 0.0);
            let bridge = Deck { pos: p, yaw: ahead.to_angle(), length: 18.0, width: 6.4, hump: 0.8 };
            Round::new(&way, vec![bridge], 60.0, way.length() - 60.0, 1 + i)
        };
        (0..4).map(one).collect()
    }

    #[test]
    fn a_team_goes_round_without_jumps_or_spins() {
        for r in some() {
            let mut last = r.team(0, 0.0);
            for i in 1..(r.period_s() * 1.05 / 0.1) as u32 {
                let now = r.team(0, f64::from(i) * 0.1);
                for (n, (a, b)) in last.iter().zip(&now).enumerate() {
                    let (d, round) = (a.pos.distance(b.pos), a.ahead.angle_to(b.ahead).abs());
                    assert!(d < 0.45, "{n} jumps {d} m at {i}");
                    assert!(round < 0.12, "{n} spins {round} at {i}");
                }
                last = now;
            }
        }
    }

    #[test]
    fn the_wagon_follows_its_oxen() {
        for r in some() {
            for i in 0..(r.period_s() / 0.5) as u32 {
                let [wagon, a, b, leader, _] = r.team(0, f64::from(i) * 0.5);
                assert!(wagon.pace.abs() < 0.75, "the pole is turned {}", wagon.pace);
                let yoke = wagon.pos + wagon.ahead * AXLE_M + DVec2::from_angle(wagon.pace).rotate(wagon.ahead) * (YOKE_M - AXLE_M);
                let necks = (a.pos + b.pos) * 0.5 + a.ahead * (YOKE_M - OXEN_M);
                assert!(yoke.distance(necks) < 0.6, "the yoke is {} m off their necks", yoke.distance(necks));
                assert!(leader.pos.distance(a.pos) > 3.0);
                for d in r.decks.iter().filter(|d| d.holds(wagon.pos)) {
                    let off = (wagon.pos - d.pos).dot(DVec2::from_angle(d.yaw).perp()).abs();
                    assert!(off + 0.2 * WAGON_M < d.width * 0.5, "{off} m from the middle of a bridge");
                }
            }
        }
    }

    #[test]
    fn wagons_on_one_round_keep_apart() {
        for r in some() {
            for i in 0..(r.period_s() / 2.0) as u32 {
                let at: Vec<DVec2> = (0..r.wagons).map(|k| r.team(k, f64::from(i) * 2.0)[0].pos).collect();
                for (k, p) in at.iter().enumerate() {
                    assert!(at[..k].iter().all(|q| q.distance(*p) > 4.0), "two wagons in one place");
                }
            }
        }
    }

    #[test]
    fn wagons_keep_dry_and_off_the_fields() {
        let scale = super::super::ScaleConfig::default();
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let mut towns = super::super::settlement::tests::towns_of(&world, &scale, &rivers);
        let roads = super::super::roads::plan(&world, scale.cell_m, &rivers, &mut towns);
        let all = rounds(&world, scale.cell_m, &rivers, &roads, &towns);
        assert!(all.len() * 2 >= roads.len(), "{} rounds on {} roads", all.len(), roads.len());
        let land = Land::within(&world, scale.cell_m, &rivers, DVec2::NEG_INFINITY, DVec2::INFINITY);
        for r in &all {
            let steps = (r.length / 5.0) as u32;
            let (mut wet, mut trod) = (0, 0);
            for i in 0..steps {
                let p = r.walk(f64::from(i) * 5.0).0;
                let over = r.decks.iter().any(|d| d.pos.distance(p) < d.length * 0.5 + 4.0);
                wet += u32::from(!over && land.freeboard(p) < 0.0);
                trod += u32::from(towns.iter().flat_map(Settlement::parcels).any(|q| q.distance(p) <= 0.0));
            }
            assert!(wet * 100 <= steps && trod * 100 <= steps, "{wet} steps in water and {trod} on fields of {steps}");
        }
    }
}
