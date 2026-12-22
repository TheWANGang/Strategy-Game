//! Procedural settlement layout for the CDLOD renderer (ADR 0028 §8).
//!
//! The split from game state: the game knows a settlement's place, seed and how built-up it
//! is (`density`, 0 to 1). Everything smaller is drawn from those and never read back.
//!
//! One rule at every level, each level standing on the one above:
//! - **Streets** walk out from the green over the easiest ground, the first one to water
//!   (least-cost roads, after Emilien et al. 2012, *Procedural generation of villages on
//!   arbitrary terrains*).
//! - **Plots** line each side of a street in a row, front to the street, sides square to it,
//!   every plot taking its boundary from its neighbour (plot series: Bereczki 2024, *The
//!   Miskolc Method*).
//! - **Buildings** fill a plot in stages, as real plots filled over centuries (Conzen's
//!   burgage cycle): a cottage, then an outbuilding, a rear wing, and in the middle of a
//!   town a taller house on the street.
//! - **Fields** lie round it in furlongs of strips that follow the contour.
//!
//! The whole plan is made once. Each piece carries the density at which it is built (and at
//! which something replaces it), so growth only adds: nothing ever moves.
//!
//! Scale note (ADR 0026 §7): the layout is made at `HOUSE_SCALE`, the size exaggeration that
//! houses share with trees.

use glam::DVec2;

use super::river_sdf::RiverSegment;
use crate::world::{World, flags};

/// Size exaggeration of houses and trees, and the spacing the layout is made at.
pub const HOUSE_SCALE: f64 = 2.0;

/// How built-up a settlement is when nothing else says so.
pub const DEFAULT_DENSITY: f32 = 0.4;

/// The densities between which a piece of the plan stands: `from <= density < until`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub from: f32,
    pub until: f32,
}

impl Span {
    fn from(from: f32) -> Self {
        Self { from, until: 2.0 }
    }

    pub fn holds(self, density: f32) -> bool {
        self.from <= density && density < self.until
    }
}

/// What a traced box holds. Keep in step with `KIND_*` in art/houses.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Building = 0,
    Hedge = 1,
}

/// Keep in step with `ROOF_*` in art/houses.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Roof {
    Thatch = 0,
    Tile = 1,
    Slate = 2,
}

/// Keep in step with `WALL_*` in art/houses.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wall {
    Timber = 0,
    Stone = 1,
    Boards = 2,
}

/// One gabled volume (a house is one or more, meeting at right angles) or a run of hedge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct House {
    pub kind: Kind,
    /// World position of the footprint centre (m).
    pub pos: DVec2,
    /// Direction of the long side, radians (0 = along +x).
    pub yaw: f32,
    pub length: f32,
    pub width: f32,
    pub wall_m: f32,
    pub roof_m: f32,
    /// +1 or −1: which long side faces the street (and has the door).
    pub door_side: f32,
    pub roof: Roof,
    pub wall: Wall,
    /// How far the gable ends lean in: 0 a plain gable, 1 a full hip.
    pub hip: f32,
    /// 0 new, 1 old: weathered, mossy, sagging.
    pub age: f32,
    pub chimney: bool,
    pub door: bool,
    pub seed: u32,
    pub span: Span,
}

impl House {
    /// The look packed for the shader (art/houses.wgsl `house_style`).
    pub fn style(&self) -> u32 {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 15.0).round() as u32;
        self.kind as u32
            | (self.roof as u32) << 3
            | (self.wall as u32) << 5
            | (self.chimney as u32) << 7
            | (self.door as u32) << 8
            | q(self.hip) << 9
            | q(self.age) << 13
    }
}

/// Keep in step with `PLOT_*` in art/ground.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlotKind {
    Yard = 1,
    Garden = 2,
    Green = 3,
    /// A building's exact footprint, for contact shade on the ground around its walls.
    Footprint = 4,
    /// A furlong: a bundle of field strips.
    Field = 5,
    /// The whole plot behind its hedge: grazed grass.
    Toft = 6,
}

/// An oriented rectangle painted onto the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plot {
    pub pos: DVec2,
    pub yaw: f32,
    pub half: [f32; 2],
    pub kind: PlotKind,
    pub span: Span,
    /// Plots drawn together, for culling: the ground tests a group's box first.
    pub group: u32,
}

/// A street, with the density each of its points is reached at.
#[derive(Debug, Clone, PartialEq)]
pub struct Street {
    pub points: Vec<DVec2>,
    pub from: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settlement {
    pub hearth: DVec2,
    pub streets: Vec<Street>,
    pub houses: Vec<House>,
    /// In group order.
    pub plots: Vec<Plot>,
    /// The big tree on the green.
    pub landmark_tree: Option<DVec2>,
}

impl Settlement {
    /// Radius around the hearth that holds everything in the layout.
    pub fn radius(&self) -> f64 {
        let streets = self.streets.iter().flat_map(|s| &s.points).map(|p| p.distance(self.hearth));
        let plots = self
            .plots
            .iter()
            .map(|p| p.pos.distance(self.hearth) + f64::from(p.half[0].hypot(p.half[1])));
        streets.chain(plots).fold(40.0, f64::max) + 30.0
    }
}

fn hash01(a: u32, b: u32, salt: u32) -> f64 {
    let mut h =
        a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    f64::from(h >> 8) / 16_777_216.0
}

fn unit(a: f64) -> DVec2 {
    DVec2::new(a.cos(), a.sin())
}

fn angle(v: DVec2) -> f64 {
    v.y.atan2(v.x)
}

/// An oriented rectangle: `x` along `yaw`, `y` across.
#[derive(Clone, Copy)]
struct Rect {
    c: DVec2,
    yaw: f64,
    half: DVec2,
}

impl Rect {
    /// World position of rect-local `(x, y)`.
    fn at(&self, x: f64, y: f64) -> DVec2 {
        let a = unit(self.yaw);
        self.c + a * x + DVec2::new(-a.y, a.x) * y
    }

    fn corners(&self) -> [DVec2; 4] {
        let h = self.half;
        [self.at(-h.x, -h.y), self.at(h.x, -h.y), self.at(h.x, h.y), self.at(-h.x, h.y)]
    }

    /// Separating axes; `slack` metres of overlap are let pass (neighbours on a bend).
    fn overlaps(&self, o: &Rect, slack: f64) -> bool {
        let (a, b) = (self.corners(), o.corners());
        for yaw in [self.yaw, o.yaw] {
            for axis in [unit(yaw), unit(yaw + std::f64::consts::FRAC_PI_2)] {
                let span = |c: &[DVec2; 4]| {
                    c.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                        let d = p.dot(axis);
                        (lo.min(d), hi.max(d))
                    })
                };
                let ((a0, a1), (b0, b1)) = (span(&a), span(&b));
                if a1 - slack <= b0 || b1 - slack <= a0 {
                    return false;
                }
            }
        }
        true
    }

    fn distance(&self, p: DVec2) -> f64 {
        let d = p - self.c;
        let a = unit(self.yaw);
        let q = DVec2::new(d.dot(a), d.dot(DVec2::new(-a.y, a.x))).abs() - self.half;
        q.max(DVec2::ZERO).length()
    }
}

/// Dry bank kept between a stream's channel and anything built or walked (m).
const BANK_M: f64 = 9.0;

/// How far from the hearth the layout looks for streams (m): past the last field.
const REACH_M: f64 = 1_400.0;

/// The ground as the layout reads it: the 100 m sim grid, heights smoothed between cells, and
/// the streams where they are really drawn (they wander off the grid).
struct Land<'a> {
    world: &'a World,
    cell_m: f64,
    /// Points along each channel near the hearth, with its half-width there.
    streams: Vec<(DVec2, f64)>,
}

/// Points along the channels no more than 4 m apart, with their half-widths.
fn channel_points(rivers: &[RiverSegment]) -> impl Iterator<Item = (DVec2, f64)> + '_ {
    rivers.iter().flat_map(|r| {
        let p = |a: [f32; 2]| DVec2::new(f64::from(a[0]), f64::from(a[1]));
        let (a, b) = (p(r.p0), p(r.p1));
        let hw = f64::from(r.half_width_m[0].max(r.half_width_m[1]));
        let n = (a.distance(b) / 4.0).ceil().max(1.0) as u32;
        (0..=n).map(move |i| (a.lerp(b, f64::from(i) / f64::from(n)), hw))
    })
}

/// The grid cells a drawn channel runs through.
pub fn channel_cells(rivers: &[RiverSegment], cell_m: f64) -> std::collections::HashSet<(i64, i64)> {
    channel_points(rivers)
        .map(|(p, _)| ((p.x / cell_m).floor() as i64, (p.y / cell_m).floor() as i64))
        .collect()
}

impl Land<'_> {
    fn cell(&self, p: DVec2) -> Option<usize> {
        self.world
            .terrain
            .index((p.x / self.cell_m).floor() as i64, (p.y / self.cell_m).floor() as i64)
    }

    fn free_of(&self, p: DVec2, no: u8) -> bool {
        self.cell(p)
            .is_some_and(|i| self.world.terrain.is_land(i) && self.world.terrain.flags[i] & no == 0)
    }

    /// Land a street can cross: it stops at rivers (no bridges yet).
    fn walkable(&self, p: DVec2) -> bool {
        self.free_of(p, flags::IS_RIVER)
            && self.streams.iter().all(|(q, hw)| q.distance(p) > hw + BANK_M)
    }

    /// Dry land to build on or till, all over a rectangle.
    fn dry(&self, r: &Rect) -> bool {
        r.corners()
            .iter()
            .chain([&r.c])
            .all(|p| self.free_of(*p, flags::IS_RIVER | flags::IS_COAST))
            && self.streams.iter().all(|(q, hw)| r.distance(*q) > hw + BANK_M)
    }

    fn height(&self, p: DVec2) -> f64 {
        let q = p / self.cell_m - 0.5;
        let (x, y) = (q.x.floor(), q.y.floor());
        let (fx, fy) = (q.x - x, q.y - y);
        let at = |dx: i64, dy: i64| {
            self.world
                .terrain
                .index(x as i64 + dx, y as i64 + dy)
                .map_or(0.0, |i| f64::from(self.world.terrain.elevation_m[i]))
        };
        (at(0, 0) * (1.0 - fx) + at(1, 0) * fx) * (1.0 - fy)
            + (at(0, 1) * (1.0 - fx) + at(1, 1) * fx) * fy
    }

    /// Uphill direction and steepness (m per m).
    fn gradient(&self, p: DVec2) -> DVec2 {
        let e = self.cell_m * 0.5;
        let (x, y) = (DVec2::new(e, 0.0), DVec2::new(0.0, e));
        DVec2::new(
            self.height(p + x) - self.height(p - x),
            self.height(p + y) - self.height(p - y),
        ) / (2.0 * e)
    }

    /// The nearest channel, or river or shore cell centre within `max_cells`, of `p`.
    fn nearest_water(&self, p: DVec2, max_cells: i64) -> Option<DVec2> {
        let t = &self.world.terrain;
        let c = (p / self.cell_m).floor();
        let mut best: Option<(f64, DVec2)> = self
            .streams
            .iter()
            .map(|(q, _)| (q.distance(p), *q))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        for dy in -max_cells..=max_cells {
            for dx in -max_cells..=max_cells {
                let Some(i) = t.index(c.x as i64 + dx, c.y as i64 + dy) else {
                    continue;
                };
                if t.is_land(i) && (t.flags[i] & flags::IS_RIVER) == 0 {
                    continue;
                }
                let w = (c + DVec2::new(dx as f64 + 0.5, dy as f64 + 0.5)) * self.cell_m;
                let d = w.distance(p);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, w));
                }
            }
        }
        best.map(|b| b.1)
    }
}

/// Half the worn width of a street, and the verge between it and the plots (m).
const STREET_HALF_M: f64 = 3.45;
const VERGE_M: f64 = 1.6;

/// Walks a street from `p`: at every step it bends towards the easiest of a few headings
/// (least climb, least turning, towards `goal` if there is one).
fn walk(land: &Land, p: DVec2, heading: f64, len: f64, goal: Option<DVec2>, seed: u32) -> Vec<DVec2> {
    let step = 6.0 * HOUSE_SCALE;
    let mut path = vec![p];
    let (mut p, mut heading) = (p, heading);
    for j in 0..(len / step) as u32 {
        let drift = (hash01(seed, j, 4) - 0.5) * 0.3;
        let cost = |turn: f64| {
            let h = heading + drift + turn;
            let q = p + unit(h) * step * 2.0;
            let climb = (land.height(q) - land.height(p)).abs() / (step * 2.0);
            let away = goal.map_or(0.0, |g| 1.0 - unit(h).dot((g - p).normalize_or_zero()));
            climb * 6.0 + turn.abs() * 0.5 + away * 1.5
        };
        let turn = [0.0, -0.12, 0.12, -0.24, 0.24]
            .into_iter()
            .min_by(|a, b| cost(*a).total_cmp(&cost(*b)))
            .unwrap_or(0.0);
        heading += drift + turn;
        let next = p + unit(heading) * step;
        if !land.walkable(next) {
            break;
        }
        p = next;
        path.push(p);
    }
    path
}

/// Point and heading `at` metres along a path.
fn along(path: &[DVec2], mut at: f64) -> Option<(DVec2, f64)> {
    for w in path.windows(2) {
        let d = w[1] - w[0];
        let l = d.length();
        if at <= l && l > 0.0 {
            return Some((w[0] + d * (at / l), angle(d)));
        }
        at -= l;
    }
    None
}

fn length(path: &[DVec2]) -> f64 {
    path.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// A plot before anything stands on it. Rect-local -y is the street.
struct Toft {
    rect: Rect,
    /// First plot of its row: it also hedges its near side.
    first: bool,
    /// Houses along this side of this street stand gable end to the street.
    gable_on: bool,
    street: usize,
    group: u32,
}

/// The whole plan of a settlement round `hearth`, at every density.
pub fn layout(
    world: &World,
    cell_m: f64,
    rivers: &[RiverSegment],
    hearth: DVec2,
    seed: u32,
) -> Settlement {
    let s = HOUSE_SCALE;
    let tau = std::f64::consts::TAU;
    let streams = channel_points(rivers).filter(|(p, _)| p.distance(hearth) < REACH_M).collect();
    let land = Land { world, cell_m, streams };

    // Streets: three or four out from the green, the first to water, then a lane off each.
    let water = land.nearest_water(hearth, 8);
    let base = water.map_or(hash01(seed, 0, 1) * tau, |w| angle(w - hearth));
    let arms = 3 + seed % 2;
    let mut streets: Vec<Vec<DVec2>> = Vec::new();
    for k in 0..arms {
        let goal = if k == 0 { water } else { None };
        let bend = if k == 0 { 0.0 } else { (hash01(seed, k, 2) - 0.5) * 0.5 };
        let heading = base + f64::from(k) / f64::from(arms) * tau + bend;
        let len = (130.0 + hash01(seed, k, 3) * 60.0) * s;
        let len = goal.map_or(len, |w| len.max(w.distance(hearth)));
        let path = walk(&land, hearth + unit(heading) * 7.0 * s, heading, len, goal, seed ^ (k * 977 + 1));
        if path.len() >= 3 {
            streets.push(path);
        }
    }
    for k in 0..streets.len() {
        let kh = k as u32;
        let at = length(&streets[k]) * (0.38 + 0.2 * hash01(seed, kh, 20));
        let Some((p, h)) = along(&streets[k], at) else { continue };
        let side = if hash01(seed, kh, 21) < 0.5 { -1.0 } else { 1.0 };
        let heading = h + side * (1.35 + 0.3 * hash01(seed, kh, 22));
        let mut path = walk(&land, p, heading, 95.0 * s, None, seed ^ (kh * 977 + 501));
        // It ends short of any other street.
        let clear = path.iter().skip(3).position(|q| {
            streets.iter().any(|o| o.iter().any(|r| r.distance(*q) < 26.0 * s))
        });
        path.truncate(clear.map_or(path.len(), |i| i + 3));
        if path.len() >= 5 {
            streets.push(path);
        }
    }

    // Plots: a row down each side of each street, each starting where the last one ended.
    let mut tofts: Vec<Toft> = Vec::new();
    let mut group = 1u32; // 0 is the green
    for (k, path) in streets.iter().enumerate() {
        for (n, side) in [-1.0, 1.0].into_iter().enumerate() {
            let row = (k * 2 + n) as u32;
            let gable_on = hash01(seed, row, 30) < 0.4;
            let total = length(path);
            let mut at = if k < arms as usize { 9.0 * s } else { 5.0 * s };
            let mut in_row = 0;
            let mut i = row * 64;
            while at < total {
                i += 1;
                let width = (15.0 + 6.0 * hash01(seed, i, 31)) * s;
                let Some((p, h)) = along(path, at + width * 0.5) else { break };
                let out = unit(h + side * std::f64::consts::FRAC_PI_2);
                // Rect-local +y points away from the street on either side.
                let yaw = if side > 0.0 { h } else { h + std::f64::consts::PI };
                let front = STREET_HALF_M + VERGE_M;
                let full = (30.0 + 14.0 * hash01(seed, i, 32)) * s;
                // As deep as the neighbours leave room for.
                let fit = [1.0, 0.75, 0.55].into_iter().find_map(|f| {
                    let half = DVec2::new(width, full * f) * 0.5;
                    let r = Rect { c: p + out * (front + half.y), yaw, half };
                    let steep = land.gradient(r.c).length() > 0.32;
                    let clear = !tofts.iter().any(|t| t.rect.overlaps(&r, 2.0))
                        && !streets.iter().flatten().any(|q| r.distance(*q) < STREET_HALF_M)
                        && r.distance(hearth) > 8.0 * s;
                    (clear && !steep && land.dry(&r)).then_some(r)
                });
                let Some(rect) = fit else {
                    at += 4.0 * s;
                    in_row = 0;
                    continue;
                };
                if in_row % 5 == 0 {
                    group += 1;
                }
                tofts.push(Toft { rect, first: in_row == 0, gable_on, street: k, group });
                in_row += 1;
                at += width;
            }
        }
    }

    // The order plots are taken in: near the green first, near water a little earlier.
    let mut order: Vec<(f64, usize)> = tofts
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let d = t.rect.c.distance(hearth);
            let lane = if t.street >= arms as usize { 40.0 * s } else { 0.0 };
            (d * (0.8 + 0.4 * hash01(seed, i as u32, 33)) + lane, i)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut out = Settlement {
        hearth,
        streets: Vec::new(),
        houses: Vec::new(),
        plots: vec![Plot {
            pos: hearth,
            yaw: 0.0,
            half: [(9.0 * s) as f32; 2],
            kind: PlotKind::Green,
            span: Span::from(0.0),
            group: 0,
        }],
        landmark_tree: None,
    };

    // The hall takes the highest of the plots by the green.
    let hall = order
        .iter()
        .take(6)
        .map(|o| o.1)
        .max_by(|a, b| land.height(tofts[*a].rect.c).total_cmp(&land.height(tofts[*b].rect.c)));
    let n = order.len().max(1) as f64;
    let mut taken = vec![0.0_f32; tofts.len()];
    for (rank, &(_, i)) in order.iter().enumerate() {
        let from = (rank as f64 / n * 0.85) as f32;
        taken[i] = from;
        let ts = seed ^ (i as u32 + 1).wrapping_mul(0x9E37_79B9);
        if Some(i) == hall {
            build_hall(&mut out, &tofts[i], ts);
        } else {
            build_plot(&mut out, &tofts[i], from, ts);
        }
    }

    // A street reaches as far as the plots taken along it; the way to water is there first.
    for (k, points) in streets.iter().enumerate() {
        let from = points
            .iter()
            .enumerate()
            .map(|(j, _)| {
                if k == 0 {
                    return 0.0;
                }
                points[j..]
                    .iter()
                    .flat_map(|q| tofts.iter().enumerate().map(move |(i, t)| (i, t, q)))
                    .filter(|(_, t, q)| t.street == k && t.rect.distance(**q) < 8.0 * s)
                    .map(|(i, _, _)| taken[i])
                    .fold(0.95, f32::min)
            })
            .collect();
        out.streets.push(Street { points: points.clone(), from });
    }

    fields(&mut out, &land, &tofts, &streets, group + 1, seed);
    out.plots.sort_by_key(|p| p.group);

    // The big tree: on the edge of the green, away from the way to water.
    let a = base + std::f64::consts::PI + (hash01(seed, 3, 12) - 0.5) * 1.2;
    let tree = (0..12).map(|j| hearth + unit(a + f64::from(j) * 0.5) * 11.0 * s).find(|t| {
        tofts.iter().all(|p| p.rect.distance(*t) > 4.0 * s)
            && streets.iter().flatten().all(|q| q.distance(*t) > 5.0 * s)
    });
    out.landmark_tree = tree.filter(|t| land.walkable(*t));
    out
}

/// A building of `length` x `width` at rect-local `(x, y)`, turned by `turn`.
struct Volume {
    x: f64,
    y: f64,
    turn: f64,
    length: f64,
    width: f64,
    wall: f64,
    /// Roof height per metre of width.
    pitch: f64,
}

fn push_volume(out: &mut Settlement, t: &Toft, v: &Volume, look: House) {
    let yaw = (t.rect.yaw + v.turn) as f32;
    let pos = t.rect.at(v.x, v.y);
    out.plots.push(Plot {
        pos,
        yaw,
        half: [(v.length * 0.5) as f32, (v.width * 0.5) as f32],
        kind: PlotKind::Footprint,
        span: look.span,
        group: t.group,
    });
    out.houses.push(House {
        pos,
        yaw,
        length: v.length as f32,
        width: v.width as f32,
        wall_m: v.wall as f32,
        roof_m: (v.width * v.pitch) as f32,
        ..look
    });
}

fn push_ground(out: &mut Settlement, t: &Toft, kind: PlotKind, c: DVec2, half: DVec2, from: f32) {
    out.plots.push(Plot {
        pos: t.rect.at(c.x, c.y),
        yaw: t.rect.yaw as f32,
        half: [half.x as f32, half.y as f32],
        kind,
        span: Span::from(from),
        group: t.group,
    });
}

const PLAIN: House = House {
    kind: Kind::Building,
    pos: DVec2::ZERO,
    yaw: 0.0,
    length: 0.0,
    width: 0.0,
    wall_m: 0.0,
    roof_m: 0.0,
    door_side: -1.0,
    roof: Roof::Thatch,
    wall: Wall::Timber,
    hip: 0.0,
    age: 0.5,
    chimney: false,
    door: false,
    seed: 0,
    span: Span { from: 0.0, until: 2.0 },
};

/// Hedges down one side of the plot (both for the first in a row) and along its back.
fn hedge(out: &mut Settlement, t: &Toft, from: f32, seed: u32) {
    let s = HOUSE_SCALE;
    let h = t.rect.half;
    let mut run = |a: DVec2, b: DVec2, salt: u32| {
        let n = (a.distance(b) / (5.0 * s)).ceil().max(1.0);
        for j in 0..n as u32 {
            let hs = seed ^ (salt * 31 + j).wrapping_mul(0x85EB_CA77);
            let kind = hash01(hs, 1, 40);
            if kind < 0.16 {
                continue; // a gap
            }
            // Here and there it has grown out into a thicket.
            let grown = if kind > 0.84 { 1.9 } else { 1.0 };
            let c = a.lerp(b, (f64::from(j) + 0.5) / n);
            out.houses.push(House {
                kind: Kind::Hedge,
                pos: t.rect.at(c.x, c.y),
                yaw: (t.rect.yaw + angle(b - a)) as f32,
                length: (a.distance(b) / n) as f32,
                width: ((1.0 + 0.6 * hash01(hs, 2, 40)) * s * grown) as f32,
                wall_m: ((0.8 + 0.7 * hash01(hs, 3, 40)) * s * grown) as f32,
                seed: hs,
                span: Span::from(from),
                ..PLAIN
            });
        }
    };
    let front = -h.y + 3.0 * s;
    run(DVec2::new(h.x, front), DVec2::new(h.x, h.y), 1);
    run(DVec2::new(h.x, h.y), DVec2::new(-h.x, h.y), 2);
    if t.first {
        run(DVec2::new(-h.x, h.y), DVec2::new(-h.x, front), 3);
    }
}

/// What a household builds on its plot as the settlement grows.
fn build_plot(out: &mut Settlement, t: &Toft, from: f32, seed: u32) {
    let s = HOUSE_SCALE;
    let quarter = std::f64::consts::FRAC_PI_2;
    let r = |k: u32| hash01(seed, k, 50);
    let h = t.rect.half;
    let flip = if r(0) < 0.5 { -1.0 } else { 1.0 };
    let age = r(1) as f32;

    push_ground(out, t, PlotKind::Toft, DVec2::ZERO, h, from);
    hedge(out, t, from + 0.02, seed);

    // The cottage: along the street, or gable end to it against one side of the plot.
    let length = (8.0 + 3.5 * r(2)) * s;
    let width = (4.9 + 0.9 * r(3)) * s;
    let setback = (1.2 + 1.6 * r(4)) * s;
    let length = length.min(if t.gable_on { h.y } else { h.x * 2.0 - 2.0 * s });
    let (turn, x, y) = if t.gable_on {
        (quarter, flip * (h.x - width * 0.5 - 1.2 * s), -h.y + setback + length * 0.5)
    } else {
        (0.0, flip * (h.x - length * 0.5 - 1.0 * s) * r(5), -h.y + setback + width * 0.5)
    };
    let back = y + if t.gable_on { length } else { width } * 0.5;
    // Later, in the middle of the settlement, a taller tiled house stands in its place.
    let rebuilt = if from < 0.32 && r(6) < 0.75 { 0.62 + from + 0.1 * r(7) as f32 } else { 2.0 };
    let look = House {
        door_side: if t.gable_on { flip as f32 } else { -1.0 },
        hip: [0.0, 0.0, 0.45, 0.6][(r(8) * 4.0) as usize & 3],
        age,
        chimney: true,
        door: true,
        seed,
        span: Span { from, until: rebuilt },
        ..PLAIN
    };
    let wall = (2.7 + 0.5 * r(9)) * s;
    let cottage = Volume { x, y, turn, length, width, wall, pitch: 0.54 + 0.12 * r(10) };
    push_volume(out, t, &cottage, look);
    if rebuilt < 1.0 {
        let tall = Volume { wall: 4.7 * s, pitch: 0.55, width: width * 1.08, ..cottage };
        let look = House {
            roof: Roof::Tile,
            hip: 0.0,
            age: age * 0.5,
            span: Span::from(rebuilt),
            ..look
        };
        push_volume(out, t, &tall, look);
    }

    // The worn yard: from the street past the door to the back of the house.
    let depth = (back + 3.5 * s + h.y).min(h.y * 1.4);
    let yard = DVec2::new(h.x * 0.8, depth * 0.5);
    push_ground(out, t, PlotKind::Yard, DVec2::new(0.0, -h.y + yard.y), yard, from);

    // A rear wing off one end, so the house turns round its yard.
    let room = h.y - back;
    if r(11) < 0.6 && room > 9.0 * s && !t.gable_on {
        let ww = width * 0.82;
        let wl = (5.0 + 2.5 * r(12)) * s;
        let wing = Volume {
            x: x + flip * (length * 0.5 - ww * 0.5),
            y: back + wl * 0.5 - 0.6 * s,
            turn: quarter,
            length: wl,
            width: ww,
            wall: wall * 0.92,
            pitch: cottage.pitch,
        };
        let look = House { chimney: false, door: false, span: Span::from(from + 0.22), ..look };
        push_volume(out, t, &wing, look);
    }

    // An outbuilding across the back of the yard, on the other side.
    let bw = (3.8 + 0.8 * r(13)) * s;
    let bl = (5.5 + 3.5 * r(14)) * s;
    if room > 14.0 * s {
        let barn = Volume {
            x: -flip * (h.x - bw * 0.5 - 1.3 * s),
            y: (back + 5.0 * s + bl * 0.5).min(h.y - bl * 0.5 - s),
            turn: quarter,
            length: bl,
            width: bw,
            wall: 2.1 * s,
            pitch: 0.6,
        };
        let look = House {
            wall: Wall::Boards,
            chimney: false,
            door_side: -flip as f32,
            hip: 0.0,
            seed: seed ^ 0x51,
            span: Span::from(from + 0.08 + 0.12 * r(15) as f32),
            ..look
        };
        push_volume(out, t, &barn, look);
    }

    // Garden beds on the open side behind the house.
    if room > 11.0 * s {
        let half = DVec2::new(h.x * 0.4, (room - 6.0 * s).min(11.0 * s) * 0.5);
        let c = DVec2::new(flip * h.x * 0.42, h.y - half.y - 2.2 * s);
        push_ground(out, t, PlotKind::Garden, c, half, from + 0.01);
    }
}

/// The settlement's hall: stone, slated, with a tower, on a walled green of its own.
fn build_hall(out: &mut Settlement, t: &Toft, seed: u32) {
    let s = HOUSE_SCALE;
    let h = t.rect.half;
    push_ground(out, t, PlotKind::Toft, DVec2::ZERO, h, 0.0);
    hedge(out, t, 0.1, seed);
    let at = 0.45;
    let look = House {
        roof: Roof::Slate,
        wall: Wall::Stone,
        age: 0.4,
        door: true,
        seed,
        span: Span::from(at),
        ..PLAIN
    };
    let turn = std::f64::consts::FRAC_PI_2;
    let length = (15.0 * s).min(h.y * 1.3);
    let width = 7.0 * s;
    let y = -h.y + 8.5 * s + length * 0.5;
    push_volume(out, t, &Volume { x: 0.0, y, turn, length, width, wall: 4.6 * s, pitch: 0.75 }, look);
    let tw = 5.0 * s;
    let ty = y - length * 0.5 - tw * 0.4;
    let look = House { hip: 1.0, span: Span::from(at + 0.15), ..look };
    push_volume(out, t, &Volume { x: 0.0, y: ty, turn, length: tw, width: tw * 0.98, wall: 15.0 * s, pitch: 1.5 }, look);
}

/// Furlongs round the plots: each turned to run along the contour, the nearest first.
fn fields(
    out: &mut Settlement,
    land: &Land,
    tofts: &[Toft],
    streets: &[Vec<DVec2>],
    first_group: u32,
    seed: u32,
) {
    let s = HOUSE_SCALE;
    let mut placed: Vec<Rect> = Vec::new();
    for i in 0..400u32 {
        // Sunflower order: candidates spread evenly outwards from the green.
        let d = (38.0 + 13.0 * f64::from(i).sqrt()) * s;
        let c = out.hearth + unit(f64::from(i) * 2.399_963 + f64::from(seed % 628) * 0.01) * d;
        let g = land.gradient(c);
        if g.length() > 0.3 {
            continue;
        }
        // Nearly flat land has no contour to follow: there strips point at the green.
        let flat = angle(out.hearth - c);
        let contour = angle(DVec2::new(-g.y, g.x));
        let yaw = if g.length() > 0.03 { contour } else { flat };
        let half = DVec2::new(26.0 + 16.0 * hash01(seed, i, 60), 14.0 + 12.0 * hash01(seed, i, 61)) * s;
        let r = Rect { c, yaw, half };
        let clear = !placed.iter().any(|o| o.overlaps(&r, -3.0))
            && !tofts.iter().any(|t| t.rect.overlaps(&r, -3.0))
            && !streets.iter().flatten().any(|q| r.distance(*q) < 5.0);
        if !clear || !land.dry(&r) {
            continue;
        }
        let n = placed.len();
        placed.push(r);
        out.plots.push(Plot {
            pos: c,
            yaw: yaw as f32,
            half: [half.x as f32, half.y as f32],
            kind: PlotKind::Field,
            span: Span::from(0.03 + 0.036 * n as f32),
            group: first_group + n as u32,
        });
        if n >= 23 {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Settlement {
        let w = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default())
            .unwrap();
        let s = &w.manifest.starts[0];
        let scale = super::super::ScaleConfig::default();
        let rivers = super::super::extract_river_network(&w, &scale, super::super::MAX_RIVER_SEGMENTS).0;
        let snapped = super::super::snap_dry_hearth_site(
            &w,
            &scale,
            &channel_cells(&rivers, scale.cell_m),
            s.x as i64,
            s.y as i64,
        );
        let hearth = DVec2::new(snapped.x, snapped.z);
        let a = layout(&w, scale.cell_m, &rivers, hearth, 7);
        assert_eq!(a, layout(&w, scale.cell_m, &rivers, hearth, 7), "same seed, same plan");
        for h in &a.houses {
            let r = Rect {
                c: h.pos,
                yaw: f64::from(h.yaw),
                half: DVec2::new(f64::from(h.length), f64::from(h.width)) * 0.5,
            };
            assert!(channel_points(&rivers).all(|(q, hw)| r.distance(q) > hw), "house in a stream");
        }
        a
    }

    #[test]
    fn plots_do_not_overlap_and_growth_only_adds() {
        let a = sample();
        let tofts: Vec<Rect> = a
            .plots
            .iter()
            .filter(|p| p.kind == PlotKind::Toft)
            .map(|p| Rect {
                c: p.pos,
                yaw: f64::from(p.yaw),
                half: DVec2::new(f64::from(p.half[0]), f64::from(p.half[1])),
            })
            .collect();
        assert!(tofts.len() >= 12, "only {} plots", tofts.len());
        for (i, r) in tofts.iter().enumerate() {
            assert!(!tofts[i + 1..].iter().any(|o| o.overlaps(r, 2.1)), "plots overlap");
        }
        // Homes only ever increase: a rebuilt house takes over the moment the old one goes.
        let homes = |d: f32| a.houses.iter().filter(|h| h.door && h.chimney && h.span.holds(d)).count();
        let counts: Vec<usize> = (0..=50).map(|k| homes(k as f32 / 50.0)).collect();
        assert!(counts.windows(2).all(|w| w[0] <= w[1]), "{counts:?}");
        assert!(counts[50] > counts[10]);
    }
}
