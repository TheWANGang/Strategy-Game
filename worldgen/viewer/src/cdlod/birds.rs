//! Birds, and the small things the air carries: butterflies, falling leaves, petals, thistledown.
//!
//! Which birds a place has follows from the land: gulls on the coast, eagles over crags, kites
//! over open country, rooks where woods meet fields, starlings over fens, swans on lakes, and
//! doves, swallows and storks about the villages; geese cross everything, high up. Like people
//! (citizens.rs) they are a pure function of time: nothing is stored or stepped, a frame can be
//! drawn again from its clock, and only the flocks in view are worked out.
//!
//! A flock says where each of its birds is at a time (`Flock::at`). How a bird holds itself
//! (heading, climb, lean into the turn, how hard it beats) follows from that by looking a moment
//! before and after. What it looks like is art/birds.wgsl.

use std::f64::consts::TAU;

use glam::{DVec2, DVec3, Vec3};

use super::citizens::{mix, share};
use super::config::FloatingOrigin;
use super::river_level::GroundHeights;
use super::weather::Weather;
use crate::world::World;

/// Parts to a bird: `BIRD_PARTS` in art/birds.wgsl.
pub const PARTS: u32 = 10;
pub const MAX_BIRDS: usize = 1536;
/// Art pixel (m) up to which their shadows are drawn.
const SHADOW_PX_M: f64 = 0.6;
/// The wind blows the way smoke and clouds go (`WEATHER_WIND` in art/weather.wgsl).
const WIND: DVec2 = DVec2::new(0.57, -0.82);
/// Squares the land is shared out in, one flock at most to each (m).
const SQUARE_M: f64 = 900.0;

/// Keep in step with `BIRD_*` in art/birds.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Rook = 0,
    Gull = 1,
    Kite = 2,
    Eagle = 3,
    Goose = 4,
    Swallow = 5,
    Dove = 6,
    Starling = 7,
    Stork = 8,
    Swan = 9,
    Butterfly = 10,
    Leaf = 11,
    Petal = 12,
    Down = 13,
}

/// What a kind is like: drawn size (m: twice life as people are, and a third over that as cats
/// are, or more for the smallest, or they would be specks), speed (m/s), wing beats a second, and the share of the time it glides.
struct Habit {
    size: f64,
    speed: f64,
    beats: f64,
    glides: f64,
}

impl Kind {
    #[cfg(not(target_arch = "wasm32"))]
    const NAMED: [(&'static str, Kind); 10] = [
        ("rook", Kind::Rook),
        ("gull", Kind::Gull),
        ("kite", Kind::Kite),
        ("eagle", Kind::Eagle),
        ("goose", Kind::Goose),
        ("swallow", Kind::Swallow),
        ("dove", Kind::Dove),
        ("starling", Kind::Starling),
        ("stork", Kind::Stork),
        ("swan", Kind::Swan),
    ];

    fn habit(self) -> Habit {
        let h = |size, speed, beats, glides| Habit { size, speed, beats, glides };
        match self {
            Kind::Rook => h(3.2, 10.0, 2.6, 0.2),
            Kind::Gull => h(4.2, 9.0, 1.9, 0.65),
            Kind::Kite => h(5.4, 8.0, 1.6, 0.85),
            Kind::Eagle => h(6.8, 9.0, 1.2, 0.92),
            Kind::Goose => h(5.2, 16.0, 2.2, 0.0),
            Kind::Swallow => h(1.6, 11.0, 5.0, 0.5),
            Kind::Dove => h(2.4, 12.0, 4.5, 0.25),
            Kind::Starling => h(1.8, 13.0, 6.0, 0.3),
            Kind::Stork => h(5.6, 8.5, 1.3, 0.9),
            Kind::Swan => h(3.4, 0.45, 0.15, 0.0),
            Kind::Butterfly => h(0.55, 1.2, 3.0, 0.2),
            Kind::Leaf => h(0.42, 0.0, 0.0, 0.0),
            Kind::Petal => h(0.25, 0.0, 0.0, 0.0),
            Kind::Down => h(0.22, 0.0, 0.0, 0.0),
        }
    }

    /// Whether they are about: some leave for the winter, and few fly in a storm.
    fn is_about(self, season: i32, w: &Weather) -> bool {
        let winter = season == 2;
        let foul = w.rain.max(w.snow) > 0.3;
        match self {
            Kind::Swallow | Kind::Stork => !winter && !foul,
            Kind::Butterfly | Kind::Down => season != 1 && !winter && !foul,
            Kind::Kite | Kind::Eagle | Kind::Dove | Kind::Starling => !foul,
            Kind::Goose => w.lightning <= 0.0,
            Kind::Rook | Kind::Gull | Kind::Swan | Kind::Leaf | Kind::Petal => true,
        }
    }
}

/// One bird in floating-origin local metres. Keep in step with `BirdF` in bird_fields.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BirdInst {
    place: [f32; 4],
    pose: [f32; 4],
    who: [u32; 4],
}

/// The part of the sky in view, and what is found in it.
pub struct Air {
    target: DVec3,
    /// Along the ground, per metre up, towards the camera.
    lean: DVec2,
    reach_m: f64,
    px_m: f64,
    time_s: f64,
    origin: FloatingOrigin,
    pub birds: Vec<BirdInst>,
}

impl Air {
    pub fn new(target: DVec3, eye: Vec3, half_width_m: f32, aspect: f32, px_m: f32, time_s: f64, origin: FloatingOrigin) -> Self {
        let up = f64::from(eye.y).max(0.1);
        let half = f64::from(half_width_m);
        let reach_m = half.hypot(half / (f64::from(aspect).max(0.1) * up)) + 60.0;
        Self { target, lean: DVec2::new(f64::from(eye.x), f64::from(eye.z)) / up, reach_m, px_m: f64::from(px_m), time_s, origin, birds: Vec::new() }
    }

    pub fn throws_shadows(&self) -> bool {
        self.px_m < SHADOW_PX_M
    }

    /// Whether something within `radius_m` of `p` may be in view: `p` is seen over ground
    /// further off the higher it flies.
    fn sees(&self, p: DVec3, radius_m: f64) -> bool {
        let over = DVec2::new(p.x, p.z) - self.lean * (p.y - self.target.y);
        over.distance(DVec2::new(self.target.x, self.target.z)) < self.reach_m + radius_m
    }

    /// Whether one of this size shows, each going at a zoom of its own as the view widens.
    fn shows(&self, id: u32, size: f64) -> bool {
        size > self.px_m * (0.9 + 0.8 * share(id, 2))
    }

    fn add(&mut self, id: u32, kind: Kind, size: f64, p: DVec3, pose: [f32; 4], effort: f32) {
        if self.birds.len() < MAX_BIRDS && self.shows(id, size) && self.sees(p, 0.0) {
            let l = self.origin.to_local(p);
            self.birds.push(BirdInst { place: [l.x, l.y, l.z, size as f32], pose, who: [id, kind as u32, effort.to_bits(), 0] });
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Flock {
    kind: Kind,
    seed: u32,
    /// The middle of where it lives, at the height it keeps.
    home: DVec3,
    roam_m: f64,
    count: u32,
}

/// Something between -1 and 1 that wanders smoothly; `n` picks which.
fn sway(seed: u32, n: u32, t: f64, period_s: f64) -> f64 {
    let a = share(seed, n) * TAU;
    0.65 * (t * TAU / period_s + a).sin() + 0.35 * (t * TAU / (period_s * 0.618) + a * 2.7).sin()
}

/// A round about nowhere, `reach_m` wide, at `speed`: never the same twice and never standing.
fn round(seed: u32, t: f64, reach_m: f64, speed: f64) -> DVec2 {
    let way = if share(seed, 20) < 0.5 { -1.0 } else { 1.0 };
    let w = speed / (reach_m * 0.8);
    let a = way * w * t + 0.4 * (0.37 * w * t).sin() + share(seed, 21) * TAU;
    let r = reach_m * (0.78 + 0.22 * (0.61 * w * t + share(seed, 22) * TAU).sin());
    DVec2::from_angle(a) * r
}

/// A place in a ball, for the `k`-th of a loose crowd.
fn in_ball(id: u32) -> DVec3 {
    let (a, y) = (share(id, 30) * TAU, share(id, 31) * 2.0 - 1.0);
    let flat = (1.0 - y * y).sqrt();
    DVec3::new(a.cos() * flat, y, a.sin() * flat) * share(id, 32).cbrt()
}

impl Flock {
    /// How far from `home` any of its birds may be (m).
    fn radius(&self) -> f64 {
        self.roam_m * 1.6 + 60.0
    }

    fn id(&self, k: u32) -> u32 {
        mix(self.seed, k + 1)
    }

    fn at(&self, k: u32, t: f64) -> DVec3 {
        let id = self.id(k);
        let speed = self.kind.habit().speed;
        let off = |p: DVec2, y: f64| self.home + DVec3::new(p.x, y, p.y);
        match self.kind {
            // Each on a circle of its own in the same rising air, one above the other.
            Kind::Kite | Kind::Eagle | Kind::Stork => {
                let drift = DVec2::new(sway(self.seed, 1, t, 310.0), sway(self.seed, 2, t, 370.0)) * self.roam_m;
                let r = (14.0 + 9.0 * share(id, 3)) * if self.kind == Kind::Eagle { 1.7 } else { 1.0 };
                let p = drift + round(id, t, r, speed);
                off(p, f64::from(k) * 5.0 + 6.0 * sway(id, 4, t, 70.0))
            }
            // Every one for itself, over the same water or the same roofs.
            Kind::Gull => {
                let p = round(id, t, self.roam_m * (0.35 + 0.6 * share(id, 3)), speed)
                    + DVec2::new(sway(id, 5, t, 23.0), sway(id, 6, t, 29.0)) * 9.0;
                off(p, (share(id, 7) - 0.3) * 22.0 + 5.0 * sway(id, 8, t, 19.0))
            }
            Kind::Swallow => {
                let p = round(id, t, self.roam_m * (0.4 + 0.6 * share(id, 3)), speed)
                    + DVec2::new(sway(id, 5, t, 9.0), sway(id, 6, t, 11.0)) * 4.0;
                off(p, 4.0 * share(id, 7) + 3.5 * sway(id, 8, t, 6.5))
            }
            // Together: all follow one way round, each in its own place about the middle.
            Kind::Rook | Kind::Dove | Kind::Starling => {
                let lag = share(id, 9) * match self.kind {
                    Kind::Rook => 5.0,
                    _ => 0.7,
                };
                let t = t - lag;
                let lead = round(self.seed, t, self.roam_m, speed);
                // The cloud they make draws out, flattens and folds as it goes.
                let q = in_ball(id);
                let (wide, high) = match self.kind {
                    Kind::Rook => (30.0, 10.0),
                    Kind::Dove => (13.0, 5.0),
                    _ => (17.0, 8.0),
                };
                // The wider they are the slower they wheel, or the outermost would race.
                let slow = f64::max(wide / 9.0, 1.4);
                let long = 1.0 + 0.55 * sway(self.seed, 10, t, 21.0 * slow);
                let turned = DVec2::from_angle(1.4 * sway(self.seed, 11, t, 34.0 * slow)).rotate(DVec2::new(q.x * long, q.z / long));
                let fold = 0.35 * (q.x * 3.0 + t * 0.9).sin();
                let own = DVec2::new(sway(id, 12, t, 7.0), sway(id, 13, t, 8.0)) * 0.9;
                off(lead + turned * wide + own, (q.y + fold) * high + 6.0 * sway(self.seed, 14, t, 26.0) + 0.6 * sway(id, 15, t, 5.0))
            }
            // Pairs and families, hardly going anywhere.
            Kind::Swan => {
                let p = round(self.seed, t, self.roam_m, speed);
                let place = DVec2::from_angle(f64::from(k) * 2.4 + share(self.seed, 16) * TAU) * 4.2 * f64::from(k).sqrt();
                off(p + place + DVec2::new(sway(id, 5, t, 90.0), sway(id, 6, t, 110.0)), 0.0)
            }
            _ => self.home,
        }
    }

    fn draw(&self, air: &mut Air) {
        let h = self.kind.habit();
        if h.size <= air.px_m * 0.9 || !air.sees(self.home, self.radius()) {
            return;
        }
        for k in 0..self.count {
            let id = self.id(k);
            let size = h.size * (0.92 + 0.16 * share(id, 1));
            fly(air, id, self.kind, size, |t| self.at(k, t));
        }
    }
}

/// Adds a bird that is at `at(t)`, held as the way it flies has it.
fn fly(air: &mut Air, id: u32, kind: Kind, size: f64, at: impl Fn(f64) -> DVec3) {
    const DT: f64 = 0.12;
    let t = air.time_s;
    let p = at(t);
    if !air.shows(id, size) || !air.sees(p, 0.0) {
        return;
    }
    let h = kind.habit();
    let (v0, v1) = ((p - at(t - DT)) / DT, (at(t + DT) - p) / DT);
    let v = (v0 + v1) * 0.5;
    let flat = DVec2::new(v.x, v.z);
    let speed = flat.length().max(0.05);
    let yaw = flat.to_angle();
    let climb = v.y / speed;
    if kind == Kind::Swan {
        air.add(id, kind, size, p, [yaw as f32, 0.0, 0.0, (t * h.beats + share(id, 40)).rem_euclid(1.0) as f32], 0.0);
        return;
    }
    // A bird leans until its lift carries it round; no further than looks right.
    let turn = DVec2::new(v0.x, v0.z).angle_to(DVec2::new(v1.x, v1.z)) / DT;
    let bank = (1.3 * speed * turn / 9.8).atan().clamp(-1.05, 1.05);
    // Beats, and rests on the air between; climbing is work, coming down is not.
    let rests = 0.5 + 0.5 * sway(id, 41, t, 9.0 + 5.0 * share(id, 42));
    let edge = h.glides - 0.8 * climb;
    let effort = ((rests - edge) / 0.18 + 0.5).clamp(0.0, 1.0);
    let effort = effort * effort * (3.0 - 2.0 * effort) * (0.75 + 0.25 * share(id, 43));
    let beat = (t * h.beats * (0.92 + 0.16 * share(id, 44)) + share(id, 40)).rem_euclid(1.0);
    let pitch = climb.atan().clamp(-0.6, 0.6);
    air.add(id, kind, size, p, [yaw as f32, pitch as f32, bank as f32, beat as f32], effort as f32);
}

#[derive(Debug, Default)]
pub struct Birds {
    flocks: Vec<Flock>,
    /// Per cell: habitat, for what the air near the ground carries.
    habitat: Vec<u8>,
    n: [usize; 2],
    cell_m: f64,
    aloft: Aloft,
}

/// Habitats (worldgen landscape.rs `Habitat`) by what they mean to a bird.
fn is_crag(h: u8) -> bool {
    matches!(h, 22 | 36..=42)
}
fn is_open(h: u8) -> bool {
    matches!(h, 26 | 29..=34)
}
fn is_wood(h: u8) -> bool {
    matches!(h, 14..=21 | 23 | 27 | 28)
}
fn is_shore(h: u8) -> bool {
    matches!(h, 5..=9)
}
fn is_fen(h: u8) -> bool {
    matches!(h, 9 | 11..=13)
}

impl Birds {
    pub fn new(world: &World, cell_m: f64, relief: f64, villages: &[DVec2]) -> Self {
        let t = &world.terrain;
        let (w, h) = (t.width as usize, t.height as usize);
        let seed = world.manifest.chosen_seed as u32 ^ 0xB19D;
        // The highest thing to clear within `r` cells: the ground, or water lying on it.
        let top = |x: usize, y: usize, r: usize| {
            let mut best = f64::from(t.sea_level_m);
            for j in y.saturating_sub(r)..=(y + r).min(h - 1) {
                for i in x.saturating_sub(r)..=(x + r).min(w - 1) {
                    best = best.max(f64::from(t.elevation_m[j * w + i]));
                }
            }
            best * relief
        };
        let cell = |p: DVec2| (((p.x / cell_m).max(0.0) as usize).min(w - 1), ((p.y / cell_m).max(0.0) as usize).min(h - 1));
        let mut flocks = Vec::new();
        let mut settle = |kind: Kind, seed: u32, p: DVec2, y: f64, roam_m: f64, least: u32, most: u32| {
            let count = least + (share(seed, 50) * f64::from(most - least + 1)) as u32;
            flocks.push(Flock { kind, seed, home: DVec3::new(p.x, y, p.y), roam_m, count });
        };
        for (k, &p) in villages.iter().enumerate() {
            let s = |n: u32| mix(seed ^ 0x71A6E, k as u32 * 8 + n);
            let (x, y) = cell(p);
            let base = top(x, y, 1);
            settle(Kind::Dove, s(0), p, base + 24.0, 42.0, 9, 16);
            settle(Kind::Swallow, s(1), p, base + 13.0, 38.0, 6, 12);
            settle(Kind::Stork, s(2), p, base + 48.0, 25.0, 1, 3);
            let aside = DVec2::from_angle(share(s(3), 1) * TAU) * 160.0;
            settle(Kind::Rook, s(3), p + aside, base + 34.0, 120.0, 14, 26);
        }
        let step = (SQUARE_M / cell_m).round().max(1.0) as usize;
        for sy in 0..h / step {
            for sx in 0..w / step {
                let s = mix(seed, (sy * 4096 + sx) as u32);
                // A few tries for a cell that somebody wants.
                for k in 0..4 {
                    let x = sx * step + (share(s, 60 + k) * step as f64) as usize;
                    let y = sy * step + (share(s, 70 + k) * step as f64) as usize;
                    let (i, luck) = (y * w + x, share(s, 80 + k));
                    let p = DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * cell_m;
                    let hab = t.habitat[i];
                    if is_shore(hab) && luck < 0.8 {
                        // Over the breakers, where there are any near.
                        let near = |d: usize, v: usize, n: usize| (v + d).saturating_sub(2).min(n - 1);
                        let sea = (0..25).map(|d| (near(d % 5, x, w), near(d / 5, y, h))).filter(|&(i, j)| t.habitat[j * w + i] <= 1);
                        let sea = sea.min_by_key(|&(i, j)| i.abs_diff(x) + j.abs_diff(y));
                        let p = sea.map_or(p, |(i, j)| DVec2::new(i as f64 + 0.5, j as f64 + 0.5) * cell_m);
                        settle(Kind::Gull, s, p, top(x, y, 1) + 20.0, 85.0, 8, 22);
                    } else if is_fen(hab) && luck < 0.6 {
                        settle(Kind::Starling, s, p, top(x, y, 1) + 38.0, 75.0, 220, 380);
                    } else if is_crag(hab) && luck < 0.12 {
                        settle(Kind::Eagle, s, p, top(x, y, 2) + 45.0, 120.0, 1, 2);
                    } else if is_open(hab) && luck < 0.55 {
                        settle(Kind::Kite, s, p, top(x, y, 2) + 40.0, 110.0, 1, 3);
                    } else if is_wood(hab) && luck < 0.15 {
                        settle(Kind::Rook, s, p, top(x, y, 2) + 42.0, 130.0, 10, 24);
                    } else {
                        continue;
                    }
                    break;
                }
            }
        }
        // Swans, on water wide enough that they stay off its banks, a few hundred metres apart.
        let lake = |i: usize| matches!(t.habitat[i], 2 | 3) && t.bathymetry_m[i] > 0.6;
        let mut swans: Vec<DVec2> = Vec::new();
        for i in (w + 1..(w * h).saturating_sub(w + 1)).filter(|&i| [i, i - 1, i + 1, i - w, i + w].into_iter().all(lake)) {
            let p = DVec2::new((i % w) as f64 + 0.5, (i / w) as f64 + 0.5) * cell_m;
            if swans.iter().all(|q| q.distance(p) > 550.0) {
                swans.push(p);
                settle(Kind::Swan, mix(seed, i as u32), p, f64::from(t.water_level_m[i]) * relief, 22.0, 2, 5);
            }
        }
        let aloft = Aloft::over([w, h], cell_m, |x, y| top(x, y, 0));
        Self { flocks, habitat: t.habitat.clone(), n: [w, h], cell_m, aloft }
    }

    pub fn summary(&self) -> String {
        let n = |k: Kind| self.flocks.iter().filter(|f| f.kind == k).count();
        let kinds = [Kind::Rook, Kind::Gull, Kind::Kite, Kind::Eagle, Kind::Swallow, Kind::Dove, Kind::Starling, Kind::Stork, Kind::Swan];
        kinds.iter().map(|&k| format!("{k:?} {}", n(k))).collect::<Vec<_>>().join(", ")
    }

    /// Where to look for the flock of a kind nearest `near`, for the headless tools: `kite`, or
    /// `kite2` for the third nearest.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn site(&self, tag: &str, near: DVec3, time_s: f64) -> Option<DVec3> {
        let name = tag.trim_end_matches(|c: char| c.is_ascii_digit());
        let nth = tag[name.len()..].parse().unwrap_or(0);
        let kind = Kind::NAMED.iter().find(|(n, _)| *n == name)?.1;
        if kind == Kind::Goose {
            let skeins = self.skeins(time_s, near, 1.0e6);
            let s = skeins.into_iter().min_by(|a, b| a.lead(&self.aloft, time_s).distance(near).total_cmp(&b.lead(&self.aloft, time_s).distance(near)))?;
            return Some(s.lead(&self.aloft, time_s));
        }
        let mut all: Vec<&Flock> = self.flocks.iter().filter(|f| f.kind == kind).collect();
        all.sort_by(|a, b| a.home.distance(near).total_cmp(&b.home.distance(near)));
        let f = all.get(nth)?;
        let all: Vec<DVec3> = (0..f.count).map(|k| f.at(k, time_s)).collect();
        let middle = all.iter().sum::<DVec3>() / f64::from(f.count);
        all.into_iter().min_by(|a, b| a.distance(middle).total_cmp(&b.distance(middle)))
    }

    pub fn draw(&self, air: &mut Air, ground: &GroundHeights, season: i32, weather: &Weather) {
        for f in self.flocks.iter().filter(|f| f.kind.is_about(season, weather)) {
            f.draw(air);
        }
        if Kind::Goose.is_about(season, weather) && Kind::Goose.habit().size > air.px_m * 0.9 {
            for s in self.skeins(air.time_s, air.target, air.reach_m + 400.0 + 1_000.0) {
                s.draw(&self.aloft, air);
            }
        }
        self.carried(air, ground, season, weather);
    }

    /// Geese on their way, in lanes across the whole land, within `reach_m` of `near`. South and
    /// west, or back again in spring.
    fn skeins(&self, time_s: f64, near: DVec3, reach_m: f64) -> Vec<Skein> {
        const LANE_M: f64 = 1_700.0;
        const APART_M: f64 = 5_200.0;
        let ahead = DVec2::new(-0.6, 0.8);
        let here = DVec2::new(near.x, near.z);
        let (along, aside) = (here.dot(ahead), here.dot(ahead.perp()));
        let reach = reach_m.min(self.n[0].max(self.n[1]) as f64 * self.cell_m * 1.5);
        let run = time_s * Kind::Goose.habit().speed;
        let mut out = Vec::new();
        for lane in ((aside - reach) / LANE_M).floor() as i64..=((aside + reach) / LANE_M).ceil() as i64 {
            let own = share(mix(0x600_5E, lane as u32), 1) * APART_M;
            let first = ((along - reach - run - own) / APART_M).floor() as i64;
            let last = ((along + reach - run - own) / APART_M).ceil() as i64;
            for n in first..=last {
                let seed = mix(mix(0x600_5E, lane as u32), n as u32);
                let from = ahead * (own + n as f64 * APART_M) + ahead.perp() * (lane as f64 + 0.6 * share(seed, 3)) * LANE_M;
                out.push(Skein { seed, from, ahead, count: 9 + (share(seed, 4) * 14.0) as u32 });
            }
        }
        out
    }

    fn habitat_at(&self, p: DVec2) -> Option<u8> {
        let c = p / self.cell_m;
        let inside = c.x >= 0.0 && c.y >= 0.0 && c.x < self.n[0] as f64 && c.y < self.n[1] as f64;
        inside.then(|| self.habitat[c.y as usize * self.n[0] + c.x as usize])
    }

    /// What drifts about near the ground, seen from close to: one thing to a square at most.
    fn carried(&self, air: &mut Air, ground: &GroundHeights, season: i32, weather: &Weather) {
        const SQUARE: f64 = 6.0;
        if air.px_m > 0.3 {
            return;
        }
        let t = air.time_s;
        let here = DVec2::new(air.target.x, air.target.z);
        let n = (air.reach_m / SQUARE).ceil() as i64;
        let c = (here / SQUARE).floor();
        for j in -n..=n {
            for i in -n..=n {
                let (x, y) = (c.x as i64 + i, c.y as i64 + j);
                let id = mix(mix(0xA1B, x as u32), y as u32);
                let at = (DVec2::new(x as f64, y as f64) + DVec2::new(share(id, 1), share(id, 5))) * SQUARE;
                let Some(h) = self.habitat_at(at) else { continue };
                let (kind, some) = match (season, is_wood(h), is_open(h)) {
                    (1, true, _) => (Kind::Leaf, 0.8),
                    (1, _, true) => (Kind::Leaf, 0.12),
                    (3, true, _) => (Kind::Petal, 0.35),
                    (0 | 3, _, true) if share(id, 3) < 0.6 => (Kind::Butterfly, 0.22),
                    (0, _, true) => (Kind::Down, 0.25),
                    (0, true, _) => (Kind::Down, 0.06),
                    _ => continue,
                };
                if share(id, 4) >= some || !kind.is_about(season, weather) {
                    continue;
                }
                let Some(y0) = ground.at(at) else { continue };
                let size = kind.habit().size * (0.8 + 0.4 * share(id, 6));
                if kind == Kind::Butterfly {
                    // From flower to flower, never straight.
                    fly(air, id, kind, size, |t| {
                        let p = at + round(id, t, 3.2, kind.habit().speed) + DVec2::new(sway(id, 7, t, 2.3), sway(id, 8, t, 2.9)) * 0.45;
                        DVec3::new(p.x, y0 + 1.7 + 0.8 * sway(id, 9, t, 3.7) + 0.5 * sway(id, 10, t, 1.3), p.y)
                    });
                    continue;
                }
                // Let go of, carried down the wind, and lost in the grass.
                let (fall_s, high) = match kind {
                    Kind::Leaf => (8.0, 11.0),
                    Kind::Petal => (9.0, 7.0),
                    _ => (15.0, 4.0),
                };
                let u = (t / fall_s + share(id, 11)).rem_euclid(1.0);
                let blown = WIND * f64::from(weather.wind) * 0.35 * (u - 0.5) * fall_s;
                let rock = DVec2::new(sway(id, 12, t, 2.6), sway(id, 13, t, 3.1)) * 0.8;
                let p = at + blown + rock;
                let rise = if kind == Kind::Down { 1.5 + 1.2 * sway(id, 14, t, 6.0) } else { 0.0 };
                let y = y0 + high * (1.0 - u) + rise;
                let size = size * (u / 0.08).min((1.0 - u) / 0.05).clamp(0.0, 1.0);
                let spin = share(id, 15) * TAU + t * (0.8 + share(id, 16));
                let tilt = |n: u32, s: f64| (0.9 * sway(id, n, t, s)) as f32;
                air.add(id, kind, size, DVec3::new(p.x, y, p.y), [spin.rem_euclid(TAU) as f32, tilt(17, 1.9), tilt(18, 2.3), 0.0], 0.0);
            }
        }
    }
}

/// A roof over the land, smoothed so far that whoever keeps above it hardly climbs or dives.
#[derive(Debug, Default)]
struct Aloft {
    step_m: f64,
    n: [usize; 2],
    y: Vec<f64>,
}

impl Aloft {
    fn over(cells: [usize; 2], cell_m: f64, ground: impl Fn(usize, usize) -> f64) -> Self {
        const CELLS: usize = 8;
        let n = cells.map(|c| c.div_ceil(CELLS) + 1);
        let mut y = vec![0.0_f64; n[0] * n[1]];
        for j in 0..cells[1] {
            for i in 0..cells[0] {
                let k = (j + CELLS / 2) / CELLS * n[0] + (i + CELLS / 2) / CELLS;
                y[k] = y[k].max(ground(i, j));
            }
        }
        let round = |y: &[f64], i: usize, j: usize| -> Vec<f64> {
            let (a, b) = (i.saturating_sub(1)..=(i + 1).min(n[0] - 1), j.saturating_sub(1)..=(j + 1).min(n[1] - 1));
            b.flat_map(|j| a.clone().map(move |i| j * n[0] + i)).map(|k| y[k]).collect()
        };
        for pass in 0..3 {
            y = (0..y.len())
                .map(|k| {
                    let v = round(&y, k % n[0], k / n[0]);
                    if pass == 0 { v.iter().fold(0.0, |a, &b| b.max(a)) } else { v.iter().sum::<f64>() / v.len() as f64 }
                })
                .collect();
        }
        Self { step_m: CELLS as f64 * cell_m, n, y }
    }

    fn at(&self, p: DVec2) -> f64 {
        if self.y.is_empty() {
            return 0.0;
        }
        let g = (p / self.step_m).max(DVec2::ZERO);
        let (i, j) = ((g.x as usize).min(self.n[0] - 2), (g.y as usize).min(self.n[1] - 2));
        let ease = |f: f64| f.min(1.0) * f.min(1.0) * (3.0 - 2.0 * f.min(1.0));
        let (fx, fz) = (ease(g.x - i as f64), ease(g.y - j as f64));
        let row = |j: usize| self.y[j * self.n[0] + i] * (1.0 - fx) + self.y[j * self.n[0] + i + 1] * fx;
        row(j) * (1.0 - fz) + row(j + 1) * fz
    }
}

/// Geese in a V.
struct Skein {
    seed: u32,
    from: DVec2,
    ahead: DVec2,
    count: u32,
}

impl Skein {
    fn lead(&self, aloft: &Aloft, t: f64) -> DVec3 {
        let p = self.from + self.ahead * t * Kind::Goose.habit().speed + self.ahead.perp() * 25.0 * sway(self.seed, 5, t, 80.0);
        DVec3::new(p.x, aloft.at(p) + 60.0 + 30.0 * share(self.seed, 2) + 5.0 * sway(self.seed, 6, t, 50.0), p.y)
    }

    fn at(&self, aloft: &Aloft, k: u32, t: f64) -> DVec3 {
        let size = Kind::Goose.habit().size;
        // One arm is longer than the other, and each bird keeps a little out of the wash of the
        // one before it: the line passes on what the leader does.
        let left = share(self.seed, 7) < 0.5;
        let (rank, side) = if k < self.count * 2 / 3 { (k.div_ceil(2), k % 2 == 1) } else { (k - self.count / 3, left) };
        let r = f64::from(rank);
        let id = mix(self.seed, k + 1);
        let lead = self.lead(aloft, t - r * 0.35);
        let slip = self.ahead * r * 0.35 * Kind::Goose.habit().speed;
        let back = self.ahead * -(r * size * 1.0) + self.ahead.perp() * r * size * if side { 0.85 } else { -0.85 };
        let own = DVec2::new(sway(id, 8, t, 11.0), sway(id, 9, t, 13.0)) * 0.6;
        let p = slip + back + own;
        lead + DVec3::new(p.x, 0.5 * sway(id, 10, t, 9.0), p.y)
    }

    fn draw(&self, aloft: &Aloft, air: &mut Air) {
        if !air.sees(self.lead(aloft, air.time_s), 120.0) {
            return;
        }
        for k in 0..self.count {
            let id = mix(self.seed, k + 1);
            fly(air, id, Kind::Goose, Kind::Goose.habit().size * (0.94 + 0.12 * share(id, 1)), |t| self.at(aloft, k, t));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 9] =
        [Kind::Rook, Kind::Gull, Kind::Kite, Kind::Eagle, Kind::Swallow, Kind::Dove, Kind::Starling, Kind::Stork, Kind::Swan];

    fn flock(kind: Kind, seed: u32) -> Flock {
        let roam_m = match kind {
            Kind::Swallow | Kind::Dove => 40.0,
            Kind::Swan => 22.0,
            Kind::Stork => 25.0,
            _ => 100.0,
        };
        Flock { kind, seed, home: DVec3::ZERO, roam_m, count: 12 }
    }

    #[test]
    fn birds_neither_stall_nor_jump() {
        for kind in KINDS {
            let speed = kind.habit().speed;
            for seed in 0..12 {
                let f = flock(kind, seed);
                for k in 0..f.count {
                    for i in 0..600 {
                        let t = 1_000.0 + f64::from(i) * 0.37;
                        let v = (f.at(k, t + 0.05) - f.at(k, t)) / 0.05;
                        let flat = DVec2::new(v.x, v.z).length();
                        assert!(flat < speed * 2.6 + 0.3, "{kind:?} {k} at {flat:.1} m/s");
                        if kind != Kind::Swan {
                            assert!(flat > speed * 0.15, "{kind:?} {k} stalls at {flat:.2} m/s");
                            assert!(v.y.abs() < speed * 0.9, "{kind:?} {k} climbs at {:.1} m/s", v.y);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_flock_stays_within_its_radius() {
        for kind in KINDS {
            for seed in 0..12 {
                let f = flock(kind, seed);
                for i in 0..2_000 {
                    let p = f.at(i % f.count, f64::from(i) * 7.3);
                    assert!(DVec2::new(p.x, p.z).length() < f.radius(), "{kind:?} strays to {p}");
                }
            }
        }
    }

    #[test]
    fn geese_keep_their_places() {
        let s = Skein { seed: 5, from: DVec2::ZERO, ahead: DVec2::new(-0.6, 0.8), count: 20 };
        let flat = Aloft::default();
        for i in 0..200 {
            let t = f64::from(i) * 3.1;
            for a in 0..s.count {
                for b in 0..a {
                    let d = s.at(&flat, a, t).distance(s.at(&flat, b, t));
                    assert!(d > 2.2, "{a} and {b} are {d:.1} m apart");
                }
            }
        }
    }

    #[test]
    fn the_shader_has_as_many_parts() {
        let want = format!("const BIRD_PARTS: u32 = {PARTS}u;");
        assert!(super::super::shaders::FOREST.contains(&want));
    }
}
