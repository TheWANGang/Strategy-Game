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
pub const BONES: u32 = 25;
/// A grown person, as drawn: twice true size, like the doors they go through (ADR 0026 §7).
const TALL_M: f64 = 3.4;
/// Ground covered by a double step, in heights (`LEG` in art/citizens.wgsl).
const STRIDE: f64 = 0.86;
/// A cat's unit of height (m), about its length without the tail, and its double step in it.
/// Some third over life beside the people, or it would be a smudge in the smallest dabs.
const CAT_M: f64 = 1.75;
const CAT_STRIDE: f64 = 0.6;
/// A sheep's unit of height (m), about its length: life size, doubled as people are.
const SHEEP_M: f64 = 2.6;
const SHEEP_STRIDE: f64 = 0.48;
/// The same for cattle.
const COW_M: f64 = 4.6;
const COW_STRIDE: f64 = 0.52;
/// A wolf's unit of height (m), about its length from nose to rump: a fifth over life size as
/// people are drawn, so that it is feared beside them. A leader is bigger still.
const WOLF_M: f64 = 3.5;
const ALPHA_M: f64 = 4.1;
const WOLF_STRIDE: f64 = 0.95;
/// A double step at the run covers this many at the trot.
const RUN_STRIDES: f64 = 2.1;
/// A wagon's (m), about the length of its bed: twice life, as people are. What it covers in one
/// turn of its back wheels, in the same (`WHEEL_BACK` in art/wagons.wgsl).
pub const WAGON_M: f64 = 6.4;
const WAGON_STRIDE: f64 = 0.195 * std::f64::consts::TAU;
/// How high a wagon is, and how far it reaches from its middle, to the tip of its yoke (in the same).
const WAGON_REACH: (f32, f32) = (0.75, 1.1);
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
    /// Putting wood on a fire, then warming their hands at it.
    Warm = 7,
    /// What only cats do: sleep curled up, wash, and lie in wait for lizards.
    Nap = 8,
    Groom = 9,
    Hunt = 10,
    /// Sheep and cattle: head down in the grass, and the young leaping about.
    Graze = 11,
    Frisk = 12,
    /// Wolves: muzzle to the sky, flat out, and at bay with their teeth bare.
    Howl = 13,
    Run = 14,
    Snarl = 15,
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
    /// A log for the fire.
    Wood = 8,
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
    /// A cat (art/cats.wgsl), drawn and moved as people are.
    Cat = 9,
    /// The one cat in the village everybody knows: black, with a white collar.
    ParsonPuss = 10,
    /// Sheep (art/sheep.wgsl).
    Sheep = 11,
    Ram = 12,
    Lamb = 13,
    /// Cattle (art/cattle.wgsl).
    Cow = 14,
    Bull = 15,
    Calf = 16,
    /// Wolves (art/wolves.wgsl), and the leader of a pack.
    Wolf = 17,
    Alpha = 18,
    /// A travelling wagon (art/wagons.wgsl). Its `pace` is how far its pole is turned (radians).
    Wagon = 19,
}

impl Dress {
    pub fn is_cat(self) -> bool {
        matches!(self, Self::Cat | Self::ParsonPuss)
    }

    /// The unit of height they are drawn by (m), and the ground a double step covers in it.
    pub(super) fn size(self) -> (f64, f64) {
        match self {
            Self::Cat | Self::ParsonPuss => (CAT_M, CAT_STRIDE),
            Self::Sheep | Self::Ram | Self::Lamb => (SHEEP_M, SHEEP_STRIDE),
            Self::Cow | Self::Bull | Self::Calf => (COW_M, COW_STRIDE),
            Self::Wolf => (WOLF_M, WOLF_STRIDE),
            Self::Alpha => (ALPHA_M, WOLF_STRIDE),
            Self::Wagon => (WAGON_M, WAGON_STRIDE),
            _ => (TALL_M, STRIDE),
        }
    }
}

/// A bridge underfoot: its middle, heading, length, width and hump (m), as its `House`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Deck {
    pub pos: DVec2,
    pub yaw: f64,
    pub length: f64,
    pub width: f64,
    pub hump: f64,
    /// A landing stage: level once up from the land, and over the water.
    pub jetty: bool,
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
    /// How far they are into it (0..1): their pace, or how settled at what they do ([`settled`]).
    pub pace: f64,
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

    /// The ground (world x, z, radius; m) that the people's shadows can lie on, under a sun in
    /// direction `sun` and with a shadow map as fine as `texel_m`.
    pub fn shadow_circles(&self, sun: glam::Vec3, texel_m: f32) -> Vec<[f32; 3]> {
        let raised = (self.px_m as f32 * 0.8).clamp(0.5, 10.0); // `vs_citizen_shadow`
        let away = -glam::Vec2::new(sun.x, sun.z) / sun.y.max(0.1);
        self.people
            .iter()
            .flat_map(|p| {
                let w = self.origin.origin_m + DVec3::new(p.pos_yaw[0].into(), 0.0, p.pos_yaw[2].into());
                // (Half as long again, for ground that falls away.)
                let (high, wide) = if p.who[1] >> 8 == Dress::Wagon as u32 { WAGON_REACH } else { (1.2, 0.5) };
                let part = away * (p.gait[2] * high + raised) * 1.5 / 8.0;
                let r = part.length() + p.gait[2] * wide + raised + 2.0 * texel_m;
                [1.0, 3.0, 5.0, 7.0].map(|k| [w.x as f32 + part.x * k, w.z as f32 + part.y * k, r])
            })
            .collect()
    }

    /// Whether a place reaching `radius_m` round `at` may have people in view.
    pub fn sees(&self, at: DVec2, radius_m: f64) -> bool {
        at.distance(self.target) < self.reach_m + radius_m
    }

    pub fn add(&mut self, c: &Citizen) {
        let (tall, stride) = c.dress.size();
        let stride = if c.act == Act::Run { stride * RUN_STRIDES } else { stride };
        // (Wagons are all of a size, or their poles would miss the oxen.)
        let own = if c.dress == Dress::Wagon { 1.0 } else { 0.94 + 0.14 * share(c.id, 1) };
        let tall = tall * own * if c.child { 0.62 } else { 1.0 };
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
            ([m.x, m.z, d.yaw as f32, d.length as f32], [d.width as f32, d.hump as f32, f32::from(u8::from(d.jetty)), 0.0])
        });
        self.people.push(CitizenInst {
            pos_yaw: [p.x, p.y, p.z, c.ahead.to_angle() as f32],
            gait: [(c.walked / (stride * tall)).rem_euclid(if c.act == Act::Frisk { 64.0 } else { 1.0 }) as f32, c.pace as f32, tall as f32, footing],
            who: [c.id, c.act as u32 | (c.load as u32) << 4 | (c.dress as u32) << 8, (self.time_s as f32).to_bits(), 0],
            deck,
            deck_size,
        });
    }
}

/// Time taken to get up to walking speed, to stop, or to turn to something (s).
pub const EASE_S: f64 = 0.9;

fn ease_s(length: f64, speed: f64) -> f64 {
    EASE_S.min(length / speed)
}

/// How long a way of `length` takes on foot, from standing to standing.
pub fn walk_s(length: f64, speed: f64) -> f64 {
    length / speed + ease_s(length, speed)
}

/// How far along it somebody is after `t` seconds, and how full their pace is.
pub fn stroll(t: f64, length: f64, speed: f64) -> (f64, f64) {
    let ease = ease_s(length, speed);
    let all = walk_s(length, speed);
    let t = t.clamp(0.0, all);
    let edge = t.min(all - t);
    if edge < ease {
        let s = speed * edge * edge / (2.0 * ease);
        return (if t < all * 0.5 { s } else { length - s }, edge / ease);
    }
    (speed * (t - ease * 0.5), 1.0)
}

/// The same for a way they are already walking when they come onto it, and stop at the end of.
/// It takes `half_s`; one they set out on and walk off the end of takes as long.
pub fn arrive(t: f64, length: f64, speed: f64) -> (f64, f64) {
    let (s, pace) = stroll(t + half_s(length, speed), length * 2.0, speed);
    (s - length, pace)
}

pub fn half_s(length: f64, speed: f64) -> f64 {
    walk_s(length * 2.0, speed) * 0.5
}

/// Where somebody stands at a place others come to as well: a step to one side or the other of
/// its middle, as they face it, so two there at once are beside and not inside each other.
/// Strangers stand `back_m` further off. `left_m` is how far they still are from it: they make for their own side on the way.
pub fn own_side(id: u32, place: DVec2, facing: DVec2, back_m: f64, left_m: f64) -> DVec2 {
    let t = 1.0 - (left_m / 5.0).clamp(0.0, 1.0);
    let to = (facing - place).normalize_or_zero();
    (to.perp() * (share(id, 70) - 0.5) * 2.4 - to * back_m) * t * t * (3.0 - 2.0 * t)
}

/// How settled somebody is at what they do, `since` they came and `left` before they go (s).
pub fn settled(since: f64, left: f64) -> f64 {
    let t = (since.min(left) / EASE_S).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// From one heading round to another, the short way.
pub fn turn(from: DVec2, to: DVec2, t: f64) -> DVec2 {
    DVec2::from_angle(from.angle_to(to) * t).rotate(from)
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
    fn people_start_and_stop_without_a_jerk() {
        for length in [0.4, 3.0, 60.0] {
            let all = walk_s(length, 2.4);
            assert_eq!(stroll(0.0, length, 2.4), (0.0, 0.0));
            assert!((stroll(all, length, 2.4).0 - length).abs() < 1e-9);
            let mut last = (0.0, 0.0);
            for k in 1..=(all / 0.01) as usize {
                let now = stroll(k as f64 * 0.01, length, 2.4);
                let speed = (now.0 - last.0) / 0.01;
                assert!((speed - 2.4 * 0.5 * (now.1 + last.1)).abs() < 0.05, "{length} m, {k}: {speed}");
                last = now;
            }
        }
        assert!(turn(DVec2::X, DVec2::NEG_Y, 1.0).distance(DVec2::NEG_Y) < 1e-9);
    }

    #[test]
    fn nobody_is_worked_out_where_nobody_can_be_seen() {
        let crowd = |half: f32| Crowd::new(DVec3::ZERO, half, half * 2.0 / 1280.0 * 3.0, 0.0, FloatingOrigin::snapped(DVec3::ZERO, 16.0));
        assert!(crowd(100.0).is_seen());
        assert!(!crowd(1_000.0).is_seen());
    }
}
