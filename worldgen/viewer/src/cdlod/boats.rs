//! Fishing boats off the villages of the game that have a fishery, as many as it says (`Boats::set`).
//!
//! A boat has a mooring off the shore and a ground it fishes, and goes round between the two for
//! ever: it lies at anchor, hoists its sail, stands out along one side of a long loop, takes in
//! sail, works its net and comes home along the other side. As with everything that moves here,
//! where it is follows from the clock alone.
//!
//! It is drawn by the ships' means (ships.rs, ship_fields.wgsl) and looks as art/boats.wgsl has
//! it. Those aboard are people like any others (citizens.rs).

use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3, Vec2, Vec3};

use super::citizens::{mix, settled, share, stroll, walk_s, Act, Citizen, Crowd, Dress, Footing, Load};
use super::config::FloatingOrigin;
use super::river_level::GroundHeights;
use super::ships::ShipInst;
use crate::world::World;

/// Drawn size over true size, as houses and people have it.
pub(super) const SIZE: f64 = 2.0;
/// Under sail (m/s, as drawn).
const SPEED: f64 = 4.6;
const MOORED_S: f64 = 50.0;
const FISHING_S: f64 = 95.0;
/// To hoist the sail or take it in.
pub(super) const HOIST_S: f64 = 7.0;
/// Net shot, in the boat's own metres.
const NET_M: f64 = 15.0;
/// Open water on either side of a boat anywhere on its way (m): the shallows are left to the waves.
const CLEAR_M: f64 = 24.0;
/// Heights are read as drawn, so where there is water they are the water's, within this (m).
const LEVEL_M: f64 = 0.1;
/// How far from its landing stage a boat may lie (m).
const REACH_M: f64 = 2_600.0;
/// Between the ways of any two boats (m): room for a net shot from one of them.
const APART_M: f64 = 45.0;
/// The most boats off one village.
pub const MOST: usize = 6;
/// Past this many metres to a dab a boat is not drawn.
pub(super) const SEEN_PX_M: f32 = 6.0;
/// They anchor about this far from the middle of the water they fish (m).
const MOORED_OFF_M: f64 = 100.0;
/// The sail's foot is this far ahead of amidships. `BOAT_MAST_X` in art/boats.wgsl.
const MAST_X: f32 = 0.35;
/// Points along half a loop at which its length is known.
const STEPS: usize = 48;

/// What an instance is. Keep in step with `BOAT_*` in art/boats.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Hull = 16,
    Sail = 17,
    Net = 18,
    Wake = 19,
}

/// The loop a boat sails: an ellipse from its mooring round to its ground and back.
#[derive(Debug, Clone, PartialEq)]
struct Round {
    middle: DVec2,
    /// From the middle to the ground, and to the side it goes out on.
    long: DVec2,
    wide: DVec2,
    /// Length from the mooring at each step to the ground (m). The way home is as long.
    at: Vec<f64>,
}

impl Round {
    fn new(mooring: DVec2, ground: DVec2, wide_m: f64) -> Self {
        let long = (ground - mooring) * 0.5;
        let mut o = Self { middle: (mooring + ground) * 0.5, long, wide: long.perp().normalize_or(DVec2::Y) * wide_m, at: vec![0.0] };
        for k in 1..=STEPS {
            let step = |k: usize| o.point(PI * k as f64 / STEPS as f64);
            let l = o.at[k - 1] + step(k - 1).distance(step(k));
            o.at.push(l);
        }
        o
    }

    /// `a`: 0 at the mooring, half a turn at the ground.
    fn point(&self, a: f64) -> DVec2 {
        self.middle - self.long * a.cos() + self.wide * a.sin()
    }

    /// Points all the way round.
    fn marks(&self) -> impl Iterator<Item = DVec2> + '_ {
        (0..STEPS).map(|i| self.point(TAU * i as f64 / STEPS as f64))
    }

    /// Whether two rounds stay apart, neither crossing the other nor inside it.
    fn keeps_clear_of(&self, other: &Self) -> bool {
        let reach = |r: &Self| r.long.length().max(r.wide.length());
        let d = self.middle.distance(other.middle);
        if d > reach(self) + reach(other) + APART_M {
            return true;
        }
        d > APART_M && self.marks().all(|p| other.marks().all(|q| p.distance(q) > APART_M))
    }

    fn half_m(&self) -> f64 {
        self.at[STEPS]
    }

    /// Place, heading and curvature (1/m, to starboard) `s` metres from the mooring.
    fn sail(&self, s: f64) -> (DVec2, DVec2, f64) {
        let half = self.half_m();
        let (s, home) = if s > half { (s - half, PI) } else { (s, 0.0) };
        let k = self.at.partition_point(|l| *l <= s).clamp(1, STEPS);
        let t = ((s - self.at[k - 1]) / (self.at[k] - self.at[k - 1]).max(1e-9)).clamp(0.0, 1.0);
        let a = home + PI * ((k - 1) as f64 + t) / STEPS as f64;
        let d = self.long * a.sin() + self.wide * a.cos();
        let dd = self.long * a.cos() - self.wide * a.sin();
        (self.point(a), d.normalize_or(DVec2::X), d.perp_dot(dd) / d.length().powi(3).max(1e-9))
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Boat {
    seed: u32,
    round: Round,
    water_y: f64,
}

/// What a boat is about at one moment.
pub(super) struct Now {
    pub at: DVec2,
    pub ahead: DVec2,
    pub curve: f64,
    /// Metres sailed since the mooring, and speed for full speed.
    pub run: f64,
    pub go: f64,
    pub hoisted: f64,
    /// Net in the water (its own metres).
    pub net: f64,
    /// How settled those aboard are at the net.
    pub hauls: f64,
    pub anchored: bool,
}

/// A boat as it is drawn, whatever it is about.
pub(super) struct Rig {
    pub seed: u32,
    /// Drawn size over true size.
    pub size: f64,
    pub water_y: f64,
    /// It carries goods and does not fish: whether it has any aboard.
    pub cargo: Option<bool>,
    /// How many people are aboard besides the two who sail it.
    pub settlers: u32,
}

/// Where they are, forward and to starboard of amidships (m, before `Rig::size`), and what they have
/// with them. Whoever has the bow looks out from it.
const SETTLERS: [(f64, f64, Act, Load); 6] = [
    (2.45, 0.1, Act::Stand, Load::Staff),
    (1.2, 0.42, Act::Sit, Load::None),
    (1.35, -0.42, Act::Stand, Load::Basket),
    (-1.0, -0.4, Act::Sit, Load::None),
    (-1.15, 0.45, Act::Stand, Load::Sack),
    (1.95, -0.3, Act::Sit, Load::None),
];

pub(super) fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Boat {
    fn leg_s(&self) -> f64 {
        walk_s(self.round.half_m(), SPEED)
    }

    fn now(&self, time_s: f64) -> Now {
        let (half, leg) = (self.round.half_m(), self.leg_s());
        // Moored, hoisting, out, taking in, fishing, hoisting, home, taking in.
        let all = MOORED_S + FISHING_S + 2.0 * leg + 4.0 * HOIST_S;
        let mut t = (time_s + share(self.seed, 1) * all).rem_euclid(all);
        let (mut s, mut go, mut hoisted, mut net, mut hauls) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let anchored = t < MOORED_S;
        t -= MOORED_S;
        for (from, rest) in [(0.0, FISHING_S), (half, 0.0)] {
            if t < 0.0 {
                break;
            }
            // The sail fills before she moves and is taken in once she has stopped.
            let up = smooth(t / HOIST_S).min(smooth((leg + 2.0 * HOIST_S - t) / HOIST_S));
            let (gone, pace) = stroll(t - HOIST_S, half, SPEED);
            (s, go, hoisted) = (from + gone, pace, up);
            t -= leg + 2.0 * HOIST_S;
            if t >= 0.0 && rest > 0.0 && t < rest {
                // Shot in a few throws, left to soak, and hauled in hand over hand.
                let shot = smooth(t / (rest * 0.2));
                let left = smooth((rest * 0.97 - t) / (rest * 0.5));
                net = NET_M * shot.min(left);
                hauls = settled(t, rest - t);
            }
            t -= rest;
        }
        let (at, ahead, curve) = self.round.sail(s);
        Now { at, ahead, curve, run: s, go, hoisted, net, hauls, anchored }
    }

    fn rig(&self) -> Rig {
        Rig { seed: self.seed, size: SIZE, water_y: self.water_y, cargo: None, settlers: 0 }
    }

    fn people(&self, crowd: &mut Crowd) {
        if crowd.sees(self.round.middle, self.round.long.length() + self.round.wide.length()) {
            self.rig().people(&self.now(crowd.time_s), crowd);
        }
    }
}

impl Rig {
    /// How she lies on the water: rise (m), and rise per metre forward and to starboard.
    fn sway(&self, time_s: f64, n: &Now) -> [f64; 3] {
        let own = share(self.seed, 2) * TAU;
        let wave = |period: f64, k: f64| (time_s * TAU / period + own * k).sin();
        // Under sail she leans, and lifts her bow a little.
        [0.07 * wave(3.7, 1.0), 0.02 * wave(4.3, 2.0) + 0.012 * n.go, 0.03 * wave(3.1, 3.0) + 0.05 * n.go * wave(9.0, 1.7)]
    }

    /// The way the yard points, off square: braced round to a wind that holds for the whole sea.
    fn brace(&self, n: &Now) -> f64 {
        let wind = DVec2::new(0.6, 0.8);
        let set = (n.ahead.angle_to(wind) * 0.5).sin() * 0.75;
        // Taken in, it lies along the boat.
        1.35 + (set - 1.35) * smooth(n.hoisted * 1.6)
    }

    pub fn draw(&self, n: &Now, time_s: f64, px: f32, origin: &FloatingOrigin, out: &mut Vec<ShipInst>) {
        let [rise, pitch, roll] = self.sway(time_s, n);
        let local = |y: f64| origin.to_local(DVec3::new(n.at.x, y, n.at.y));
        let l = local(self.water_y + rise);
        let yaw = n.ahead.to_angle() as f32;
        let hull = ShipInst {
            pos_yaw: [l.x, l.y, l.z, yaw],
            sway: [pitch as f32, roll as f32, self.size as f32, n.curve as f32],
            place: [0.0; 4],
            anchor: [l.x, l.y, l.z, n.go as f32],
            look: [Kind::Hull as u32, u32::from(n.anchored) | self.cargo.map_or(0, |full| 2 | u32::from(full) << 2), self.seed, 0],
        };
        out.push(hull);
        let (up, brace) = (n.hoisted as f32, self.brace(n) as f32);
        out.push(ShipInst { place: [MAST_X, 0.0, 0.0, brace], look: [Kind::Sail as u32, up.to_bits(), self.seed, 0], ..hull });
        // What lies on the water keeps level.
        let w = local(self.water_y);
        let level = ShipInst { pos_yaw: [w.x, w.y, w.z, yaw], sway: [0.0, 0.0, self.size as f32, n.curve as f32], ..hull };
        if n.net > 1.5 && px < 1.2 {
            out.push(ShipInst { place: [-0.3, 0.0, 0.0, 0.0], look: [Kind::Net as u32, (n.net as f32).to_bits(), self.seed, 0], ..level });
        }
        if px < 2.5 {
            let run = (n.run / self.size) as f32;
            out.push(ShipInst { place: [0.0, up, 0.0, brace], look: [Kind::Wake as u32, run.to_bits(), self.seed, 0], ..level });
        }
    }

    pub fn people(&self, n: &Now, crowd: &mut Crowd) {
        let [rise, pitch, roll] = self.sway(crowd.time_s, n);
        let starboard = n.ahead.perp();
        let mut aboard = |k: u32, x: f64, z: f64, faces: DVec2, (act, load): (Act, Load), pace: f64, dress: Dress| {
            // They stand on the floor boards.
            let y = self.water_y + rise + (0.02 + pitch * x + roll * z) * self.size;
            crowd.add(&Citizen {
                id: mix(self.seed, 40 + k),
                pos: n.at + (n.ahead * x + starboard * z) * self.size,
                ahead: faces,
                footing: Footing::Floor(y),
                act,
                load,
                dress,
                child: false,
                walked: 0.0,
                pace,
            });
        };
        // One sits aft with the steering oar to hand; the other hauls the net, or looks out.
        aboard(0, -2.15, 0.1, n.ahead, (Act::Sit, Load::None), 1.0, Dress::Farmer);
        if n.hauls > 0.0 {
            aboard(1, -0.05, 0.5, starboard, (Act::Draw, Load::None), n.hauls, Dress::Village);
        } else {
            aboard(1, -0.05, 0.5, starboard, (Act::Stand, Load::None), 1.0, Dress::Village);
        }
        for (k, (x, z, act, load)) in (0..self.settlers).zip(SETTLERS) {
            let dress = [Dress::Wayfarer, Dress::Village, Dress::Farmer][k as usize % 3];
            aboard(2 + k, x, z, n.ahead.rotate(DVec2::from_angle(0.5 * share(self.seed, 20 + k) - 0.25)), (act, load), 1.0, dress);
        }
    }
}

/// The ground (world x, z, radius; m) that the shadows of `boats` can lie on, under a sun in direction
/// `sun`, with a shadow map as fine as `texel_m` and `px` metres to a dab.
pub(super) fn shadow_circles(boats: &[ShipInst], origin: &FloatingOrigin, sun: Vec3, texel_m: f32, px: f32) -> Vec<[f32; 3]> {
    // (Half as long again, for ground that falls away.)
    let away = -Vec2::new(sun.x, sun.z) / sun.y.max(0.1) * 1.5;
    // Solids grow with the dab (`boat_box`), and `lt_sunlit` looks a little off the ground.
    let spare = px * 0.6 + (px * 0.8).clamp(0.5, 10.0) + 2.0 * texel_m;
    let mut out = Vec::new();
    for b in boats {
        // What stands along a line in the boat's own metres (forward, to starboard): how far it reaches round it, and how high.
        // As `boat_box` in art/boats.wgsl has them.
        let solids: &[([f32; 2], [f32; 2], f32, f32)] = match b.look[0] {
            k if k == Kind::Hull as u32 => &[([-4.5, 0.0], [6.6, 0.0], 1.7, 2.0), ([MAST_X, 0.0], [MAST_X, 0.0], 0.3, 5.7)],
            k if k == Kind::Sail as u32 => &[([MAST_X, 0.0], [MAST_X, 0.0], 2.6, 5.7)],
            k if k == Kind::Net as u32 => &[([-0.3, 0.0], [-0.3, f32::from_bits(b.look[1]) + 0.6], 1.6, 2.1)],
            _ => continue,
        };
        let size = b.sway[2];
        let at = origin.origin_m + DVec3::new(b.pos_yaw[0].into(), 0.0, b.pos_yaw[2].into());
        let at = Vec2::new(at.x as f32, at.z as f32);
        for &(from, to, wide, high) in solids {
            let (from, to) = (Vec2::from(from) * size, Vec2::from(to) * size);
            let (wide, fall) = (wide * size, away * high * size);
            let steps = |long: f32| (long / wide).ceil() as u32;
            let (along, down) = (steps(from.distance(to)), steps(fall.length()));
            for i in 0..=along {
                let on = from.lerp(to, i as f32 / along.max(1) as f32);
                let on = at + Vec2::from_angle(b.pos_yaw[3]).rotate(on);
                out.extend((0..=down).map(|j| on + fall * (j as f32 / down.max(1) as f32)).map(|p| [p.x, p.y, wide * 1.5 + spare]));
            }
        }
    }
    out
}

/// The boats of one settlement.
#[derive(Debug)]
struct Fleet {
    settlement: usize,
    /// What they are sent to fish round.
    about: DVec2,
    /// Where there is room, the nearest first.
    boats: Vec<Boat>,
    /// How many of them are out.
    out: usize,
}

#[derive(Debug, Default)]
pub struct Boats {
    fleets: Vec<Fleet>,
}

impl Boats {
    /// Says how many are out off each settlement. Room for them is looked for once, about the place
    /// that `from` gives, when the ground has been read: the shore as it is drawn decides where a boat can go.
    pub fn set(&mut self, world: &World, cell_m: f64, relief: f64, ground: &GroundHeights, out: &[(usize, usize, DVec2)]) {
        for f in &mut self.fleets {
            f.out = 0;
        }
        for (settlement, n, at) in out {
            // Sent elsewhere.
            self.fleets.retain(|f| f.settlement != *settlement || f.about == *at);
            if let Some(f) = self.fleets.iter_mut().find(|f| f.settlement == *settlement) {
                f.out = *n;
            } else if *n > 0 && ground.band(0.0, 0.0).is_some() {
                let boats = self.room(world, cell_m, relief, ground, *at);
                log::info!("cdlod boats: room for {} off settlement {settlement}", boats.len());
                self.fleets.push(Fleet { settlement: *settlement, about: *at, boats, out: *n });
            }
        }
    }

    /// Boats with room to sail about a place, clear of all there are.
    fn room(&self, world: &World, cell_m: f64, relief: f64, ground: &GroundHeights, near: DVec2) -> Vec<Boat> {
        let t = &world.terrain;
        let middle = |i: usize| DVec2::new((i % t.width) as f64 + 0.5, (i / t.width) as f64 + 0.5) * cell_m;
        // The sea and lakes; rivers are too narrow to go about in.
        let water = (0..t.width * t.height).filter(|&i| t.bathymetry_m[i] > 0.5 && !t.is_land(i) && middle(i).distance(near) < REACH_M);
        let mut water: Vec<usize> = water.collect();
        // From about the edge of what is marked to fish (`GROUND_M` in town.rs), to sail across it.
        let off = |i: &usize| (middle(*i).distance(near) - MOORED_OFF_M).abs();
        water.sort_by(|a, b| off(a).total_cmp(&off(b)));
        let mut found: Vec<Boat> = Vec::new();
        for i in water {
            if found.len() == MOST {
                break;
            }
            let (cell, water_y) = (middle(i), f64::from(t.water_level_m[i]) * relief);
            let seed = mix(world.manifest.chosen_seed as u32 ^ 0xB0A7, i as u32);
            let mooring = cell + DVec2::new(share(seed, 1) - 0.5, share(seed, 2) - 0.5) * 60.0;
            let afloat = |p: DVec2| ground.at(p).is_some_and(|y| (y - water_y).abs() < LEVEL_M);
            let clear = |r: &Round| self.fleets.iter().flat_map(|f| &f.boats).chain(&found).all(|b| b.round.keeps_clear_of(r));
            let round = find_round(mooring, near, seed, afloat, clear);
            found.extend(round.map(|round| Boat { seed, round, water_y }));
        }
        found
    }

    fn out(&self) -> impl Iterator<Item = &Boat> {
        self.fleets.iter().flat_map(|f| f.boats.iter().take(f.out))
    }

    /// Where the `n`-th boat is at `time_s`, for the headless tools.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn site(&self, n: usize, time_s: f64) -> Option<DVec3> {
        self.out().nth(n).map(|b| {
            let at = b.now(time_s).at;
            DVec3::new(at.x, b.water_y, at.y)
        })
    }

    /// The parts of those within `reach_m` of `target`. `px`: an art pixel (m).
    pub fn draw(&self, target: DVec3, reach_m: f64, px: f32, time_s: f64, origin: &FloatingOrigin, out: &mut Vec<ShipInst>) {
        if px > SEEN_PX_M {
            return;
        }
        for b in self.out() {
            let now = b.now(time_s);
            if now.at.distance(DVec2::new(target.x, target.z)) < reach_m + 80.0 {
                b.rig().draw(&now, time_s, px / SIZE as f32, origin, out);
            }
        }
    }

    pub fn people(&self, crowd: &mut Crowd) {
        self.out().for_each(|b| b.people(crowd));
    }
}

/// A round from `mooring` that is `afloat` all the way, over `fish` if it can be.
fn find_round(mooring: DVec2, fish: DVec2, seed: u32, afloat: impl Fn(DVec2) -> bool, clear: impl Fn(&Round) -> bool) -> Option<Round> {
    let wet = |p: DVec2| (0..8).all(|k| afloat(p + DVec2::from_angle(f64::from(k) * TAU / 8.0) * CLEAR_M));
    if !afloat(mooring) || !wet(mooring) {
        return None;
    }
    let out = (fish - mooring).normalize_or(DVec2::X);
    let first = (share(seed, 3) - 0.5) * 0.9;
    for long in [130.0, 95.0] {
        let long = long * (0.85 + 0.3 * share(seed, 4));
        for k in 0..12 {
            let turn = first + f64::from((k + 1) / 2) * if k % 2 == 0 { -1.0 } else { 1.0 } * PI / 6.0;
            let ground = mooring + DVec2::from_angle(turn).rotate(out) * long;
            let side = if share(seed, 5) < 0.5 { -1.0 } else { 1.0 };
            let round = Round::new(mooring, ground, side * long * (0.36 + 0.12 * share(seed, 6)));
            if round.marks().all(&wet) && clear(&round) {
                return Some(round);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boat() -> Boat {
        Boat { seed: 7, round: Round::new(DVec2::new(50.0, 20.0), DVec2::new(260.0, -40.0), 60.0), water_y: 0.0 }
    }

    #[test]
    fn a_boat_never_jumps_and_goes_the_way_it_points() {
        let b = boat();
        let mut last = b.now(0.0);
        for k in 1..12_000 {
            let n = b.now(f64::from(k) * 0.05);
            let step = n.at - last.at;
            assert!(step.length() < SPEED * 0.05 * 1.1, "jump at {k}: {}", step.length());
            assert!(step.length() < 0.01 || step.normalize().dot(n.ahead) > 0.99, "sideways at {k}");
            assert!(n.ahead.dot(last.ahead) > 0.99, "spun at {k}");
            assert!((n.hoisted - last.hoisted).abs() < 0.02 && (n.net - last.net).abs() < 0.2, "sail or net at {k}");
            assert!(n.go < 0.01 || n.hoisted > 0.99, "moves without a sail at {k}");
            last = n;
        }
    }

    #[test]
    fn the_wake_bends_the_way_the_boat_turned() {
        let r = boat().round;
        let ((_, a, curve), (_, b, _)) = (r.sail(100.0), r.sail(100.5));
        assert!((a.angle_to(b) / 0.5 - curve).abs() < 1e-3);
    }

    #[test]
    fn the_whole_shadow_of_a_boat_is_marked() {
        let origin = FloatingOrigin { origin_m: DVec3::new(4_000.0, 0.0, 9_000.0) };
        for (sun, yaw, size) in [(30f32, 0.4f32, 2.0f32), (30.0, 2.9, 3.0), (12.0, -1.2, 3.0), (85.0, 5.0, 2.0)] {
            let sun = Vec3::new(0.6 * sun.to_radians().cos(), sun.to_radians().sin(), 0.8 * sun.to_radians().cos());
            let part = |kind: Kind, turn: f32| ShipInst {
                pos_yaw: [30.0, 0.0, -20.0, yaw],
                sway: [0.0, 0.0, size, 0.0],
                place: [if kind == Kind::Net { -0.3 } else if kind == Kind::Sail { MAST_X } else { 0.0 }, 0.0, 0.0, turn],
                anchor: [0.0; 4],
                look: [kind as u32, (NET_M as f32).to_bits(), 7, 0],
            };
            // The boxes of `boat_box`, all but the empty corners above the hull.
            let net = NET_M as f32 + 0.6;
            for (kind, lo, hi) in [
                (Kind::Hull, [-4.5, 0.0, -1.5], [6.6, 1.9, 1.7]),
                (Kind::Hull, [0.2, 0.0, -0.1], [0.5, 5.7, 0.1]),
                (Kind::Sail, [-0.5, 1.0, -2.3], [1.2, 5.5, 2.3]),
                (Kind::Net, [-1.6, 0.0, 0.6], [1.6, 1.9, net]),
            ] {
                let b = part(kind, if kind == Kind::Sail { 1.1 } else { 0.0 });
                let circles = shadow_circles(&[b], &origin, sun, 0.1, 0.05);
                for n in 0..9 * 9 * 9 {
                    let t = |k: usize, step: usize| lo[k] + (hi[k] - lo[k]) * ((n / step) % 9) as f32 / 8.0;
                    let q = Vec3::new(t(0, 1), t(1, 9), t(2, 81));
                    let flat = Vec2::from_angle(b.place[3]).rotate(Vec2::new(q.x, q.z)) + Vec2::new(b.place[0], 0.0);
                    let flat = Vec2::from_angle(yaw).rotate(flat * size) + Vec2::new(4_030.0, 8_980.0);
                    let p = flat - Vec2::new(sun.x, sun.z) / sun.y * q.y * size;
                    assert!(circles.iter().any(|c| (p.x - c[0]).abs().max((p.y - c[1]).abs()) <= c[2]), "{kind:?} at {q} is left out");
                }
            }
        }
    }

    #[test]
    fn rounds_keep_off_the_land() {
        // Land west of x = 0.
        let r = find_round(DVec2::new(40.0, 0.0), DVec2::new(140.0, 0.0), 3, |p| p.x > 0.0, |_| true).expect("room");
        assert!((0..100).all(|k| r.point(f64::from(k) * TAU / 100.0).x > CLEAR_M * 0.9));
        let near = |r: &Round| find_round(DVec2::new(60.0, 90.0), DVec2::new(140.0, 0.0), 4, |p| p.x > 0.0, |o| r.keeps_clear_of(o));
        let other = near(&r);
        assert!(other.is_none_or(|o| o.marks().all(|p| r.marks().all(|q| p.distance(q) > APART_M))));
        assert!(!r.keeps_clear_of(&r));
        assert!(find_round(DVec2::new(5.0, 0.0), DVec2::ZERO, 3, |p| p.x > 0.0, |_| true).is_none());
    }

    #[test]
    fn a_village_has_as_many_boats_as_it_says() {
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let t = &world.terrain;
        let cell_m = super::super::config::ScaleConfig::default().cell_m;
        // The ground as the map has it: level water, and land well above it.
        let mut ground = GroundHeights::over([(t.width as f64 * cell_m) as f32, (t.height as f64 * cell_m) as f32]);
        let y = ground.points().into_iter().map(|p| {
            let i = t.index((f64::from(p[0]) / cell_m) as i64, (f64::from(p[1]) / cell_m) as i64);
            i.map_or(0.0, |i| t.water_level_m[i] + if t.is_land(i) { 9.0 } else { 0.0 })
        });
        let y: Vec<f32> = y.collect();
        let sea = |x: i64, y: i64| t.index(x, y).is_some_and(|i| !t.is_land(i));
        let coast = (0..t.width * t.height).filter(|i| t.is_land(*i)).map(|i| ((i % t.width) as i64, (i / t.width) as i64)).find(|(x, y)| sea(x + 4, *y)).unwrap();
        let coast = DVec2::new(coast.0 as f64, coast.1 as f64) * cell_m;
        let mut boats = Boats::default();
        boats.set(&world, cell_m, 1.0, &ground, &[(3, 2, coast)]);
        assert!(boats.fleets.is_empty(), "looked before the ground was read");
        ground.fill(y);
        boats.set(&world, cell_m, 1.0, &ground, &[(3, 2, coast)]);
        assert_eq!(boats.fleets.len(), 1, "one to a village");
        assert_eq!(boats.out().count(), 2);
        assert!((2..=MOST).contains(&boats.fleets[0].boats.len()));
        boats.set(&world, cell_m, 1.0, &ground, &[]);
        assert_eq!(boats.out().count(), 0);

        // Out on open water they are seen at the place they are sent to.
        let open = |x: i64, y: i64| (-3..=3).all(|i| (-3..=3).all(|j| sea(x + i, y + j)));
        let spot = (0..t.width * t.height).map(|i| ((i % t.width) as i64, (i / t.width) as i64)).find(|(x, y)| open(*x, *y)).unwrap();
        let spot = (DVec2::new(spot.0 as f64, spot.1 as f64) + 0.5) * cell_m;
        boats.set(&world, cell_m, 1.0, &ground, &[(3, 2, spot)]);
        assert_eq!(boats.out().count(), 2);
        let furthest = boats.out().flat_map(|b| b.round.marks()).map(|p| p.distance(spot)).fold(0.0, f64::max);
        assert!(furthest < 210.0, "{furthest:.0} m off");
    }
}
