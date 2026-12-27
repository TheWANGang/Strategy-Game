//! Roads between settlements, for people to walk from one region to another (ADR 0037).
//!
//! A road leaves from the end of one village's street and comes in at the end of another's. It
//! is found twice: over the map's cells first, then on a fine grid along that way, against the
//! shores, streams and fields as they are drawn. It takes the easiest slopes and few streams,
//! and bridges those it meets square across. Settlements that land connects are joined
//! shortest way first, so there is a way from each to every other in reach.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use glam::{DVec2, I64Vec2};

use crate::world::World;

use super::river_sdf::RiverSegment;
use super::settlement::{self, Change, Channel, House, Land, Plot, Settlement};

/// Fine grid (m), and how far either side of the coarse way it looks: further where the first
/// leaves no way through, as between two villages with their fields all round them.
const FINE_M: f64 = 14.0;
const CORRIDORS_M: [f64; 2] = [190.0, 550.0];
/// The slope at which a metre of road costs twice what it does on the level.
const EASY_GRADE: f64 = 0.09;
/// Half the width of a cart road (m), so that two carts can pass. `CART_ROAD_HALF_M` in deco.wgsl.
#[cfg(test)]
pub const CART_ROAD_HALF_M: f64 = 4.6;
/// The same of a great road. `GREAT_ROAD_HALF_M` in deco.wgsl.
#[cfg(test)]
pub const GREAT_ROAD_HALF_M: f64 = 5.6;
/// Steps to one stretch: what is looked at, and drawn, together.
const STRETCH: usize = 16;

/// What a step of a road is made of. The numbers are what deco.wgsl knows them by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Made {
    Track = 0,
    Cart = 1,
    Great = 2,
}

impl Made {
    /// The best first.
    pub const ALL: [Made; 3] = [Made::Great, Made::Cart, Made::Track];
}

#[cfg_attr(test, derive(PartialEq))]
pub struct Road {
    /// The settlements it joins, in the order of its points.
    pub towns: [usize; 2],
    pub points: Vec<DVec2>,
    /// Set where the step to a point is a bridge.
    over: Vec<bool>,
    /// The steps up to this point are a cart road, and the others a track.
    made: usize,
    /// The steps up to this one are a great road, whatever they were before.
    great: usize,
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
        let mut road = Self { towns, over: vec![false; points.len()], points, bridges: Vec::new(), shades: Vec::new(), made: 0, great: 0 };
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

    /// Makes so great a share of it into a cart road, from its start. Returns where that changed it.
    pub(super) fn make_cart_road(&mut self, share: f64) -> Option<Change> {
        let steps = self.steps(share);
        let was = std::mem::replace(&mut self.made, steps);
        self.change_between(was, self.made)
    }

    /// The same for a great road, which takes the place of a track or a cart road.
    pub(super) fn make_great_road(&mut self, share: f64) -> Option<Change> {
        let steps = self.steps(share);
        let was = std::mem::replace(&mut self.great, steps);
        self.change_between(was, self.great)
    }

    /// The ground between two of its steps, with the stretches they lie in.
    fn change_between(&self, a: usize, b: usize) -> Option<Change> {
        let (from, to) = (a.min(b).saturating_sub(STRETCH), (a.max(b) + STRETCH).min(self.points.len() - 1));
        (a != b).then(|| Change::along(&self.points[from..=to])).flatten()
    }

    fn steps(&self, share: f64) -> usize {
        ((self.points.len() - 1) as f64 * share.clamp(0.0, 1.0)) as usize
    }

    /// Whether carts can go the whole way.
    pub fn is_cart_road(&self) -> bool {
        self.made + 1 == self.points.len()
    }

    /// The trodden steps of each stretch within `reach_m` of `at`, `every` steps drawn as one:
    /// those that are `made` so.
    pub fn worn(&self, at: DVec2, reach_m: f64, every: usize, made: Made) -> impl Iterator<Item = Vec<(DVec2, DVec2)>> + '_ {
        let every = every.clamp(1, STRETCH);
        (0..self.points.len().div_ceil(STRETCH)).filter_map(move |k| {
            let (from, to) = (k * STRETCH, ((k + 1) * STRETCH).min(self.points.len() - 1));
            let (from, to) = match made {
                Made::Great => (from, to.min(self.great)),
                Made::Cart => (from.max(self.great), to.min(self.made)),
                Made::Track => (from.max(self.great).max(self.made), to),
            };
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
        let Some((road, streets)) = map.road(towns, [a, b]) else { continue };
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
    /// All the streams as they are drawn, and whether one runs through a cell.
    channels: Vec<Channel>,
    streams: Vec<bool>,
}

impl<'a> Map<'a> {
    pub(super) fn new(world: &'a World, cell_m: f64, rivers: &[RiverSegment]) -> Self {
        let t = &world.terrain;
        let height = (0..t.width * t.height)
            .map(|i| if settlement::open_water(t, i) { f32::NAN } else { t.elevation_m[i] })
            .collect();
        let size = DVec2::new(t.width as f64, t.height as f64);
        let channels: Vec<Channel> = settlement::channel_points(rivers).collect();
        let mut streams = vec![false; t.width * t.height];
        for c in &channels {
            let c = (c.p / cell_m).floor();
            if c.cmpge(DVec2::ZERO).all() && c.cmplt(size).all() {
                streams[c.y as usize * t.width + c.x as usize] = true;
            }
        }
        Self { world, cell_m, size, height, channels, streams }
    }

    /// The road between two villages, and the street of each that it leaves by.
    pub(super) fn road(&self, towns: &[Settlement], pair: [usize; 2]) -> Option<(Road, [usize; 2])> {
        let [from, to] = pair.map(|k| towns[k].road_ends());
        let grid = Grid { corner: DVec2::ZERO, step: self.cell_m, w: self.size.x as i64, h: self.size.y as i64 };
        let cells = |ends: &[(usize, DVec2)]| ends.iter().filter_map(|e| grid.cell(e.1)).collect::<Vec<_>>();
        let way = grid.search(&cells(&from), &cells(&to), |i, j, m| {
            let (a, b) = (f64::from(self.height[i]), f64::from(self.height[j]));
            let wet = if self.streams[j] { 220.0 } else { 0.0 };
            (!b.is_nan()).then(|| m * slope(if a.is_nan() { 0.0 } else { (b - a).abs() / m }) + wet)
        })?;
        CORRIDORS_M.into_iter().find_map(|m| self.refine(towns, pair, &way, [&from, &to], m))
    }

    /// The road along the coarse `way`, on the ground as it is drawn.
    fn refine(
        &self,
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
        let land = Land::among(self.world, self.cell_m, &self.channels, lo, hi);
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
                ground[i] = land.dry_height(grid.middle(i)).map_or(f32::INFINITY, |h| h as f32);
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
    let mut road = Road { towns, points: Vec::new(), over: Vec::new(), made: 0, great: 0, bridges: Vec::new(), shades: Vec::new() };
    let mut put = |p: DVec2, over: bool| {
        road.points.push(p);
        road.over.push(over);
    };
    // The streams by squares as wide as one is looked for from a point. (A rill is only stepped over.)
    const NEAR_M: f64 = FINE_M * 1.5;
    let square = |p: DVec2| (p / NEAR_M).floor().as_i64vec2();
    let by_line: HashSet<_> = line.iter().map(|p| square(*p)).collect();
    let round = |s: I64Vec2| (-1..=1).flat_map(move |y| (-1..=1).map(move |x| s + I64Vec2::new(x, y)));
    let mut squares: HashMap<I64Vec2, Vec<usize>> = by_line.into_iter().flat_map(round).map(|s| (s, Vec::new())).collect();
    for (k, c) in land.streams.iter().enumerate().filter(|(_, c)| c.hw >= settlement::MIN_STREAM_HALF_M) {
        if let Some(s) = squares.get_mut(&square(c.p)) {
            s.push(k);
        }
    }
    // The step on which each stream's middle is crossed.
    let crossed = |a: DVec2, b: DVec2| {
        let mid = a.lerp(b, 0.5);
        let near = round(square(a)).filter_map(|s| squares.get(&s)).flatten().map(|k| (*k, &land.streams[*k]));
        let near = near.filter(|(_, c)| c.p.distance(a) < NEAR_M).map(|(k, c)| (c.p.distance(mid), k, c));
        // Of two as near, the first of the streams.
        let (.., near) = near.min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)))?;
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
    /// is what a move of so many metres costs, at least a metre's worth each, or none if the cell
    /// it goes to is barred.
    fn search(&self, from: &[usize], to: &[usize], mut cost: impl FnMut(usize, usize, f64) -> Option<f64>) -> Option<Vec<DVec2>> {
        // Eight neighbours and the knight's moves between them, for sixteen headings.
        const MOVES: [(i64, i64); 16] = [
            (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1),
            (2, 1), (1, 2), (-1, 2), (-2, 1), (-2, -1), (-1, -2), (1, -2), (2, -1),
        ];
        let round = |i: usize| {
            let (x, y) = (i as i64 % self.w, i as i64 / self.w);
            let on = move |(dx, dy): (i64, i64)| (x + dx, y + dy, ((dx * dx + dy * dy) as f64).sqrt() * self.step);
            let within = MOVES.into_iter().map(on).filter(|(x, y, _)| (0..self.w).contains(x) && (0..self.h).contains(y));
            within.map(|(x, y, m)| ((y * self.w + x) as usize, m))
        };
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
        // The cells that lead to `to`, found one for each that is reached, until the two meet. If
        // they run out there is no way, however far there is to go on this side.
        let mut leads = vec![false; n];
        let mut behind: VecDeque<usize> = VecDeque::new();
        for i in to {
            if !std::mem::replace(&mut leads[*i], true) && cost(*i, *i, self.step).is_some() {
                behind.push_back(*i);
            }
        }
        let mut met = false;
        while let Some(Reverse((_, i))) = open.pop() {
            if std::mem::replace(&mut done[i], true) {
                continue;
            }
            if !met {
                let k = behind.pop_front()?;
                for (j, m) in round(k) {
                    met |= best[j].is_finite();
                    if !leads[j] && cost(k, j, m).is_some() {
                        leads[j] = true;
                        behind.push_back(j);
                    }
                }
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
            for (j, m) in round(i) {
                if done[j] {
                    continue;
                }
                let Some(c) = cost(i, j, m) else { continue };
                if best[i] + c < best[j] {
                    met |= leads[j];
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
    fn a_way_is_found_just_where_there_is_one() {
        let grid = Grid { corner: DVec2::ZERO, step: 1.0, w: 24, h: 24 };
        let mut found = 0;
        for seed in 0..200 {
            let barred: Vec<bool> = (0..24 * 24).map(|i| settlement::hash_at(DVec2::new(f64::from(i), f64::from(seed))) % 100 < 62).collect();
            // All that can be reached, step by step.
            let mut reached = vec![false; barred.len()];
            let mut next = vec![0_usize];
            while let Some(i) = next.pop() {
                for j in 0..barred.len() {
                    let (dx, dy) = ((i % 24).abs_diff(j % 24), (i / 24).abs_diff(j / 24));
                    let is_move = dx.max(dy) == 1 || (dx.min(dy), dx.max(dy)) == (1, 2);
                    if is_move && !barred[j] && !std::mem::replace(&mut reached[j], true) {
                        next.push(j);
                    }
                }
            }
            let end = 24 * 24 - 1;
            let way = grid.search(&[0], &[end], |_, j, m| (!barred[j]).then_some(m));
            assert_eq!(way.is_some(), reached[end], "seed {seed}");
            found += u32::from(way.is_some());
        }
        assert!((20..180).contains(&found), "{found} of 200 have a way");
    }

    #[test]
    fn each_step_is_made_of_one_thing() {
        let points: Vec<DVec2> = (0..41).map(|k| DVec2::new(f64::from(k) * 14.0, 0.0)).collect();
        let mut road = Road::again(&RoadPlan::along(&points), [0, 1]);
        for (cart, great, want) in [(0.0, 0.0, [0, 0, 40]), (0.5, 0.0, [0, 20, 20]), (0.0, 0.5, [20, 0, 20]), (1.0, 0.25, [10, 30, 0]), (1.0, 1.0, [40, 0, 0])] {
            road.make_cart_road(cart);
            road.make_great_road(great);
            let steps = Made::ALL.map(|made| road.worn(DVec2::ZERO, 1e4, 1, made).flatten().count());
            assert_eq!(steps, want, "{cart} and {great}");
        }
    }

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
