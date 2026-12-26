//! Getting about on foot: what the land costs people to cross, and the easiest way over it.
//!
//! People go by the slope they climb, not by how steep the ground is, so they follow a hillside
//! round where that is easier than going over it, and make for the low points of a ridge. Rivers
//! are the ones that are drawn, and count once for each time they are crossed: a stream is
//! stepped over, a river is waded, and a wide one stops people.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::DVec2;
use sim::town::band::{Leg, PARTS, REACH};

use crate::cdlod::river_sdf::{RiverSegment, drawn_at};
use crate::cdlod::settlement::open_water;
use crate::world::{Terrain, flags};

/// A day's walk over open level ground, which is what effort is counted in (m).
const DAY_M: f64 = (REACH * PARTS) as f64;
/// Narrower than this (m), water is stepped over; from the second width up, nobody wades it.
pub const STREAM_M: f64 = 5.0;
pub const WIDE_M: f64 = 15.0;
/// Ground as steep as this (rise over run) is a cliff.
const CLIFF: f64 = 1.0;
/// The land is looked at this often along a line (m).
const LOOK_M: f64 = 25.0;
/// How far round people go to keep out of one river (m of open ground): ten days.
const DREAD_M: f64 = 10.0 * DAY_M;
/// This near to a pass (m), people go over it.
const PASS_M: f64 = 200.0;
/// The cells next to one, each as far round as the next.
const ROUND: [(i64, i64); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
const NO_WAY: u32 = u32::MAX;

/// What keeps people from getting somewhere on foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Barrier {
    /// The sea or a lake.
    Water,
    /// A river too wide to wade.
    River,
    Cliff,
}

/// What people look for in a way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum How {
    #[default]
    Quickest,
    /// They wade only what they cannot go round.
    Dry,
}

impl How {
    pub fn other(self) -> Self {
        match self {
            Self::Quickest => Self::Dry,
            Self::Dry => Self::Quickest,
        }
    }
}

/// A way to somewhere.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Route {
    pub legs: Vec<Leg>,
    /// Where each river that has to be waded is left again: each is the end of a leg.
    pub fords: Vec<(i32, i32)>,
    pub passes: usize,
}

/// A straight run of a river, as drawn.
struct Reach {
    a: DVec2,
    b: DVec2,
    width: [f64; 2],
}

/// A river in the way of a line: how far along it (0 to 1), how wide the river is, and how much
/// of the line (m) is in it.
#[derive(Clone, Copy, Debug)]
struct Crossing {
    at: f64,
    width: f64,
    wet_m: f64,
}

pub struct Land {
    w: i64,
    h: i64,
    cell_m: f64,
    height: Vec<f32>,
    canopy: Vec<u8>,
    dry: Vec<bool>,
    /// The cells that nobody has seen, which people take for level open ground until they have.
    /// Empty if there are none.
    unseen: Vec<bool>,
    passes: Vec<DVec2>,
    reaches: Vec<Reach>,
    /// Which reaches touch each cell.
    near: Vec<Vec<u32>>,
    /// The effort (cm of open ground) of going from the middle of each cell to the next (`ROUND`).
    steps: Vec<[u32; 8]>,
    /// How many rivers are waded on each of those steps.
    waded: Vec<[u8; 8]>,
}

/// What it takes to get across a river (m of open ground), or none if it is too wide.
fn wading(width: f64) -> Option<f64> {
    if width < STREAM_M {
        // An hour for the widest.
        Some(DAY_M / 24.0 * width / STREAM_M)
    } else if width < WIDE_M {
        Some(DAY_M * (0.5 + 0.5 * (width - STREAM_M) / (WIDE_M - STREAM_M)))
    } else {
        None
    }
}

/// How much harder a slope is to walk than the level: Tobler's hiking function, by which people
/// go best a little downhill. Nothing is easier than the level here.
fn climbing(grade: f64) -> f64 {
    (3.5 * ((grade + 0.05).abs() - 0.05)).exp().max(1.0)
}

impl Land {
    pub fn new(t: &Terrain, cell_m: f64, rivers: &[RiverSegment]) -> Self {
        let n = t.width * t.height;
        let point = |p: [f32; 2]| {
            let [x, y] = drawn_at(p);
            DVec2::new(f64::from(x), f64::from(y))
        };
        let reaches: Vec<Reach> = rivers
            .iter()
            .map(|r| Reach { a: point(r.p0), b: point(r.p1), width: r.half_width_m.map(|hw| 2.0 * f64::from(hw)) })
            .collect();
        let land = Self {
            w: t.width as i64,
            h: t.height as i64,
            cell_m,
            height: (0..n).map(|i| t.surface_m(i)).collect(),
            canopy: t.canopy.clone(),
            dry: (0..n).map(|i| !open_water(t, i)).collect(),
            unseen: Vec::new(),
            passes: Vec::new(),
            reaches,
            near: Vec::new(),
            steps: Vec::new(),
            waded: Vec::new(),
        };
        land.surveyed(|i| t.flags[i] & flags::IS_PASS != 0)
    }

    /// Works out what the cells are worth to people on foot.
    fn surveyed(mut self, is_pass: impl Fn(usize) -> bool) -> Self {
        let (n, cell_m) = (self.dry.len(), self.cell_m);
        self.passes = (0..n).filter(|i| is_pass(*i)).map(|i| self.middle(self.cell(i))).collect();
        self.near = vec![Vec::new(); n];
        for k in 0..self.reaches.len() {
            let r = &self.reaches[k];
            let (lo, hi) = ((r.a.min(r.b) / cell_m).floor(), (r.a.max(r.b) / cell_m).floor());
            for y in lo.y as i64..=hi.y as i64 {
                for x in lo.x as i64..=hi.x as i64 {
                    if let Some(i) = self.index((x, y)) {
                        self.near[i].push(k as u32);
                    }
                }
            }
        }
        (self.steps, self.waded) = (0..n).map(|i| self.steps_from(self.cell(i))).unzip();
        self
    }

    // (The world goes round its edge, but the picture does not, so nobody walks across it.)
    fn index(&self, (x, y): (i64, i64)) -> Option<usize> {
        ((0..self.w).contains(&x) && (0..self.h).contains(&y)).then(|| (y * self.w + x) as usize)
    }

    fn cell(&self, i: usize) -> (i64, i64) {
        (i as i64 % self.w, i as i64 / self.w)
    }

    fn cell_at(&self, p: DVec2) -> (i64, i64) {
        let c = (p / self.cell_m).floor();
        (c.x as i64, c.y as i64)
    }

    fn middle(&self, (x, y): (i64, i64)) -> DVec2 {
        DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * self.cell_m
    }

    fn is_dry(&self, c: (i64, i64)) -> bool {
        self.index(c).is_some_and(|i| self.dry_at(i))
    }

    fn is_unseen(&self, i: usize) -> bool {
        self.unseen.get(i).copied().unwrap_or(false)
    }

    fn dry_at(&self, i: usize) -> bool {
        self.dry[i] || self.is_unseen(i)
    }

    /// The reaches in a cell, as far as anybody knows.
    fn rivers_in(&self, i: usize) -> &[u32] {
        if self.is_unseen(i) { &[] } else { &self.near[i] }
    }

    /// These cells have been seen, and no others: ways are found by what is known of them.
    pub fn see(&mut self, cells: &[bool]) {
        let n = self.dry.len();
        if cells.len() != n {
            return;
        }
        let was = std::mem::replace(&mut self.unseen, cells.iter().map(|c| !c).collect());
        let mut again = vec![false; n];
        for i in (0..n).filter(|i| was.get(*i).copied().unwrap_or(false) != self.unseen[*i]) {
            // A step reads the land of the cells round both its ends.
            let (x, y) = self.cell(i);
            for k in (y - 2..=y + 2).flat_map(|y| (x - 2..=x + 2).map(move |x| (x, y))) {
                if let Some(k) = self.index(k) {
                    again[k] = true;
                }
            }
        }
        for i in (0..n).filter(|i| again[*i]) {
            (self.steps[i], self.waded[i]) = self.steps_from(self.cell(i));
        }
    }

    /// How the ground rises where it has been seen.
    fn rise(&self, p: DVec2) -> DVec2 {
        let (x, y) = self.cell_at(p - 0.5 * self.cell_m);
        let unseen = !self.unseen.is_empty() && [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].into_iter().any(|c| self.index(c).is_some_and(|i| self.is_unseen(i)));
        if unseen { DVec2::ZERO } else { self.ground(p).1 }
    }

    /// How high the ground is (m), or the water where there is some.
    pub fn height_m(&self, p: DVec2) -> f64 {
        self.ground(p).0
    }

    /// The height of the ground (m), and how it rises to the east and to the south.
    fn ground(&self, p: DVec2) -> (f64, DVec2) {
        let q = p / self.cell_m - 0.5;
        let (c, f) = (q.floor(), q - q.floor());
        let at = |dx: i64, dy: i64| {
            let x = (c.x as i64 + dx).clamp(0, self.w - 1);
            let y = (c.y as i64 + dy).clamp(0, self.h - 1);
            f64::from(self.height[(y * self.w + x) as usize])
        };
        let (nw, ne, sw, se) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        let (north, south) = (nw + (ne - nw) * f.x, sw + (se - sw) * f.x);
        let east = (ne - nw) * (1.0 - f.y) + (se - sw) * f.y;
        (north + (south - north) * f.y, DVec2::new(east, south - north) / self.cell_m)
    }

    /// The effort of a straight line over the land, but for its rivers (m of open ground).
    fn over_land(&self, a: DVec2, b: DVec2) -> Result<f64, Barrier> {
        let length = a.distance(b);
        let ahead = (b - a).normalize_or_zero();
        let n = (length / LOOK_M).ceil().max(1.0) as u32;
        let mut sum = 0.0;
        for k in 0..n {
            let p = a.lerp(b, (f64::from(k) + 0.5) / f64::from(n));
            let i = self.index(self.cell_at(p)).filter(|i| self.dry_at(*i)).ok_or(Barrier::Water)?;
            let rise = self.rise(p);
            if rise.length() > CLIFF {
                return Err(Barrier::Cliff);
            }
            let woods = if self.is_unseen(i) { 0.0 } else { 0.8 * f64::from(self.canopy[i]) / 255.0 };
            // Walking along a slope is a little harder than on the level.
            let along = 0.5 * rise.perp_dot(ahead).abs();
            sum += climbing(rise.dot(ahead)) + woods + along;
        }
        Ok(sum * length / f64::from(n))
    }

    /// The rivers a straight line goes across, in order.
    fn crossings(&self, a: DVec2, b: DVec2) -> Vec<Crossing> {
        let ab = b - a;
        let mut near: Vec<u32> = Vec::new();
        let n = (a.distance(b) / (self.cell_m * 0.5)).ceil().max(1.0) as u32;
        for k in 0..=n {
            // (The line may clip the corner of a cell between two looks.)
            let (x, y) = self.cell_at(a.lerp(b, f64::from(k) / f64::from(n)));
            for (dx, dy) in ROUND.into_iter().chain([(0, 0)]) {
                near.extend(self.index((x + dx, y + dy)).iter().flat_map(|i| self.rivers_in(*i)));
            }
        }
        near.sort_unstable();
        near.dedup();
        let mut out: Vec<Crossing> = near
            .into_iter()
            .filter_map(|k| {
                let r = &self.reaches[k as usize];
                let run = r.b - r.a;
                // Which side each end is on: one of them has the line itself, so that a line
                // through where two reaches meet crosses one of them.
                let (sa, sb) = (ab.perp_dot(r.a - a) >= 0.0, ab.perp_dot(r.b - a) >= 0.0);
                let across = ab.perp_dot(run);
                if sa == sb || across == 0.0 {
                    return None;
                }
                let at = (r.a - a).perp_dot(run) / across;
                if !(0.0..1.0).contains(&at) {
                    return None;
                }
                let u = ((r.a - a).perp_dot(ab) / across).clamp(0.0, 1.0);
                let width = r.width[0] + (r.width[1] - r.width[0]) * u;
                let sine = (across / (ab.length() * run.length())).abs().max(0.34);
                Some(Crossing { at, width, wet_m: width / sine })
            })
            .collect();
        out.sort_by(|a, b| a.at.total_cmp(&b.at));
        out
    }

    /// The effort of a straight line (m of open ground), and how many rivers are waded on it.
    fn effort(&self, a: DVec2, b: DVec2) -> Result<(f64, u8), Barrier> {
        let land = self.over_land(a, b)?;
        self.crossings(a, b)
            .iter()
            .try_fold((land, 0), |(sum, n), c| Ok((sum + wading(c.width).ok_or(Barrier::River)?, n + u8::from(c.width >= STREAM_M))))
    }

    /// What a straight line is worth to people who go this way: its effort, and what they would
    /// give to keep out of its rivers.
    fn worth(&self, a: DVec2, b: DVec2, how: How) -> Result<f64, Barrier> {
        self.effort(a, b).map(|(m, waded)| m + dread(how) * f64::from(waded))
    }

    /// How wide the river is that a place is in, if it has to be waded.
    fn river_at(&self, p: DVec2) -> Option<f64> {
        let i = self.index(self.cell_at(p))?;
        let near = self.rivers_in(i).iter().map(|k| &self.reaches[*k as usize]);
        // (Not right at the bank, where people come out of it.)
        let within = near.filter(|r| off_line(p, r.a, r.b) < 0.4 * r.width[0]).map(|r| r.width[0]);
        within.filter(|w| *w >= STREAM_M).max_by(f64::total_cmp)
    }

    fn steps_from(&self, c: (i64, i64)) -> ([u32; 8], [u8; 8]) {
        let steps = ROUND.map(|(dx, dy)| {
            let n = (c.0 + dx, c.1 + dy);
            // Not across the corner of a lake.
            let open = [c, n, (n.0, c.1), (c.0, n.1)].into_iter().all(|c| self.is_dry(c));
            let effort = if open { self.effort(self.middle(c), self.middle(n)).ok() } else { None };
            effort.map_or((NO_WAY, 0), |(m, waded)| (whole(m), waded))
        });
        (steps.map(|s| s.0), steps.map(|s| s.1))
    }

    /// The cells round a place that people can get to straight from there, and the effort of it.
    fn doors(&self, p: DVec2, out: bool, how: How) -> Vec<(usize, u32)> {
        let (x, y) = self.cell_at(p);
        let door = |(dx, dy): (i64, i64)| {
            let c = (x + dx, y + dy);
            let i = self.index(c)?;
            let m = self.middle(c);
            let effort = if out { self.worth(p, m, how) } else { self.worth(m, p, how) };
            Some((i, whole(effort.ok()?)))
        };
        [(0, 0)].into_iter().chain(ROUND).filter_map(door).collect()
    }

    /// The best way on foot from one place to another, or what is in the way.
    pub fn way(&self, from: DVec2, to: DVec2, how: How) -> Result<Route, Barrier> {
        if !self.is_dry(self.cell_at(to)) {
            return Err(Barrier::Water);
        }
        let ends = self.doors(to, false, how);
        let dread = whole(dread(how));
        let left = |i: usize| (self.middle(self.cell(i)).distance(to) * 100.0) as u32;
        let mut best = vec![(NO_WAY, usize::MAX); self.dry.len()];
        let mut open = BinaryHeap::new();
        for (i, spent) in self.doors(from, true, how) {
            best[i] = (spent, usize::MAX);
            open.push(Reverse((spent.saturating_add(left(i)), spent, i)));
        }
        // The least there can be yet, the effort so far and the cell; and the best arrival.
        let mut arrived = (NO_WAY, usize::MAX);
        while let Some(Reverse((least, spent, i))) = open.pop() {
            if least >= arrived.0 {
                break;
            }
            if spent > best[i].0 {
                continue;
            }
            if let Some((_, last)) = ends.iter().find(|e| e.0 == i) {
                arrived = arrived.min((spent.saturating_add(*last), i));
            }
            let c = self.cell(i);
            for (k, (dx, dy)) in ROUND.into_iter().enumerate() {
                let step = self.steps[i][k];
                if step == NO_WAY {
                    continue;
                }
                let n = self.index((c.0 + dx, c.1 + dy)).expect("a step stays on the map");
                let spent = spent.saturating_add(step).saturating_add(dread * u32::from(self.waded[i][k]));
                if spent < best[n].0 {
                    best[n] = (spent, i);
                    open.push(Reverse((spent.saturating_add(left(n)), spent, n)));
                }
            }
        }
        if arrived.0 == NO_WAY {
            return Err(self.barrier(from, to));
        }
        let mut points = vec![to];
        let mut i = arrived.1;
        while i != usize::MAX {
            points.push(self.middle(self.cell(i)));
            i = best[i].1;
        }
        points.push(from);
        points.reverse();
        Ok(self.route(&self.straightened(&points, how)))
    }

    /// The same way in as few lines as make it no harder: people do not walk from cell to cell.
    fn straightened(&self, points: &[DVec2], how: How) -> Vec<DVec2> {
        const FURTHEST: usize = 24;
        let cost = |a: DVec2, b: DVec2| self.worth(a, b, how).unwrap_or(f64::INFINITY);
        let mut out = vec![points[0]];
        let mut k = 0;
        while k + 1 < points.len() {
            let mut to = k + 1;
            let mut sum = cost(points[k], points[k + 1]);
            for j in k + 2..points.len().min(k + FURTHEST) {
                sum += cost(points[j - 1], points[j]);
                if cost(points[k], points[j]) <= sum * 1.01 {
                    to = j;
                }
            }
            out.push(points[to]);
            k = to;
        }
        out
    }

    /// The legs along some lines. What is waded is a leg of its own, so that the time it takes
    /// passes in the water and not on the way there.
    fn route(&self, points: &[DVec2]) -> Route {
        let mut r = Route { legs: Vec::new(), fords: Vec::new(), passes: 0 };
        let mut push = |to: DVec2, effort: f64| {
            let to = (to.x.round() as i32, to.y.round() as i32);
            r.legs.push(Leg { to, effort: (effort.round() as u32).max(1) });
            to
        };
        for ab in points.windows(2) {
            let (a, b) = (ab[0], ab[1]);
            let length = a.distance(b).max(0.01);
            let (mut gone, mut brooks) = (0.0, 0.0);
            let land = |from: f64, to: f64| self.over_land(a.lerp(b, from), a.lerp(b, to)).unwrap_or((to - from) * length);
            for c in self.crossings(a, b) {
                let wade = wading(c.width).unwrap_or(DAY_M);
                if c.width < STREAM_M {
                    brooks += wade;
                    continue;
                }
                let half = c.wet_m * 0.5 / length;
                let (into, out) = ((c.at - half).max(gone), (c.at + half).clamp(gone, 1.0));
                if into > gone {
                    push(a.lerp(b, into), land(gone, into) + std::mem::take(&mut brooks));
                }
                r.fords.push(push(a.lerp(b, out), wade));
                gone = out;
            }
            if gone < 1.0 {
                push(b, land(gone, 1.0) + brooks);
            }
        }
        // Whoever turns round in the middle of a river still has to get out of it.
        if let (Some(width), Some(first)) = (self.river_at(points[0]), r.legs.first_mut()) {
            first.effort += (wading(width).unwrap_or(DAY_M) * 0.5) as u32;
        }
        let known = |p: &&DVec2| self.index(self.cell_at(**p)).is_some_and(|i| !self.is_unseen(i));
        let by = |p: &&DVec2| points.windows(2).any(|ab| off_line(**p, ab[0], ab[1]) < PASS_M);
        r.passes = self.passes.iter().filter(known).filter(by).count();
        r
    }

    /// The edge of the land that people get to from a place with this much effort (m of open
    /// ground), as short lines.
    pub fn edge(&self, from: DVec2, effort: f64) -> Vec<[DVec2; 2]> {
        // A little past it, to know where between two cells it is.
        let most = effort + 2.0 * self.cell_m;
        let reach = ((most / self.cell_m).ceil() as i64) + 2;
        let (x0, y0) = self.cell_at(from);
        let side = 2 * reach + 1;
        let slot = |(x, y): (i64, i64)| {
            let (dx, dy) = (x - x0 + reach, y - y0 + reach);
            ((0..side).contains(&dx) && (0..side).contains(&dy)).then(|| (dy * side + dx) as usize)
        };
        // The effort to each cell, and where the straight line starts that they come to it by.
        let mut best = vec![(f64::INFINITY, from); (side * side) as usize];
        let mut open = BinaryHeap::new();
        for (i, spent) in self.doors(from, true, How::Quickest) {
            let c = self.cell(i);
            if let Some(s) = slot(c) {
                best[s].0 = f64::from(spent) / 100.0;
                open.push(Reverse((spent, c)));
            }
        }
        while let Some(Reverse((spent, c))) = open.pop() {
            let (Some(i), Some(s)) = (self.index(c), slot(c)) else { continue };
            let (sum, start) = best[s];
            if spent > whole(sum) || sum > most {
                continue;
            }
            for (k, (dx, dy)) in ROUND.into_iter().enumerate() {
                let n = (c.0 + dx, c.1 + dy);
                let (true, Some(to)) = (self.steps[i][k] != NO_WAY, slot(n)) else { continue };
                let stepped = (sum + f64::from(self.steps[i][k]) / 100.0, self.middle(c));
                // Straight on, rather than from cell to cell.
                let before = if start == from { 0.0 } else { slot(self.cell_at(start)).map_or(f64::INFINITY, |s| best[s].0) };
                let straight = self.effort(start, self.middle(n)).map_or(f64::INFINITY, |e| before + e.0);
                let new = if straight < stepped.0 { (straight, start) } else { stepped };
                if new.0 < best[to].0 {
                    best[to] = new;
                    open.push(Reverse((whole(new.0), n)));
                }
            }
        }
        // Between the middles of four cells at a time.
        let at = |c: (i64, i64)| slot(c).map_or(most, |s| best[s].0.min(most));
        let mut out = Vec::new();
        for y in y0 - reach..y0 + reach {
            for x in x0 - reach..x0 + reach {
                let round = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
                let mut cuts = Vec::new();
                for k in 0..4 {
                    let (a, b) = (round[k], round[(k + 1) % 4]);
                    let (ea, eb) = (at(a), at(b));
                    if (ea <= effort) != (eb <= effort) {
                        cuts.push(self.middle(a).lerp(self.middle(b), (effort - ea) / (eb - ea)));
                    }
                }
                out.extend(cuts.chunks_exact(2).map(|ab| [ab[0], ab[1]]));
            }
        }
        out
    }

    /// The cells people could get to from a place if only some things stopped them.
    fn reached(&self, from: DVec2, stops: impl Fn(Barrier) -> bool) -> Vec<bool> {
        let mut seen = vec![false; self.dry.len()];
        let mut open: Vec<usize> = self.index(self.cell_at(from)).into_iter().collect();
        while let Some(i) = open.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            let c = self.cell(i);
            for (k, (dx, dy)) in ROUND.into_iter().enumerate() {
                let Some(n) = self.index((c.0 + dx, c.1 + dy)).filter(|n| self.dry_at(*n) && !seen[*n]) else { continue };
                let goes = self.steps[i][k] != NO_WAY || self.effort(self.middle(c), self.middle(self.cell(n))).is_err_and(|b| !stops(b));
                if goes {
                    open.push(n);
                }
            }
        }
        seen
    }

    fn barrier(&self, from: DVec2, to: DVec2) -> Barrier {
        let Some(goal) = self.index(self.cell_at(to)) else { return Barrier::Water };
        if !self.reached(from, |b| b == Barrier::Water)[goal] {
            Barrier::Water
        } else if !self.reached(from, |b| b != Barrier::Cliff)[goal] {
            Barrier::River
        } else {
            Barrier::Cliff
        }
    }

    /// How much land people can get to from a place (square km).
    pub fn roam_km2(&self, from: DVec2) -> f64 {
        let cells = self.reached(from, |_| true).into_iter().filter(|c| *c).count();
        cells as f64 * (self.cell_m / 1000.0).powi(2)
    }
}

/// What people would give to keep out of a river (m of open ground).
fn dread(how: How) -> f64 {
    match how {
        How::Quickest => 0.0,
        How::Dry => DREAD_M,
    }
}

/// Effort in whole centimetres, so that the order is the same everywhere.
fn whole(m: f64) -> u32 {
    (m * 100.0) as u32
}

/// How far a place is from a line between two others.
fn off_line(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let u = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
    p.distance(a + ab * u)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::cdlod::config::ScaleConfig;
    use crate::cdlod::river_sdf::extract_river_network;
    use crate::world::{self, World};

    const CELL: f64 = 100.0;

    pub fn land_of(w: &World) -> Land {
        let scale = ScaleConfig::default();
        Land::new(&w.terrain, scale.cell_m, &extract_river_network(w, &scale, 65_536).0)
    }

    /// Bare land, 4 km each way, with rivers through these points and this wide at each.
    pub fn land(height: impl Fn(DVec2) -> f64, river: &[(f64, f64, f64)]) -> Land {
        let n = 40;
        let cell = |i: i64| DVec2::new((i % n) as f64 + 0.5, (i / n) as f64 + 0.5) * CELL;
        let reaches = river.windows(2).map(|p| Reach { a: DVec2::new(p[0].0, p[0].1), b: DVec2::new(p[1].0, p[1].1), width: [p[0].2, p[1].2] });
        let land = Land {
            w: n,
            h: n,
            cell_m: CELL,
            height: (0..n * n).map(|i| height(cell(i)) as f32).collect(),
            canopy: vec![0; (n * n) as usize],
            dry: vec![true; (n * n) as usize],
            unseen: Vec::new(),
            passes: Vec::new(),
            reaches: reaches.collect(),
            near: Vec::new(),
            steps: Vec::new(),
            waded: Vec::new(),
        };
        land.surveyed(|_| false)
    }

    fn effort(r: &Route) -> f64 {
        f64::from(r.legs.iter().map(|l| l.effort).sum::<u32>())
    }

    fn line(from: DVec2, r: &Route) -> Vec<DVec2> {
        let ends = r.legs.iter().map(|l| DVec2::new(f64::from(l.to.0), f64::from(l.to.1)));
        [from].into_iter().chain(ends).collect()
    }

    const WEST: DVec2 = DVec2::new(1_030.0, 2_020.0);
    const EAST: DVec2 = DVec2::new(3_010.0, 2_040.0);

    #[test]
    fn people_go_straight_over_level_ground() {
        let r = land(|_| 0.0, &[]).way(WEST, EAST, How::Quickest).unwrap();
        assert_eq!(r.legs.len(), 1);
        assert!((effort(&r) - WEST.distance(EAST)).abs() < 2.0);
    }

    #[test]
    fn people_follow_a_hill_round_and_cross_a_ridge_where_it_is_low() {
        let hill = |p: DVec2| 260.0 * (-(p.distance(DVec2::splat(2_000.0)) / 420.0).powi(2)).exp();
        let l = land(hill, &[]);
        let highest = |r: &Route, l: &Land| {
            let along = line(WEST, r);
            let looks = along.windows(2).flat_map(|ab| (0..=20).map(move |k| ab[0].lerp(ab[1], f64::from(k) / 20.0)));
            looks.map(|p| l.ground(p).0).fold(0.0, f64::max)
        };
        let r = l.way(WEST, EAST, How::Quickest).unwrap();
        assert!(highest(&r, &l) < 110.0, "{}", highest(&r, &l));
        // A ridge from north to south with a gap 900 m south of the straight way.
        let ridge = |p: DVec2| {
            let gap = (-((p.y - 2_900.0) / 350.0).powi(2)).exp();
            300.0 * (1.0 - 0.8 * gap) * (-((p.x - 2_000.0) / 400.0).powi(2)).exp()
        };
        let l = land(ridge, &[]);
        let r = l.way(WEST, EAST, How::Quickest).unwrap();
        assert!(highest(&r, &l) < 150.0, "{}", highest(&r, &l));
    }

    #[test]
    fn wider_water_takes_longer_until_it_cannot_be_waded() {
        let across = |width: f64| land(|_| 0.0, &[(2_040.0, -50.0, width), (1_980.0, 1_700.0, width), (2_030.0, 4_050.0, width)]).way(WEST, EAST, How::Quickest);
        let bare = WEST.distance(EAST);
        let brook = across(3.0).unwrap();
        assert!(brook.fords.is_empty());
        assert!((3.0..12.0).contains(&(effort(&brook) - bare)), "{}", effort(&brook) - bare);
        let (narrow, broad) = (across(6.0).unwrap(), across(14.0).unwrap());
        assert_eq!((narrow.fords.len(), broad.fords.len()), (1, 1));
        assert!((90.0..125.0).contains(&(effort(&narrow) - bare)), "{}", effort(&narrow) - bare);
        assert!((160.0..215.0).contains(&(effort(&broad) - bare)), "{}", effort(&broad) - bare);
        assert_eq!(across(16.0), Err(Barrier::River));
        // The time goes by in the water.
        let k = broad.legs.iter().position(|l| broad.fords.contains(&l.to)).unwrap();
        let at = line(WEST, &broad);
        assert!(at[k].distance(at[k + 1]) < 20.0 && broad.legs[k].effort > 150);
    }

    #[test]
    fn people_go_up_a_wide_river_to_where_they_can_wade_it() {
        let l = land(|_| 0.0, &[(2_000.0, -50.0, 6.0), (2_000.0, 1_000.0, 12.0), (2_000.0, 1_300.0, 30.0), (2_000.0, 4_050.0, 40.0)]);
        let r = l.way(WEST, EAST, How::Quickest).unwrap();
        assert_eq!(r.fords.len(), 1);
        assert!(r.fords[0].1 < 1_080, "{:?}", r.fords);
    }

    #[test]
    fn people_who_keep_dry_go_round_a_river_but_not_for_ever() {
        // It ends 900 m south of the straight way.
        let l = land(|_| 0.0, &[(2_000.0, -50.0, 8.0), (2_000.0, 2_900.0, 8.0)]);
        let (quick, dry) = (l.way(WEST, EAST, How::Quickest).unwrap(), l.way(WEST, EAST, How::Dry).unwrap());
        assert_eq!((quick.fords.len(), dry.fords.len()), (1, 0));
        assert!(effort(&quick) < effort(&dry));
        assert!(line(WEST, &dry).iter().any(|p| p.y > 2_850.0));
        // There is no way round this one.
        let l = land(|_| 0.0, &[(2_000.0, -50.0, 8.0), (2_000.0, 4_050.0, 8.0)]);
        assert_eq!(l.way(WEST, EAST, How::Dry).unwrap().fords.len(), 1);
    }

    #[test]
    fn the_edge_is_as_far_as_people_get() {
        let mid = DVec2::new(2_020.0, 2_010.0);
        let open = land(|_| 0.0, &[]).edge(mid, 800.0);
        assert!(open.len() > 20);
        for p in open.iter().flatten() {
            assert!((p.distance(mid) - 800.0).abs() < 25.0, "{}", p.distance(mid));
        }
        // Nobody gets past water too wide to wade, and wading costs them ground.
        let furthest = |width: f64| {
            let l = land(|_| 0.0, &[(2_300.0, -50.0, width), (2_300.0, 4_050.0, width)]);
            l.edge(mid, 800.0).iter().flatten().map(|p| p.x).fold(0.0, f64::max)
        };
        assert!(furthest(20.0) < 2_360.0, "{}", furthest(20.0));
        assert!((2_600.0..2_750.0).contains(&furthest(8.0)), "{}", furthest(8.0));
    }

    #[test]
    fn turning_round_in_a_river_is_no_way_out_of_it() {
        let l = land(|_| 0.0, &[(2_000.0, -50.0, 12.0), (2_000.0, 4_050.0, 12.0)]);
        let mid = DVec2::new(2_001.0, 2_020.0);
        let r = l.way(mid, EAST, How::Quickest).unwrap();
        assert!(effort(&r) > mid.distance(EAST) + 60.0);
    }

    #[test]
    fn ways_over_real_land_keep_off_water_too_wide_to_wade() {
        let w = world::generate("continents", 42, 4, 0, &world::Shape::default()).expect("a world");
        let (t, l) = (&w.terrain, land_of(&w));
        let (mut found, mut fords) = (0, 0);
        for s in &w.manifest.starts {
            let from = ((DVec2::new(f64::from(s.x), f64::from(s.y)) + 0.5) * CELL).round();
            assert!(l.roam_km2(from) > 20.0);
            for k in 0..16 {
                let to = (from + DVec2::from_angle(f64::from(k) * 0.4) * 3_000.0).round();
                let Ok(r) = l.way(from, to, How::Quickest) else { continue };
                found += 1;
                fords += r.fords.len();
                let at = line(from, &r);
                assert_eq!(at[at.len() - 1], to);
                assert!(effort(&r) >= from.distance(to) - 5.0);
                for ab in at.windows(2) {
                    assert!(l.crossings(ab[0], ab[1]).iter().all(|c| c.width < WIDE_M + 0.5));
                    let looks = (0..=20).map(|k| (ab[0].lerp(ab[1], f64::from(k) / 20.0) / CELL).floor());
                    let wet = looks.filter(|c| t.index(c.x as i64, c.y as i64).is_none_or(|i| open_water(t, i)));
                    assert!(wet.count() <= 1, "a leg goes through water");
                }
            }
        }
        assert!(found >= 10 && fords >= 10, "{found} ways, {fords} fords");
        let sea = (0..t.flags.len()).find(|i| !t.is_land(*i)).expect("a sea");
        let from = (DVec2::new(f64::from(w.manifest.starts[0].x), f64::from(w.manifest.starts[0].y)) + 0.5) * CELL;
        assert_eq!(l.way(from, l.middle(l.cell(sea)), How::Quickest), Err(Barrier::Water));
        assert_eq!(l.way(from, DVec2::splat(-500.0), How::Quickest), Err(Barrier::Water));
    }

    #[test]
    fn a_way_is_found_by_what_has_been_seen() {
        // A lake lies across the straight line.
        let lake = |p: DVec2| (p.x - 2_000.0).abs() < 300.0 && p.y > 600.0;
        let mut l = land(|_| 0.0, &[]);
        let n = l.dry.len();
        for i in 0..n {
            l.dry[i] = !lake(l.middle(l.cell(i)));
        }
        let mut l = l.surveyed(|_| false);
        let (from, to) = (DVec2::new(850.0, 2_050.0), DVec2::new(3_250.0, 2_050.0));
        let round = l.way(from, to, How::Quickest).unwrap();
        assert!(round.legs.len() > 1);

        let near = |l: &Land, r: f64| (0..n).map(|i| l.middle(l.cell(i)).distance(from) < r).collect::<Vec<_>>();
        let seen = near(&l, 500.0);
        l.see(&seen);
        let effort = |r: Route| r.legs.iter().map(|l| l.effort).sum::<u32>();
        assert!(effort(l.way(from, to, How::Quickest).unwrap()).abs_diff(2_400) < 5 && effort(round.clone()) > 3_000, "nobody knows of the lake");
        assert!(l.way(from, DVec2::new(2_050.0, 2_050.0), How::Quickest).is_ok(), "nor that a place is in it");
        let seen = near(&l, 1_500.0);
        l.see(&seen);
        assert_eq!(l.way(from, DVec2::new(2_050.0, 2_050.0), How::Quickest), Err(Barrier::Water));
        l.see(&vec![true; n]);
        assert_eq!(l.way(from, to, How::Quickest).unwrap(), round, "once all is seen it is as it was");
    }
}
