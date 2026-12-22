//! Canals: a stand-in for the game's cuts between waters (ADR 0020), as a layer of its own over
//! the generated world, like the railways.
//!
//! One rule at every size. Water lies level, so a canal is a string of level pounds, and where
//! the land rises or falls a lock lets boats from one to the next. How big all of it is follows
//! from the waters it joins: a village's arm is a boat wide with timber gates worked by hand, a
//! cut between rivers takes barges, and one between seas takes ships through paired chambers
//! with iron gates. Walls are built of what the ground there gives (`Stone`).
//!
//! The way is a least-cost one between two waters, eased into curves; the drawn ground is read
//! back along it, and the pounds and locks follow that. The channel and its banks are cut into
//! the drawn ground (canal_ground.wgsl); locks, aqueducts and boats are solids
//! (canal_fields.wgsl, art/canal.wgsl).
//!
//! Boats, gates and the water in the locks are a pure function of time. A boat works one
//! stretch to and fro, and its way back is its way out run backwards, so each lock always
//! stands as the boat left it.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use glam::{DVec2, DVec3};

use super::room::{self, Ease, Lie, Room};
use super::config::FloatingOrigin;
use super::railway::{Puff, blur, hash, resample};
use super::river_sdf::{RiverSegment, drawn_at};
use super::waters::{Place, Waters};
use super::settlement::{self, Settlement, open_water};
use super::crossings::Mover;
use super::waits::Openings;
use super::works::{Item, Layer};
use crate::world::{World, flags};

/// Spacing of the stored centreline (m), and ground readings per step.
const STEP_M: f64 = 8.0;
const READS: usize = 2;
/// How far beyond its channel a canal's earthworks are looked for (m). Keep in step with
/// `CANAL_REACH_M` in canal_ground.wgsl.
const REACH_M: f64 = 60.0;
/// Building a metre up costs as much as this many metres along.
const CLIMB_COST: f32 = 45.0;
/// How long a canal may be (cells).
const LENGTH_CELLS: std::ops::RangeInclusive<usize> = 9..=95;
const MAX_LINKS: usize = 7;
const MAX_ARMS: usize = 4;
/// The mitre of a gate: how far its leaves lean upstream when shut (tangent). Keep in step with
/// `MITRE` in art/canal.wgsl.
const MITRE: f64 = 0.36;

/// Which boats a canal takes. Keep in step with `CLASS_*` in art/canal.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Narrow = 0,
    Broad = 1,
    Ship = 2,
}

/// What walls are built of. Keep in step with `STONE_*` in art/canal.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stone {
    Brick = 0,
    Pale = 1,
    Buff = 2,
    Dark = 3,
}

impl Stone {
    /// By the rock under a place (worldgen geology.rs `Rock`); clay country burns bricks.
    fn of(rock: u8) -> Self {
        match rock {
            4 | 5 => Self::Pale,
            3 => Self::Buff,
            0..=2 => Self::Dark,
            _ => Self::Brick,
        }
    }
}

/// Sizes of a canal and its locks (m, as drawn: twice true size like all that is built).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gauge {
    pub class: Class,
    /// Half the channel's width, and its depth.
    pub half: f64,
    pub depth: f64,
    /// Half a chamber's width and length.
    pub chamber_half: f64,
    pub chamber_long: f64,
    /// From the middle to each of a pair of chambers; 0 for a single one.
    pub twin: f64,
    pub wall: f64,
    /// Coping over the water.
    pub free: f64,
    /// The most a lock lifts.
    pub lift: f64,
    /// Beside the channel, and beside a lock.
    pub path: f64,
    pub yard: f64,
    pub boat_long: f64,
    pub boat_half: f64,
    pub speed: f64,
    /// Seconds a gate takes, and the water per metre of lift.
    pub gate_s: f64,
    pub fill_s: f64,
}

impl Gauge {
    /// The usual one of a class.
    fn of(class: Class) -> Self {
        Self::new([9.0, 26.0, 100.0][class as usize])
    }

    /// For waters `size` m from middle to bank.
    fn new(size: f64) -> Self {
        // Each class has its own proportions; within one everything grows together.
        if size < 13.0 {
            let k = (size / 9.0).clamp(0.9, 1.25);
            Self {
                class: Class::Narrow,
                half: 5.0 * k,
                depth: 1.6,
                chamber_half: 2.9 * k,
                chamber_long: 13.5 * k,
                twin: 0.0,
                wall: 1.7,
                free: 0.8,
                lift: 4.0,
                path: 3.6,
                yard: 15.0,
                boat_long: 10.5 * k,
                boat_half: 2.1 * k,
                speed: 2.6,
                gate_s: 5.0,
                fill_s: 2.6,
            }
        } else if size < 60.0 {
            let k = (size / 26.0).clamp(0.85, 1.35);
            Self {
                class: Class::Broad,
                half: 10.5 * k,
                depth: 2.6,
                chamber_half: 5.4 * k,
                chamber_long: 23.0 * k,
                twin: 0.0,
                wall: 2.6,
                free: 1.1,
                lift: 6.5,
                path: 4.8,
                yard: 20.0,
                boat_long: 17.0 * k,
                boat_half: 4.0 * k,
                speed: 3.6,
                gate_s: 6.0,
                fill_s: 2.2,
            }
        } else {
            let k = (size / 100.0).clamp(0.85, 1.2);
            Self {
                class: Class::Ship,
                half: 34.0 * k,
                depth: 9.0,
                chamber_half: 11.5 * k,
                chamber_long: 76.0 * k,
                twin: 15.5 * k,
                wall: 6.0,
                free: 2.2,
                lift: 17.0,
                path: 9.0,
                yard: 34.0,
                boat_long: 58.0 * k,
                boat_half: 8.4 * k,
                speed: 7.0,
                gate_s: 9.0,
                fill_s: 1.7,
            }
        }
    }

    /// How hard a boat at `speed` works the water: hardly at a crawl, steeply more towards its
    /// best.
    fn wash(&self, speed: f64) -> f64 {
        (self.speed / 4.0).clamp(0.65, 1.3) * (speed / self.speed).powf(1.7)
    }

    /// Half the lock's inside width, both chambers and the pier between.
    fn inside(&self) -> f64 {
        self.twin + self.chamber_half
    }

    /// How far the shut gates' point stands upstream of their hinges.
    fn point(&self) -> f64 {
        self.chamber_half * MITRE
    }

    /// Where the walls widen from the channel to the chamber, above and below a lock.
    fn head(&self) -> f64 {
        (self.half - self.inside()).max(2.0) * 1.6 + self.point() + 2.0
    }

    fn tail(&self, lift: f64) -> f64 {
        // A ship lock's walls come down steeply; a small one's bank must not look like a step.
        self.head().max(lift * if self.class == Class::Ship { 1.9 } else { 2.8 })
    }

    /// Half the length of canal a lock takes up.
    fn lock_reach(&self) -> f64 {
        self.chamber_long + self.head().max(self.tail(self.lift)) + 2.0
    }
}

/// What a solid is. Keep in step with `CANAL_*` in art/canal.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Lock = 0,
    Trough = 1,
    Boat = 2,
    Wake = 3,
    Bow = 4,
}

/// One solid, in floating-origin local metres. Keep in step with `CanalF` in canal_fields.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CanalInst {
    /// Its middle at the (lower) water level, and its heading: a lock's x runs downstream.
    pub pos_yaw: [f32; 4],
    /// Half length, half width inside, middle to each chamber, lift.
    pub dims: [f32; 4],
    /// Wall thickness, coping over the water, channel's half width, depth.
    pub works: [f32; 4],
    /// Lock: chamber water over the lower level, upper and lower gates (0 shut .. 1 open), how
    /// hard the water runs (+ filling, - emptying). Trough: curvature, metres along, bay.
    /// Boat: speed.
    pub state: [f32; 4],
    /// Lock: lengths of the head and the tail. Then how deep and how high the solid reaches.
    pub reach: [f32; 4],
    /// Kind, class, stone, seed.
    pub look: [u32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lock {
    /// Its middle along the canal (m).
    pub s: f64,
    pub upper: f64,
    pub lower: f64,
    /// The water falls towards greater `s`.
    pub down: bool,
}

impl Lock {
    pub fn lift(&self) -> f64 {
        self.upper - self.lower
    }
}

/// How a stretch is carried. Keep in step with `CUT_*` in canal_ground.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Earth = 0,
    /// Over a stream or a valley: the ground is left as it is.
    Trough = 1,
    /// Between a lock's gates: the solid holds the water.
    Chamber = 2,
    /// In the river or sea it opens into.
    Mouth = 3,
}

#[derive(Debug, Clone)]
pub struct Canal {
    pub gauge: Gauge,
    points: Vec<DVec2>,
    /// Whether each end opens into water.
    open: [bool; 2],
    /// The canal's own water lies between these (m along).
    from: f64,
    to: f64,
    pub locks: Vec<Lock>,
    /// Water level at `from`.
    first: f64,
    /// Stretches on an aqueduct (m along).
    troughs: Vec<(f64, f64)>,
    /// How deep the ground lies under the water at each point (m; below 0 in a cutting).
    fill: Vec<f64>,
    stones: Vec<Stone>,
    /// Where streams pass under it (m along), and half their widths.
    streams: Vec<(f64, f64)>,
    /// Where railways cross it (m along).
    rails: Vec<f64>,
    boats: Vec<Boat>,
    /// How far it is dug yet (m along); no boats use it until it is done.
    dug: f64,
    /// The ways its boats take over the waters beyond either end.
    beyond: [Fairway; 2],
    seed: u32,
}

/// A way over open water, from the end of a canal: a point every `STEP_M`, and the water there.
#[derive(Debug, Clone, Default)]
struct Fairway {
    points: Vec<DVec2>,
    levels: Vec<f64>,
}

impl Fairway {
    fn length(&self) -> f64 {
        self.points.len().saturating_sub(1) as f64 * STEP_M
    }

    /// The point and the water's height `d` m out.
    fn at(&self, d: f64) -> (DVec2, f64) {
        let q = (d / STEP_M).clamp(0.0, (self.points.len() - 1) as f64);
        let i = (q as usize).min(self.points.len() - 2);
        let t = q - i as f64;
        (self.points[i].lerp(self.points[i + 1], t), self.levels[i] + (self.levels[i + 1] - self.levels[i]) * t)
    }
}

/// A lock-keeper's way over the canal and back to the lock.
pub struct Towpath {
    pub s: f64,
    pub points: Vec<DVec2>,
    /// The last point before it crosses.
    pub last: usize,
}

/// A boat at work between two turning places, locks and all.
#[derive(Debug, Clone)]
struct Boat {
    legs: Vec<Leg>,
    /// Lock, and when the boat comes to rest in it on its way out.
    stops: Vec<(usize, f64)>,
    out_s: f64,
    /// There and back, turning and waiting included.
    round_s: f64,
    phase: f64,
    seed: u32,
}

#[derive(Debug, Clone, Copy)]
struct Leg {
    t: f64,
    s0: f64,
    s1: f64,
}

/// So near its end a canal's water and that which it opens into are one (m).
const JOIN_M: f64 = 50.0;
const TURN_S: f64 = 16.0;
const REST_S: f64 = 2.0;

/// Seconds a run of `d` m takes from rest to rest.
fn run_s(d: f64, g: &Gauge) -> f64 {
    let a = g.speed / 9.0;
    if d < g.speed * g.speed / a { 2.0 * (d / a).sqrt() } else { d / g.speed + g.speed / a }
}

/// Where such a run is after `t` seconds, and how fast.
fn run_at(d: f64, t: f64, g: &Gauge) -> (f64, f64) {
    let a = g.speed / 9.0;
    let top = g.speed.min((d * a).sqrt());
    let all = run_s(d, g);
    let ramp = top / a;
    if t <= 0.0 {
        (0.0, 0.0)
    } else if t >= all {
        (d, 0.0)
    } else if t < ramp {
        (0.5 * a * t * t, a * t)
    } else if t > all - ramp {
        let r = all - t;
        (d - 0.5 * a * r * r, a * r)
    } else {
        (0.5 * a * ramp * ramp + top * (t - ramp), top)
    }
}

fn lock_s(l: &Lock, g: &Gauge) -> f64 {
    2.0 * (REST_S + g.gate_s) + l.lift() * g.fill_s
}

fn ease01(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The next longer of 600 s, 900 s and their doubles: any few of these soon repeat together.
fn on_beat(s: f64) -> f64 {
    let up = |base: f64| base * (s / base).log2().ceil().max(0.0).exp2();
    up(600.0).min(up(900.0))
}

/// Where a boat is and how it moves.
#[derive(Debug, Clone, Copy)]
struct Sail {
    s: f64,
    speed: f64,
    /// Heading against the canal's own: 0 along it, pi back; between while it turns.
    turn: f64,
}

impl Boat {
    fn new(from: f64, to: f64, locks: &[Lock], g: &Gauge, seed: u32) -> Self {
        let (mut t, mut at) = (0.0, from);
        let (mut legs, mut stops) = (Vec::new(), Vec::new());
        for (k, l) in locks.iter().enumerate().filter(|(_, l)| l.s > from && l.s < to) {
            legs.push(Leg { t, s0: at, s1: l.s });
            t += run_s(l.s - at, g);
            stops.push((k, t));
            t += lock_s(l, g);
            at = l.s;
        }
        legs.push(Leg { t, s0: at, s1: to });
        t += run_s(to - at, g);
        // Boats that bridges open for keep to a beat, so that trains can be timed by them.
        let need = 2.0 * (t + TURN_S);
        let round_s = if g.class == Class::Narrow { need } else { on_beat(need) };
        Self { legs, stops, out_s: t, round_s, phase: (hash(seed, 71) % 1000) as f64 / 1000.0, seed }
    }

    /// The moment of its way out that it is at (it runs on past both ends while turning), and
    /// whether it is on its way back.
    fn clock(&self, time_s: f64) -> (f64, bool) {
        let half = self.round_s * 0.5;
        let t = (time_s + self.phase * 2.0 * half).rem_euclid(2.0 * half);
        if t < half { (t, false) } else { (self.out_s - (t - half), true) }
    }

    fn sail(&self, time_s: f64, g: &Gauge) -> Sail {
        let (t, back) = self.clock(time_s);
        let leg = self.legs.iter().rev().find(|l| l.t <= t).unwrap_or(&self.legs[0]);
        let (d, v) = run_at(leg.s1 - leg.s0, t - leg.t, g);
        let pi = std::f64::consts::PI;
        let turn = if back {
            pi + pi * ease01(-t / TURN_S)
        } else {
            pi * ease01((t - self.out_s) / TURN_S)
        };
        Sail { s: leg.s0 + d, speed: v, turn }
    }

    /// Lock `k` as this boat has it: water over the lower level, upper and lower gates, flow.
    fn lock(&self, k: usize, l: &Lock, g: &Gauge, time_s: f64) -> Option<[f64; 4]> {
        let &(_, stop) = self.stops.iter().find(|(i, _)| *i == k)?;
        let (t, back) = self.clock(time_s);
        let t = t - stop - REST_S;
        let fill = l.lift() * g.fill_s;
        let shut = ease01(t / g.gate_s);
        let run = ((t - g.gate_s) / fill).clamp(0.0, 1.0);
        let open = ease01((t - g.gate_s - fill) / g.gate_s);
        // The head on the paddles falls as the levels meet, so the water starts fast and
        // slackens (Torricelli); run backwards on the way back, it is eased the same way there.
        let done = ease01(run);
        let flow = if run > 0.0 && run < 1.0 { (run * std::f64::consts::PI).sin().sqrt() } else { 0.0 };
        // Out and downstream the lock empties; so it does back and upstream run forwards.
        let level = if l.down { 1.0 - done } else { done };
        let (upper, lower) = if l.down { (1.0 - shut, open) } else { (open, 1.0 - shut) };
        let filling = l.down == back;
        Some([level * l.lift(), upper, lower, if filling { flow } else { -flow }])
    }
}

/// How far along a canal from a railway's bridge a road's keeps (m).
const RAIL_CLEAR_M: f64 = 56.0;
/// The least between two bridges (m).
const BRIDGES_APART_M: f64 = 60.0;

/// Where a road is led over a canal.
pub struct BridgeSite {
    pub s: f64,
    pub pos: DVec2,
    /// The way the canal runs there.
    pub ahead: DVec2,
    /// Half the channel, the bank beside it, and the bank's height (m).
    pub half: f64,
    pub path: f64,
    pub bank: f64,
}

impl Canal {
    pub fn line(&self) -> &[DVec2] {
        &self.points
    }

    /// Whether it lies in the ground at point `k` of its line, and not over it or in a river.
    pub fn is_dug(&self, k: usize) -> bool {
        let s = k as f64 * STEP_M;
        s > self.from && s < self.to && !self.troughs.iter().any(|t| s > t.0 && s < t.1)
    }

    /// Where `way` crosses it: how far along each (points of `way`; m).
    pub fn crossed(&self, way: &[DVec2]) -> Vec<(f64, f64)> {
        // Under an aqueduct a road passes as a stream does.
        let dug = |s: f64| s > self.from && s < self.to && !self.troughs.iter().any(|t| s > t.0 && s < t.1);
        let met = super::road_lead::meets(way, &self.points).into_iter().map(|(i, j)| (i, j * STEP_M));
        met.filter(|(_, s)| dug(*s)).collect()
    }

    /// When boats are within `near_m` of the place `s` m along.
    pub fn boats_near(&self, s: f64, near_m: f64) -> Vec<Openings> {
        let of = |b: &Boat| {
            let near = |t: f64| (b.sail(t, &self.gauge).s - s).abs() < self.gauge.boat_long + near_m + 4.0;
            let mut busy: Vec<(f64, f64)> = Vec::new();
            for t in (0..b.round_s as usize).map(|k| k as f64).filter(|t| near(*t)) {
                match busy.last_mut() {
                    Some(r) if t - r.1 < 1.5 => r.1 = t,
                    _ => busy.push((t, t)),
                }
            }
            (!busy.is_empty()).then(|| Openings::new(&[(b.round_s, busy)], 1.0, 4.0))
        };
        self.boats.iter().filter_map(of).collect()
    }

    /// The best place for a bridge near `s`: on an open reach, clear of locks and of where
    /// boats lie and turn, so that it need not stand open for long.
    /// `built`: where others stand (m along).
    pub fn bridge_site(&self, s: f64, built: &[f64]) -> BridgeSite {
        let g = &self.gauge;
        let clear = g.lock_reach() + g.boat_long * 1.5 + 12.0;
        let costs = |x: f64| {
            let near_lock = self.locks.iter().map(|l| (clear - (l.s - x).abs()).max(0.0)).fold(0.0, f64::max);
            let ends = (clear * 0.6 - (x - self.from).min(self.to - x)).max(0.0);
            let near_stream = self.streams.iter().map(|(at, hw)| (hw + 34.0 - (at - x).abs()).max(0.0)).fold(0.0, f64::max);
            let near_rail = self.rails.iter().map(|at| (RAIL_CLEAR_M - (at - x).abs()).max(0.0)).fold(0.0, f64::max);
            let near_bridge = built.iter().map(|at| (BRIDGES_APART_M - (at - x).abs()).max(0.0)).fold(0.0, f64::max);
            let trough = self.troughs.iter().any(|t| x > t.0 - 12.0 && x < t.1 + 12.0);
            (x - s).abs() + 6.0 * near_lock + 4.0 * ends + 8.0 * (self.half(x) - g.half) + 6.0 * (near_stream + near_rail + near_bridge) + if trough { 2000.0 } else { 0.0 }
        };
        // (The mouth widens into the other water: nothing spans it. canal_mouth_m in the shader.)
        let mouth = 2.4 * g.half + 16.0;
        let places = (0..=((self.to - self.from) / 4.0) as usize).map(|k| self.from + k as f64 * 4.0).filter(|x| self.own(*x) > mouth);
        let s = places.min_by(|a, b| costs(*a).total_cmp(&costs(*b))).unwrap_or(s);
        let (half, bank, path) = self.section(s);
        BridgeSite { s, pos: self.at(s), ahead: self.along(s, STEP_M), half, path, bank }
    }

    /// The locks with a keeper's house: one to a flight.
    fn kept(&self) -> Vec<&Lock> {
        let mut out: Vec<&Lock> = Vec::new();
        for l in &self.locks {
            if out.last().is_none_or(|k| l.s - k.s >= 420.0) {
                out.push(l);
            }
        }
        out
    }

    /// For each keeper, the ways on foot from the house over the water and back to the lock's
    /// other side, where each crosses (m along) and the last point before it does: above the
    /// lock and below it. `more`: roadway beyond the channel on the first side and
    /// the other; `run`: straight way up to that. None
    /// over a ship canal, where a keeper goes by the gates.
    pub fn towpaths(&self, more: [f64; 2], run: f64) -> Vec<Vec<Towpath>> {
        let g = &self.gauge;
        if g.class == Class::Ship {
            return Vec::new();
        }
        let clear = g.lock_reach() + g.boat_long * 1.5 + 12.0;
        let to = |l: &Lock, dir: f64| {
            let site = self.bridge_site(l.s + dir * clear, &[]);
            let long = (site.s - l.s).abs();
            if (site.s - l.s) * dir < clear * 0.6 || long > clear + 60.0 {
                return None;
            }
            // (Nor over a stream on the way.)
            let (lo, hi) = (site.s.min(l.s) - 12.0, site.s.max(l.s) + 12.0);
            if self.streams.iter().any(|(s, _)| (lo..hi).contains(s)) {
                return None;
            }
            let reach = |side: f64| site.half + more[usize::from(side > 0.0)];
            let over = |out: f64, side: f64| site.pos + DVec2::new(-site.ahead.y, site.ahead.x) * side * out;
            // Along the bank as the canal bends, and out to the foot of the bridge.
            let bank = |s: f64, side: f64| {
                let d = self.along(s, 4.0);
                let beside = if (s - l.s).abs() < g.chamber_long { g.inside() + g.wall + 2.5 } else { self.half(s) + g.path * 0.6 };
                let out = beside + (reach(side) + run - beside) * ease01(((s - l.s).abs() / long - 0.35) / 0.55);
                self.at(s) + DVec2::new(-d.y, d.x) * side * out
            };
            let n = (long / 5.0).ceil() as usize;
            let half = |side: f64| {
                let mut p: Vec<DVec2> = (0..n).map(|k| bank(l.s + (site.s - l.s) * k as f64 / n as f64, side)).collect();
                p.push(over(reach(side) + run, side));
                for _ in 0..4 {
                    let q = p.clone();
                    (1..n).for_each(|k| p[k] = (q[k - 1] + q[k] * 2.0 + q[k + 1]) * 0.25);
                }
                p.push(over(reach(side), side));
                p
            };
            let mut points = half(-1.0);
            let last = points.len() - 1;
            points.extend(half(1.0).into_iter().rev());
            Some(Towpath { s: site.s, points, last })
        };
        self.kept().into_iter().map(|l| [-1.0, 1.0].into_iter().filter_map(|dir| to(l, dir)).collect()).collect()
    }

    /// How far along `way` (one step) it meets the canal, away from the canal's own ends.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn crossed_midway(&self, way: &[DVec2; 2]) -> Vec<f64> {
        let ends = JOIN_M + self.gauge.half;
        let met = self.crossed(way).into_iter().filter(|(_, s)| (s - self.from).min(self.to - s) > ends);
        met.map(|(t, _)| t).collect()
    }

    fn length(&self) -> f64 {
        (self.points.len() - 1) as f64 * STEP_M
    }

    /// The place and the water's height where `s` lies past an end.
    fn out_at(&self, s: f64) -> Option<(DVec2, f64)> {
        let (way, d) = if s < 0.0 { (&self.beyond[0], -s) } else { (&self.beyond[1], s - self.length()) };
        (d > 0.0 && way.points.len() > 1).then(|| way.at(d))
    }

    /// Where the digging stands: a lock is built whole or not at all.
    fn front(&self) -> f64 {
        let spans = self.locks.iter().map(|l| self.lock_span(l));
        spans
            .filter(|(a, b)| *a < self.dug && *b > self.dug)
            .map(|(a, _)| a)
            .fold(self.dug, f64::min)
    }

    /// How far `s` lies in from where the canal opens into other water; below 0 out in that.
    fn own(&self, s: f64) -> f64 {
        let ends = [(self.open[0], s - self.from), (self.open[1], self.to - s)];
        ends.iter()
            .filter(|e| e.0)
            .map(|e| e.1)
            .fold(1_000.0, f64::min)
    }

    /// The first and the last `s` a boat can be at.
    fn reach(&self) -> (f64, f64) {
        (-self.beyond[0].length(), self.length() + self.beyond[1].length())
    }

    /// Where `s` is; out over the waters beyond when it lies past an end.
    fn at(&self, s: f64) -> DVec2 {
        if let Some((p, _)) = self.out_at(s) {
            return p;
        }
        let n = self.points.len();
        let q = (s / STEP_M).clamp(0.0, (n - 1) as f64);
        let i = (q.floor() as usize).min(n - 2);
        self.points[i].lerp(self.points[i + 1], q - i as f64)
    }

    /// Unit heading at `s`, over a boat's length or so.
    fn along(&self, s: f64, over: f64) -> DVec2 {
        (self.at(s + over) - self.at(s - over)).normalize_or(DVec2::X)
    }

    /// The pound's level at `s`; within a lock the one on the nearer side.
    fn level(&self, s: f64) -> f64 {
        self.locks.iter().take_while(|l| l.s <= s).last().map_or(self.first, |l| {
            if l.down { l.lower } else { l.upper }
        })
    }

    fn stone(&self, s: f64) -> Stone {
        self.stones[((s / STEP_M) as usize).min(self.stones.len() - 1)]
    }

    /// Half the channel's width at `s`: wider where boats turn.
    fn half(&self, s: f64) -> f64 {
        let g = &self.gauge;
        if self.dug < f64::MAX {
            return g.half;
        }
        let need = g.boat_long * 1.12 + 2.0;
        let ends = self.boats.iter().flat_map(|b| [b.legs[0].s0, b.legs[b.legs.len() - 1].s1]);
        ends.map(|e| {
            let t = 1.0 - ((s - e).abs() / (need * 1.7)).min(1.0);
            g.half + (need - g.half).max(0.0) * ease01(t * 1.5)
        })
        .fold(g.half, f64::max)
    }

    /// Everything with a bend in it: the ends of the channel, the locks' parts, aqueducts.
    fn stretches(&self) -> Vec<(f64, f64, Way)> {
        let g = &self.gauge;
        let mut cuts = vec![0.0, self.from, self.to, self.length()];
        let mut put = |a: f64, b: f64| cuts.extend([a, b]);
        for l in &self.locks {
            let (a, b) = self.lock_span(l);
            put(a, b);
            // (Well clear of the upper gates, or the pound's bed would show through them.)
            let (up, down) = (g.chamber_long + g.point() + 4.5, g.chamber_long + 1.5);
            if l.down { put(l.s - up, l.s + down) } else { put(l.s - down, l.s + up) }
            // The bank comes down along the tail in a curve.
            let tail = g.chamber_long + g.tail(l.lift());
            let side = if l.down { 1.0 } else { -1.0 };
            (1..8).for_each(|k| {
                let s = l.s + side * (down + (tail - down) * k as f64 / 8.0);
                put(s, s);
            });
        }
        self.troughs.iter().for_each(|t| put(t.0, t.1));
        for k in 0..self.points.len() {
            // Within a lock the line is straight.
            let s = k as f64 * STEP_M;
            if !self.locks.iter().any(|l| (s - l.s).abs() < g.chamber_long) {
                cuts.push(s);
            }
        }
        cuts.retain(|s| (0.0..=self.length()).contains(s));
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 0.05);
        cuts.windows(2)
            .map(|w| {
                let m = (w[0] + w[1]) * 0.5;
                let way = if m < self.from || m > self.to {
                    Way::Mouth
                } else if self.locks.iter().any(|l| {
                    let x = if l.down { m - l.s } else { l.s - m };
                    x > -g.chamber_long - g.point() - 4.5 && x < g.chamber_long + 1.5
                }) {
                    Way::Chamber
                } else if self.troughs.iter().any(|t| m > t.0 && m < t.1) {
                    Way::Trough
                } else {
                    Way::Earth
                };
                (w[0], w[1], way)
            })
            .collect()
    }

    /// Where a lock's walls begin and end.
    fn lock_span(&self, l: &Lock) -> (f64, f64) {
        let g = &self.gauge;
        let (up, down) = (g.chamber_long + g.head(), g.chamber_long + g.tail(l.lift()));
        if l.down { (l.s - up, l.s + down) } else { (l.s - down, l.s + up) }
    }

    /// Half the channel, the bank's height over the water and the bank's width at `s`, with
    /// the locks near by: the walls draw in to the chamber, and the bank keeps the upper level
    /// to the lower gates and comes down along the tail.
    fn section(&self, s: f64) -> (f64, f64, f64) {
        let g = &self.gauge;
        let (mut half, mut path) = (self.half(s), g.path);
        let mut bank = self.level(s) + g.free;
        for l in &self.locks {
            let (a, b) = self.lock_span(l);
            let x = if l.down { s - l.s } else { l.s - s };
            // The yard round a lock eases out into the towpath.
            let past = (a - s).max(s - b).max(0.0);
            path = path.max(g.path + (g.yard - g.path) * (1.0 - ease01(past / (g.yard * 1.5))));
            if s < a - 0.01 || s > b + 0.01 {
                continue;
            }
            let (head, tail) = (g.head(), g.tail(l.lift()));
            let point = g.point() + 1.5;
            let t = if x < 0.0 {
                (-x - g.chamber_long - point) / (head - point)
            } else {
                (x - g.chamber_long - 1.5) / (tail - 1.5)
            };
            half = g.inside() + (g.half - g.inside()) * t.clamp(0.0, 1.0);
            let fall = ((x - g.chamber_long - 1.5) / (tail - 1.5)).clamp(0.0, 1.0);
            bank = l.upper - l.lift() * ease01(fall) + g.free;
        }
        // Its outer edge runs on past the locks, though the channel draws in there.
        (half, bank, path + self.half(s) - half)
    }

    /// The middle lock of the first boat's run, and when it first comes to rest there.
    fn pass(&self) -> Option<(usize, f64)> {
        let b = self.boats.first()?;
        let (lock, stop) = *b.stops.get(b.stops.len() / 2)?;
        Some((lock, (stop - b.phase * b.round_s).rem_euclid(b.round_s)))
    }

    /// Where a boat is on its way over the water beyond an end, and when it first is there.
    fn abroad(&self) -> Option<(DVec2, f64)> {
        let far = |s: f64| (-s).max(s - self.length());
        let b = self.boats.iter().find(|b| far(b.legs[0].s0).max(far(b.legs[b.legs.len() - 1].s1)) > 0.0)?;
        let most = far(b.legs[0].s0).max(far(b.legs[b.legs.len() - 1].s1)) * 0.5;
        let t = (0..b.round_s as usize).map(|t| t as f64).find(|t| far(b.sail(*t, &self.gauge).s) > most)?;
        Some((self.at(b.sail(t, &self.gauge).s), t))
    }

    fn lock_state(&self, k: usize, time_s: f64) -> [f64; 4] {
        let l = &self.locks[k];
        self.boats
            .iter()
            .find_map(|b| b.lock(k, l, &self.gauge, time_s))
            .unwrap_or([l.lift(), 1.0, 0.0, 0.0])
    }

    /// The water a boat at `s` floats on.
    fn water_at(&self, s: f64, time_s: f64) -> f64 {
        let near = self.locks.iter().enumerate().find(|(_, l)| (l.s - s).abs() < self.gauge.chamber_long);
        match near {
            Some((k, l)) if (l.s - s).abs() < 0.5 => l.lower + self.lock_state(k, time_s)[0],
            _ => self.level_side(s),
        }
    }

    /// The level at `s`, a lock's chamber counted to the side its open gates are on.
    fn level_side(&self, s: f64) -> f64 {
        if let Some((_, y)) = self.out_at(s) {
            return y;
        }
        let mut y = self.first;
        for l in &self.locks {
            if l.s <= s {
                y = if l.down { l.lower } else { l.upper };
            }
        }
        y
    }

    /// How far to its right a boat keeps: in line with one of a pair of chambers near a lock.
    fn lane(&self, s: f64) -> f64 {
        let g = &self.gauge;
        let near = self.locks.iter().map(|l| (s - l.s).abs() - g.chamber_long).fold(f64::MAX, f64::min);
        // Straight by the time its bow is between the gates; steered over gently before.
        g.twin * (1.0 - ease01((near - g.boat_long * 1.7) / (g.boat_long * 3.5)))
    }

    /// Where a boat's middle passes at `s`.
    fn course(&self, s: f64) -> DVec2 {
        let d = self.along(s, self.gauge.boat_long * 0.7);
        self.at(s) + DVec2::new(-d.y, d.x) * self.lane(s)
    }

    /// Where a boat is and its heading: it points the way it is steered.
    fn pose(&self, sail: &Sail) -> (DVec2, f64) {
        let reach = self.gauge.boat_long * 0.6;
        let (lo, hi) = self.reach();
        let (a, b) = ((sail.s - reach).max(lo), (sail.s + reach).min(hi));
        let d = self.course(b) - self.course(a);
        (self.course(sail.s), d.y.atan2(d.x) + sail.turn)
    }

    /// The churned water a boat has left: a piece for each stretch it has lately passed, which
    /// stays where it was made and settles (art/canal.wgsl `wake_paint`).
    fn wake(&self, b: &Boat, time_s: f64, origin: &FloatingOrigin, out: &mut Vec<CanalInst>) {
        let g = &self.gauge;
        let life = 6.5 * g.boat_long / g.speed;
        let every = life / 24.0;
        let now = b.sail(time_s, g).s;
        // Along the canal: where the stern was at `t`; how far astern that lies now, and how much
        // is left of the stir it made.
        let stern = |t: f64| {
            let sail = b.sail(t, g);
            let fore = if sail.turn.cos() < 0.0 { -1.0 } else { 1.0 };
            let s = (sail.s - fore * g.boat_long * 0.9).clamp(self.reach().0, self.reach().1);
            (s, (now - s).abs() - 0.9 * g.boat_long, g.wash(sail.speed) * (1.0 - ease01((time_s - t) / life)))
        };
        let last = (time_s / every).floor() * every;
        let mut late = stern(time_s);
        for k in 0..24 {
            let early = stern(last - k as f64 * every);
            let (p, q) = if early.0 < late.0 { (early, late) } else { (late, early) };
            late = early;
            // Not while it swings round, nor at rest.
            if q.0 - p.0 < 0.05 || q.0 - p.0 > g.speed * every * 1.5 {
                continue;
            }
            let mid = (p.0 + q.0) * 0.5;
            let (a, d) = (self.at(p.0), self.at(q.0) - self.at(p.0));
            let l = origin.to_local(DVec3::new(a.x + d.x * 0.5, 0.0, a.y + d.y * 0.5));
            let lock = self.locks.iter().position(|l| (l.s - mid).abs() < g.chamber_long);
            let y = lock.map_or(self.level_side(mid), |k| self.locks[k].lower + self.lock_state(k, time_s)[0]);
            let wide = self.lane(p.0).abs().max(self.lane(q.0).abs()) + g.boat_half * 1.4;
            out.push(CanalInst {
                pos_yaw: [l.x, y as f32, l.z, d.y.atan2(d.x) as f32],
                dims: [(d.length() * 0.5) as f32, wide as f32, p.1 as f32, q.1 as f32],
                works: [p.2 as f32, q.2 as f32, self.lane(p.0) as f32, self.lane(q.0) as f32],
                state: [g.boat_half as f32, 0.0, 0.0, 0.0],
                reach: [0.0, 0.0, 0.3, 0.3],
                look: [Kind::Wake as u32, g.class as u32, 0, b.seed & 0xffff],
            });
        }
    }
}

/// Puts down the rivers and streams that are more than a step across.
pub fn add_rivers(room: &mut Room, rivers: &[RiverSegment]) {
    let wide = rivers.iter().map(|r| (r, r.half_width_m[0].max(r.half_width_m[1]))).filter(|(_, half)| *half > 1.2);
    room.add_net(wide.map(|(r, half)| {
        ([r.p0, r.p1].map(drawn_at).map(|[x, z]| DVec2::new(f64::from(x), f64::from(z))), f64::from(half))
    }));
}

/// Canals laid out but not yet levelled: they wait for the ground read along them.
#[derive(Clone, Default)]
pub struct Survey {
    plans: Vec<Plan>,
    /// How many of them, the last, were drawn by hand.
    drawn: usize,
}

#[derive(Clone)]
struct Plan {
    points: Vec<DVec2>,
    gauge: Gauge,
    /// Whether each end opens into water.
    open: [bool; 2],
    stones: Vec<Stone>,
    /// Locks that are there already, and how far along nothing more is put (m).
    kept: Vec<Lock>,
    held: f64,
    /// Where its own water begins, if that is settled (readings along).
    start: Option<usize>,
}

/// Which water a cell holds, for planning (`Waters::by_cell`).
#[derive(Clone, Copy)]
struct Water {
    body: u32,
    /// From its middle to its bank (m): how big a boat it takes.
    size: f32,
    /// Where a river is drawn in this cell (m).
    at: DVec2,
    /// In a lake or a sea.
    open: bool,
}

struct Field<'a> {
    world: &'a World,
    cell_m: f64,
    w: usize,
    h: usize,
    /// NaN where nothing can be dug.
    height: Vec<f32>,
    water: HashMap<usize, Water>,
    /// The rivers and streams, for the room a canal gives them.
    room: Room,
    land: settlement::Land<'a>,
}

impl<'a> Field<'a> {
    fn new(world: &'a World, cell_m: f64, waters: &Waters, rivers: &[RiverSegment], towns: &[Settlement]) -> Self {
        let t = &world.terrain;
        let (w, h) = (t.width, t.height);
        let mut height: Vec<f32> = (0..w * h).map(|i| t.surface_m(i)).collect();
        for st in towns {
            let r = (st.radius() + 25.0) / cell_m;
            let c = st.hearth / cell_m;
            for y in (c.y - r) as i64..=(c.y + r) as i64 {
                for x in (c.x - r) as i64..=(c.x + r) as i64 {
                    let d = DVec2::new(x as f64 + 0.5, y as f64 + 0.5).distance(c);
                    if d < r && x >= 0 && y >= 0 && x < w as i64 && y < h as i64 {
                        height[y as usize * w + x as usize] = f32::NAN;
                    }
                }
            }
        }
        let water = waters
            .by_cell()
            .filter(|((x, y), ..)| *x > 0 && *y > 0 && *x < w as i64 - 1 && *y < h as i64 - 1)
            .map(|((x, y), p, size)| (y as usize * w + x as usize, Water { body: p.body, size, at: p.at, open: p.open }))
            .collect();
        let mut room = Room::default();
        add_rivers(&mut room, rivers);
        Self { world, cell_m, w, h, height, water, room, land: settlement::Land::bare(world, cell_m) }
    }

    fn centre(&self, i: usize) -> DVec2 {
        DVec2::new((i % self.w) as f64 + 0.5, (i / self.w) as f64 + 0.5) * self.cell_m
    }

    fn step(&self, i: usize, dx: i64, dy: i64) -> Option<usize> {
        let (x, y) = ((i % self.w) as i64 + dx, (i / self.w) as i64 + dy);
        // Off the world's rim, where the ground read has no neighbours.
        (x >= 2 && y >= 2 && x < self.w as i64 - 2 && y < self.h as i64 - 2).then(|| y as usize * self.w + x as usize)
    }

    fn cost(&self, from: usize, to: usize, len: f32) -> f32 {
        let climb = (self.height[to] - self.height[from]).abs() / self.cell_m as f32;
        let stream = self.world.terrain.flags[to] & flags::IS_RIVER != 0 && !self.water.contains_key(&to);
        // Over a river if it must, but never down its bed.
        len + climb * CLIMB_COST + if stream { 9.0 } else { 0.0 }
    }

    /// The cheapest way over land to every cell from the water it is best reached from.
    fn flood(&self) -> (Vec<f32>, Vec<u32>, Vec<u32>) {
        let n = self.w * self.h;
        let (mut cost, mut back, mut body) = (vec![f32::INFINITY; n], vec![u32::MAX; n], vec![0_u32; n]);
        let mut open = BinaryHeap::new();
        for (&i, w) in &self.water {
            cost[i] = 0.0;
            body[i] = w.body;
            open.push(Reverse((0_u32, i)));
        }
        while let Some(Reverse((c, i))) = open.pop() {
            if f32::from_bits(c) > cost[i] || cost[i] > 260.0 {
                continue;
            }
            for (dx, dy) in MOVES {
                let Some(j) = self.step(i, dx, dy) else { continue };
                if self.height[j].is_nan() || self.water.contains_key(&j) {
                    continue;
                }
                let c = cost[i] + self.cost(i, j, ((dx * dx + dy * dy) as f32).sqrt());
                if c < cost[j] {
                    (cost[j], back[j], body[j]) = (c, i as u32, body[i]);
                    open.push(Reverse((c.to_bits(), j)));
                }
            }
        }
        (cost, back, body)
    }

    /// The cheapest way from one cell to another over land and the waters `ends`.
    fn way(&self, from: usize, to: usize, ends: [Option<u32>; 2]) -> Option<Vec<usize>> {
        let left = |i: usize| (self.centre(i).distance(self.centre(to)) / self.cell_m) as f32;
        let (mut cost, mut back) = (vec![f32::INFINITY; self.w * self.h], vec![u32::MAX; self.w * self.h]);
        let mut open = BinaryHeap::from([Reverse((left(from).to_bits(), from))]);
        cost[from] = 0.0;
        while let Some(Reverse((c, i))) = open.pop() {
            if i == to {
                let mut out = vec![i];
                while back[out[out.len() - 1]] != u32::MAX {
                    out.push(back[out[out.len() - 1]] as usize);
                }
                out.reverse();
                return Some(out);
            }
            if f32::from_bits(c) > cost[i] + left(i) {
                continue;
            }
            for (dx, dy) in MOVES {
                let Some(j) = self.step(i, dx, dy) else { continue };
                if self.height[j].is_nan() || self.water.get(&j).is_some_and(|w| !ends.contains(&Some(w.body))) {
                    continue;
                }
                let c = cost[i] + self.cost(i, j, ((dx * dx + dy * dy) as f32).sqrt());
                if c < cost[j] {
                    (cost[j], back[j]) = (c, i as u32);
                    open.push(Reverse(((c + left(j)).to_bits(), j)));
                }
            }
        }
        None
    }

    /// Cells on out from the shore, so the end lies in open water however the shore wanders.
    fn seaward(&self, mut i: usize, from: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let away = self.centre(i) - self.centre(from);
        for _ in 0..4 {
            let score = |j: usize| {
                let wet = MOVES[..8].iter().filter_map(|m| self.step(j, m.0, m.1)).filter(|k| open_water(&self.world.terrain, *k));
                wet.count() as f64 * 60.0 + (self.centre(j) - self.centre(from)).dot(away.normalize_or_zero())
            };
            let next = MOVES[..8]
                .iter()
                .filter_map(|m| self.step(i, m.0, m.1))
                .filter(|j| open_water(&self.world.terrain, *j) && !out.contains(j))
                .max_by(|a, b| score(*a).total_cmp(&score(*b)));
            let Some(j) = next else { break };
            out.push(j);
            i = j;
        }
        out
    }

    /// A way of cells as a line boats can take. Big canals run straight and cut through; small
    /// ones follow the lie of the land.
    /// `pins`: places it goes through whatever the land says.
    fn plan(&self, cells: &[usize], gauge: Gauge, pins: &[DVec2]) -> Plan {
        let mut line: Vec<DVec2> = Vec::new();
        let (first, last) = (cells[0], cells[cells.len() - 1]);
        let sea = |i: usize| self.water.get(&i).is_some_and(|w| w.open);
        if sea(first) {
            line.extend(self.seaward(first, cells[1]).into_iter().rev().map(|i| self.centre(i)));
        }
        line.extend(cells.iter().map(|i| self.water.get(i).map_or(self.centre(*i), |w| w.at)));
        if sea(last) {
            line.extend(self.seaward(last, cells[cells.len() - 2]).into_iter().map(|i| self.centre(i)));
        }
        let sigma_m = match gauge.class {
            Class::Narrow => 100.0,
            Class::Broad => 160.0,
            Class::Ship => 320.0,
        };
        let p = resample(&line, STEP_M);
        let x = blur(&p.iter().map(|q| q.x).collect::<Vec<_>>(), sigma_m / STEP_M);
        let y = blur(&p.iter().map(|q| q.y).collect::<Vec<_>>(), sigma_m / STEP_M);
        let mut eased: Vec<DVec2> = x.into_iter().zip(y).map(|(x, y)| DVec2::new(x, y)).collect();
        let free = room::held_ends(&eased, 120.0 + gauge.half * 2.0);
        let ease = Ease { half: gauge.half + gauge.path, gap: 18.0, bend: sigma_m * 0.6, most: 160.0, radius: sigma_m * 0.8 };
        // It lies level along a slope, as a railway must, but takes a steep place by locks. The
        // big ones are cut straight.
        let height = |p: DVec2| {
            let c = (p / self.cell_m).floor();
            let i = (c.y.max(0.0) as usize).min(self.h - 1) * self.w + (c.x.max(0.0) as usize).min(self.w - 1);
            (!self.height[i].is_nan()).then(|| self.land.height(p))
        };
        let strict = [0.9, 0.7, 0.15][gauge.class as usize];
        let lie = Lie { height: &height, grade: 0.004, strict, takes: 0.07 };
        self.room.ease(&mut eased, &ease, Some(&lie), |k| free[k]);
        go_through(&mut eased, pins, sigma_m);
        let points = resample(&eased, STEP_M);
        let stones = stones(self.world, self.cell_m, &points);
        Plan {
            points,
            gauge,
            open: [first, last].map(|i| self.water.contains_key(&i)),
            stones,
            kept: Vec::new(),
            held: 0.0,
            start: None,
        }
    }
}

/// Eight neighbours, then the knight's moves between them.
const MOVES: [(i64, i64); 16] = [
    (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1),
    (2, 1), (1, 2), (-1, 2), (-2, 1), (-2, -1), (-1, -2), (1, -2), (2, -1),
];

/// Bends a line through the pins, each over some way to either side but never past the next.
fn go_through(line: &mut [DVec2], inner: &[DVec2], bend_m: f64) {
    let mut from = 1;
    let at: Vec<usize> = inner
        .iter()
        .map(|p| {
            let end = line.len().saturating_sub(1).max(from + 1);
            let k = (from..end).min_by(|a, b| line[*a].distance(*p).total_cmp(&line[*b].distance(*p))).unwrap_or(from);
            from = k;
            k
        })
        .collect();
    for (n, (p, k)) in inner.iter().zip(&at).enumerate() {
        let before = if n == 0 { 0 } else { at[n - 1] };
        let after = at.get(n + 1).copied().unwrap_or(line.len() - 1);
        let off = *p - line[*k];
        let most = ((bend_m * 2.0 + off.length() * 1.5) / STEP_M).max(1.0);
        for i in before + 1..after {
            let room = (if i < *k { k - before } else { after - k }) as f64;
            let t = (i.abs_diff(*k) as f64 / most.min(room)).min(1.0);
            line[i] += off * (1.0 - t * t * (3.0 - 2.0 * t));
        }
    }
}

impl Survey {
    /// These and the ones players drew. What was planned gives way to what was drawn.
    pub fn with(mut self, drawn: &[Sketch], world: &World, cell_m: f64) -> Self {
        let drawn: Vec<Plan> = drawn.iter().map(|d| d.plan(world, cell_m)).collect();
        self.plans.retain(|p| {
            !drawn.iter().any(|d| {
                let near = 120.0 + p.gauge.half + d.gauge.half;
                d.points.iter().step_by(4).any(|a| p.points.iter().step_by(4).any(|b| a.distance(*b) < near))
            })
        });
        self.drawn = drawn.len();
        self.plans.extend(drawn);
        self
    }

    /// Canals where two waters come close: worldgen's isthmuses between seas, the cheapest cuts
    /// between rivers and lakes, and an arm from each village to the nearest water with boats.
    pub fn new(world: &World, cell_m: f64, waters: &Waters, rivers: &[RiverSegment], towns: &[Settlement]) -> Self {
        let f = Field::new(world, cell_m, waters, rivers, towns);
        let (cost, back, body) = f.flood();
        let trace = |mut i: usize| {
            let mut out = vec![i];
            while back[i] != u32::MAX {
                i = back[i] as usize;
                out.push(i);
            }
            out
        };
        // Each way, what it costs for its size, and how big it is.
        let mut ways: Vec<(f64, Vec<usize>, f64)> = Vec::new();
        for c in &world.manifest.candidate_canals {
            let mut cells: Vec<usize> = c.path.iter().map(|p| p[1] as usize * f.w + p[0] as usize).collect();
            // The path runs from shore to shore: on into the water at both ends.
            for _ in 0..2 {
                cells.reverse();
                let end = cells[cells.len() - 1];
                let wet = MOVES[..8].iter().filter_map(|m| f.step(end, m.0, m.1)).find(|j| !world.terrain.is_land(*j));
                cells.extend(wet);
            }
            let climb: f32 = cells.windows(2).map(|w| (f.height[w[1]] - f.height[w[0]]).abs()).sum();
            let price = cells.len() as f64 + climb as f64 * CLIMB_COST as f64 / cell_m;
            let ends_wet = [cells[0], cells[cells.len() - 1]].iter().all(|i| f.water.contains_key(i));
            if climb.is_finite() && ends_wet && cells.len() >= 6 {
                ways.push((price / 100.0, cells, 100.0));
            }
        }
        // Where the floods from two waters meet, the best place for each pair of them.
        let mut best: HashMap<(u32, u32), (f32, usize, usize)> = HashMap::new();
        for i in (0..f.w * f.h).filter(|i| cost[*i].is_finite()) {
            for (dx, dy) in &MOVES[..4] {
                let Some(j) = f.step(i, *dx, *dy) else { continue };
                if !cost[j].is_finite() || body[i] == body[j] {
                    continue;
                }
                let c = cost[i] + cost[j] + f.cost(i, j, 1.2);
                let pair = (body[i].min(body[j]), body[i].max(body[j]));
                let e = best.entry(pair).or_insert((f32::INFINITY, 0, 0));
                if c < e.0 {
                    *e = (c, i, j);
                }
            }
        }
        for (c, i, j) in best.into_values() {
            let mut cells = trace(i);
            cells.reverse();
            cells.extend(trace(j));
            if !LENGTH_CELLS.contains(&cells.len()) {
                continue;
            }
            let size = |i: usize| f.water.get(&i).map_or(0.0, |w| w.size as f64);
            let size = size(cells[0]).min(size(cells[cells.len() - 1]));
            ways.push((c as f64 / size.max(1.0), cells, size));
        }
        // (The way's own cells settle ties, so every client digs the same canals.)
        ways.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        let mut plans: Vec<Plan> = Vec::new();
        let clear = |plans: &[Plan], p: &Plan| {
            let near = 250.0 + 2.0 * p.gauge.half;
            !plans.iter().any(|q| q.points.iter().step_by(4).any(|a| p.points.iter().step_by(4).any(|b| a.distance(*b) < near)))
        };
        // Off the ground a town, its station and its fields will want.
        let apart = |p: &Plan| {
            towns.iter().all(|t| {
                let keep = t.radius() + 200.0 + p.gauge.half + p.gauge.path;
                p.points.iter().all(|a| a.distance(t.hearth) > keep)
            })
        };
        // The best few of each size, so a world shows them all.
        let mut left = [3, MAX_LINKS - 3, 3];
        for (_, cells, size) in ways {
            let gauge = Gauge::new(size);
            let left = &mut left[gauge.class as usize];
            if *left == 0 {
                continue;
            }
            let plan = f.plan(&cells, gauge, &[]);
            if apart(&plan) && clear(&plans, &plan) {
                *left -= 1;
                plans.push(plan);
            }
        }
        let mut arms = 0;
        for st in towns {
            let c = st.hearth / cell_m;
            let r = (st.radius() + 160.0) / cell_m;
            let mut ring: Vec<usize> = Vec::new();
            for y in (c.y - r).max(2.0) as usize..=((c.y + r) as usize).min(f.h - 3) {
                for x in (c.x - r).max(2.0) as usize..=((c.x + r) as usize).min(f.w - 3) {
                    let i = y * f.w + x;
                    if cost[i].is_finite() && f.centre(i).distance(st.hearth) < r * cell_m && !f.water.contains_key(&i) {
                        ring.push(i);
                    }
                }
            }
            let Some(i) = ring.into_iter().min_by(|a, b| cost[*a].total_cmp(&cost[*b])) else { continue };
            let cells = trace(i);
            if arms < MAX_ARMS && LENGTH_CELLS.contains(&cells.len()) {
                let plan = f.plan(&cells, Gauge::new(9.0), &[]);
                if clear(&plans, &plan) {
                    arms += 1;
                    plans.push(plan);
                }
            }
        }
        Self { plans, drawn: 0 }
    }

    /// The ways laid out, with half the width of each.
    pub fn lines(&self) -> Vec<(Vec<DVec2>, f64)> {
        self.plans.iter().map(|p| (p.points.clone(), p.gauge.half + p.gauge.path)).collect()
    }

    /// Where to read the drawn ground.
    pub fn probes(&self) -> Vec<[f32; 2]> {
        let mut out = Vec::new();
        for p in &self.plans {
            for w in p.points.windows(2) {
                out.extend((0..READS).map(|k| w[0].lerp(w[1], k as f64 / READS as f64)));
            }
            out.extend(p.points.last());
        }
        out.iter().map(|p| [p.x as f32, p.y as f32]).collect()
    }

    /// Sets pounds and locks from the ground read at `probes`: x bed, y water level, z bank
    /// distance.
    pub fn level(self, read: &[[f32; 4]]) -> Canals {
        let mut at = 0;
        let (mut canals, mut troubles) = (Vec::new(), Vec::new());
        let planned = self.plans.len() - self.drawn;
        for (k, plan) in self.plans.into_iter().enumerate() {
            let count = (plan.points.len() - 1) * READS + 1;
            let g = &read[at..at + count];
            at += count;
            let dug = dig(plan, g, k as u32);
            if let Err(e) = &dug {
                log::info!("canal {k} not dug: {e:?}");
            }
            if k >= planned {
                troubles.push(dug.as_ref().err().copied());
            }
            canals.extend(dug);
        }
        Canals { canals, troubles }
    }
}

/// Why a way cannot be dug.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Short,
    Steep,
    Level,
    Barred,
}

impl Trouble {
    /// What the player is told.
    pub fn say(self) -> &'static str {
        match self {
            Self::Short => "Too short for a canal of this size",
            Self::Steep => "Too steep for its length, even with lock after lock",
            Self::Level => "The two waters lie too near one level for a lock",
            Self::Barred => "No way through: water or a village bars it",
        }
    }
}

/// A canal as a player drew it. In whole decimetres: this is what a game would keep and send, so
/// that everyone digs the same one, and a better way of finding ways moves none already dug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sketch {
    pub class: Class,
    pub pins: Vec<[i32; 2]>,
    line: Vec<[i32; 2]>,
    /// Whether each end opens into water.
    open: [bool; 2],
    /// Its locks once dug: how far along (dm), the levels at their upper and lower end (cm), and
    /// whether they go down along the line. As far as `held` (dm) there are no others.
    locks: Vec<([i32; 3], bool)>,
    held: i32,
    /// Where its own water begins, in readings of the ground along it, once dug.
    start: Option<u32>,
}

fn whole(p: DVec2) -> [i32; 2] {
    [(p.x * 10.0).round() as i32, (p.y * 10.0).round() as i32]
}

/// An end put down within this of water that takes boats opens into it (m).
const REACH_WATER_M: f64 = 170.0;

/// What is left of a canal before its last pin that is not settled yet, by class (m).
const LOOSE_M: [f64; 3] = [70.0, 110.0, 220.0];

impl Sketch {
    /// Finds the way for a canal by the pins: along the lie of the land from each to the next,
    /// through every one. `before`: what is dug by all of them but the last, which it goes on from.
    pub fn find(
        world: &World,
        cell_m: f64,
        waters: &Waters,
        rivers: &[RiverSegment],
        towns: &[Settlement],
        pins: &[DVec2],
        class: Class,
        before: Option<&Self>,
    ) -> Result<Self, Trouble> {
        if let Some(b) = before
            && let Some((_, rest)) = pins.split_last()
            && b.class == class
            && !b.open[1]
            && b.pins == rest.iter().copied().map(whole).collect::<Vec<_>>()
        {
            return b.go_on(world, cell_m, waters, rivers, towns, pins);
        }
        let f = Field::new(world, cell_m, waters, rivers, towns);
        let cell = |p: DVec2| {
            let c = (p / cell_m).floor().clamp(DVec2::splat(2.0), DVec2::new(f.w as f64, f.h as f64) - 3.0);
            c.y as usize * f.w + c.x as usize
        };
        let mut stops: Vec<usize> = pins.iter().map(|p| cell(*p)).collect();
        let last = stops.len().saturating_sub(1);
        for k in [0, last] {
            let Some(p) = pins.get(k) else { return Err(Trouble::Short) };
            let gap = |i: &usize| f.water[i].at.distance(*p);
            let near = f.water.keys().copied().filter(|i| gap(i) < REACH_WATER_M);
            if let Some(i) = near.min_by(|a, b| gap(a).total_cmp(&gap(b)).then(a.cmp(b))) {
                stops[k] = i;
            }
        }
        // Boats sail what lies in the waters at its ends: it is dug from shore to shore.
        let body = |i: usize| f.water.get(&i).map(|w| w.body);
        let ends = [body(stops[0]), body(stops[last])];
        let mut cells = vec![stops[0]];
        for w in stops.windows(2) {
            let way = f.way(w[0], w[1], ends).ok_or(Trouble::Barred)?;
            cells.extend(&way[1..]);
        }
        cells.dedup();
        let sailed = |i: &&usize, end: Option<u32>| end.is_some() && body(**i) == end;
        let from = cells.iter().take_while(|i| sailed(i, ends[0])).count().saturating_sub(1);
        let to = cells.len() - cells.iter().rev().take_while(|i| sailed(i, ends[1])).count().saturating_sub(1);
        if from + 3 > to {
            return Err(Trouble::Short);
        }
        let cells = &cells[from..to];
        let between: Vec<DVec2> = pins[1..last.max(1)].iter().copied().filter(|p| body(cell(*p)).is_none()).collect();
        let plan = f.plan(cells, Gauge::of(class), &between);
        Ok(Self {
            class,
            pins: pins.iter().copied().map(whole).collect(),
            line: plan.points.iter().copied().map(whole).collect(),
            open: plan.open,
            locks: Vec::new(),
            held: 0,
            start: None,
        })
    }

    /// How far it is settled, whatever comes after: short of its last pin, where it has yet to
    /// turn to the next, unless it has come to the water (m along).
    pub fn settled(&self) -> f64 {
        let long = (self.line.len() - 1) as f64 * STEP_M;
        if self.open[1] {
            long
        } else {
            ((long - LOOSE_M[self.class as usize]) / STEP_M)
                .floor()
                .max(0.0)
                * STEP_M
        }
    }

    /// The same canal led on to one more pin. What is settled of it stays as it is.
    fn go_on(
        &self,
        world: &World,
        cell_m: f64,
        waters: &Waters,
        rivers: &[RiverSegment],
        towns: &[Settlement],
        pins: &[DVec2],
    ) -> Result<Self, Trouble> {
        let (turn, to) = (pins[pins.len() - 2], pins[pins.len() - 1]);
        let old = self.points();
        let cut = (self.settled() / STEP_M) as usize;
        let (leg, open) = match Self::find(
            world,
            cell_m,
            waters,
            rivers,
            towns,
            &[turn, to],
            self.class,
            None,
        ) {
            Ok(leg) => (leg.points(), leg.open[1]),
            // (A little way further.)
            Err(Trouble::Short) => (resample(&[turn, to], STEP_M), false),
            Err(e) => return Err(e),
        };
        // Out of the straight at `cut`, round by the pin and into the new way.
        let loose = LOOSE_M[self.class as usize];
        let far = leg
            .into_iter()
            .skip_while(|p| p.distance(turn) < loose * 0.6);
        let line: Vec<DVec2> = [old[cut], turn].into_iter().chain(far).collect();
        let mut new = resample(&line, STEP_M);
        let end = (((old[cut].distance(turn) + loose * 1.6) / STEP_M) as usize)
            .min(new.len().saturating_sub(2));
        // (It leaves the old line the way that ran.)
        let ahead = if cut > 0 {
            old[cut] - old[cut - 1]
        } else {
            DVec2::ZERO
        };
        for _ in 0..160 {
            for k in 1..=end {
                let back = if k == 1 && cut > 0 {
                    old[cut] + ahead
                } else {
                    new[k - 1]
                };
                new[k] = new[k] * 0.5 + (back + new[k + 1]) * 0.25;
            }
        }
        let new = resample(&new, STEP_M);
        let points = old[..cut].iter().chain(&new).copied().map(whole).collect();
        let held = (cut as f64 * STEP_M * 10.0) as i32;
        let g = Gauge::of(self.class);
        let clear = held - ((g.lock_reach() + 6.0) * 10.0) as i32;
        Ok(Self {
            class: self.class,
            pins: pins.iter().copied().map(whole).collect(),
            line: points,
            open: [self.open[0], open],
            locks: self
                .locks
                .iter()
                .copied()
                .filter(|l| l.0[0] < clear)
                .collect(),
            held,
            start: self.start,
        })
    }

    /// The line it was dug by, a point every 8 m.
    pub fn points(&self) -> Vec<DVec2> {
        self.line
            .iter()
            .map(|p| DVec2::new(f64::from(p[0]), f64::from(p[1])) / 10.0)
            .collect()
    }

    fn plan(&self, world: &World, cell_m: f64) -> Plan {
        let points = self.points();
        let lock = |([s, upper, lower], down): &([i32; 3], bool)| Lock {
            s: f64::from(*s) / 10.0,
            upper: f64::from(*upper) / 100.0,
            lower: f64::from(*lower) / 100.0,
            down: *down,
        };
        Plan {
            stones: stones(world, cell_m, &points),
            points,
            gauge: Gauge::of(self.class),
            open: self.open,
            kept: self.locks.iter().map(lock).collect(),
            held: f64::from(self.held) / 10.0,
            start: self.start.map(|s| s as usize),
        }
    }
}

/// What the walls are built of along a line: the rock it lies on.
fn stones(world: &World, cell_m: f64, points: &[DVec2]) -> Vec<Stone> {
    let t = &world.terrain;
    let of = |p: &DVec2| {
        let c = (*p / cell_m).floor();
        let i = (c.y.max(0.0) as usize).min(t.height - 1) * t.width + (c.x.max(0.0) as usize).min(t.width - 1);
        Stone::of(t.rock[i])
    };
    points.iter().map(of).collect()
}

/// Pounds and locks for a planned way, if it can have them.
fn dig(plan: Plan, read: &[[f32; 4]], seed: u32) -> Result<Canal, Trouble> {
    let Plan {
        points,
        gauge: g,
        open,
        stones,
        kept,
        held,
        start,
    } = plan;
    let dt = STEP_M / READS as f64;
    let n = read.len();
    let wet = |i: usize| read[i][1] > read[i][0] && read[i][1] > -1.0e4;
    // The waters it opens into: from the end to the first shore that is not just a bar.
    let shore = |at: &dyn Fn(usize) -> usize| {
        let mut last = 0;
        for k in 0..n {
            if wet(at(k)) {
                last = k;
            } else if k > last + 6 {
                return last;
            }
        }
        // (Water all the way: half of it is each end's.)
        last.min(n / 2)
    };
    let from = start.unwrap_or_else(|| if open[0] { shore(&|k| k) } else { 0 });
    let to = n - 1 - if open[1] { shore(&|k| n - 1 - k) } else { 0 };
    let room = g.lock_reach() * 2.0 + 60.0;
    if to <= from || (to - from) as f64 * dt < room + 160.0 {
        return Err(Trouble::Short);
    }
    // The level the water would have if it could follow the ground: a little under it, and
    // clear over the streams a small canal crosses.
    let bridges = g.class != Class::Ship;
    let over = g.depth + 2.6;
    let land: Vec<f64> = (0..n)
        .map(|i| if wet(i) && bridges { read[i][1] as f64 + over } else { read[i][0].max(read[i][1]) as f64 - g.free })
        .collect();
    let end_level = |i: usize| if wet(i) { read[i][1] as f64 } else { land[i] };
    let (first, last) = (end_level(from), end_level(to));
    // Locks set as close as they will go climb this steeply: no pound may ask for more.
    let grade = g.lift / (g.lock_reach() * 2.0 + g.boat_long * 0.8) * dt * 0.92;
    let bound = |up: f64| {
        let mut e: Vec<f64> = blur(&land, 60.0 / dt).iter().map(|y| y * up).collect();
        for i in 1..n {
            e[i] = e[i].max(e[i - 1] - grade);
        }
        for i in (0..n - 1).rev() {
            e[i] = e[i].max(e[i + 1] - grade);
        }
        e.iter().map(|y| y * up).collect::<Vec<f64>>()
    };
    let (hi, lo) = (bound(1.0), bound(-1.0));
    // Straight off the ends lie the entrance locks.
    let stand = (g.lock_reach() + 12.0) / dt;
    let (a, b) = (from as f64 + stand, to as f64 - stand);
    if (first - last).abs() > grade * (b - a).max(0.0) {
        return Err(Trouble::Steep);
    }
    let want: Vec<f64> = (0..n)
        .map(|i| {
            let i_f = i as f64;
            let (ra, rb) = (grade * (i_f - a).max(0.0), grade * (b - i_f).max(0.0));
            ((hi[i] + lo[i]) * 0.5).clamp(first - ra, first + ra).clamp(last - rb, last + rb)
        })
        .collect();

    // Walk the way; the water steps when the ground has drawn half a lift away from it. Every
    // lock of a canal lifts alike, so its gates and boats serve them all.
    let mut locks = kept;
    let apart = g.lock_reach() * 2.0 + g.boat_long * 0.6;
    let mut level = locks
        .last()
        .map_or(first, |l| if l.down { l.lower } else { l.upper });
    let mut next = locks.last().map_or(a * dt, |l| l.s + apart).max(held);
    for (i, want) in want.iter().enumerate().take(b as usize).skip(a as usize) {
        let s = i as f64 * dt;
        let off = want - level;
        if off.abs() < g.lift * 0.5 || s < next {
            continue;
        }
        // Not on a stream.
        let r = (g.lock_reach() / dt) as usize;
        if bridges && (i.saturating_sub(r)..(i + r).min(n)).any(wet) {
            continue;
        }
        let to_level = level + g.lift * off.signum();
        locks.push(Lock { s, upper: level.max(to_level), lower: level.min(to_level), down: off < 0.0 });
        level = to_level;
        next = s + apart;
    }
    // The last lock takes what is left to the water at the end.
    // (One that ends on land just stops.)
    let rest = if open[1] { last - level } else { 0.0 };
    if rest.abs() > 0.05 {
        let s = b * dt;
        // Too little for a lock of its own, or no room for one: the last lock there takes it on.
        if rest.abs() <= 1.2 || s < next {
            if let Some(l) = locks.pop_if(|l| l.s >= held) {
                level = if l.down { l.upper } else { l.lower };
                let all = last - level;
                if all.abs() > g.lift * 1.6 {
                    return Err(Trouble::Level);
                }
                if all.abs() >= 1.0 {
                    locks.push(Lock {
                        s: l.s,
                        upper: level.max(last),
                        lower: level.min(last),
                        down: all < 0.0,
                    });
                    level = last;
                }
            } else if s < next {
                return Err(Trouble::Level);
            }
        }
        // (With nothing to take it, a low stop lock does.)
        if (last - level).abs() > 0.05 {
            locks.push(Lock {
                s,
                upper: level.max(last),
                lower: level.min(last),
                down: last < level,
            });
        }
    }

    let mut points = points;
    // A lock is straight, and so is the way into it.
    let straight = Canal {
        gauge: g,
        points: points.clone(),
        open,
        from: 0.0,
        to: 0.0,
        locks: Vec::new(),
        first,
        troughs: Vec::new(),
        fill: Vec::new(),
        stones: stones.clone(),
        streams: Vec::new(),
        rails: Vec::new(),
        boats: Vec::new(),
        dug: f64::MAX,
        beyond: Default::default(),
        seed,
    };
    for l in &locks {
        let r = g.lock_reach() + 6.0;
        let (p, q) = (straight.at(l.s - r), straight.at(l.s + r));
        for (k, x) in points.iter_mut().enumerate() {
            let s = k as f64 * STEP_M;
            if (s - l.s).abs() < r + STEP_M {
                let t = (s - (l.s - r)) / (2.0 * r);
                *x = p.lerp(q, t);
            }
        }
    }
    // It swings into those reaches: a corner would fold the banks beside it.
    let fixed: Vec<bool> = (0..points.len())
        .map(|k| locks.iter().any(|l| (k as f64 * STEP_M - l.s).abs() < g.lock_reach() + 1.0))
        .collect();
    for _ in 0..24 {
        for k in 1..points.len() - 1 {
            if !fixed[k] {
                points[k] = points[k] * 0.5 + (points[k - 1] + points[k + 1]) * 0.25;
            }
        }
    }
    let mut c = Canal {
        gauge: g,
        fill: Vec::new(),
        points,
        open,
        from: from as f64 * dt,
        to: to as f64 * dt,
        locks,
        first,
        troughs: Vec::new(),
        stones,
        streams: Vec::new(),
        rails: Vec::new(),
        boats: Vec::new(),
        dug: f64::MAX,
        beyond: Default::default(),
        seed,
    };
    c.fill = (0..c.points.len())
        .map(|k| {
            let i = k * READS;
            let low = read[i.saturating_sub(READS * 2)..(i + READS * 2 + 1).min(n)].iter().map(|r| r[0] as f64).fold(f64::MAX, f64::min);
            c.level(k as f64 * STEP_M) - low
        })
        .collect();
    if bridges {
        // Over water it opens into, round a bar or a headland, it is that water and has no walls.
        let opens = |i: usize, y: f64| {
            wet(i) && (y - read[i][1] as f64).abs() < 0.3 && [(open[0], first), (open[1], last)].iter().any(|(o, l)| *o && (y - l).abs() < 0.05)
        };
        let carried = |i: usize| {
            let s = i as f64 * dt;
            let in_lock = c.locks.iter().any(|l| {
                let (a, b) = c.lock_span(l);
                s > a - 8.0 && s < b + 8.0
            });
            let y = c.level(s);
            s > c.from + 20.0 && s < c.to - 20.0 && !in_lock
                && !opens(i, y)
                && (y - read[i][0] as f64 > 6.5 || (wet(i) && y > read[i][1] as f64 - 0.3))
        };
        let mut runs: Vec<(f64, f64)> = Vec::new();
        for i in (0..n).filter(|i| carried(*i)) {
            let s = i as f64 * dt;
            match runs.last_mut() {
                Some(r) if s - r.1 < 40.0 => r.1 = s,
                _ => runs.push((s, s)),
            }
        }
        // Abutments reach some way into the banks.
        c.troughs = runs.into_iter().map(|(a, b)| (a - 8.0, b + 8.0)).collect();
    }
    c.boats = boats(&c);
    Ok(c)
}

/// A way by `places` as a boat steers it, from a canal's end at `from` that points `ahead`.
fn fairway(from: DVec2, ahead: DVec2, level: f64, places: &[Place], g: &Gauge) -> Fairway {
    // What lies behind the mouth is not gone back to.
    let ahead = ahead.normalize_or_zero();
    let past = places.iter().position(|p| (p.at - from).dot(ahead) > g.boat_long).unwrap_or(places.len());
    let places = &places[past..];
    if places.len() < 3 {
        return Fairway::default();
    }
    let line: Vec<DVec2> = [from, from + ahead * g.boat_long].into_iter().chain(places.iter().map(|p| p.at)).collect();
    let mut points = resample(&line, STEP_M);
    // Over open water it makes long easy bends; on a river it keeps to the middle.
    let nearest = |p: DVec2| places.iter().min_by(|a, b| a.at.distance_squared(p).total_cmp(&b.at.distance_squared(p)));
    let near: Vec<&Place> = points.iter().filter_map(|p| nearest(*p)).collect();
    let open = blur(&near.iter().map(|p| f64::from(u8::from(p.open))).collect::<Vec<_>>(), 60.0 / STEP_M);
    let eased = |sigma: f64| {
        let of = |v: Vec<f64>| blur(&v, sigma / STEP_M);
        let (x, y) = (of(points.iter().map(|p| p.x).collect()), of(points.iter().map(|p| p.y).collect()));
        x.into_iter().zip(y).map(|(x, y)| DVec2::new(x, y)).collect::<Vec<_>>()
    };
    let (tight, wide) = (eased(16.0), eased(140.0));
    let levels = blur(&near.iter().map(|p| f64::from(p.level)).collect::<Vec<_>>(), 40.0 / STEP_M);
    let eased: Vec<DVec2> = (0..points.len())
        .map(|k| {
            let t = ((open[k] - 0.6) / 0.4).clamp(0.0, 1.0);
            tight[k].lerp(wide[k], t * t)
        })
        .collect();
    // To the right of the middle, so that boats from the canal it leads to have the other side.
    let end = points.len() - 1;
    for k in 0..=end {
        let d = (eased[(k + 1).min(end)] - eased[k.saturating_sub(1)]).normalize_or_zero();
        let side = (f64::from(near[k].room) * 0.4).min(g.boat_half * 2.5);
        let into = ease01(k as f64 * STEP_M / (g.boat_long * 6.0));
        points[k] = points[k].lerp(eased[k] + DVec2::new(-d.y, d.x) * side, into);
    }
    let levels = levels.iter().enumerate().map(|(k, y)| level + (y - level) * ease01(k as f64 * STEP_M / 80.0)).collect();
    // (Another boat turns at the far end.)
    let mut out = Fairway { points: resample(&points, STEP_M), levels };
    let n = out.points.len().min(out.levels.len()).saturating_sub(((g.boat_long * 2.0) / STEP_M) as usize);
    out.points.truncate(n);
    out.levels.truncate(n);
    if out.length() < g.boat_long * 6.0 { Fairway::default() } else { out }
}

/// Boats share a canal out between them, each with some locks to work and a wide place to turn
/// at either end.
fn boats(c: &Canal) -> Vec<Boat> {
    let g = &c.gauge;
    let turn = g.boat_long * 2.0 + 14.0;
    // Where one can turn: clear of locks and aqueducts, on ground near the water's level.
    let clear = |s: f64| {
        let lock = c.locks.iter().map(|l| (l.s - s).abs() - g.lock_reach()).fold(f64::MAX, f64::min);
        let trough = c.troughs.iter().all(|t| s < t.0 - turn || s > t.1 + turn);
        let fill = c.fill[((s / STEP_M) as usize).min(c.fill.len() - 1)];
        lock > turn * 0.7 && trough && fill < 4.0
    };
    let spot = |near: f64, lo: f64, hi: f64| {
        let mut k = 0.0;
        while near + k <= hi || near - k >= lo {
            for s in [near + k, near - k] {
                if s >= lo && s <= hi && clear(s) {
                    return Some(s);
                }
            }
            k += 8.0;
        }
        None
    };
    let (lo, hi) = (c.from + turn * 0.6, c.to - turn * 0.6);
    let mut out = Vec::new();
    if hi - lo < turn {
        return out;
    }
    let share = match g.class {
        Class::Narrow => 1_300.0,
        Class::Broad => 2_200.0,
        Class::Ship => 6_000.0,
    };
    let count = ((hi - lo) / share).round().max(1.0) as u32;
    // Ends where nothing is clear: in the water beyond.
    // Where there is water to sail, the boats at either end go out over it.
    let (first, last) = c.reach();
    let mut at = if first < 0.0 {
        first
    } else {
        spot(lo, lo, hi).filter(|s| *s < lo + turn * 3.0).unwrap_or((c.from - turn).max(4.0))
    };
    for k in 0..count {
        let aim = lo + (hi - lo) * (k + 1) as f64 / count as f64;
        let end = if k + 1 == count && last > c.length() {
            last
        } else if k + 1 == count {
            spot(hi, at + turn, hi).filter(|s| *s > hi - turn * 3.0).unwrap_or((c.to + turn).min(c.length() - 4.0))
        } else {
            let Some(s) = spot(aim, at.max(lo) + turn * 2.0, hi - turn * 3.0) else { continue };
            s
        };
        // Two boats never turn in one place.
        let mine = if k + 1 == count { end } else { end - turn * 0.55 };
        if mine > at + turn {
            out.push(Boat::new(at, mine, &c.locks, g, hash(c.seed, k)));
        }
        at = end + turn * 0.55;
    }
    out
}

#[derive(Debug, Clone, Default)]
pub struct Canals {
    pub canals: Vec<Canal>,
    /// For each one drawn by hand, what kept it from being dug.
    pub troubles: Vec<Option<Trouble>>,
}

/// Tall boats passing one place.
#[derive(Debug, Clone)]
pub struct Passage {
    /// How high their masts reach (m).
    pub top: f64,
    /// Each boat's round (s), and when in it the boat is there.
    pub boats: Vec<(f64, Vec<(f64, f64)>)>,
}

/// Everything of the canals that a view shows.
#[derive(Default)]
pub struct Drawn {
    /// Locks and aqueducts first, then `still` onward the boats.
    pub solids: Vec<CanalInst>,
    pub still: usize,
    pub puffs: Vec<Puff>,
}

impl Canals {
    /// Where the boats are, for what opens by them.
    pub fn movers(&self, time_s: f64, out: &mut Vec<Mover>) {
        for (id, c) in self
            .canals
            .iter()
            .enumerate()
            .filter(|(_, c)| c.dug == f64::MAX)
        {
            for b in &c.boats {
                let (p, yaw) = c.pose(&b.sail(time_s, &c.gauge));
                let along = DVec2::from_angle(yaw) * c.gauge.boat_long;
                out.push(Mover::new(Layer::Canal, id, p - along, p + along));
            }
        }
    }

    /// The channels for the ground shaders (canal_ground.wgsl), stretch by stretch.
    pub fn stretches(&self, out: &mut Vec<Item>) {
        for (id, c) in self.canals.iter().enumerate() {
            for (s0, s1, way) in c.stretches() {
                // Half a lock is not built.
                let (s0, s1) = (s0, s1.min(c.front()));
                if s1 <= s0 + 0.05 {
                    continue;
                }
                let e = 0.02;
                let (a, b) = (c.at(s0), c.at(s1));
                let (sa, sb) = (c.section(s0 + e), c.section(s1 - e));
                let mid = (s0 + s1) * 0.5;
                // A chamber is dug for its lower pound: its water falls that far.
                let lock = c.locks.iter().min_by(|a, b| (a.s - mid).abs().total_cmp(&(b.s - mid).abs()));
                let water = lock.filter(|_| way == Way::Chamber).map_or(c.level(mid), |l| l.lower);
                let words = vec![
                    a.x as f32,
                    a.y as f32,
                    b.x as f32,
                    b.y as f32,
                    water as f32,
                    sa.1 as f32,
                    sb.1 as f32,
                    sa.0 as f32,
                    sb.0 as f32,
                    sa.2 as f32,
                    sb.2 as f32,
                    way as u32 as f32,
                    c.gauge.class as u32 as f32,
                    c.stone(mid) as u32 as f32,
                    id as f32,
                    c.own(s0) as f32,
                    c.own(s1) as f32,
                ];
                let reach_m = REACH_M + sa.0.max(sb.0) + sa.2.max(sb.2);
                out.push(Item { layer: Layer::Canal, reach_m, words });
            }
        }
    }

    /// Finds the boats their ways over the waters the canals open into: to the next canal that
    /// opens into the same, or out and back.
    pub fn sail_out(&mut self, waters: &Waters) {
        let mouths: Vec<(usize, DVec2)> =
            self.canals.iter().enumerate().flat_map(|(k, c)| [(k, c.points[0]), (k, c.points[c.points.len() - 1])]).collect();
        for (k, c) in self.canals.iter_mut().enumerate() {
            let havens: Vec<DVec2> = mouths.iter().filter(|m| m.0 != k).map(|m| m.1).collect();
            let g = &c.gauge;
            let wants = (g.boat_half * 2.2).max(g.boat_long * 0.5) as f32;
            for end in 0..2 {
                if !c.open[end] {
                    continue;
                }
                let (s, back) = if end == 0 { (0.0, STEP_M) } else { (c.length(), -STEP_M) };
                let level = if end == 0 { c.first } else { c.level(c.length()) };
                let way = waters.fairway(c.at(s), level, wants, &havens, 2_200.0);
                c.beyond[end] = fairway(c.at(s), c.at(s) - c.at(s + back), level, &way, g);
            }
            c.boats = boats(c);
        }
    }

    /// Writes into the last canal's sketch what the digging has settled.
    pub fn settle(&self, sketch: &mut Sketch) {
        let Some(c) = self.canals.last() else { return };
        let whole = |l: &Lock| {
            (
                [
                    (l.s * 10.0).round() as i32,
                    (l.upper * 100.0).round() as i32,
                    (l.lower * 100.0).round() as i32,
                ],
                l.down,
            )
        };
        sketch.locks = c.locks.iter().map(whole).collect();
        sketch.held = (c.length() * 10.0) as i32;
        sketch.start = Some((c.from / (STEP_M / READS as f64)).round() as u32);
    }

    /// Digs the last canal only as far as `to_m` along it; `f64::MAX`: it is done.
    pub fn dig_to(&mut self, to_m: f64) {
        if let Some(c) = self.canals.last_mut() {
            c.dug = to_m;
        }
    }

    /// Puts them down for others to keep off.
    pub fn take_room(&self, room: &mut Room) {
        for c in &self.canals {
            room.add(&c.points, c.gauge.half + c.gauge.path);
        }
    }

    /// Whether a place lies about the locks of one of the larger canals.
    pub fn is_yard(&self, p: DVec2) -> bool {
        self.canals.iter().filter(|c| c.gauge.class != Class::Narrow).any(|c| c.locks.iter().any(|l| c.at(l.s).distance(p) < c.gauge.lock_reach() + 130.0))
    }

    /// Tells the canals which streams they meet, so that bridges keep clear of them.
    pub fn mark_streams(&mut self, rivers: &[RiverSegment]) {
        let ends = rivers.iter().map(|r| ([r.p0, r.p1].map(super::river_sdf::drawn_at), r.half_width_m[0].max(r.half_width_m[1])));
        let lines: Vec<([DVec2; 2], f64)> = ends
            .filter(|(_, hw)| *hw > 0.6)
            .map(|(e, hw)| (e.map(|[x, z]| DVec2::new(f64::from(x), f64::from(z))), f64::from(hw)))
            .collect();
        for c in &mut self.canals {
            let lo = c.points.iter().fold(DVec2::INFINITY, |m, p| m.min(*p));
            let hi = c.points.iter().fold(DVec2::NEG_INFINITY, |m, p| m.max(*p));
            let near = lines.iter().filter(|(l, _)| l[0].min(l[1]).cmple(hi).all() && l[0].max(l[1]).cmpge(lo).all());
            c.streams = near
                .flat_map(|(l, hw)| super::road_lead::meets(l, &c.points).into_iter().map(|(_, j)| (j * STEP_M, *hw)))
                .collect();
        }
    }

    /// The same for the railways over them.
    pub fn mark_rails(&mut self, rails: &super::railway::Railways) {
        for c in &mut self.canals {
            let met = |l: &super::railway::Line| super::road_lead::meets(&l.points, &c.points);
            c.rails = rails.lines.iter().flat_map(met).map(|(_, j)| j * STEP_M).collect();
        }
    }

    /// The keepers' houses, drawn with the houses: one to a flight, in the country's own style.
    pub fn cottages(&self) -> Vec<settlement::House> {
        use settlement::{Roof, Wall};
        let mut out = Vec::new();
        for c in &self.canals {
            let g = &c.gauge;
            for l in c.kept() {
                let d = c.along(l.s, 4.0);
                let right = DVec2::new(-d.y, d.x);
                let up = if l.down { -1.0 } else { 1.0 };
                let (length, width, wall_m) = match g.class {
                    Class::Narrow => (11.0, 7.0, 4.6),
                    Class::Broad => (14.0, 8.0, 6.0),
                    Class::Ship => (30.0, 11.0, 9.5),
                };
                let (wall, roof) = match c.stone(l.s) {
                    Stone::Brick => (Wall::Timber, Roof::Tile),
                    Stone::Pale => (Wall::Stone, if g.class == Class::Narrow { Roof::Thatch } else { Roof::Tile }),
                    Stone::Buff => (Wall::Stone, Roof::Tile),
                    Stone::Dark => (Wall::Stone, Roof::Slate),
                };
                out.push(settlement::House {
                    kind: settlement::Kind::Building,
                    pos: c.at(l.s) + d * up * g.chamber_long * 0.35 - right * (g.inside() + g.wall + g.yard - width * 0.5 - 1.5),
                    yaw: d.y.atan2(d.x) as f32,
                    length: length as f32,
                    width: width as f32,
                    wall_m,
                    roof_m: width as f32 * 0.52,
                    door_side: 1.0,
                    roof,
                    wall,
                    hip: 0.15,
                    age: 0.3,
                    chimney: true,
                    door: true,
                    seed: hash(c.seed, l.s as u32 + 900),
                    span: settlement::Span { from: 0.0, until: 2.0 },
                    built: 1.0,
                    ruin: 0.0,
                });
            }
        }
        out
    }

    /// Everything within `reach_m` of `target`, in local metres, for an art pixel of `px` m.
    pub fn draw(&self, target: DVec3, reach_m: f64, px: f32, time_s: f64, origin: &FloatingOrigin) -> Drawn {
        let near = |p: DVec2, more: f64| p.distance(DVec2::new(target.x, target.z)) < reach_m + more;
        let place = |p: DVec2, y: f64, yaw: f64| {
            let l = origin.to_local(DVec3::new(p.x, y, p.y));
            [l.x, l.y, l.z, yaw as f32]
        };
        let mut out = Drawn::default();
        for c in &self.canals {
            let g = &c.gauge;
            // Too small to show from here.
            if g.half < px as f64 * 0.8 {
                continue;
            }
            let works = [g.wall as f32, g.free as f32, g.half as f32, g.depth as f32];
            let look = |kind: Kind, s: f64, seed: u32| [kind as u32, g.class as u32, c.stone(s) as u32, seed & 0xffff];
            for (k, l) in c.locks.iter().enumerate() {
                let p = c.at(l.s);
                if !near(p, g.lock_reach() + 60.0) || c.lock_span(l).1 > c.front() {
                    continue;
                }
                let d = c.along(l.s, 2.0) * if l.down { 1.0 } else { -1.0 };
                let high = l.lift() + if g.class == Class::Ship { 24.0 } else { 5.0 };
                out.solids.push(CanalInst {
                    pos_yaw: place(p, l.lower, d.y.atan2(d.x)),
                    dims: [g.chamber_long as f32, g.chamber_half as f32, g.twin as f32, l.lift() as f32],
                    works,
                    state: c.lock_state(k, time_s).map(|v| v as f32),
                    reach: [g.head() as f32, g.tail(l.lift()) as f32, 1.5, high as f32],
                    look: look(Kind::Lock, l.s, hash(c.seed, k as u32)),
                });
            }
            for (a, b) in &c.troughs {
                let n = ((b - a) / 16.0).ceil().max(1.0);
                let bay = (b - a) / ((b - a) / (g.half * 1.9)).round().max(1.0);
                for k in 0..n as usize {
                    let (s0, s1) = (a + (b - a) * k as f64 / n, a + (b - a) * (k + 1) as f64 / n);
                    let mid = (s0 + s1) * 0.5;
                    let p = c.at(mid);
                    if !near(p, 80.0) || s1 > c.front() {
                        continue;
                    }
                    let h = (s1 - s0) * 0.5;
                    let (d0, d1) = (p - c.at(s0), c.at(s1) - p);
                    let (ta, tb) = (d0.y.atan2(d0.x), d1.y.atan2(d1.x));
                    let bend = (tb - ta + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
                    let i = ((mid / STEP_M) as usize).min(c.fill.len() - 2);
                    let deep = c.fill[i].max(c.fill[i + 1]) + 5.0;
                    out.solids.push(CanalInst {
                        pos_yaw: place((c.at(s0) + c.at(s1)) * 0.5, c.level(mid), ta + bend * 0.5),
                        dims: [h as f32, g.half as f32, 0.0, 0.0],
                        works,
                        state: [(bend / h) as f32, (mid - a) as f32, bay as f32, 0.0],
                        reach: [0.0, 0.0, deep as f32, 3.0],
                        look: look(Kind::Trough, mid, 0),
                    });
                }
            }
        }
        out.still = out.solids.len();
        for c in self
            .canals
            .iter()
            .filter(|c| c.dug == f64::MAX && c.gauge.half >= px as f64 * 0.8)
        {
            let g = &c.gauge;
            for b in &c.boats {
                let sail = b.sail(time_s, g);
                let (p, yaw) = c.pose(&sail);
                if !near(p, g.boat_long * 8.0) {
                    continue;
                }
                let y = c.water_at(sail.s, time_s);
                let boat = CanalInst {
                    pos_yaw: place(p, y, yaw),
                    dims: [g.boat_long as f32, g.boat_half as f32, 0.0, 0.0],
                    works: [0.0, g.free as f32, c.half(sail.s) as f32, g.depth as f32],
                    state: [sail.speed as f32, 0.0, 0.0, 0.0],
                    reach: [0.0, 0.0, 0.6, [6.0, 24.0, 40.0][g.class as usize]],
                    look: [Kind::Boat as u32, g.class as u32, 0, b.seed & 0xffff],
                };
                out.solids.push(boat);
                if px < 6.0 {
                    c.wake(b, time_s, origin, &mut out.solids);
                    // The wave it pushes up at the stem.
                    let mut bow = boat;
                    bow.dims[2] = g.wash(sail.speed) as f32;
                    bow.look[0] = Kind::Bow as u32;
                    bow.reach = [0.0, 0.0, 0.3, 0.3];
                    if bow.dims[2] > 0.08 {
                        out.solids.push(bow);
                    }
                }
                if g.class != Class::Broad && px < 6.0 {
                    smoke(c, b, time_s, origin, &mut out.puffs);
                }
            }
        }
        out
    }

    /// Where a canal is worth looking at, for the headless tools: `canal-narrow`, `canal-broad`
    /// or `canal-ship` (a lock of that size), with `-flight` where locks stand closest,
    /// `-boat`, `-trough`, `-end` or `-turn`; `canal` is the first lock of all. `:2` takes the
    /// third such canal.
    pub fn site(&self, tag: &str, time_s: f64) -> Option<DVec3> {
        let (tag, nth) = tag.split_once(':').map_or((tag, 0), |(t, n)| (t, n.parse().unwrap_or(0)));
        let mut words = tag.split('-').skip(1);
        let class = words.next();
        let what = words.next().unwrap_or("lock");
        let fits = |c: &&Canal| match class {
            Some("narrow") => c.gauge.class == Class::Narrow,
            Some("broad") => c.gauge.class == Class::Broad,
            Some("ship") => c.gauge.class == Class::Ship,
            _ => true,
        };
        self.canals
            .iter()
            .filter(fits)
            .filter_map(|c| {
                let s = match what {
                    "boat" => c.boats.first()?.sail(time_s, &c.gauge).s,
                    "trough" => c.troughs.iter().max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0))).map(|t| (t.0 + t.1) * 0.5)?,
                    "end" => c.from,
                    // A lock with boats passing it; `summary` says when.
                    "pass" => c.pass().map(|p| c.locks[p.0].s)?,
                    "turn" => c.boats.first()?.legs[0].s0,
                    "flight" => c
                        .locks
                        .windows(3)
                        .min_by(|a, b| (a[2].s - a[0].s).total_cmp(&(b[2].s - b[0].s)))
                        .map(|w| w[1].s)?,
                    _ => c.locks.get(c.locks.len() / 2)?.s,
                };
                let p = c.at(s);
                Some(DVec3::new(p.x, c.level(s), p.y))
            })
            .nth(nth)
    }

    /// When tall boats pass under a bridge over `deck`, points along it. None if none do.
    pub fn passage(&self, deck: &[DVec2]) -> Option<Passage> {
        let mut out: Option<Passage> = None;
        for c in self.canals.iter().filter(|c| c.gauge.class != Class::Narrow) {
            let g = &c.gauge;
            let (mut lo, mut hi) = (f64::MAX, f64::MIN);
            for p in deck {
                let near = (0..c.points.len()).min_by(|a, b| {
                    c.points[*a].distance_squared(*p).total_cmp(&c.points[*b].distance_squared(*p))
                });
                let s = near.map_or(0.0, |k| k as f64 * STEP_M);
                if c.at(s).distance(*p) < g.half {
                    (lo, hi) = (lo.min(s), hi.max(s));
                }
            }
            if lo > hi {
                continue;
            }
            let water = c.locks.iter().filter(|l| l.s > lo - g.lock_reach() && l.s < hi + g.lock_reach());
            let water = water.map(|l| l.upper).fold(c.level(lo).max(c.level(hi)), f64::max);
            let mast = if g.class == Class::Ship { 27.5 } else { 22.0 };
            for b in &c.boats {
                let clear = g.boat_long + 4.0;
                let steps = (b.round_s * 2.0) as usize;
                let under = |k: usize| {
                    let s = b.sail(k as f64 * 0.5, g).s;
                    s > lo - clear && s < hi + clear
                };
                let mut busy: Vec<(f64, f64)> = Vec::new();
                for k in (0..steps).filter(|k| under(*k)) {
                    let t = k as f64 * 0.5;
                    match busy.last_mut() {
                        Some(r) if t - r.1 < 0.6 => r.1 = t,
                        _ => busy.push((t, t)),
                    }
                }
                if busy.is_empty() {
                    continue;
                }
                let o = out.get_or_insert(Passage { top: f64::MIN, boats: Vec::new() });
                o.top = o.top.max(water + mast);
                o.boats.push((b.round_s, busy));
            }
        }
        out
    }

    /// Whether `p` lies over a canal or the edge its boats and towpath want clear.
    pub fn wants_clear(&self, p: DVec2) -> bool {
        self.canals.iter().any(|c| {
            let near = (0..c.points.len()).min_by(|a, b| {
                c.points[*a].distance_squared(p).total_cmp(&c.points[*b].distance_squared(p))
            });
            near.is_some_and(|k| {
                let s = k as f64 * STEP_M;
                let across = (p - c.points[k]).perp_dot(c.along(s, STEP_M)).abs();
                let (half, _, _) = c.section(s);
                s > c.from && s < c.to && c.points[k].distance(p) < half + 60.0
                    && across < half + 4.0 + 2.0 * c.gauge.class as u32 as f64
            })
        })
    }

    pub fn summary(&self) -> String {
        let one = |c: &Canal| {
            let m = c.at(c.length() * 0.5);
            let (a, b) = (c.at(c.from), c.at(c.to));
            let pass = c.pass().map_or(String::new(), |p| format!(", one in a lock at {:.0} s", p.1));
            let out = c.abroad().map_or(String::new(), |(p, t)| format!(", one out at {p:.0} at {t:.0} s"));
            format!(
                "{:?} {:.1} km, {} locks, {} aqueducts, {} boats at {:.0},{:.0} from {a:.0} to {b:.0}{pass}{out}",
                c.gauge.class, (c.to - c.from) / 1000.0, c.locks.len(), c.troughs.len(), c.boats.len(), m.x, m.y
            )
        };
        self.canals.iter().map(one).collect::<Vec<_>>().join("; ")
    }
}

/// Smoke from a cabin's stove or a steamer's funnel, puff by puff, where the boat was then.
fn smoke(c: &Canal, b: &Boat, time_s: f64, origin: &FloatingOrigin, out: &mut Vec<Puff>) {
    let g = &c.gauge;
    let ship = g.class == Class::Ship;
    let (every, life) = if ship { (0.16, 11.0) } else { (0.3, 4.5) };
    let newest = (time_s / every).floor();
    for k in 0..(life / every) as i64 {
        let born = (newest - k as f64) * every;
        let age_s = time_s - born;
        if age_s >= life {
            continue;
        }
        let id = (newest as i64 - k) as u32;
        let r = |n: u32| (hash(b.seed ^ n, id) & 1023) as f64 / 1023.0;
        let sail = b.sail(born, g);
        let pull = if ship { 0.35 + 0.65 * sail.speed / g.speed } else { 0.1 };
        if r(3) > 0.35 + pull {
            continue;
        }
        let (mid, head) = c.pose(&sail);
        let fore = DVec2::new(head.cos(), head.sin());
        // Keep in step with the funnel and the chimney in art/canal.wgsl.
        let (at, high) = if ship { (-0.1, 21.5) } else { (-0.62, 3.6) };
        let p = mid + fore * (at * g.boat_long);
        let size = if ship { 1.0 } else { 0.22 };
        // Up, then off on the wind (prop_fields WIND).
        let up = high + size * (7.0 * (1.0 - (-age_s * 1.1).exp()) + 1.1 * age_s);
        let blow = 3.0 * size.sqrt() * (age_s - (1.0 - (-age_s * 1.2).exp()) / 1.2);
        let puffed = DVec3::new(
            p.x + 0.57 * blow + (r(5) - 0.5) * size * (0.6 + age_s),
            c.water_at(sail.s, born) + up + (r(6) - 0.5) * size * (0.3 + age_s * 0.8),
            p.y - 0.82 * blow + (r(7) - 0.5) * size * (0.6 + age_s),
        );
        let a = age_s / life;
        let radius = size * (0.9 + 2.6 * (1.0 - (-age_s * 0.5).exp())) * (0.75 + 0.5 * r(8)) * (1.0 - a).sqrt();
        let l = origin.to_local(puffed);
        out.push(Puff { centre: [l.x, l.y, l.z, radius as f32], age: [a as f32, r(9) as f32, pull as f32, 0.0] });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A way over `ground` from one water to another.
    fn over(size: f64, n: usize, ground: impl Fn(f64) -> f64) -> Option<Canal> {
        let points: Vec<DVec2> = (0..n).map(|i| DVec2::new(i as f64 * STEP_M, 0.0)).collect();
        let count = (n - 1) * READS + 1;
        let read: Vec<[f32; 4]> = (0..count)
            .map(|i| {
                let y = ground(i as f64 / (count - 1) as f64) as f32;
                if i < 10 || i >= count - 10 { [y - 5.0, y, -9.0, 0.0] } else { [y + 1.0, -1.0e5, 40.0, 0.0] }
            })
            .collect();
        let stones = vec![Stone::Pale; n];
        dig(
            Plan {
                points,
                gauge: Gauge::new(size),
                open: [true; 2],
                stones,
                kept: Vec::new(),
                held: 0.0,
                start: None,
            },
            &read,
            3,
        )
        .ok()
    }

    fn hill(size: f64) -> Canal {
        over(size, 1000, |t| 20.0 + 45.0 * (t * std::f64::consts::PI).sin() + 9.0 * t).unwrap()
    }

    #[test]
    fn pounds_join_the_waters_at_both_ends() {
        for size in [8.0, 25.0, 100.0] {
            let c = hill(size);
            assert!(c.locks.len() >= 4, "{} locks", c.locks.len());
            let mut y = c.first;
            for l in &c.locks {
                assert!((y - if l.down { l.upper } else { l.lower }).abs() < 1e-6);
                y = if l.down { l.lower } else { l.upper };
                assert!(l.lift() > 0.9 && l.lift() <= c.gauge.lift * 1.6 + 1e-6);
            }
            assert!((c.first - 20.0).abs() < 1.0 && (y - 29.0).abs() < 1.0, "{} -> {y}", c.first);
        }
    }

    #[test]
    fn locks_stand_clear_of_each_other() {
        for size in [8.0, 25.0, 100.0] {
            let c = hill(size);
            for w in c.locks.windows(2) {
                assert!(c.lock_span(&w[0]).1 < c.lock_span(&w[1]).0);
            }
        }
    }

    #[test]
    fn flat_land_needs_no_lock() {
        assert!(over(25.0, 400, |_| 12.0).unwrap().locks.is_empty());
    }

    #[test]
    fn a_boat_is_in_its_lock_when_said() {
        for size in [8.0, 25.0, 100.0] {
            let c = hill(size);
            let (lock, t) = c.pass().unwrap();
            assert!((c.boats[0].sail(t + 0.01, &c.gauge).s - c.locks[lock].s).abs() < 0.5);
        }
    }

    #[test]
    fn a_bigger_water_has_bigger_locks() {
        let g = [8.0, 25.0, 100.0].map(Gauge::new);
        for w in g.windows(2) {
            assert!(w[0].class < w[1].class && w[0].lift < w[1].lift && w[0].chamber_long < w[1].chamber_long);
        }
        for g in g {
            assert!(g.boat_half < g.chamber_half && g.boat_long < g.chamber_long && g.inside() <= g.half);
        }
    }

    /// Never through a shut gate, never up or down but with the water, never in a jump.
    #[test]
    fn boats_pass_locks_by_the_gates() {
        for size in [8.0, 25.0, 100.0] {
            let c = hill(size);
            let g = &c.gauge;
            assert!(!c.boats.is_empty());
            for b in &c.boats {
                assert!(!b.stops.is_empty());
                let (mut s_was, mut y_was) = (b.sail(0.0, g).s, c.water_at(b.sail(0.0, g).s, 0.0));
                for k in 1..60_000 {
                    let t = k as f64 * 0.1;
                    let sail = b.sail(t, g);
                    let y = c.water_at(sail.s, t);
                    assert!((sail.s - s_was).abs() <= g.speed * 0.1 + 1e-6, "jump at {t}");
                    assert!((y - y_was).abs() < 0.25, "level jumps {y_was} -> {y} at {t}");
                    for &(i, _) in &b.stops {
                        let l = &c.locks[i];
                        let [w, up, low, _] = b.lock(i, l, g, t).unwrap();
                        let x = if l.down { sail.s - l.s } else { l.s - sail.s };
                        let spans = |gate: f64| (x - gate).abs() < g.boat_long;
                        assert!(!spans(-g.chamber_long) || up > 0.99, "upper gate {up} at {x}");
                        assert!(!spans(g.chamber_long) || low > 0.99, "lower gate {low} at {x}");
                        // A gate opens only on level water.
                        assert!(up < 1e-9 || (w - l.lift()).abs() < 1e-6);
                        assert!(low < 1e-9 || w < 1e-6);
                    }
                    (s_was, y_was) = (sail.s, y);
                }
            }
        }
    }

    #[test]
    fn every_lock_is_worked_by_one_boat_at_most() {
        let c = hill(8.0);
        for k in 0..c.locks.len() {
            assert!(c.boats.iter().filter(|b| b.stops.iter().any(|s| s.0 == k)).count() <= 1);
        }
    }

    #[test]
    fn a_bridge_hears_of_every_tall_boat() {
        let c = hill(100.0);
        let b = c.boats[0].clone();
        let g = c.gauge.clone();
        let s = b.legs[0].s0 * 0.5 + b.legs[0].s1 * 0.5;
        let deck = [c.at(s)];
        let all = Canals { canals: vec![c], ..Canals::default() };
        let p = all.passage(&deck).expect("ships pass here");
        let (round, busy) = &p.boats[0];
        assert!([600.0, 900.0].iter().any(|b| (round / b).log2().fract() == 0.0));
        for k in 0..(round * 2.0) as usize {
            let t = k as f64 * 0.5;
            let near = (b.sail(t, &g).s - s).abs() < g.boat_long;
            assert!(!near || busy.iter().any(|u| u.0 <= t && t <= u.1), "unseen at {t}");
        }
        assert!(all.passage(&[DVec2::splat(1.0e6)]).is_none());
    }

    #[test]
    fn boats_go_where_they_point() {
        for size in [8.0, 25.0, 100.0] {
            let c = hill(size);
            let g = &c.gauge;
            for b in &c.boats {
                for k in 0..(b.round_s * 2.0) as usize {
                    let t = k as f64 * 0.5;
                    let (was, now) = (b.sail(t, g), b.sail(t + 0.5, g));
                    let ((p, yaw), (q, _)) = (c.pose(&was), c.pose(&now));
                    if p.distance(q) > 0.3 {
                        let aside = (q - p).normalize().perp_dot(DVec2::new(yaw.cos(), yaw.sin()));
                        assert!(aside.abs() < 0.06, "slides sideways at {t}: {aside}");
                    }
                }
            }
        }
    }

    #[test]
    fn what_is_dug_stays_when_a_canal_is_led_on() {
        // A slope down to the east, one reading every four metres.
        let long = |n: usize| {
            (0..n)
                .map(|k| DVec2::new(k as f64 * STEP_M, 0.0))
                .collect::<Vec<_>>()
        };
        let read = |n: usize| {
            (0..(n - 1) * READS + 1)
                .map(|i| [60.0 - i as f32 * 0.09, -1.0e5, 0.0, 0.0])
                .collect::<Vec<_>>()
        };
        let plan = |n: usize, kept: Vec<Lock>, held: f64, start| {
            let points = long(n);
            Plan {
                stones: vec![Stone::Pale; points.len()],
                points,
                gauge: Gauge::of(Class::Narrow),
                open: [false; 2],
                kept,
                held,
                start,
            }
        };
        let first = dig(plan(120, Vec::new(), 0.0, None), &read(120), 1).expect("it is dug");
        let held = 700.0;
        let kept: Vec<Lock> = first
            .locks
            .iter()
            .copied()
            .filter(|l| l.s < held - 60.0)
            .collect();
        assert!(kept.len() > 1);
        let on = dig(plan(260, kept.clone(), held, Some(0)), &read(260), 1).expect("it goes on");
        assert_eq!(on.locks[..kept.len()], kept);
        assert!(on.locks[kept.len()].s >= held && on.locks.len() > first.locks.len());
        assert!((0..80).all(|k| on.level(k as f64 * STEP_M) == first.level(k as f64 * STEP_M)));
    }
}
