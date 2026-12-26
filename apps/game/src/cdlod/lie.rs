//! The lie of the land round a hearth, on a grid: where its shore runs, and the easiest ways up
//! its slopes. `settlement::layout` lays its streets by it where the ground is not simple.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::DVec2;

use super::settlement::{BUILD_M, Land, Path, SHORE_M, STREET_STEP_M, Way, angle, length, unit};

/// The grid's cells, and how far it reaches from the hearth (m).
const CELL_M: f64 = 16.0;
const REACH_M: f64 = 460.0;
/// A shore is where dry land ends no further than this (m) from water.
const BEACH_M: f64 = 70.0;
/// From where dry land ends to the middle of a street along the shore (m): room for a plot between.
pub(super) const WATERFRONT_M: f64 = 48.0;
/// The slope at which a metre of street costs twice what it does on the level, and the steepest
/// a street is planned.
const EASY_GRADE: f64 = 0.05;
const MOST_GRADE: f64 = 0.13;
/// What it costs to turn back on itself, in metres on the level: one long bend is better than many.
const HAIRPIN_M: f64 = 90.0;
/// Two streets nearer than this (m) are one, and the ends of two are this far apart.
const ONE_STREET_M: f64 = 45.0;
const APART_M: f64 = 85.0;

/// Sixteen headings, in order round the circle: the neighbours and the knight's moves.
const MOVES: [(i64, i64); 16] = [
    (1, 0), (2, 1), (1, 1), (1, 2), (0, 1), (-1, 2), (-1, 1), (-2, 1),
    (-1, 0), (-2, -1), (-1, -1), (-1, -2), (0, -1), (1, -2), (1, -1), (2, -1),
];

pub(super) struct Lie {
    hearth: DVec2,
    corner: DVec2,
    w: i64,
    /// Height (m), or NaN where no street can run.
    height: Vec<f64>,
    /// Points along the edge of the land that can be built on, where water lies beyond it.
    shore: Vec<DVec2>,
}

/// The easiest ways from the hearth to everywhere: for each cell and heading what it costs to be
/// there, how far it is (m), and the state before.
pub(super) struct Ways {
    best: Vec<(f64, f64, u32)>,
}

impl Lie {
    pub(super) fn new(land: &Land, hearth: DVec2) -> Self {
        let w = (2.0 * REACH_M / CELL_M).ceil() as i64;
        let corner = hearth - w as f64 * 0.5 * CELL_M;
        let mut lie = Self { hearth, corner, w, height: Vec::new(), shore: Vec::new() };
        let over: Vec<f64> = (0..w * w).map(|i| land.freeboard(lie.middle(i as usize))).collect();
        lie.height = (0..over.len())
            .map(|i| {
                let p = lie.middle(i);
                if over[i] > SHORE_M && land.walkable(p) { land.height(p) } else { f64::NAN }
            })
            .collect();
        let wet: Vec<DVec2> = (0..over.len()).filter(|i| over[*i] < 0.0).map(|i| lie.middle(i)).collect();
        if !wet.is_empty() {
            for i in 0..over.len() as i64 {
                for (dx, dy) in [(1, 0), (0, 1)] {
                    if i % w + dx >= w || i / w + dy >= w {
                        continue;
                    }
                    let (a, b) = (i as usize, (i + dx + dy * w) as usize);
                    let (over_a, over_b) = (over[a] - BUILD_M, over[b] - BUILD_M);
                    if (over_a < 0.0) == (over_b < 0.0) || !(over_a.is_finite() && over_b.is_finite()) {
                        continue;
                    }
                    let p = lie.middle(a).lerp(lie.middle(b), over_a / (over_a - over_b));
                    if wet.iter().any(|q| q.distance(p) < BEACH_M) {
                        lie.shore.push(p);
                    }
                }
            }
        }
        lie
    }

    fn middle(&self, i: usize) -> DVec2 {
        let i = i as i64;
        self.corner + DVec2::new((i % self.w) as f64 + 0.5, (i / self.w) as f64 + 0.5) * CELL_M
    }

    fn cell(&self, x: i64, y: i64) -> Option<usize> {
        (x >= 0 && y >= 0 && x < self.w && y < self.w).then_some((y * self.w + x) as usize)
    }

    pub(super) fn hearth(&self) -> DVec2 {
        self.hearth
    }

    /// The point of the shore nearest to a place.
    pub(super) fn shore(&self, p: DVec2) -> Option<DVec2> {
        self.shore.iter().copied().min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p)))
    }

    /// Walks a street along the shore, with room for a plot between, till something is in the way.
    pub(super) fn along_shore(&self, land: &Land, from: DVec2, left: bool, len: f64) -> Path {
        let mut path = Path::new(from, Way::Shore);
        let mut p = from;
        let mut heading: Option<f64> = None;
        for _ in 0..(len / STREET_STEP_M) as u32 {
            let Some(s) = self.shore(p) else { break };
            let inland = (p - s).normalize_or_zero();
            let along = if left { inland.perp() } else { -inland.perp() };
            let back = ((WATERFRONT_M - p.distance(s)) * 0.03).clamp(-0.8, 0.8);
            let to = angle(along + inland * back);
            // It takes the bends of the shore easily.
            let turn = heading.map_or(0.0, |h| (to - h + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI);
            let h = heading.map_or(to, |h| h + turn.clamp(-0.35, 0.35));
            heading = Some(h);
            let next = p + unit(h) * STREET_STEP_M;
            let far = next.distance(self.hearth) > REACH_M - 2.0 * CELL_M;
            // Round a small island, or a lake, it would come back to where it was.
            let met = path.points.iter().rev().skip(14).any(|q| q.distance(next) < APART_M);
            if far || met || !land.walkable(next) {
                break;
            }
            p = next;
            path.push(p, false);
        }
        path
    }

    /// The easiest ways up and down from the hearth, with hairpins where it takes them.
    pub(super) fn ways(&self) -> Ways {
        let n = self.height.len() * 16;
        let mut best = vec![(f64::INFINITY, 0.0, u32::MAX); n];
        let mut open = BinaryHeap::new();
        // Anywhere on the green will do to start from.
        for i in (0..self.height.len()).filter(|i| !self.height[*i].is_nan() && self.middle(*i).distance(self.hearth) < CELL_M) {
            for h in 0..16 {
                best[i * 16 + h] = (0.0, 0.0, u32::MAX);
                open.push(Reverse((0_u64, i * 16 + h)));
            }
        }
        while let Some(Reverse((c, k))) = open.pop() {
            let (cost, run, _) = best[k];
            if cost.to_bits() != c {
                continue;
            }
            let (i, h) = (k / 16, k % 16);
            let (x, y) = (i as i64 % self.w, i as i64 / self.w);
            for (to, (dx, dy)) in MOVES.iter().enumerate() {
                let turn = (to as i64 - h as i64 + 8).rem_euclid(16) - 8;
                let bend = match turn.abs() {
                    0 => 0.0,
                    1 => 3.0,
                    2 => 10.0,
                    3 => 25.0,
                    5..=7 => HAIRPIN_M,
                    _ => continue,
                };
                let Some(j) = self.cell(x + dx, y + dy).filter(|j| !self.height[*j].is_nan()) else { continue };
                let m = ((dx * dx + dy * dy) as f64).sqrt() * CELL_M;
                let grade = (self.height[j] - self.height[i]).abs() / m;
                if grade > MOST_GRADE {
                    continue;
                }
                let bend = if cost == 0.0 { 0.0 } else { bend };
                let next = cost + m * (1.0 + (grade / EASY_GRADE).powi(2)) + bend;
                let q = j * 16 + to;
                if next < best[q].0 {
                    best[q] = (next, run + m, k as u32);
                    open.push(Reverse((next.to_bits(), q)));
                }
            }
        }
        Ways { best }
    }

    /// How much of the ground about a cell is easy to build on, 0 to 1.
    fn room(&self, i: usize) -> f64 {
        let (x, y) = (i as i64 % self.w, i as i64 / self.w);
        let near = (-3..=3).flat_map(|b| (-3..=3).map(move |a| (a, b)));
        let good = near.filter(|(a, b)| {
            let at = |dx: i64, dy: i64| self.cell(x + a + dx, y + b + dy).map_or(f64::NAN, |j| self.height[j]);
            DVec2::new(at(1, 0) - at(-1, 0), at(0, 1) - at(0, -1)).length() / (2.0 * CELL_M) < 0.18
        });
        good.count() as f64 / 49.0
    }

    /// The street of about `len` metres that goes best towards `heading`, clear of those there are.
    /// It leaves one of them where they part.
    pub(super) fn street(&self, ways: &Ways, streets: &[Path], heading: f64, len: f64) -> Option<Path> {
        let taken = |p: DVec2| streets.iter().flat_map(|s| &s.points).any(|q| q.distance(p) < APART_M);
        let mut goals: Vec<(f64, usize)> = Vec::new();
        for i in 0..self.height.len() {
            let k = (i * 16..i * 16 + 16).min_by(|a, b| ways.best[*a].0.total_cmp(&ways.best[*b].0))?;
            let (cost, run, _) = ways.best[k];
            let d = self.middle(i) - self.hearth;
            if !cost.is_finite() || run > len * 1.3 || d.length() < 90.0 {
                continue;
            }
            let towards = unit(heading).dot(d.normalize_or_zero());
            goals.push((d.length() / len + 0.7 * towards - 0.25 * cost / len + 1.2 * self.room(i), k));
        }
        goals.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (_, goal) = *goals.iter().find(|(_, k)| !taken(self.middle(k / 16)))?;
        let mut line = Vec::new();
        let mut k = goal;
        loop {
            line.push(self.middle(k / 16));
            match ways.best[k].2 {
                u32::MAX => break,
                back => k = back as usize,
            }
        }
        line.reverse();
        // Take the grid's corners out of it.
        for _ in 0..3 {
            let q = line.clone();
            for i in 1..line.len() - 1 {
                line[i] = (q[i - 1] + q[i] * 2.0 + q[i + 1]) * 0.25;
            }
        }
        // It starts at the edge of the green, or where it parts from another street.
        let green = 7.0 * super::settlement::HOUSE_SCALE;
        let points = |p: DVec2| {
            let all = streets.iter().enumerate().flat_map(|(k, s)| s.points.iter().enumerate().map(move |(j, q)| (k, j, *q)));
            all.map(|(k, j, q)| (q.distance(p), k, j, q)).min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let parts = (0..line.len()).rev().find_map(|i| {
            let (d, k, j, q) = points(line[i])?;
            (d < ONE_STREET_M && line[i].distance(self.hearth) > green * 2.0).then_some((i, k, j, q))
        });
        let (first, from, leaves) = match parts {
            Some((i, k, j, q)) => (i + 1, q, Some((k, j.max(1)))),
            None => {
                let i = line.iter().position(|p| p.distance(self.hearth) > green + STREET_STEP_M)?;
                (i, self.hearth + (line[i] - self.hearth).normalize_or_zero() * green, None)
            }
        };
        let mut way = vec![from];
        way.extend(line.get(first..)?);
        // In even steps, like every other street.
        let mut path = Path::new(from, Way::Open);
        path.leaves = leaves;
        for n in 1..=(length(&way) / STREET_STEP_M) as u32 {
            let (p, _) = super::settlement::along(&way, f64::from(n) * STREET_STEP_M)?;
            path.push(p, false);
        }
        Some(path)
    }

    /// The easiest way to the line that a street along the shore keeps to.
    pub(super) fn to_shore(&self) -> Option<DVec2> {
        let s = self.shore(self.hearth)?;
        Some(s + (self.hearth - s).normalize_or_zero() * WATERFRONT_M)
    }
}
