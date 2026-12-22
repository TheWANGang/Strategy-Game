//! People: what every place that has them shares (ADR 0037).
//!
//! A place (a village, a railway) owns where its people are and what they are doing, because
//! only it knows its streets or its timetable. It says so as a [`Citizen`] and draws nothing.
//! How anybody looks and holds themselves is one description for all of them
//! (art/citizens.wgsl), found from their id, so somebody handed from one place to another
//! stays the same person.
//!
//! Like trains, people are a pure function of time: nothing about them is stored or stepped,
//! a frame can be drawn again from its clock, and a view costs what is in it, not what lives
//! in the world.

use glam::{DVec2, DVec3};

use super::config::FloatingOrigin;

/// Most people drawn at once. Keep in step with prop_fields.wgsl.
pub const MAX_CITIZENS: usize = 2048;
/// Parts to a body, each drawn by itself: `CITIZEN_BONES` in art/citizens.wgsl.
pub const BONES: u32 = 16;
/// A grown person, as drawn: twice true size, like the doors they go through (ADR 0026 §7).
const TALL_M: f64 = 3.4;
/// Ground covered by a double step, in heights (`LEG` in art/citizens.wgsl).
const STRIDE: f64 = 0.86;
/// Heights in dabs between which people come into view, each at their own.
const SEEN_FROM: f64 = 2.0;
const ALL_SEEN: f64 = 3.6;
/// Art pixel (m) up to which their shadows are drawn: beyond it one is a dab or two.
const SHADOW_PX_M: f64 = 0.6;

/// Keep in step with `ACT_*` in art/citizens.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Walk = 0,
    Stand = 1,
    Talk = 2,
    Hoe = 3,
    Sit = 4,
    Draw = 5,
    /// Working with a mallet on something in front of them.
    Build = 6,
}

/// Keep in step with `LOAD_*` in art/citizens.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Load {
    None = 0,
    Bucket = 1,
    Basket = 2,
    Sack = 3,
    Case = 4,
    Hoe = 5,
    /// A pedlar's pack.
    Pack = 6,
    Staff = 7,
}

/// What somebody wears, by what they are. Keep in step with `DRESS_*` in art/citizens.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dress {
    /// Anybody about the house and village.
    Village = 0,
    /// A passenger of the railway age.
    Travel = 1,
    Farmer = 2,
    Builder = 3,
    Trader = 4,
    Pedlar = 5,
    Wayfarer = 6,
    Railway = 7,
    Child = 8,
}

/// A bridge underfoot: its middle, heading, length, width and hump (m), as its `House`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Deck {
    pub pos: DVec2,
    pub yaw: f64,
    pub length: f64,
    pub width: f64,
    pub hump: f64,
}

impl Deck {
    pub fn holds(&self, p: DVec2) -> bool {
        let (d, a) = (p - self.pos, DVec2::from_angle(self.yaw));
        d.dot(a).abs() <= self.length * 0.5 && d.dot(a.perp()).abs() <= self.width * 0.5
    }
}

/// What somebody stands on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Footing {
    /// The ground, as it is drawn.
    Ground,
    /// A floor at this height (m).
    Floor(f64),
    Bridge(Deck),
}

/// Somebody, somewhere, doing something.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Citizen {
    /// Who: their face and build follow from it, and which clothes of their kind they have.
    pub id: u32,
    pub pos: DVec2,
    /// The way they face.
    pub ahead: DVec2,
    pub footing: Footing,
    pub act: Act,
    pub load: Load,
    pub dress: Dress,
    pub child: bool,
    /// How far they have walked (m): their feet follow the ground, not the clock.
    pub walked: f64,
}

/// One person, in floating-origin local metres. Keep in step with `CitizenF` in
/// citizen_fields.wgsl and `CitizenRow` in prop_fields.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CitizenInst {
    pos_yaw: [f32; 4],
    gait: [f32; 4],
    who: [u32; 4],
    deck: [f32; 4],
    deck_size: [f32; 4],
}

/// The people in one view.
pub struct Crowd {
    target: DVec2,
    reach_m: f64,
    px_m: f64,
    pub time_s: f64,
    origin: FloatingOrigin,
    pub people: Vec<CitizenInst>,
}

impl Crowd {
    pub fn new(target: DVec3, half_width_m: f32, px_m: f32, time_s: f64, origin: FloatingOrigin) -> Self {
        // The view's corners on level ground, and as much again as hills may bring into it.
        let reach_m = f64::from(half_width_m) * 1.7 + 40.0;
        let target = DVec2::new(target.x, target.z);
        Self { target, reach_m, px_m: f64::from(px_m), time_s, origin, people: Vec::new() }
    }

    /// Whether anybody can be seen at this zoom; if not, no place need work its people out.
    pub fn is_seen(&self) -> bool {
        TALL_M * 1.08 > self.px_m * SEEN_FROM
    }

    pub fn throws_shadows(&self) -> bool {
        self.px_m < SHADOW_PX_M
    }

    /// Whether a place reaching `radius_m` round `at` may have people in view.
    pub fn sees(&self, at: DVec2, radius_m: f64) -> bool {
        at.distance(self.target) < self.reach_m + radius_m
    }

    pub fn add(&mut self, c: &Citizen) {
        let tall = TALL_M * (0.94 + 0.14 * share(c.id, 1)) * if c.child { 0.62 } else { 1.0 };
        // Each comes into view at a zoom of their own.
        let from = SEEN_FROM + (ALL_SEEN - SEEN_FROM) * share(c.id, 2);
        if self.people.len() >= MAX_CITIZENS || tall < self.px_m * from || !self.sees(c.pos, 0.0) {
            return;
        }
        let (height, footing, deck) = match c.footing {
            Footing::Ground => (0.0, 0.0, None),
            Footing::Floor(y) => (y, 1.0, None),
            Footing::Bridge(d) => (0.0, 2.0, Some(d)),
        };
        let local = |p: DVec2, y: f64| self.origin.to_local(DVec3::new(p.x, y, p.y));
        let p = local(c.pos, height);
        let (deck, deck_size) = deck.map_or(([0.0; 4], [0.0; 4]), |d| {
            let m = local(d.pos, 0.0);
            ([m.x, m.z, d.yaw as f32, d.length as f32], [d.width as f32, d.hump as f32, 0.0, 0.0])
        });
        self.people.push(CitizenInst {
            pos_yaw: [p.x, p.y, p.z, c.ahead.to_angle() as f32],
            gait: [(c.walked / (STRIDE * tall)).rem_euclid(1.0) as f32, 1.0, tall as f32, footing],
            who: [c.id, c.act as u32 | (c.load as u32) << 4 | (c.dress as u32) << 8, 0, 0],
            deck,
            deck_size,
        });
    }
}

/// Mixes two numbers into an id.
pub fn mix(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_add(0x7F4A_7C15).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// The `n`-th random value of `id`, 0 to 1.
pub fn share(id: u32, n: u32) -> f64 {
    f64::from(mix(id, n) >> 8) / 16_777_216.0
}

/// A way walked on foot.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    points: Vec<DVec2>,
    /// Distance along at each point.
    at: Vec<f64>,
}

impl Route {
    pub fn new(points: Vec<DVec2>) -> Self {
        let mut at = Vec::with_capacity(points.len());
        let mut sum = 0.0;
        for (i, p) in points.iter().enumerate() {
            sum += if i == 0 { 0.0 } else { p.distance(points[i - 1]) };
            at.push(sum);
        }
        Self { points, at }
    }

    pub fn length(&self) -> f64 {
        self.at.last().copied().unwrap_or(0.0)
    }

    /// How far along it comes nearest to `p`.
    pub fn nearest(&self, p: DVec2) -> f64 {
        let on = self.points.windows(2).zip(&self.at).map(|(w, at)| {
            let d = w[1] - w[0];
            let t = ((p - w[0]).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
            (w[0].lerp(w[1], t).distance_squared(p), at + d.length() * t)
        });
        on.min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |x| x.1)
    }

    pub fn point(&self, s: f64) -> DVec2 {
        let i = self.at.partition_point(|a| *a <= s).clamp(1, self.points.len() - 1);
        let (a, b) = (self.at[i - 1], self.at[i]);
        let t = if b > a { ((s - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
        self.points[i - 1].lerp(self.points[i], t)
    }

    /// Where somebody is `s` metres along, keeping `aside` metres to the right, and which way
    /// they face. Corners are cut as people cut them; at both ends they are on the line.
    pub fn walk(&self, s: f64, aside: f64) -> (DVec2, DVec2) {
        const EASE_M: f64 = 5.0;
        let l = self.length();
        let near_end = s.min(l - s).max(0.0);
        let cut = near_end.min(2.5);
        let (a, b) = (self.point(s - cut), self.point(s + cut));
        let c = self.point(s);
        // Over the wider span the direction turns smoothly through a corner.
        let (from, to) = ((s - 2.5).max(0.0), (s + 2.5).min(l));
        let span = self.point(to) - self.point(from);
        let ahead = span.normalize_or(DVec2::X);
        // Back on the line where the way doubles back, or its right would change sides at once.
        let straight = (span.length() / (to - from).max(1e-6)).min(1.0);
        let t = (near_end / EASE_M).min(1.0);
        let aside = aside * ((straight - 0.35) / 0.5).clamp(0.0, 1.0);
        let on = (a + b + c * 2.0) * 0.25;
        (on + ahead.perp() * aside * t * t * (3.0 - 2.0 * t), ahead)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_has_no_jumps_and_ends_where_it_should() {
        let r = Route::new(vec![DVec2::ZERO, DVec2::new(20.0, 0.0), DVec2::new(20.0, 30.0), DVec2::new(5.0, 34.0)]);
        assert!(r.walk(0.0, 1.5).0.distance(DVec2::ZERO) < 1e-9);
        assert!(r.walk(r.length(), 1.5).0.distance(DVec2::new(5.0, 34.0)) < 1e-9);
        let mut last = r.walk(0.0, 1.5).0;
        for k in 1..=(r.length() / 0.05) as usize {
            let p = r.walk(k as f64 * 0.05, 1.5).0;
            assert!(p.distance(last) < 0.16, "jump at {k}: {last} -> {p}");
            last = p;
        }
    }

    #[test]
    fn nobody_is_worked_out_where_nobody_can_be_seen() {
        let crowd = |half: f32| Crowd::new(DVec3::ZERO, half, half * 2.0 / 1280.0 * 3.0, 0.0, FloatingOrigin::snapped(DVec3::ZERO, 16.0));
        assert!(crowd(100.0).is_seen());
        assert!(!crowd(1_000.0).is_seen());
    }
}
