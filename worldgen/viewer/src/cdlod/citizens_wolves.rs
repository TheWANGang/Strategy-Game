//! Wolves (citizens.rs, art/wolves.wgsl): an early enemy. Each village has a pack in the wild
//! land beyond its fields.
//!
//! A pack has a den and a raid it goes on over and over. It lies up, howls, and sets off in
//! single file behind its leader; short of the fields it fans out, stalks, rushes, and stands
//! at bay in a half ring, teeth bare; then it goes home. As with everybody else, where a wolf
//! is follows from the clock alone. Until the game has enemies the raid is only shown: it stops
//! at the edge of the village's land and harms nobody.

use glam::DVec2;

use super::citizens::{mix, settled, share, stroll, turn, walk_s, Act, Citizen, Crowd, Dress, Footing, Load, Route};
use super::settlement::{hash_at, Land, Settlement, MIN_STREAM_HALF_M};
use super::RiverSegment;
use crate::world::World;

const TROT: f64 = 4.4;
const CREEP: f64 = 1.1;
const RUN: f64 = 12.0;
/// From nose to nose in file (m).
const FILE_M: f64 = 5.6;
/// How far they stalk, and then rush (m).
const STALK_M: f64 = 15.0;
const RUSH_M: f64 = 34.0;
/// The half ring: how far from its middle, and the angle between two of them.
const RING_M: f64 = 12.5;
const RING_STEP: f64 = 0.46;
/// Side by side in the line they stalk in (m).
const LINE_M: f64 = 6.5;
/// They lie up this long, howl this long before they go, and stand at bay this long (s).
const REST_S: f64 = 40.0;
const HOWL_S: f64 = 14.0;
const BAY_S: f64 = 24.0;
/// Clear of water on either side of their trail (m), and the least height above it.
const DRY_M: f64 = 16.0;
const DRY_UP_M: f64 = 0.6;

/// One way gone on foot, at a pace.
struct Leg {
    from_s: f64,
    route: Route,
    speed: f64,
    act: Act,
}

impl Leg {
    fn over_s(&self) -> f64 {
        self.from_s + walk_s(self.route.length(), self.speed)
    }

    fn sets_out(&self) -> DVec2 {
        self.route.walk(0.0, 0.0).1
    }

    fn comes_in(&self) -> DVec2 {
        self.route.walk(self.route.length(), 0.0).1
    }
}

struct Wolf {
    id: u32,
    dress: Dress,
    /// Out, stalk, rush, home.
    legs: [Leg; 4],
    /// What it does at the den, and the way it faces there.
    lies: Act,
    den_faces: DVec2,
    howls_s: f64,
}

pub struct Pack {
    seed: u32,
    /// A circle that holds everywhere they go.
    middle: DVec2,
    reach_m: f64,
    /// What they stand round at bay.
    quarry: DVec2,
    period_s: f64,
    wolves: Vec<Wolf>,
}

/// The trail from the den to the last point before they fan out: straight, but for a wander.
fn trail(den: DVec2, to: DVec2, seed: u32) -> Vec<DVec2> {
    let (d, l) = ((to - den).normalize_or(DVec2::X), den.distance(to));
    let n = (l / 9.0).ceil().max(2.0) as usize;
    let (a, b) = (share(seed, 1) * 6.0, share(seed, 2) * 6.0);
    let at = |i: usize| {
        let t = i as f64 / n as f64;
        let s = t * l;
        let still = (t * (1.0 - t) * 4.0).min(1.0);
        den + d * s + d.perp() * still * (10.0 * (s / 38.0 + a).sin() + 4.0 * (s / 17.0 + b).sin())
    };
    (0..=n).map(at).collect()
}

/// Left and right of the leader by turns: 0, 1, -1, 2, -2 and so on.
fn rank(k: usize) -> f64 {
    let n = k.div_ceil(2) as f64;
    if k % 2 == 1 { n } else { -n }
}

impl Pack {
    /// A pack that dens at `den` and raids towards `quarry`.
    fn new(den: DVec2, quarry: DVec2, seed: u32) -> Self {
        let count = 5 + (share(seed, 3) * 3.999) as usize;
        let ahead = (quarry - den).normalize_or(DVec2::X);
        let line = quarry - ahead * (RING_M + RUSH_M + STALK_M);
        let way = trail(den, line - ahead * 24.0, seed);
        let back: Vec<DVec2> = way.iter().rev().copied().collect();

        // Where each lies, stands in line, and stands at bay.
        // (On an arc behind the den, so that no two cross on the way in or out.)
        let lair = |k: usize| den - DVec2::from_angle(rank(k) * 0.42).rotate(ahead) * (9.5 + 4.5 * share(mix(seed, k as u32), 5));
        let lined = |k: usize| line + ahead.perp() * rank(k) * LINE_M + ahead * (rank(k).abs() * 2.2 + share(mix(seed, k as u32), 6));
        let ring = |k: usize| quarry - DVec2::from_angle(-rank(k) * RING_STEP).rotate(ahead) * (RING_M + share(mix(seed, k as u32), 7));

        let route = |from: DVec2, by: &[DVec2], to: DVec2| Route::new(std::iter::once(from).chain(by.iter().copied()).chain([to]).collect());
        // In file: each comes onto the trail so long after the one before it.
        let in_file = |from: &dyn Fn(usize) -> DVec2, onto: DVec2| {
            let most = (0..count).map(|k| from(k).distance(onto)).fold(0.0, f64::max);
            (0..count).map(|k| (k as f64 * FILE_M + most - from(k).distance(onto)) / TROT).collect::<Vec<_>>()
        };

        let out_s = in_file(&lair, way[0]);
        let out: Vec<Leg> = (0..count).map(|k| Leg { from_s: out_s[k], route: route(lair(k), &way, lined(k)), speed: TROT, act: Act::Walk }).collect();
        let lined_up = out.iter().map(Leg::over_s).fold(0.0, f64::max) + 2.0;
        let own = |k: usize, n: u32| share(mix(seed, k as u32), n);
        let creep = |k: usize| Leg { from_s: lined_up + 1.6 * own(k, 8), route: route(lined(k), &[], lined(k) + ahead * STALK_M), speed: CREEP, act: Act::Hunt };
        let crept = lined_up + 1.6 + walk_s(STALK_M, CREEP) + 3.0;
        // The leader breaks first, and the rest with it.
        let rush = |k: usize| Leg { from_s: crept + 0.3 * rank(k).abs() + 0.2 * own(k, 9), route: route(lined(k) + ahead * STALK_M, &[], ring(k)), speed: RUN, act: Act::Run };
        let home_s = crept + 1.6 + walk_s(RUSH_M + RING_M, RUN) + BAY_S;
        let gone_s = in_file(&ring, back[0]);
        let home = |k: usize| Leg { from_s: home_s + gone_s[k], route: route(ring(k), &back, lair(k)), speed: TROT, act: Act::Walk };

        let wolves: Vec<Wolf> = out
            .into_iter()
            .enumerate()
            .map(|(k, out)| {
                let id = mix(seed, k as u32);
                Wolf {
                    id,
                    dress: if k == 0 { Dress::Alpha } else { Dress::Wolf },
                    legs: [out, creep(k), rush(k), home(k)],
                    lies: if k == 0 || share(id, 10) < 0.3 { Act::Sit } else { Act::Nap },
                    den_faces: DVec2::from_angle((share(id, 11) - 0.5) * 3.0).rotate(ahead),
                    howls_s: HOWL_S - if k == 0 { 0.0 } else { 1.0 + 3.5 * share(id, 12) },
                }
            })
            .collect();
        let period_s = wolves.iter().map(|w| w.legs[3].over_s()).fold(0.0, f64::max) + REST_S + HOWL_S;
        let middle = (den + quarry) * 0.5;
        Self { seed, middle, reach_m: den.distance(quarry) * 0.5 + 45.0, quarry, period_s, wolves }
    }

    /// How far the pack is into its round (s).
    fn clock(&self, time_s: f64) -> f64 {
        (time_s + share(self.seed, 13) * self.period_s).rem_euclid(self.period_s)
    }

    fn at(&self, k: usize, time_s: f64) -> Citizen {
        let w = &self.wolves[k];
        let mut t = self.clock(time_s);
        // Before it is up it is still lying where it came home to.
        if t < w.legs[0].from_s {
            t += self.period_s;
        }
        let now = w.legs.iter().rposition(|l| l.from_s <= t).unwrap_or(0);
        let leg = &w.legs[now];
        let base = Citizen { id: w.id, pos: DVec2::ZERO, ahead: DVec2::X, footing: Footing::Ground, act: leg.act, load: Load::None, dress: w.dress, child: false, walked: 0.0, pace: 0.0 };
        let length = leg.route.length();
        let (since, over) = (t - leg.from_s, leg.over_s() - leg.from_s);
        let next = w.legs.get(now + 1);
        let next_s = next.map_or(self.period_s + w.legs[0].from_s, |l| l.from_s);
        let left = next_s - t;
        if now == 1 {
            // It keeps low from the first step till it breaks, whether it moves or not: it goes
            // on by fits and starts, a paw in the air when it stops.
            let s = stroll(since, length, leg.speed).0;
            let beat = 3.1;
            let s = (s - 0.42 * beat / std::f64::consts::TAU * (s * std::f64::consts::TAU / beat).sin() * 2.2).clamp(0.0, length);
            let (pos, ahead) = leg.route.walk(s, 0.0);
            return Citizen { pos, ahead, walked: s, pace: settled(since, left), ..base };
        }
        if since < over {
            let (s, pace) = stroll(since, length, leg.speed);
            let (pos, ahead) = leg.route.walk(s, 0.0);
            return Citizen { pos, ahead, walked: s, pace, ..base };
        }
        // Standing: come in facing one way, turn to what it is about, and to the way on.
        let busy = since - over;
        let pos = leg.route.walk(length, 0.0).0;
        let came = leg.comes_in();
        let goes = next.unwrap_or(&w.legs[0]).sets_out();
        let (faces, act) = match now {
            0 => (goes, Act::Stand),
            2 => ((self.quarry - pos).normalize_or(came), Act::Snarl),
            _ => (w.den_faces, w.lies),
        };
        const TURN: f64 = 1.6;
        let ahead = if busy < left { turn(came, faces, settled(busy / TURN, 9.0)) } else { turn(goes, faces, settled(left / TURN, 9.0)) };
        // At the den: down to rest, then up to howl before they go.
        let (act, pace) = if now == 3 {
            let to_howl = left - w.howls_s;
            if to_howl > 0.0 { (act, settled(busy, to_howl)) } else { (Act::Howl, settled(-to_howl, left - 1.0).max(0.0)) }
        } else {
            (act, settled(busy, left))
        };
        Citizen { pos, ahead, act, pace, ..base }
    }

    /// Where its leader is, for the headless tools.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn site(&self, time_s: f64) -> glam::DVec3 {
        let c = self.at(0, time_s);
        let l = &self.wolves[0].legs;
        let (t, off) = (self.clock(time_s), time_s - self.clock(time_s));
        log::info!(
            "pack of {} at {:.0} {:.0}, {:?} ({t:.0} s of {:.0}); sets off at {:.0}, stalks {:.0}, rushes {:.0}, at bay {:.0}, home {:.0}, howls {:.0}",
            self.wolves.len(), c.pos.x, c.pos.y, c.act, self.period_s,
            off + l[0].from_s, off + l[1].from_s, off + l[2].from_s, off + l[2].over_s(), off + l[3].from_s, off + self.period_s - HOWL_S
        );
        glam::DVec3::new(c.pos.x, 0.0, c.pos.y)
    }

    pub fn wolves(&self, crowd: &mut Crowd) {
        if crowd.sees(self.middle, self.reach_m) {
            (0..self.wolves.len()).for_each(|k| crowd.add(&self.at(k, crowd.time_s)));
        }
    }
}

/// A pack for each village that has somewhere for one: a den out of sight in rough land, and dry
/// ground all the way from it to the edge of the fields.
pub fn packs(world: &World, cell_m: f64, rivers: &[RiverSegment], towns: &[Settlement]) -> Vec<Pack> {
    towns.iter().filter_map(|st| pack(world, cell_m, rivers, st, towns)).collect()
}

fn pack(world: &World, cell_m: f64, rivers: &[RiverSegment], st: &Settlement, towns: &[Settlement]) -> Option<Pack> {
    const WAYS: u32 = 24;
    let seed = mix(hash_at(st.hearth), 0x0F0F);
    let edge = st.radius() + RING_M + 6.0;
    let most = edge + 420.0;
    let land = Land::within(world, cell_m, rivers, st.hearth - most - 60.0, st.hearth + most + 60.0);
    let t = &world.terrain;
    let thickest = f64::from(t.canopy.iter().copied().max().unwrap_or(1).max(1));
    let canopy = |p: DVec2| {
        let i = t.index((p.x / cell_m).floor() as i64, (p.y / cell_m).floor() as i64);
        i.map_or(0.0, |i| f64::from(t.canopy[i]) / thickest)
    };
    let dry = |p: DVec2| land.freeboard(p) > DRY_UP_M && land.streams.iter().all(|c| c.hw < MIN_STREAM_HALF_M || c.edge(p) > DRY_M);
    let empty = |p: DVec2| towns.iter().all(|o| o.hearth == st.hearth || o.hearth.distance(p) > o.radius());
    let sites = (0..WAYS).flat_map(|i| [190.0, 260.0, 340.0].map(|far| (i, far)));
    let all = sites.filter_map(|(i, far)| {
        let out = DVec2::from_angle((f64::from(i) + share(seed, 20)) * std::f64::consts::TAU / f64::from(WAYS));
        let (quarry, den) = (st.hearth + out * edge, st.hearth + out * (edge + far));
        let way = trail(den, quarry, seed);
        // The way they go and the room they fan out in.
        let fits = way.iter().all(|p| [-1.0, 0.0, 1.0].iter().all(|s| dry(*p + out.perp() * s * 18.0)) && empty(*p));
        let steepest = way.windows(2).map(|w| (land.height(w[0]) - land.height(w[1])).abs() / w[0].distance(w[1])).fold(0.0, f64::max);
        if !fits || steepest > 0.4 {
            return None;
        }
        // Open ground to be seen on, with the wood at their backs.
        let open = way.iter().map(|p| canopy(*p)).sum::<f64>() / way.len() as f64;
        let wood = canopy(den - (quarry - den).normalize_or(DVec2::X) * cell_m).min(0.5);
        Some((open * 3.0 - wood + steepest * 4.0 + 0.1 * share(mix(seed, i), 21), den, quarry))
    });
    all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, den, quarry)| Pack::new(den, quarry, seed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Pack> {
        (0..6).map(|i| Pack::new(DVec2::ZERO, DVec2::from_angle(f64::from(i)) * (250.0 + 40.0 * f64::from(i)), 1 + i)).collect()
    }

    #[test]
    fn wolves_go_round_without_jumps_or_spins() {
        for p in some() {
            for k in 0..p.wolves.len() {
                let mut last = p.at(k, 0.0);
                for i in 1..(p.period_s * 1.1 / 0.05) as usize {
                    let now = p.at(k, i as f64 * 0.05);
                    let d = now.pos.distance(last.pos);
                    assert!(d < 0.8, "{k} jumps {d} m from {:?} to {:?}", last.act, now.act);
                    let round = now.ahead.angle_to(last.ahead).abs();
                    assert!(round < 0.4, "{k} spins {round} from {:?} to {:?}", last.act, now.act);
                    let sinks = (now.pace - last.pace).abs();
                    assert!(now.act != last.act && now.pace.max(last.pace) < 0.2 || now.act == last.act && sinks < 0.2, "{k} snaps {:?} {} to {:?} {}", last.act, last.pace, now.act, now.pace);
                    assert!(p.middle.distance(now.pos) < p.reach_m, "{k} is out of its pack's reach");
                    last = now;
                }
            }
        }
    }

    #[test]
    fn wolves_keep_clear_of_each_other() {
        for p in some() {
            let mut acts = Vec::new();
            for i in 0..(p.period_s / 0.25) as usize {
                let all: Vec<Citizen> = (0..p.wolves.len()).map(|k| p.at(k, i as f64 * 0.25)).collect();
                for (a, x) in all.iter().enumerate() {
                    acts.push(x.act);
                    for (b, y) in all[..a].iter().enumerate() {
                        let d = x.pos.distance(y.pos);
                        assert!(d > 1.7, "{a} {:?} and {b} {:?} are {d} m apart", x.act, y.act);
                    }
                }
            }
            for act in [Act::Walk, Act::Stand, Act::Sit, Act::Nap, Act::Hunt, Act::Run, Act::Snarl, Act::Howl] {
                assert!(acts.contains(&act), "no wolf at {act:?}");
            }
        }
    }

    #[test]
    fn packs_keep_dry_and_out_of_the_villages() {
        let scale = super::super::ScaleConfig::default();
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let rivers = super::super::extract_river_network(&world, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let towns = super::super::settlement::tests::towns_of(&world, &scale, &rivers);
        let all = packs(&world, scale.cell_m, &rivers, &towns);
        assert!(all.len() * 2 >= towns.len(), "{} packs for {} villages", all.len(), towns.len());
        let land = Land::within(&world, scale.cell_m, &rivers, DVec2::NEG_INFINITY, DVec2::INFINITY);
        for p in &all {
            for i in 0..(p.period_s / 2.0) as usize {
                for k in 0..p.wolves.len() {
                    let at = p.at(k, i as f64 * 2.0).pos;
                    assert!(land.freeboard(at) > 0.0, "{k} swims");
                    assert!(land.streams.iter().all(|c| c.hw < MIN_STREAM_HALF_M || c.edge(at) > 0.0), "{k} is in a stream");
                    assert!(towns.iter().all(|t| t.hearth.distance(at) > t.radius() - 5.0), "{k} is in a village");
                }
            }
        }
    }
}
