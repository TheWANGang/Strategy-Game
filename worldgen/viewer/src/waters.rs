//! Where boats can go: one network over all the water there is. Seas, lakes and rivers are read into
//! the same places, and those a boat can pass between are linked. All that is linked is one body,
//! whatever it is called on a map. Which rivers carry a boat is for waterways.rs to say, whose map
//! goes by this network too, so that it never shows a way that no boat finds.
//!
//! The way over it ([`Waters::lane`]) keeps to the coast, as the boats of this age do (ADR 0020, 0045).
//! Boats carry goods along it from dock to dock (`sim::town::lanes`).
//!
//! From `waters.rs` of the canals branch, without the canals.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use glam::DVec2;

use crate::cdlod::river_sdf::{RiverSegment, drawn_at};
use crate::world::World;

/// No boat goes further from land than this (m), so it can cross twice as much.
const MOST_OFF_M: f32 = 2_000.0;
/// From here on (m) a boat would rather be nearer the shore, and goes this many times as far for it.
const OFF_M: f32 = 500.0;
const OFF_COSTS: f64 = 1.5;
/// Close in are shallows and surf, and rivers wind.
const SHALLOWS_M: f32 = 100.0;
const SHALLOWS_COST: f64 = 1.25;
/// A course is cut straight for no more than this (m), so that it still follows the coast, and has
/// a point every so many metres.
const CUT_M: f64 = 1_200.0;
const POINT_M: f64 = 15.0;
/// It keeps so far off the land (m) where there is room for that.
const OFFING_M: f64 = 35.0;
/// How often its bends are eased: some 80 m to either side.
const EASED: usize = 60;
/// Places along a river are no further apart than this (m), so that the way between is as it is drawn.
const STEP_M: f64 = 22.0;

/// A place in the water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: DVec2,
    /// To the nearest bank or shore (m).
    pub room_m: f32,
    /// In a lake or the sea, not a river.
    pub open: bool,
    /// Boats can get to all places of the same body, and to no others.
    pub body: u32,
}

/// The way from one place to another.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub line: Vec<DVec2>,
    pub metres: f64,
}

pub struct Waters {
    cell_m: f64,
    /// Those of lakes and the sea come first, by cell.
    places: Vec<Place>,
    links: Vec<Vec<u32>>,
    /// How many places each body has, by its name.
    sizes: HashMap<u32, u32>,
    /// By cell of the map.
    cells: HashMap<(i64, i64), Vec<u32>>,
    /// The place at each end of each segment, if it carries boats.
    ends: Vec<Option<[u32; 2]>>,
}

impl Waters {
    /// `carries` says which of the segments boats can use.
    pub fn new(world: &World, cell_m: f64, segments: &[RiverSegment], carries: &[bool]) -> Self {
        let mut out = Self { cell_m, places: Vec::new(), links: Vec::new(), sizes: HashMap::new(), cells: HashMap::new(), ends: vec![None; segments.len()] };
        out.add_open(world);
        out.add_rivers(segments, carries);
        out.name_bodies();
        out
    }

    /// Lakes and seas: a place to a cell. Boats pass only by cells with water on all sides: in
    /// narrows of one cell or two the ground is as often drawn as a sandbank.
    fn add_open(&mut self, world: &World) {
        let t = &world.terrain;
        let (w, h) = (t.width as i64, t.height as i64);
        let off = off_shore(world);
        let mut own = vec![None; off.len()];
        for (i, far) in off.iter().enumerate().filter(|(i, _)| !t.is_land(*i)) {
            let at = (DVec2::new((i % t.width) as f64, (i / t.width) as f64) + 0.5) * self.cell_m;
            // Where there is no land at all everything is far off.
            let far = far.map_or(f32::MAX, |n| (n as f32 + 0.5) * self.cell_m as f32);
            own[i] = Some(self.put(at, far, true));
        }
        let there = |x: i64, y: i64| if x >= 0 && y >= 0 && x < w && y < h { own[(y * w + x) as usize] } else { None };
        let is_wide = |x: i64, y: i64| (-1..=1).all(|dy| (-1..=1).all(|dx| there(x + dx, y + dy).is_some()));
        for y in 0..h {
            for x in 0..w {
                let Some(a) = there(x, y) else { continue };
                let wide = is_wide(x, y);
                for (dx, dy) in [(1, 0), (1, 1), (0, 1), (-1, 1)] {
                    // Not across a corner of the land.
                    let is_clear = dx * dy == 0 || there(x + dx, y).is_some() && there(x, y + dy).is_some();
                    if let Some(b) = there(x + dx, y + dy).filter(|_| is_clear && (wide || is_wide(x + dx, y + dy))) {
                        self.link(a, b);
                    }
                }
            }
        }
    }

    fn add_rivers(&mut self, segments: &[RiverSegment], carries: &[bool]) {
        let key = |p: [f32; 2]| p.map(f32::to_bits);
        let starts: HashMap<_, _> = segments.iter().enumerate().map(|(i, s)| (key(s.p0), i)).collect();
        let mouths: std::collections::HashSet<_> = segments.iter().map(|s| key(s.p1)).collect();
        let mut at: HashMap<[u32; 2], u32> = HashMap::new();
        for (i, s) in segments.iter().enumerate().filter(|(i, _)| carries[*i]) {
            let mix = |v: [f32; 2], f: f32| v[0] + (v[1] - v[0]) * f;
            let long = f64::from((s.p0[0] - s.p1[0]).hypot(s.p0[1] - s.p1[1]));
            let n = (long / STEP_M).ceil().max(1.0) as usize;
            let mut ends = [0; 2];
            let mut last = None;
            for k in 0..=n {
                let f = k as f32 / n as f32;
                let mut put = || {
                    let p = drawn_at([mix([s.p0[0], s.p1[0]], f), mix([s.p0[1], s.p1[1]], f)]);
                    self.put(DVec2::new(p[0].into(), p[1].into()), mix(s.half_width_m, f), false)
                };
                let here = match k {
                    0 => *at.entry(key(s.p0)).or_insert_with(put),
                    _ if k == n => *at.entry(key(s.p1)).or_insert_with(put),
                    _ => put(),
                };
                if let Some(last) = last {
                    self.link(last, here);
                }
                last = Some(here);
                ends[usize::from(k > 0)] = here;
            }
            self.ends[i] = Some(ends);
            // Where a river begins in a lake, and where it ends in one or in the sea.
            for (p, end, is_loose) in [(s.p0, ends[0], !mouths.contains(&key(s.p0))), (s.p1, ends[1], !starts.contains_key(&key(s.p1)))] {
                if let Some(open) = self.open_by(p).filter(|_| is_loose) {
                    self.link(end, open);
                }
            }
        }
    }

    /// The nearest place of a lake or the sea in the cell of a point or one next to it.
    fn open_by(&self, p: [f32; 2]) -> Option<u32> {
        let p = DVec2::new(p[0].into(), p[1].into());
        let c = (p / self.cell_m).floor();
        let round = (-1..=1).flat_map(|y| (-1..=1).map(move |x| (c.x as i64 + x, c.y as i64 + y)));
        let all = round.filter_map(|c| self.cells.get(&c)).flatten().copied().filter(|i| self.places[*i as usize].open);
        self.nearest(p, all)
    }

    fn nearest(&self, p: DVec2, of: impl Iterator<Item = u32>) -> Option<u32> {
        let far = |i: &u32| self.places[*i as usize].at.distance_squared(p);
        of.min_by(|a, b| far(a).total_cmp(&far(b)).then(a.cmp(b)))
    }

    fn put(&mut self, at: DVec2, room_m: f32, open: bool) -> u32 {
        let i = self.places.len() as u32;
        self.places.push(Place { at, room_m, open, body: u32::MAX });
        self.links.push(Vec::new());
        let c = (at / self.cell_m).floor();
        self.cells.entry((c.x as i64, c.y as i64)).or_default().push(i);
        i
    }

    fn link(&mut self, a: u32, b: u32) {
        if a != b {
            self.links[a as usize].push(b);
            self.links[b as usize].push(a);
        }
    }

    fn name_bodies(&mut self) {
        for first in 0..self.places.len() {
            if self.places[first].body != u32::MAX {
                continue;
            }
            let body = first as u32;
            self.places[first].body = body;
            let mut left = vec![body];
            while let Some(i) = left.pop() {
                *self.sizes.entry(body).or_default() += 1;
                for &j in &self.links[i as usize] {
                    let of = &mut self.places[j as usize].body;
                    if *of == u32::MAX {
                        *of = body;
                        left.push(j);
                    }
                }
            }
        }
    }

    /// The places of lakes and seas, by cell in the order of the map.
    pub fn open(&self) -> impl Iterator<Item = &Place> {
        self.places.iter().take_while(|p| p.open)
    }

    /// The body that a segment is of, if it carries boats.
    pub fn body_of(&self, segment: usize) -> Option<u32> {
        self.ends[segment].map(|e| self.places[e[0] as usize].body)
    }

    /// How many places a body has.
    pub fn size_of(&self, body: u32) -> u32 {
        self.sizes.get(&body).copied().unwrap_or(0)
    }

    /// Everywhere in lakes and the sea that boats get to from the water by a point within
    /// `most_m`, and how far they go to it. In the order of the map.
    pub fn within(&self, from: DVec2, most_m: f64) -> Vec<(DVec2, f64)> {
        let Some(start) = self.haven_at(from, 200.0, 0.0) else { return Vec::new() };
        let mut far: HashMap<u32, f64> = HashMap::from([(start, 0.0)]);
        let mut open = BinaryHeap::from([Reverse((0_u64, start))]);
        while let Some(Reverse((bits, i))) = open.pop() {
            let here = f64::from_bits(bits);
            if here > far[&i] {
                continue;
            }
            for &j in &self.links[i as usize] {
                let to = here + self.places[i as usize].at.distance(self.places[j as usize].at);
                if to <= most_m && self.places[j as usize].room_m <= MOST_OFF_M && far.get(&j).is_none_or(|f| to < *f) {
                    far.insert(j, to);
                    open.push(Reverse((to.to_bits(), j)));
                }
            }
        }
        let mut all: Vec<(u32, f64)> = far.into_iter().filter(|(i, _)| self.places[*i as usize].open).collect();
        all.sort_by_key(|(i, _)| *i);
        all.into_iter().map(|(i, m)| (self.places[i as usize].at, m)).collect()
    }

    /// The nearest place within `far_m` with `room_m` to either side.
    pub fn haven(&self, p: DVec2, far_m: f64, room_m: f32) -> Option<Place> {
        self.haven_at(p, far_m, room_m).map(|i| self.places[i as usize])
    }

    fn haven_at(&self, p: DVec2, far_m: f64, room_m: f32) -> Option<u32> {
        let (lo, hi) = (((p - far_m) / self.cell_m).floor(), ((p + far_m) / self.cell_m).floor());
        let cells = (lo.y as i64..=hi.y as i64).flat_map(|y| (lo.x as i64..=hi.x as i64).map(move |x| (x, y)));
        let all = cells.filter_map(|c| self.cells.get(&c)).flatten().copied();
        let fits = |i: &u32| self.places[*i as usize].room_m >= room_m && self.places[*i as usize].at.distance(p) <= far_m;
        self.nearest(p, all.filter(fits))
    }

    /// Whether a boat floats there, with `room_m` to the bank of a river. A cell of a lake or the
    /// sea is all water.
    pub fn floats(&self, p: DVec2, room_m: f64) -> bool {
        let c = (p / self.cell_m).floor();
        let here = self.cells.get(&(c.x as i64, c.y as i64));
        here.is_some_and(|all| all.iter().any(|i| self.places[*i as usize].open)) || self.in_river(p, room_m)
    }

    /// Whether a place is in a river that carries boats, with `room_m` to its bank.
    pub fn in_river(&self, p: DVec2, room_m: f64) -> bool {
        let c = (p / self.cell_m).floor();
        let round = (-1..=1).flat_map(|y| (-1..=1).map(move |x| (c.x as i64 + x, c.y as i64 + y)));
        let near = round.filter_map(|c| self.cells.get(&c)).flatten().map(|i| self.places[*i as usize]);
        near.filter(|q| !q.open).any(|q| q.at.distance(p) <= f64::from(q.room_m) - room_m)
    }

    /// The same way round the land as `floats` has it, which a lane from the map's cells may lie
    /// over. Where there is no way round it keeps to the lane, as up a river too narrow to tell.
    pub fn round_land(lane: &[DVec2], floats: impl Fn(DVec2, f64) -> bool) -> Vec<DVec2> {
        /// How far apart the places looked at are, and how far off the lane (m).
        const GRID_M: f64 = 25.0;
        const ABOUT_M: f64 = 700.0;
        let (Some(first), Some(last)) = (lane.first(), lane.last()) else { return Vec::new() };
        let (lo, hi) = lane.iter().fold((*first, *first), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let lo = lo - ABOUT_M;
        let n = ((hi + ABOUT_M - lo) / GRID_M).ceil();
        let (w, h) = (n.x as i64 + 1, n.y as i64 + 1);
        let at = |i: usize| lo + DVec2::new((i as i64 % w) as f64, (i as i64 / w) as f64) * GRID_M;
        let index = |p: DVec2| { let c = ((p - lo) / GRID_M).round(); (c.y as i64 * w + c.x as i64) as usize };
        let mut on_lane = vec![false; (w * h) as usize];
        dotted(lane).iter().for_each(|p| on_lane[index(*p)] = true);
        // How many times as far a boat would go to stay clear of it. Found once for each place.
        let mut costs: Vec<Option<f64>> = vec![None; on_lane.len()];
        let cost = |i: usize| {
            let p = at(i);
            let round = |m: f64| (0..8).all(|a| floats(p + DVec2::from_angle(f64::from(a) * std::f64::consts::FRAC_PI_4) * m, 0.0));
            match (floats(p, 0.0), on_lane[i]) {
                (true, _) if round(OFFING_M) => 1.0,
                (true, _) if round(OFFING_M * 0.4) => 2.5,
                (true, _) => 5.0,
                (false, true) => 12.0,
                (false, false) => 200.0,
            }
        };
        let (start, goal) = (index(*first), index(*last));
        let mut best: HashMap<usize, (f64, usize)> = HashMap::from([(start, (0.0, start))]);
        let left = |i: usize| at(i).distance(at(goal));
        let mut open = BinaryHeap::from([Reverse((left(start).to_bits(), start))]);
        let mut done = vec![false; on_lane.len()];
        while let Some(Reverse((_, i))) = open.pop() {
            if i == goal {
                break;
            }
            if std::mem::replace(&mut done[i], true) {
                continue;
            }
            let (x, y) = (i as i64 % w, i as i64 / w);
            for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
                let (x, y) = (x + dx, y + dy);
                if x < 0 || y < 0 || x >= w || y >= h {
                    continue;
                }
                let j = (y * w + x) as usize;
                let to = best[&i].0 + at(i).distance(at(j)) * *costs[j].get_or_insert_with(|| cost(j));
                if best.get(&j).is_none_or(|b| to < b.0) {
                    best.insert(j, (to, i));
                    open.push(Reverse(((to + left(j)).to_bits(), j)));
                }
            }
        }
        let back = std::iter::successors(Some(goal), |i| best.get(i).map(|b| b.1).filter(|f| f != i));
        let mut line: Vec<DVec2> = back.map(at).collect();
        line.reverse();
        if let [a, .., b] = &mut line[..] {
            (*a, *b) = (*first, *last);
        }
        line
    }

    /// A line over the water as it is sailed: straight wherever that is over water, with its bends
    /// eased. It has a point every few metres, and the same ends, from which it goes straight on for
    /// `held` points. `floats` says where a boat floats, with so much room to the bank.
    pub fn course(line: &[DVec2], room_m: f64, held: usize, floats: impl Fn(DVec2, f64) -> bool) -> Vec<DVec2> {
        let line = dotted(line);
        let clear = |a: DVec2, b: DVec2, room_m: f64| {
            let aside = (b - a).normalize_or_zero().perp() * room_m;
            dotted(&[a, b]).iter().all(|p| [*p, *p + aside, *p - aside].iter().all(|p| floats(*p, 0.0)))
        };
        let last = line.len().saturating_sub(1);
        let most = (CUT_M / POINT_M) as usize;
        let mut at = held.min(last);
        let mut cut: Vec<DVec2> = line[..(at + 1).min(line.len())].to_vec();
        let end = last.saturating_sub(held).max(at);
        while at < end {
            // The furthest it can see, or else the next.
            let next = (at + 1..=(at + most).min(end)).rev().find(|k| clear(line[at], line[*k], OFFING_M));
            // In narrow water nearer to the banks.
            let next = next.filter(|k| *k > at + 1).or_else(|| (at + 1..=(at + most).min(end)).rev().find(|k| clear(line[at], line[*k], room_m))).unwrap_or(at + 1);
            cut.push(line[next]);
            at = next;
        }
        cut.extend(line.iter().skip(end + 1));
        let mut out = dotted(&cut);
        for _ in 0..EASED {
            let before = out.clone();
            for k in held + 1..out.len().saturating_sub(held + 1) {
                let to = before[k - 1] * 0.25 + before[k] * 0.5 + before[k + 1] * 0.25;
                let has_room = |p: DVec2, m: f64| (0..8).all(|a| floats(p + DVec2::from_angle(f64::from(a) * std::f64::consts::FRAC_PI_4) * m, 0.0));
                if has_room(to, OFFING_M) || floats(to, room_m) && !has_room(before[k], OFFING_M) {
                    out[k] = to;
                }
            }
        }
        out
    }

    /// The way for a boat that wants `room_m` to either side, from the water within `far_m` of one
    /// point to that by another. It keeps to the coast. None if there is none.
    pub fn lane(&self, [from, to]: [DVec2; 2], far_m: f64, room_m: f32) -> Option<Lane> {
        let (start, goal) = (self.haven_at(from, far_m, room_m)?, self.haven_at(to, far_m, room_m)?);
        if self.places[start as usize].body != self.places[goal as usize].body {
            return None;
        }
        // What it costs to get to each place, and from where.
        let mut seen: HashMap<u32, (f64, u32)> = HashMap::from([(start, (0.0, start))]);
        let mut open = BinaryHeap::from([Reverse((0_u64, start))]);
        while let Some(Reverse((bits, i))) = open.pop() {
            let cost = f64::from_bits(bits);
            if cost > seen[&i].0 {
                continue;
            }
            if i == goal {
                break;
            }
            let p = self.places[i as usize];
            for &j in &self.links[i as usize] {
                let q = self.places[j as usize];
                if q.room_m < room_m || q.open && q.room_m > MOST_OFF_M {
                    continue;
                }
                let worse = match q.room_m {
                    r if r < SHALLOWS_M => SHALLOWS_COST,
                    r if r > OFF_M => OFF_COSTS,
                    _ => 1.0,
                };
                let to = cost + p.at.distance(q.at) * worse;
                if seen.get(&j).is_none_or(|s| to < s.0) {
                    seen.insert(j, (to, i));
                    // Of numbers from 0 up the bits are in the same order.
                    open.push(Reverse((to.to_bits(), j)));
                }
            }
        }
        seen.get(&goal)?;
        let back = std::iter::successors(Some(goal), |i| Some(seen[i].1).filter(|f| f != i));
        let mut line: Vec<DVec2> = back.map(|i| self.places[i as usize].at).collect();
        line.reverse();
        let metres = line.windows(2).map(|w| w[0].distance(w[1])).sum();
        Some(Lane { line, metres })
    }
}

/// Points along a line, `POINT_M` apart or a little less.
pub fn dotted(line: &[DVec2]) -> Vec<DVec2> {
    let Some(first) = line.first() else { return Vec::new() };
    let mut out = vec![*first];
    for w in line.windows(2) {
        let n = (w[0].distance(w[1]) / POINT_M).ceil() as usize;
        out.extend((1..=n).map(|k| w[0].lerp(w[1], k as f64 / n as f64)));
    }
    out
}

/// How many cells each cell of water is from land, the first being 0. None without any land.
fn off_shore(world: &World) -> Vec<Option<u32>> {
    let t = &world.terrain;
    let round = |i: usize| {
        let (x, y) = ((i % t.width) as i64, (i / t.width) as i64);
        (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (dx, dy))).filter_map(move |(dx, dy)| t.index(x + dx, y + dy))
    };
    let mut off = vec![None; t.width * t.height];
    let mut next: Vec<usize> = (0..off.len()).filter(|i| !t.is_land(*i) && round(*i).any(|j| t.is_land(j))).collect();
    let mut far = 0;
    while !next.is_empty() {
        next.iter().for_each(|i| off[*i] = Some(far));
        let mut on: Vec<usize> = next.iter().flat_map(|i| round(*i)).filter(|j| !t.is_land(*j) && off[*j].is_none()).collect();
        on.sort_unstable();
        on.dedup();
        next = on;
        far += 1;
    }
    off
}

#[cfg(test)]
mod course_tests {
    use super::*;

    /// The most a line turns within 60 m, in degrees.
    fn bends(line: &[DVec2]) -> f64 {
        let line = dotted(line);
        let ways: Vec<DVec2> = line.windows(2).map(|w| (w[1] - w[0]).normalize_or(DVec2::X)).collect();
        ways.windows(5).map(|w| w[0].angle_to(w[4]).abs().to_degrees()).fold(0.0, f64::max)
    }

    #[test]
    fn a_lane_over_land_goes_round_it() {
        // An island on a straight lane, and a narrow river that the shore as drawn does not show.
        let sea = |p: DVec2, _: f64| p.x < 1_600.0 && p.distance(DVec2::new(800.0, 40.0)) > 220.0;
        let line = Waters::round_land(&[DVec2::ZERO, DVec2::new(1_600.0, 0.0), DVec2::new(1_900.0, 0.0)], sea);
        assert_eq!((line[0], line[line.len() - 1]), (DVec2::ZERO, DVec2::new(1_900.0, 0.0)));
        let course = Waters::course(&line, 7.0, 0, sea);
        for p in course.iter().filter(|p| p.x < 1_570.0) {
            assert!(p.distance(DVec2::new(800.0, 40.0)) > 220.0, "ashore at {p}");
        }
        assert!(course.iter().filter(|p| p.x > 1_650.0).all(|p| p.y.abs() < 40.0), "up the river");
    }

    #[test]
    fn boats_do_not_pass_through_narrows() {
        let mut n = 0;
        for (preset, seed) in [("continents", 42), ("archipelago", 7)] {
            let scale = crate::cdlod::config::ScaleConfig::default();
            let world = crate::world::generate(preset, seed, 6, 1, &crate::world::Shape::default()).unwrap();
            let w = Waters::new(&world, scale.cell_m, &[], &[]);
            let is_wide = |p: DVec2| {
                let c = (p / scale.cell_m).floor();
                (-1..=1).all(|y| (-1..=1).all(|x| world.terrain.index(c.x as i64 + x, c.y as i64 + y).is_some_and(|i| !world.terrain.is_land(i))))
            };
            for (i, links) in w.links.iter().enumerate() {
                for j in links {
                    let [a, b] = [i, *j as usize].map(|k| w.places[k].at);
                    assert!(is_wide(a) || is_wide(b), "{preset} {seed}: from {a} to {b}");
                    n += 1;
                }
            }
        }
        assert!(n > 10_000);
    }

    #[test]
    fn a_course_is_straighter_than_its_lane_and_stays_afloat() {
        let mut n = 0;
        for (preset, seed) in [("continents", 42), ("archipelago", 7), ("frontier", 1)] {
            let scale = crate::cdlod::config::ScaleConfig::default();
            let world = crate::world::generate(preset, seed, 6, 1, &crate::world::Shape::default()).unwrap();
            let (rivers, ..) = crate::cdlod::river_sdf::extract_river_network(&world, &scale, 65_536);
            let w = crate::waterways::of_world(&world, scale.cell_m, &rivers).waters;
            let from: Vec<DVec2> = w.open().step_by(4_001).map(|p| p.at).collect();
            for a in from {
                let Some(to) = w.within(a, 5_000.0).last().map(|p| p.0) else { continue };
                let Some(lane) = w.lane([a, to], 200.0, 0.0).filter(|l| l.metres > 1_000.0) else { continue };
                let course = Waters::course(&lane.line, 7.0, 0, |p, r| w.floats(p, r));
                assert_eq!((course[0], course[course.len() - 1]), (lane.line[0], lane.line[lane.line.len() - 1]));
                let long: f64 = course.windows(2).map(|w| w[0].distance(w[1])).sum();
                println!("{preset} {seed}: {:.0} m, {:.0} deg; course {long:.0} m, {:.0} deg", lane.metres, bends(&lane.line), bends(&course));
                assert!(long <= lane.metres + 1.0 && bends(&course) < 60.0);
                let dry = course.iter().filter(|p| !w.floats(**p, 0.0)).count();
                assert_eq!(dry, 0, "{preset} {seed}: over land");
                n += 1;
            }
        }
        assert!(n > 4, "{n}");
    }
}
