//! Roads between settlements, for people to walk from one region to another (ADR 0037).
//!
//! A road leaves from the end of one village's street and comes in at the end of another's. It
//! is found twice: over the map's cells first, then on a fine grid along that way, against the
//! shores, streams and fields as they are drawn. It takes the easiest slopes and few streams,
//! and bridges those it meets square across. Settlements that land connects are joined
//! shortest way first, so there is a way from each to every other in reach.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};

use glam::DVec2;

use crate::world::World;

use super::river_sdf::RiverSegment;
use super::settlement::{self, House, Land, Plot, Settlement};

/// Fine grid (m), and how far either side of the coarse way it looks: further where the first
/// leaves no way through, as between two villages with their fields all round them.
const FINE_M: f64 = 14.0;
const CORRIDORS_M: [f64; 2] = [190.0, 550.0];
/// The slope at which a metre of road costs twice what it does on the level.
const EASY_GRADE: f64 = 0.09;
/// Half the width of a cart road (m), so that two carts can pass. `CART_ROAD_HALF_M` in deco.wgsl.
#[cfg(test)]
pub const CART_ROAD_HALF_M: f64 = 4.6;
/// Steps to one stretch: what is looked at, and drawn, together.
const STRETCH: usize = 16;

#[cfg_attr(test, derive(PartialEq))]
pub struct Road {
    /// The settlements it joins, in the order of its points.
    pub towns: [usize; 2],
    pub points: Vec<DVec2>,
    /// Set where the step to a point is a bridge.
    over: Vec<bool>,
    /// The steps up to this point are a cart road, and the others a track.
    made: usize,
    pub bridges: Vec<House>,
    shades: Vec<Plot>,
}

/// All it takes to lay a road again.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RoadPlan {
    points: Vec<[f64; 2]>,
    /// The points that a bridge comes to.
    bridges: Vec<usize>,
    /// The streets it joins, in the first settlement and the second.
    streets: [usize; 2],
}

impl RoadPlan {
    /// A road of which only this is known. It joins no streets, so another is looked for.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn along(points: &[DVec2]) -> Self {
        Self { points: points.iter().map(|p| p.to_array()).collect(), bridges: Vec::new(), streets: [usize::MAX; 2] }
    }

    /// Whether it still goes from the end of its street in one settlement to that in the other.
    pub(super) fn joins(&self, towns: [&Settlement; 2]) -> bool {
        let ends = [self.points.first(), self.points.last()];
        (0..2).all(|k| {
            let meets = |(street, at): (usize, DVec2)| street == self.streets[k] && ends[k].is_some_and(|p| DVec2::from_array(*p).distance(at) < 1.0);
            towns[k].road_ends().into_iter().any(meets)
        })
    }

    pub(super) fn streets(&self) -> [usize; 2] {
        self.streets
    }
}

impl Road {
    pub(super) fn plan(&self, streets: [usize; 2]) -> RoadPlan {
        let bridges = (0..self.over.len()).filter(|k| self.over[*k]).collect();
        RoadPlan { points: self.points.iter().map(|p| p.to_array()).collect(), bridges, streets }
    }

    /// The road that was laid so between `towns`.
    pub(super) fn again(plan: &RoadPlan, towns: [usize; 2]) -> Self {
        let points: Vec<DVec2> = plan.points.iter().copied().map(DVec2::from_array).collect();
        let mut road = Self { towns, over: vec![false; points.len()], points, bridges: Vec::new(), shades: Vec::new(), made: 0 };
        for k in plan.bridges.iter().copied().filter(|k| (1..road.points.len()).contains(k)) {
            let (a, b) = (road.points[k - 1], road.points[k]);
            let (house, shade) = settlement::road_bridge(a, b, settlement::hash_at(a));
            road.over[k] = true;
            road.bridges.push(house);
            road.shades.push(shade);
        }
        road
    }

    pub fn length(&self) -> f64 {
        self.points.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    /// Makes so great a share of it into a cart road, from its start.
    pub fn make_cart_road(&mut self, share: f64) {
        self.made = ((self.points.len() - 1) as f64 * share.clamp(0.0, 1.0)) as usize;
    }

    /// Whether carts can go the whole way.
    pub fn is_cart_road(&self) -> bool {
        self.made + 1 == self.points.len()
    }

    /// The trodden steps of each stretch within `reach_m` of `at`, `every` steps drawn as one:
    /// those that are `made` for carts, or the others.
    pub fn worn(&self, at: DVec2, reach_m: f64, every: usize, made: bool) -> impl Iterator<Item = Vec<(DVec2, DVec2)>> + '_ {
        let every = every.clamp(1, STRETCH);
        (0..self.points.len().div_ceil(STRETCH)).filter_map(move |k| {
            let (from, to) = (k * STRETCH, ((k + 1) * STRETCH).min(self.points.len() - 1));
            let (from, to) = if made { (from, to.min(self.made)) } else { (from.max(self.made), to) };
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

    pub fn shades(&self) -> &[Plot] {
        &self.shades
    }
}

/// What was laid: each road's ends, length, bridges and middle.
pub fn summary(roads: &[Road]) -> String {
    let one = |r: &Road| {
        let m = r.points[r.points.len() / 2];
        let b: Vec<String> = r.bridges.iter().map(|b| format!("{:.0},{:.0}", b.pos.x, b.pos.y)).collect();
        format!("{:?} {:.1} km past {:.0},{:.0}, bridges [{}]", r.towns, r.length() / 1e3, m.x, m.y, b.join(" "))
    };
    roads.iter().map(one).collect::<Vec<_>>().join("; ")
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
    roads
}

/// The map's cells, by what they cost to cross.
pub(super) struct Map<'a> {
    world: &'a World,
    cell_m: f64,
    size: DVec2,
    /// Height (m); NaN where no road can go.
    height: Vec<f32>,
    streams: HashSet<(i64, i64)>,
}

impl<'a> Map<'a> {
    pub(super) fn new(world: &'a World, cell_m: f64, rivers: &[RiverSegment]) -> Self {
        let t = &world.terrain;
        let height = (0..t.width * t.height)
            .map(|i| if settlement::open_water(t, i) { f32::NAN } else { t.elevation_m[i] })
            .collect();
        let size = DVec2::new(t.width as f64, t.height as f64);
        Self { world, cell_m, size, height, streams: settlement::channel_cells(rivers, cell_m) }
    }

    /// The road between two villages, and the street of each that it leaves by.
    pub(super) fn road(&self, rivers: &[RiverSegment], towns: &[Settlement], pair: [usize; 2]) -> Option<(Road, [usize; 2])> {
        let [from, to] = pair.map(|k| towns[k].road_ends());
        let grid = Grid { corner: DVec2::ZERO, step: self.cell_m, w: self.size.x as i64, h: self.size.y as i64 };
        let cells = |ends: &[(usize, DVec2)]| ends.iter().filter_map(|e| grid.cell(e.1)).collect::<Vec<_>>();
        let way = grid.search(&cells(&from), &cells(&to), |i, j, m| {
            let (a, b) = (f64::from(self.height[i]), f64::from(self.height[j]));
            let (x, y) = ((j as i64 % grid.w), (j as i64 / grid.w));
            let wet = if self.streams.contains(&(x, y)) { 220.0 } else { 0.0 };
            (!b.is_nan()).then(|| m * slope(if a.is_nan() { 0.0 } else { (b - a).abs() / m }) + wet)
        })?;
        CORRIDORS_M.into_iter().find_map(|m| self.refine(rivers, towns, pair, &way, [&from, &to], m))
    }

    /// The road along the coarse `way`, on the ground as it is drawn.
    fn refine(
        &self,
        rivers: &[RiverSegment],
        towns: &[Settlement],
        pair: [usize; 2],
        way: &[DVec2],
        [from, to]: [&[(usize, DVec2)]; 2],
        corridor_m: f64,
    ) -> Option<(Road, [usize; 2])> {
        const FREE: u8 = 1;
        const STREAM: u8 = 2;
        const BLOCKED: u8 = 4;
        let ends = || from.iter().chain(to).map(|e| e.1);
        let all = || way.iter().copied().chain(ends());
        let lo = all().fold(DVec2::INFINITY, DVec2::min) - corridor_m - FINE_M;
        let hi = all().fold(DVec2::NEG_INFINITY, DVec2::max) + corridor_m + FINE_M;
        let size = ((hi - lo) / FINE_M).ceil();
        let grid = Grid { corner: lo, step: FINE_M, w: size.x as i64, h: size.y as i64 };
        let mut state = vec![0_u8; (grid.w * grid.h) as usize];
        for w in way.windows(2) {
            let n = (w[0].distance(w[1]) / 60.0).ceil() as u32;
            for k in 0..=n {
                grid.disc(w[0].lerp(w[1], f64::from(k) / f64::from(n)), corridor_m, |i| state[i] |= FREE);
            }
        }
        for e in ends() {
            grid.disc(e, corridor_m, |i| state[i] |= FREE);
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
                    if p.distance(grid.middle(i)) < 6.0 {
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
    let mut road = Road { towns, points: Vec::new(), over: Vec::new(), made: 0, bridges: Vec::new(), shades: Vec::new() };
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
        let (house, shade) = settlement::road_bridge(a, b, settlement::hash_at(a));
        road.bridges.push(house);
        road.shades.push(shade);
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
