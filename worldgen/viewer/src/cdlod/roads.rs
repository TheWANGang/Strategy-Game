//! Roads between settlements, for people to walk from one region to another (ADR 0037).
//!
//! A road leaves from the end of one village's street and comes in at the end of another's. It
//! is found twice: over the map's cells first, then on a fine grid along that way, against the
//! shores, streams and fields as they are drawn. It takes the easiest slopes and few streams,
//! and bridges those it meets square across. Settlements that land connects are joined
//! shortest way first, so there is a way from each to every other in reach.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use glam::DVec2;

use crate::world::World;

use super::room::{self, Ease, Lie, Room};
use super::waits::Gate;
use super::works::{Item, Layer};
use super::river_sdf::RiverSegment;
use super::settlement::{self, Land, Settlement};

/// Fine grid (m), and how far either side of the coarse way it looks.
const FINE_M: f64 = 14.0;
const CORRIDOR_M: f64 = 190.0;
/// The slope at which a metre of road costs twice what it does on the level.
const EASY_GRADE: f64 = 0.09;
/// Steps to one stretch: what is looked at, and drawn, together.
const STRETCH: usize = 16;
/// A road that so many settlements on either side of it depend on is laid out for cars.
const CAR_TOWNS: usize = 2;

/// What goes on a road. Keep in step with `WAY_*` in works_layout.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// A footpath.
    Foot = 0,
    Lane = 1,
    /// Wide and level enough for cars.
    Car = 2,
}

impl Way {
    /// Half the width worn or laid on the ground (m).
    pub fn half_m(self) -> f64 {
        match self {
            Self::Foot => 1.7,
            Self::Lane => 3.45,
            Self::Car => 4.5,
        }
    }
}

#[derive(Clone)]
pub struct Road {
    pub way: Way,
    /// The settlements it joins, in the order of its points.
    pub towns: [usize; 2],
    pub points: Vec<DVec2>,
    /// Set where the step to a point is a bridge.
    over: Vec<bool>,
    /// What is shut to walkers at times (crossings.rs).
    pub gates: Vec<Gate>,
}

impl Road {
    /// One with no settlement at its ends. `over`: the point it comes to by a bridge.
    pub fn along(points: Vec<DVec2>, way: Way, over: Option<usize>) -> Self {
        let over = (0..points.len()).map(|k| Some(k) == over).collect();
        Self { way, towns: [usize::MAX; 2], points, over, gates: Vec::new() }
    }

    pub fn length(&self) -> f64 {
        self.points.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    /// Whether the step to point `k` is a bridge or a crossing.
    pub fn is_over(&self, k: usize) -> bool {
        self.over.get(k).copied().unwrap_or(false)
    }

    /// Takes up its plan for the streams it crosses within `reach_m` of `line`: what is built
    /// there decides anew where it crosses.
    pub fn free_near(&mut self, line: &[DVec2], reach_m: f64) {
        for k in (1..self.points.len()).filter(|k| self.over[*k]).collect::<Vec<_>>() {
            let mid = self.points[k - 1].lerp(self.points[k], 0.5);
            if line.iter().any(|p| p.distance(mid) < reach_m) {
                self.over[k] = false;
            }
        }
    }

    /// Eases it off what it runs beside, but for its streets' ends and the bridges it has.
    /// `land`: its height, or none where no road may go; without it only neighbours count.
    pub fn give_room(&mut self, room: &Room, land: &dyn Fn(DVec2) -> Option<f64>, by_land: bool) {
        let set: Vec<bool> = (0..self.points.len()).map(|k| self.is_over(k) || self.is_over(k + 1)).collect();
        let ends = room::held_ends(&self.points, 60.0);
        let free = |k: usize| {
            let near = (k.saturating_sub(4)..(k + 5).min(set.len())).filter(|j| set[*j]).map(|j| j.abs_diff(k)).min();
            ends[k] * near.map_or(1.0, |d| d as f64 / 5.0)
        };
        // A road for cars keeps to its grade more strictly than a lane; a path goes as it likes.
        let (grade, strict, most, radius) = match self.way {
            Way::Car => (0.035, 0.9, 110.0, 90.0),
            Way::Lane => (0.07, 0.5, 60.0, 30.0),
            Way::Foot => (1.0, 0.0, 20.0, 8.0),
        };
        let ease = Ease { half: self.way.half_m(), gap: 16.0, bend: 34.0, most, radius };
        let lie = Lie { height: land, grade, strict: if by_land { strict } else { 0.0 }, takes: 1.0 };
        room.ease(&mut self.points, &ease, Some(&lie), free);
    }

    /// Leads it square over what it crosses on the step after point `i`: straight for `run`
    /// either side of a roadway that reaches `half` back and on from `at`. `keep`: points from and before
    /// which it is not to be changed. Returns where the changed part begins.
    pub fn lead_over(&mut self, i: usize, keep: (usize, usize), at: DVec2, ahead: DVec2, half: [f64; 2], run: f64) -> usize {
        let last = self.points.len() - 1;
        // Back and on far enough for an easy bend.
        let far = self.points[i].distance(at) * 1.4 + half[0] + run + 100.0;
        let (mut lo, mut hi) = (i, (i + 1).min(last));
        let mut gone = 0.0;
        while lo > keep.0.max(1) && gone < far && !self.is_over(lo) {
            gone += self.points[lo].distance(self.points[lo - 1]);
            lo -= 1;
        }
        gone = 0.0;
        while hi + 1 < last.min(keep.1) && gone < far && !self.is_over(hi + 1) {
            gone += self.points[hi].distance(self.points[hi + 1]);
            hi += 1;
        }
        let bend = |a: DVec2, b: DVec2, c: DVec2| {
            let n = (a.distance(b) / FINE_M).ceil().max(2.0) as usize;
            let mut p: Vec<DVec2> = (0..=n).map(|k| a.lerp(b, k as f64 / n as f64)).collect();
            p.push(b.lerp(c, 0.6));
            p.push(c);
            for _ in 0..24 {
                let q = p.clone();
                for k in 1..p.len() - 2 {
                    p[k] = (q[k - 1] + q[k] * 2.0 + q[k + 1]) * 0.25;
                }
            }
            p
        };
        let (near, on) = (at - ahead * half[0], at + ahead * half[1]);
        let mut way = bend(self.points[lo], near - ahead * run, near);
        let over = way.len();
        let mut back = bend(self.points[hi], on + ahead * run, on);
        back.reverse();
        way.extend(back);
        let marks = (0..way.len()).map(|k| k == over || k == 0 && self.over[lo]);
        let marks: Vec<bool> = marks.collect();
        self.over.splice(lo..=hi, marks);
        self.points.splice(lo..=hi, way);
        lo
    }

    /// The trodden steps of each stretch within `reach_m` of `at`, `every` steps drawn as one.
    pub fn worn(&self, at: DVec2, reach_m: f64, every: usize) -> impl Iterator<Item = Vec<(DVec2, DVec2)>> + '_ {
        let every = every.clamp(1, STRETCH);
        (0..self.points.len().div_ceil(STRETCH)).filter_map(move |k| {
            let (from, to) = (k * STRETCH, ((k + 1) * STRETCH).min(self.points.len() - 1));
            if from >= to || self.points[from].distance(at) > reach_m + STRETCH as f64 * FINE_M * 2.0 {
                return None;
            }
            let mut out = Vec::new();
            let mut j = from;
            while j < to {
                let mut end = j + 1;
                while end < to && end - j < every && !self.over[end] && !self.over[end + 1] {
                    end += 1;
                }
                if !self.over[j + 1] {
                    out.push((self.points[j], self.points[end]));
                }
                j = end;
            }
            Some(out)
        })
    }

    /// The road for the shaders that find what it crosses (crossings.wgsl): short stretches with
    /// how far along they lie, as `ROAD_WORDS` in works_layout.wgsl has them.
    pub fn stretches(&self, id: usize, out: &mut Vec<Item>) {
        let mut s = 0.0;
        for w in self.points.windows(2) {
            let long = w[0].distance(w[1]);
            let n = (long / 14.5).ceil().max(1.0);
            for k in 0..n as usize {
                let (a, b) = (w[0].lerp(w[1], k as f64 / n), w[0].lerp(w[1], (k + 1) as f64 / n));
                let (s0, s1) = (s + long * k as f64 / n, s + long * (k + 1) as f64 / n);
                let words = vec![
                    a.x as f32, a.y as f32, b.x as f32, b.y as f32, -1e5, 1e5, -1e5, 1e5,
                    f32::from_bits(id as u32), s0 as f32, s1 as f32, 0.0, self.way as u32 as f32,
                ];
                out.push(Item { layer: Layer::Road, reach_m: 34.0, words });
            }
            s += long;
        }
    }

}

/// What was laid: each road's sort, ends, length and middle.
pub fn summary(roads: &[Road]) -> String {
    let one = |r: &Road| {
        let m = r.points[r.points.len() / 2];
        format!("{:?} {:?} {:.1} km past {:.0},{:.0}", r.way, r.towns, r.length() / 1e3, m.x, m.y)
    };
    roads.iter().map(one).collect::<Vec<_>>().join("; ")
}

/// The villages' plots and fields, for roads to go round.
pub struct Fields(HashMap<(i64, i64), Vec<settlement::Rect>>);

const FIELD_CELL_M: f64 = 128.0;

pub fn fields(towns: &[Settlement]) -> Fields {
    let mut out: HashMap<(i64, i64), Vec<settlement::Rect>> = HashMap::new();
    for r in towns.iter().flat_map(Settlement::parcels).map(|p| p.rect) {
        let reach = r.half.length() + 6.0;
        let (lo, hi) = (((r.c - reach) / FIELD_CELL_M).floor(), ((r.c + reach) / FIELD_CELL_M).floor());
        for y in lo.y as i64..=hi.y as i64 {
            for x in lo.x as i64..=hi.x as i64 {
                out.entry((x, y)).or_default().push(r);
            }
        }
    }
    Fields(out)
}

impl Fields {
    pub fn holds(&self, p: DVec2) -> bool {
        let c = (p / FIELD_CELL_M).floor();
        self.0.get(&(c.x as i64, c.y as i64)).is_some_and(|f| f.iter().any(|r| r.distance(p) < 5.0))
    }
}

/// Plans the roads, and opens the streets they leave by to their ends.
pub fn plan(world: &World, cell_m: f64, rivers: &[RiverSegment], towns: &mut [Settlement]) -> Vec<Road> {
    let mut pairs: Vec<(usize, usize)> =
        (0..towns.len()).flat_map(|a| (a + 1..towns.len()).map(move |b| (a, b))).collect();
    let far = |(a, b): &(usize, usize)| towns[*a].hearth.distance_squared(towns[*b].hearth);
    pairs.sort_by(|p, q| far(p).total_cmp(&far(q)));
    let map = Map::new(world, cell_m, rivers);
    let mut group: Vec<usize> = (0..towns.len()).collect();
    let mut roads = Vec::new();
    for (a, b) in pairs {
        if group[a] == group[b] {
            continue;
        }
        let Some((road, streets)) = map.road(rivers, towns, [a, b]) else { continue };
        towns[a].open_street(streets[0]);
        towns[b].open_street(streets[1]);
        roads.push(road);
        let (from, to) = (group[b], group[a]);
        group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
    }
    let busy: Vec<bool> = (0..roads.len()).map(|k| between(&roads, k) >= CAR_TOWNS).collect();
    roads.iter_mut().zip(busy).filter(|(_, b)| *b).for_each(|(r, _)| r.way = Way::Car);
    let land = Land::bare(world, cell_m);
    let fields = fields(towns);
    let mut room = Room::default();
    super::canal::add_rivers(&mut room, rivers);
    let height = |p: DVec2| (!fields.holds(p) && !room.holds(p, settlement::BANK_M) && land.freeboard(p) > settlement::SHORE_M).then(|| land.height(p));
    roads.iter_mut().for_each(|r| r.give_room(&room, &height, true));
    roads
}

/// How many settlements have no other way than road `k` to those beyond it, on the side with
/// fewer.
fn between(roads: &[Road], k: usize) -> usize {
    let side = |from: usize| {
        let mut seen = vec![from];
        let mut n = 0;
        while n < seen.len() {
            for (_, r) in roads.iter().enumerate().filter(|(j, _)| *j != k) {
                if let Some(end) = r.towns.iter().position(|t| *t == seen[n])
                    && !seen.contains(&r.towns[1 - end])
                {
                    seen.push(r.towns[1 - end]);
                }
            }
            n += 1;
        }
        seen.len()
    };
    roads[k].towns.map(side).into_iter().min().unwrap_or(0)
}

/// The map's cells, by what they cost to cross.
struct Map<'a> {
    world: &'a World,
    cell_m: f64,
    size: DVec2,
    /// Height (m); NaN where no road can go.
    height: Vec<f32>,
    streams: HashSet<(i64, i64)>,
}

impl<'a> Map<'a> {
    fn new(world: &'a World, cell_m: f64, rivers: &[RiverSegment]) -> Self {
        let t = &world.terrain;
        let height = (0..t.width * t.height)
            .map(|i| if settlement::open_water(t, i) { f32::NAN } else { t.elevation_m[i] })
            .collect();
        let size = DVec2::new(t.width as f64, t.height as f64);
        Self { world, cell_m, size, height, streams: settlement::channel_cells(rivers, cell_m) }
    }

    fn road(&self, rivers: &[RiverSegment], towns: &[Settlement], pair: [usize; 2]) -> Option<(Road, [usize; 2])> {
        let [from, to] = pair.map(|k| towns[k].road_ends());
        let grid = Grid { corner: DVec2::ZERO, step: self.cell_m, w: self.size.x as i64, h: self.size.y as i64 };
        let cells = |ends: &[(usize, DVec2)]| ends.iter().filter_map(|e| grid.cell(e.1)).collect::<Vec<_>>();
        let way = grid.search(&cells(&from), &cells(&to), |i, j, m| {
            let (a, b) = (f64::from(self.height[i]), f64::from(self.height[j]));
            let (x, y) = ((j as i64 % grid.w), (j as i64 / grid.w));
            let wet = if self.streams.contains(&(x, y)) { 220.0 } else { 0.0 };
            (!b.is_nan()).then(|| m * slope(if a.is_nan() { 0.0 } else { (b - a).abs() / m }) + wet)
        })?;
        self.refine(rivers, towns, pair, &way, &from, &to)
    }

    /// The road along the coarse `way`, on the ground as it is drawn.
    fn refine(
        &self,
        rivers: &[RiverSegment],
        towns: &[Settlement],
        pair: [usize; 2],
        way: &[DVec2],
        from: &[(usize, DVec2)],
        to: &[(usize, DVec2)],
    ) -> Option<(Road, [usize; 2])> {
        const FREE: u8 = 1;
        const STREAM: u8 = 2;
        const BLOCKED: u8 = 4;
        let ends = || from.iter().chain(to).map(|e| e.1);
        let all = || way.iter().copied().chain(ends());
        let lo = all().fold(DVec2::INFINITY, DVec2::min) - CORRIDOR_M - FINE_M;
        let hi = all().fold(DVec2::NEG_INFINITY, DVec2::max) + CORRIDOR_M + FINE_M;
        let size = ((hi - lo) / FINE_M).ceil();
        let grid = Grid { corner: lo, step: FINE_M, w: size.x as i64, h: size.y as i64 };
        let mut state = vec![0_u8; (grid.w * grid.h) as usize];
        for w in way.windows(2) {
            let n = (w[0].distance(w[1]) / 60.0).ceil() as u32;
            for k in 0..=n {
                grid.disc(w[0].lerp(w[1], f64::from(k) / f64::from(n)), CORRIDOR_M, |i| state[i] |= FREE);
            }
        }
        for e in ends() {
            grid.disc(e, CORRIDOR_M, |i| state[i] |= FREE);
        }
        let land = Land::within(self.world, self.cell_m, rivers, lo, hi);
        for c in &land.streams {
            if c.hw < settlement::MIN_STREAM_HALF_M {
                continue;
            }
            let mark = if c.hw < settlement::MAX_BRIDGE_HALF_M { STREAM } else { BLOCKED };
            grid.disc(c.p, c.hw + settlement::BANK_M, |i| state[i] |= mark);
        }
        for p in towns.iter().flat_map(Settlement::parcels) {
            let r = p.rect.half.length() + 6.0;
            if p.rect.c.cmpge(lo - r).all() && p.rect.c.cmple(hi + r).all() {
                grid.disc(p.rect.c, r, |i| {
                    if p.rect.distance(grid.middle(i)) < 6.0 {
                        state[i] |= BLOCKED;
                    }
                });
            }
        }
        for e in ends() {
            grid.disc(e, FINE_M * 1.6, |i| state[i] = (state[i] & !BLOCKED) | FREE);
        }
        // Heights and shores are asked for only where the search comes by.
        let mut ground = vec![f32::NAN; state.len()];
        let mut height = |i: usize| {
            if ground[i].is_nan() {
                let p = grid.middle(i);
                ground[i] = if land.freeboard(p) > settlement::SHORE_M { land.height(p) as f32 } else { f32::INFINITY };
            }
            f64::from(ground[i])
        };
        let cells = |ends: &[(usize, DVec2)]| ends.iter().filter_map(|e| grid.cell(e.1)).collect::<Vec<_>>();
        let fine = grid.search(&cells(from), &cells(to), |i, j, m| {
            if state[j] & FREE == 0 || state[j] & BLOCKED != 0 {
                return None;
            }
            let (a, b) = (height(i), height(j));
            let wet = if state[j] & STREAM != 0 { 7.0 } else { 1.0 };
            b.is_finite().then(|| m * wet * slope(if a.is_finite() { (b - a).abs() / m } else { 0.0 }))
        })?;
        let nearest = |ends: &[(usize, DVec2)], p: DVec2| {
            *ends.iter().min_by(|a, b| a.1.distance(p).total_cmp(&b.1.distance(p))).expect("a way has ends")
        };
        let (a, b) = (nearest(from, fine[0]), nearest(to, fine[fine.len() - 1]));
        let line = ease(&fine, a.1, b.1);
        Some((span(&land, &line, pair), [a.0, b.0]))
    }
}

fn slope(grade: f64) -> f64 {
    1.0 + (grade / EASY_GRADE).powi(2).min(40.0)
}

/// Takes the grid's corners out of a way, keeping its ends.
fn ease(way: &[DVec2], a: DVec2, b: DVec2) -> Vec<DVec2> {
    let mut p = way.to_vec();
    p[0] = a;
    let last = p.len() - 1;
    p[last] = b;
    for _ in 0..6 {
        let q = p.clone();
        for i in 1..last {
            p[i] = (q[i - 1] + q[i] * 2.0 + q[i + 1]) * 0.25;
        }
    }
    p
}

/// The road along `line`, with a bridge square across wherever it comes over a stream.
fn span(land: &Land, line: &[DVec2], towns: [usize; 2]) -> Road {
    let mut road = Road { way: Way::Lane, towns, points: Vec::new(), over: Vec::new(), gates: Vec::new() };
    let mut put = |p: DVec2, over: bool| {
        road.points.push(p);
        road.over.push(over);
    };
    // The step on which each stream's middle is crossed.
    let crossed = |a: DVec2, b: DVec2| {
        // (A rill is only stepped over.)
        let near = land.streams.iter().filter(|c| c.hw >= settlement::MIN_STREAM_HALF_M && c.p.distance(a) < FINE_M * 1.5);
        let near = near.min_by(|x, y| x.p.distance(a.lerp(b, 0.5)).total_cmp(&y.p.distance(a.lerp(b, 0.5))))?;
        let n = near.dir.perp();
        (n.dot(a - near.p) * n.dot(b - near.p) <= 0.0).then_some(*near)
    };
    let mut i = 0;
    while i < line.len() {
        let hit = (i + 1 < line.len()).then(|| crossed(line[i], line[i + 1])).flatten();
        let Some(c) = hit else {
            put(line[i], false);
            i += 1;
            continue;
        };
        let over = -c.side(line[i]);
        let reach = c.hw + settlement::BANK_M * 0.6;
        let (a, b) = (c.p - over * reach, c.p + over * reach);
        put(a, false);
        put(b, true);
        // On from the first point well past the far end.
        i += 1;
        while i < line.len() && (line[i] - b).dot(over) < 4.0 && line[i].distance(b) < 60.0 {
            i += 1;
        }
    }
    // What lay on the near bank between the last point and the bridge doubles back: drop it.
    let mut k = 1;
    while k + 1 < road.points.len() {
        let starts_bridge = road.over.get(k + 1).copied().unwrap_or(false);
        let back = (road.points[k] - road.points[k - 1]).dot(road.points[k + 1] - road.points[k]) < 0.0;
        if starts_bridge && back && !road.over[k - 1] && k > 1 {
            road.points.remove(k - 1);
            road.over.remove(k - 1);
            k -= 1;
        } else {
            k += 1;
        }
    }
    road
}

/// Square cells for a search.
struct Grid {
    corner: DVec2,
    step: f64,
    w: i64,
    h: i64,
}

impl Grid {
    fn cell(&self, p: DVec2) -> Option<usize> {
        let q = ((p - self.corner) / self.step).floor();
        let (x, y) = (q.x as i64, q.y as i64);
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then(|| (y * self.w + x) as usize)
    }

    fn middle(&self, i: usize) -> DVec2 {
        let i = i as i64;
        self.corner + DVec2::new((i % self.w) as f64 + 0.5, (i / self.w) as f64 + 0.5) * self.step
    }

    fn disc(&self, at: DVec2, r: f64, mut f: impl FnMut(usize)) {
        let (lo, hi) = ((at - r - self.corner) / self.step, (at + r - self.corner) / self.step);
        for y in (lo.y as i64).max(0)..=(hi.y as i64).min(self.h - 1) {
            for x in (lo.x as i64).max(0)..=(hi.x as i64).min(self.w - 1) {
                let i = (y * self.w + x) as usize;
                if self.middle(i).distance(at) < r {
                    f(i);
                }
            }
        }
    }

    /// The cheapest way from any of `from` to any of `to`, as the middles of its cells. `cost`
    /// is what a move of so many metres costs, at least a metre's worth each, or none if barred.
    fn search(&self, from: &[usize], to: &[usize], mut cost: impl FnMut(usize, usize, f64) -> Option<f64>) -> Option<Vec<DVec2>> {
        // Eight neighbours and the knight's moves between them, for sixteen headings.
        const MOVES: [(i64, i64); 16] = [
            (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1),
            (2, 1), (1, 2), (-1, 2), (-2, 1), (-2, -1), (-1, -2), (1, -2), (2, -1),
        ];
        let ends: Vec<DVec2> = to.iter().map(|i| self.middle(*i)).collect();
        let left = |i: usize| ends.iter().map(|e| e.distance(self.middle(i))).fold(f64::INFINITY, f64::min);
        let n = (self.w * self.h) as usize;
        let mut best = vec![f64::INFINITY; n];
        let mut back = vec![u32::MAX; n];
        let mut done = vec![false; n];
        let mut open = BinaryHeap::new();
        for i in from {
            best[*i] = 0.0;
            open.push(Reverse((left(*i).to_bits(), *i)));
        }
        while let Some(Reverse((_, i))) = open.pop() {
            if std::mem::replace(&mut done[i], true) {
                continue;
            }
            if to.contains(&i) {
                let mut way = vec![self.middle(i)];
                let mut k = i;
                while back[k] != u32::MAX {
                    k = back[k] as usize;
                    way.push(self.middle(k));
                }
                way.reverse();
                return (way.len() > 2).then_some(way);
            }
            let (x, y) = (i as i64 % self.w, i as i64 / self.w);
            for (dx, dy) in MOVES {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= self.w || ny >= self.h {
                    continue;
                }
                let j = (ny * self.w + nx) as usize;
                if done[j] {
                    continue;
                }
                let Some(c) = cost(i, j, ((dx * dx + dy * dy) as f64).sqrt() * self.step) else { continue };
                if best[i] + c < best[j] {
                    best[j] = best[i] + c;
                    back[j] = i as u32;
                    open.push(Reverse(((best[j] + left(j)).to_bits(), j)));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::ScaleConfig;
    use super::super::river_sdf::extract_river_network;
    use super::super::settlement::tests::towns_of;
    use super::*;

    #[test]
    fn roads_join_the_villages_over_dry_ground() {
        let scale = ScaleConfig::default();
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let (segs, ..) = extract_river_network(&world, &scale, 65_536);
        let mut towns = towns_of(&world, &scale, &segs);
        let roads = plan(&world, scale.cell_m, &segs, &mut towns);
        for st in &mut towns {
            st.show_ways_out(true);
            st.settle();
        }
        assert!(!roads.is_empty(), "no roads between {} settlements", towns.len());
        for r in &roads {
            let land = Land::within(&world, scale.cell_m, &segs, DVec2::NEG_INFINITY, DVec2::INFINITY);
            let steps = || r.points.windows(2).zip(&r.over[1..]);
            let wet = steps().filter(|(w, over)| !**over && {
                let p = w[0].lerp(w[1], 0.5);
                land.freeboard(p) < 0.0 || land.streams.iter().any(|c| c.hw >= settlement::MIN_STREAM_HALF_M && c.edge(p) < 0.0)
            });
            let wet = wet.count();
            assert!(wet * 100 <= r.points.len(), "{:?}: {wet} of {} steps in water", r.towns, r.points.len());
            assert!(steps().all(|(w, _)| w[0].distance(w[1]) < 90.0), "{:?} jumps", r.towns);
            for (k, e) in [(0, r.points[0]), (1, r.points[r.points.len() - 1])] {
                let st = &towns[r.towns[k]];
                assert!(st.streets().iter().any(|s| s.points[s.walked()].distance(e) < 1.0), "ends at no street");
            }
        }
    }
}
