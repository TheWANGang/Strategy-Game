//! Where boats can go: one field over all the water there is. Rivers, lakes and seas are read
//! into the same places, each with its level and how much room it has; places a boat can pass
//! between are linked, and what is linked is one body whatever it is called on a map. A river
//! that drops is a break between two bodies: its rapids stay as they are, and a canal is what
//! joins the water above them to the water below.
//!
//! It only reads the water. How a river looks, its stones and its white water, is synth.wgsl's.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use glam::DVec2;

use super::river_sdf::{RiverSegment, drawn_at};
use super::settlement::open_water;
use crate::world::World;

/// A river falling faster than this is no way for boats (rise over run). The game's rivers lie
/// well to either side of it: long still reaches, and drops between them.
const DROP_GRADE: f32 = 0.003;
/// The least a river's middle is from its bank for a boat to turn there (m).
const LEAST_ROOM_M: f32 = 7.0;
/// Waters whose levels differ by less are one (m).
const SAME_LEVEL_M: f32 = 0.5;
/// A canal opens into a river no nearer than this to a drop (m).
const QUIET_M: f64 = 110.0;
/// Smaller than this many cells is a pond.
const POND_CELLS: usize = 6;

/// A place in the water.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub at: DVec2,
    /// Height of the water (m).
    pub level: f32,
    /// To the nearest bank (m).
    pub room: f32,
    /// In a lake or a sea, not a river.
    pub open: bool,
    /// Near the head or the foot of a drop: water to pass, but not to open a canal into.
    pub fast: bool,
    /// Everywhere a boat can get to from here without a lock is of the same body.
    pub body: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Waters {
    cell_m: f64,
    places: Vec<Place>,
    links: Vec<Vec<u32>>,
    cells: HashMap<(i64, i64), Vec<u32>>,
    /// How big a boat each body has a use for: a lake or a sea by its size, a river by its room.
    sizes: HashMap<u32, f32>,
}

impl Waters {
    pub fn new(world: &World, cell_m: f64, rivers: &[RiverSegment]) -> Self {
        let mut out = Self { cell_m, ..Self::default() };
        let t = &world.terrain;
        let (w, h) = (t.width as i64, t.height as i64);
        // Lakes and seas: a place a cell, with its distance from the shore.
        let wet = |x: i64, y: i64| x >= 0 && y >= 0 && x < w && y < h && open_water(t, (y * w + x) as usize);
        let mut shore: HashMap<(i64, i64), u32> = HashMap::new();
        let mut next: Vec<(i64, i64)> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let edge = (-1..=1).any(|dy| (-1..=1).any(|dx| {
                    let (a, b) = (x + dx, y + dy);
                    a >= 0 && b >= 0 && a < w && b < h && !wet(a, b)
                }));
                if wet(x, y) && edge {
                    shore.insert((x, y), 0);
                    next.push((x, y));
                }
            }
        }
        for far in 1..=8 {
            let mut on = Vec::new();
            for (x, y) in next {
                for (dx, dy) in AROUND {
                    let c = (x + dx, y + dy);
                    if wet(c.0, c.1) && !shore.contains_key(&c) {
                        shore.insert(c, far);
                        on.push(c);
                    }
                }
            }
            next = on;
        }
        let mut lake: HashMap<(i64, i64), u32> = HashMap::new();
        for y in 0..h {
            for x in 0..w {
                if wet(x, y) {
                    let far = shore.get(&(x, y)).copied().unwrap_or(9);
                    let level = t.water_level_m[(y * w + x) as usize];
                    let at = DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * cell_m;
                    lake.insert((x, y), out.put(at, level, (far as f32 + 0.5) * cell_m as f32, true));
                }
            }
        }
        for y in 0..h {
            for x in 0..w {
                let Some(&a) = lake.get(&(x, y)) else { continue };
                for (dx, dy) in &AROUND[..4] {
                    // Not across the corner of the land.
                    if let Some(&b) = lake.get(&(x + dx, y + dy))
                        && (dx * dy == 0 || (wet(x + dx, y) && wet(x, y + dy)))
                    {
                        out.link(a, b);
                    }
                }
            }
        }
        // Rivers, where they have the room and lie still.
        let key = |p: [f32; 2]| ((p[0] * 4.0) as i64, (p[1] * 4.0) as i64);
        let mut ends: HashMap<(i64, i64), u32> = HashMap::new();
        let long = |r: &RiverSegment| (r.p0[0] - r.p1[0]).hypot(r.p0[1] - r.p1[1]).max(1.0);
        let wide = rivers
            .iter()
            .filter(|r| r.half_width_m[0].min(r.half_width_m[1]) >= LEAST_ROOM_M);
        let (steep, still): (Vec<_>, Vec<_>) =
            wide.partition(|r| (r.water_y_m[0] - r.water_y_m[1]).abs() / long(r) > DROP_GRADE);
        let over = riffles(&steep, key);
        let drops: Vec<[f32; 2]> = steep
            .iter()
            .filter(|r| !over.iter().any(|o| std::ptr::eq(*o, **r)))
            .flat_map(|r| [r.p0, r.p1])
            .collect();
        for r in still.into_iter().chain(over) {
            let long = long(r);
            // Close enough together that the way between them is the river as drawn.
            let n = (long / 22.0).ceil().max(1.0) as usize;
            let mut last = None;
            for k in 0..=n {
                let f = k as f32 / n as f32;
                let mix = |v: [f32; 2]| v[0] + (v[1] - v[0]) * f;
                let mut put = || {
                    let q = drawn_at([mix([r.p0[0], r.p1[0]]), mix([r.p0[1], r.p1[1]])]);
                    out.put(DVec2::new(f64::from(q[0]), f64::from(q[1])), mix(r.water_y_m), mix(r.half_width_m), false)
                };
                let i = match k {
                    0 => *ends.entry(key(r.p0)).or_insert_with(put),
                    _ if k == n => *ends.entry(key(r.p1)).or_insert_with(put),
                    _ => put(),
                };
                if let Some(l) = last {
                    out.link(l, i);
                }
                last = Some(i);
            }
        }
        // Where they run into a lake or a sea at its level.
        for &i in ends.values() {
            let p = out.places[i as usize];
            let near = out.about(p.at, cell_m * 1.2).filter(|j| {
                let q = &out.places[*j as usize];
                q.open && (q.level - p.level).abs() < SAME_LEVEL_M
            });
            let to = near.min_by(|a, b| {
                let d = |j: &u32| out.places[*j as usize].at.distance_squared(p.at);
                d(a).total_cmp(&d(b)).then(a.cmp(b))
            });
            if let Some(j) = to {
                out.link(i, j);
            }
        }
        out.name_bodies();
        for p in drops {
            let p = drawn_at(p);
            let near: Vec<u32> = out
                .about(DVec2::new(f64::from(p[0]), f64::from(p[1])), QUIET_M)
                .collect();
            for i in near {
                let q = &mut out.places[i as usize];
                q.fast = !q.open;
            }
        }
        out
    }

    fn put(&mut self, at: DVec2, level: f32, room: f32, open: bool) -> u32 {
        let i = self.places.len() as u32;
        self.places.push(Place {
            at,
            level,
            room,
            open,
            fast: false,
            body: u32::MAX,
        });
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

    /// Everything within `far_m` of a place.
    fn about(&self, p: DVec2, far_m: f64) -> impl Iterator<Item = u32> + '_ {
        let (lo, hi) = (((p - far_m) / self.cell_m).floor(), ((p + far_m) / self.cell_m).floor());
        (lo.y as i64..=hi.y as i64)
            .flat_map(move |y| (lo.x as i64..=hi.x as i64).map(move |x| (x, y)))
            .flat_map(|c| self.cells.get(&c).into_iter().flatten().copied())
            .filter(move |i| self.places[*i as usize].at.distance(p) < far_m)
    }

    fn name_bodies(&mut self) {
        for first in 0..self.places.len() {
            if self.places[first].body != u32::MAX {
                continue;
            }
            let body = first as u32;
            let mut all = vec![body];
            self.places[first].body = body;
            let mut k = 0;
            while k < all.len() {
                for &j in &self.links[all[k] as usize] {
                    if self.places[j as usize].body == u32::MAX {
                        self.places[j as usize].body = body;
                        all.push(j);
                    }
                }
                k += 1;
            }
            let lake = all.iter().filter(|i| self.places[**i as usize].open).count();
            let round = (lake as f64 / std::f64::consts::PI).sqrt() * self.cell_m * 0.12;
            let size = if lake < POND_CELLS { 0.0 } else { round.min(100.0) as f32 };
            self.sizes.insert(body, size);
        }
    }

    /// The water of each cell of the map: its place with the most room, and how big a boat has
    /// a use for it. Ponds are left out.
    pub fn by_cell(&self) -> impl Iterator<Item = ((i64, i64), Place, f32)> + '_ {
        self.cells.iter().filter_map(|(c, all)| {
            let best = all
                .iter()
                .filter(|i| !self.places[**i as usize].fast)
                .max_by(|a, b| {
                    let of =
                        |i: &u32| (self.places[*i as usize].open, self.places[*i as usize].room);
                    let (a_, b_) = (of(a), of(b));
                    a_.0.cmp(&b_.0).then(a_.1.total_cmp(&b_.1)).then(b.cmp(a))
                })?;
            let p = self.places[*best as usize];
            let size = if p.open { self.sizes[&p.body] } else { p.room };
            (size > 0.0).then_some((*c, p, size))
        })
    }

    /// The nearest place within `far_m` where a canal can open into the water.
    pub fn haven(&self, p: DVec2, far_m: f64) -> Option<Place> {
        let all = self.about(p, far_m).filter(|i| {
            let q = &self.places[*i as usize];
            !q.fast && (!q.open || self.sizes[&q.body] > 0.0)
        });
        let far = |i: &u32| self.places[*i as usize].at.distance(p);
        all.min_by(|a, b| far(a).total_cmp(&far(b)).then(a.cmp(b))).map(|i| self.places[i as usize])
    }

    /// The water for boats that a wet place belongs to, if to any. Where one of `ours` comes as
    /// near as others do, it is that.
    pub fn body_at(&self, p: DVec2, ours: &[u32]) -> Option<u32> {
        let far = |i: &u32| self.places[*i as usize].at.distance(p) - f64::from(self.places[*i as usize].room);
        let near = self.about(p, self.cell_m * 1.2).filter(|i| self.places[*i as usize].open || far(i) < 25.0);
        let theirs = |i: &u32| !ours.contains(&self.places[*i as usize].body);
        near.min_by(|a, b| theirs(a).cmp(&theirs(b)).then(far(a).total_cmp(&far(b))).then(a.cmp(b)))
            .map(|i| self.places[i as usize].body)
    }

    /// The way over the water from `from`, for a boat that wants `room_m` to either side: to the
    /// nearest of `havens` on the same body, or else as far out as `far_m` where there is most
    /// room. The places it goes by.
    pub fn fairway(&self, from: DVec2, level: f64, room_m: f32, havens: &[DVec2], far_m: f64) -> Vec<Place> {
        let start = self.about(from, 150.0).filter(|i| {
            let p = &self.places[*i as usize];
            (f64::from(p.level) - level).abs() < f64::from(SAME_LEVEL_M) && p.room >= room_m
        });
        let gap = |i: &u32| self.places[*i as usize].at.distance(from);
        let Some(start) = start.min_by(|a, b| gap(a).total_cmp(&gap(b)).then(a.cmp(b))) else { return Vec::new() };
        let is_haven = |i: usize| havens.iter().any(|h| self.places[i].at.distance(*h) < 120.0);
        let mut seen: HashMap<u32, (f64, f64, u32)> = HashMap::from([(start, (0.0, 0.0, u32::MAX))]);
        let mut open = BinaryHeap::from([Reverse((0_u64, start))]);
        // The best place to turn back, by its room and how far off it is.
        let mut best = (0.0, start);
        let mut goal = None;
        while let Some(Reverse((c, i))) = open.pop() {
            let (cost, long, _) = seen[&i];
            if f64::from_bits(c) > cost {
                continue;
            }
            if long > 200.0 && is_haven(i as usize) {
                goal = Some(i);
                break;
            }
            let p = self.places[i as usize];
            let worth = long.min(far_m * 0.6) + f64::from(p.room.min(500.0));
            if long < far_m && worth > best.0 {
                best = (worth, i);
            }
            if long > far_m * 2.0 {
                continue;
            }
            for &j in &self.links[i as usize] {
                let q = self.places[j as usize];
                if q.room < room_m {
                    continue;
                }
                let d = p.at.distance(q.at);
                // Off the shore where there is the water for it.
                let hug = if q.open { 1.0 + 160.0 / f64::from(q.room.max(50.0)) } else { 1.6 };
                let (to, run) = (cost + d * hug, long + d);
                if seen.get(&j).is_none_or(|s| to < s.0) {
                    seen.insert(j, (to, run, i));
                    open.push(Reverse((to.to_bits(), j)));
                }
            }
        }
        let mut out = Vec::new();
        let mut i = goal.unwrap_or(best.1);
        while i != u32::MAX {
            out.push(self.places[i as usize]);
            i = seen[&i].2;
        }
        out.reverse();
        out
    }

    /// For the log: what there is.
    pub fn summary(&self) -> String {
        let mut of: HashMap<u32, (usize, f64)> = HashMap::new();
        for (i, p) in self.places.iter().enumerate() {
            let e = of.entry(p.body).or_default();
            if p.open {
                e.0 += 1;
            }
            let run = self.links[i].iter().filter(|j| !p.open && **j > i as u32).map(|j| p.at.distance(self.places[*j as usize].at));
            e.1 += run.sum::<f64>();
        }
        let lakes = of.values().filter(|b| b.0 >= POND_CELLS).count();
        let reaches = of.values().filter(|b| b.0 == 0 && b.1 > 300.0).count();
        let joined = of.values().filter(|b| b.0 >= POND_CELLS && b.1 > 300.0).count();
        let km = of.values().map(|b| b.1).sum::<f64>() / 1000.0;
        // Where a reach ends nearest to other water: a place for a canal round the drop.
        let mut round: HashMap<(u32, u32), (f64, DVec2, DVec2, f32)> = HashMap::new();
        for p in self.places.iter().filter(|p| !p.open && of[&p.body].1 > 300.0) {
            for q in self.about(p.at, 900.0).map(|j| self.places[j as usize]).filter(|q| q.body > p.body && of[&q.body].1 > 300.0) {
                let (d, e) = (p.at.distance(q.at), round.entry((p.body, q.body)).or_insert((f64::MAX, p.at, q.at, 0.0)));
                if d < e.0 {
                    *e = (d, p.at, q.at, p.level - q.level);
                }
            }
        }
        let mut round: Vec<_> = round.into_values().collect();
        round.sort_by(|a, b| a.0.total_cmp(&b.0));
        let drops: String = round.iter().take(6).map(|r| format!("; {:.0} to {:.0} falls {:.1} m", r.1, r.2, r.3)).collect();
        format!("{lakes} lakes and seas, {joined} of them with rivers boats can go up; {km:.1} km of river for boats, {reaches} reaches cut off by drops{drops}")
    }

    /// The places about `p` as marks for a view to put over the water: where, and a colour that
    /// all of one body share. Ponds are left out.
    pub fn marks(&self, p: DVec2, far_m: f64) -> impl Iterator<Item = (DVec2, [u8; 3])> + '_ {
        const COLOURS: [[u8; 3]; 6] =
            [[250, 214, 92], [244, 128, 92], [150, 232, 170], [214, 160, 246], [250, 250, 240], [120, 224, 246]];
        self.about(p, far_m).filter_map(|i| {
            let q = self.places[i as usize];
            (!q.open || self.sizes[&q.body] > 0.0).then(|| (q.at, COLOURS[(super::railway::hash(q.body, 5) % 6) as usize]))
        })
    }
}

/// Of stretches that fall, those that fall so little before the river lies still again that a
/// boat goes over them.
fn riffles<'a>(steep: &[&'a RiverSegment], key: impl Fn([f32; 2]) -> (i64, i64)) -> Vec<&'a RiverSegment> {
    let mut at: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, r) in steep.iter().enumerate() {
        at.entry(key(r.p0)).or_default().push(i);
        at.entry(key(r.p1)).or_default().push(i);
    }
    let mut seen = vec![false; steep.len()];
    let mut out = Vec::new();
    for first in 0..steep.len() {
        if std::mem::replace(&mut seen[first], true) {
            continue;
        }
        let mut run = vec![first];
        let mut k = 0;
        while k < run.len() {
            for p in [steep[run[k]].p0, steep[run[k]].p1] {
                for &j in &at[&key(p)] {
                    if !std::mem::replace(&mut seen[j], true) {
                        run.push(j);
                    }
                }
            }
            k += 1;
        }
        let levels = || run.iter().flat_map(|i| steep[*i].water_y_m);
        if levels().fold(f32::MIN, f32::max) - levels().fold(f32::MAX, f32::min) < SAME_LEVEL_M {
            out.extend(run.iter().map(|i| steep[*i]));
        }
    }
    out
}

/// Eight neighbours, the first four half of them.
const AROUND: [(i64, i64); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];

#[cfg(test)]
mod tests {
    use super::*;

    /// A river of `n` places a hundred metres apart, broken after `drop`, a lake at its end.
    fn river(n: u32, drop: u32) -> Waters {
        let mut w = Waters { cell_m: 100.0, ..Waters::default() };
        for k in 0..n {
            let high = if k <= drop { 5.0 } else { 0.0 };
            w.put(DVec2::new(f64::from(k) * 100.0 + 50.0, 50.0), high, 10.0, false);
            if k > 0 && k != drop + 1 {
                w.link(k - 1, k);
            }
        }
        for k in 0..12 {
            let i = w.put(DVec2::new(f64::from(n + k) * 100.0 + 50.0, 50.0), 0.0, 400.0, true);
            w.link(i - 1, i);
        }
        w.name_bodies();
        w
    }

    #[test]
    fn a_drop_parts_two_bodies_and_a_lake_joins_its_river() {
        let w = river(20, 7);
        let body = |k: usize| w.places[k].body;
        assert_eq!(body(0), body(7));
        assert_ne!(body(7), body(8), "a drop between them");
        assert_eq!(body(8), body(31), "the river goes on into the lake");
    }

    #[test]
    fn a_fairway_stays_on_its_own_water_and_seeks_a_haven() {
        let w = river(20, 7);
        let up = w.fairway(DVec2::new(50.0, 50.0), 5.0, 7.0, &[], 5000.0);
        assert!(up.len() > 4 && up.iter().all(|p| p.level == 5.0), "not over the drop: {up:?}");
        let haven = DVec2::new(2450.0, 50.0);
        let down = w.fairway(DVec2::new(950.0, 50.0), 0.0, 7.0, &[haven], 5000.0);
        assert!(down.last().is_some_and(|p| p.at.distance(haven) < 121.0), "{down:?}");
        assert!(w.fairway(DVec2::new(950.0, 50.0), 0.0, 30.0, &[], 5000.0).is_empty(), "too narrow for a ship");
    }
}
