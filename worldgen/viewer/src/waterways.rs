//! Which water a boat could use, for the map of the waterways (town/views.rs). Nothing in the rules
//! goes by it yet. The limits are first guesses, for a small barge.

use std::collections::{HashMap, HashSet};

use glam::DVec2;

use crate::cdlod::river_sdf::RiverSegment;
use crate::waters::Waters;
use crate::world::World;

/// A river has to be so wide and so deep (m).
const LEAST_WIDE_M: f64 = 6.0;
const LEAST_DEEP_M: f32 = 0.4;
/// And fall by no more than this on average over `REACH_M` downstream, or there are rapids.
const MOST_STEEP: f64 = 0.01;
const REACH_M: f64 = 400.0;
/// A stretch of river has to be so long (m), and a lake so large (cells), to be worth a boat.
const LEAST_LONG_M: f64 = 300.0;
const LEAST_LAKE: usize = 10;

pub struct Waterways {
    /// By cell: whether its water is joined to the sea, or none if a boat has no use for it.
    pub open: Vec<Option<bool>>,
    pub rivers: Vec<River>,
    /// The ways over all of it.
    #[allow(dead_code)] // For harbours, which there are none of yet.
    pub waters: Waters,
}

/// How far a boat gets on a stretch of river.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Sea,
    /// Only along it, and to a lake if it ends in one.
    Apart,
    /// Nowhere: it is wide enough, but too steep or too shallow.
    Rapids,
}

/// A stretch of river, going downstream.
pub struct River {
    pub line: Vec<DVec2>,
    pub wide_m: f64,
    pub reach: Reach,
}

pub fn of_world(world: &World, cell_m: f64, segments: &[RiverSegment]) -> Waterways {
    let t = &world.terrain;
    let (body, sizes) = bodies(world);
    // The sea is the largest water, and what goes on past the edge of the world.
    let largest = (0..sizes.len()).max_by_key(|b| sizes[*b]);
    let mut joined: Vec<bool> = (0..sizes.len()).map(|b| Some(b) == largest).collect();
    let edge = |i: &usize| i % t.width == 0 || i % t.width == t.width - 1 || i / t.width == 0 || i / t.width == t.height - 1;
    for b in (0..body.len()).filter(edge).filter_map(|i| body[i]) {
        joined[b] = true;
    }

    let runs = Runs::new(segments);
    let good: Vec<bool> = (0..segments.len()).map(|i| runs.is_navigable(i)).collect();
    let in_water = |p: [f32; 2]| t.index((f64::from(p[0]) / cell_m).floor() as i64, (f64::from(p[1]) / cell_m).floor() as i64).is_some_and(|i| !t.is_land(i));
    // What boats can get to from the sea, up rivers and through lakes.
    let waters = Waters::new(world, cell_m, segments, &good);
    let wet: Vec<usize> = (0..body.len()).filter(|i| !t.is_land(*i)).collect();
    let sea: HashSet<u32> = wet.iter().zip(waters.open()).filter(|(i, _)| body[**i].is_some_and(|b| joined[b])).map(|(_, p)| p.body).collect();
    for (i, p) in wet.iter().zip(waters.open()) {
        if let Some(b) = body[*i].filter(|_| sea.contains(&p.body)) {
            joined[b] = true;
        }
    }
    let to_sea = |i: usize| waters.body_of(i).is_some_and(|b| sea.contains(&b));

    let open = body.iter().map(|b| b.filter(|b| joined[*b] || sizes[*b] >= LEAST_LAKE).map(|b| joined[b])).collect();
    let rough: Vec<bool> = segments.iter().zip(&good).map(|(s, good)| !good && width(s) >= LEAST_WIDE_M).collect();
    let mut rivers = Vec::new();
    for (own, carries) in [(&rough, false), (&good, true)] {
        for (head, line, wide_m) in runs.stretches(own, in_water) {
            let reach = match carries {
                true if to_sea(head) => Reach::Sea,
                true => Reach::Apart,
                false => Reach::Rapids,
            };
            rivers.push(River { line, wide_m, reach });
        }
    }
    Waterways { open, rivers, waters }
}

/// Which water each cell belongs to, if any, and how many cells each has.
fn bodies(world: &World) -> (Vec<Option<usize>>, Vec<usize>) {
    let t = &world.terrain;
    let mut body = vec![None; t.width * t.height];
    let mut sizes = Vec::new();
    for from in 0..body.len() {
        if t.is_land(from) || body[from].is_some() {
            continue;
        }
        let (own, mut size, mut left) = (sizes.len(), 0, vec![from]);
        body[from] = Some(own);
        while let Some(i) = left.pop() {
            size += 1;
            let (x, y) = ((i % t.width) as i64, (i / t.width) as i64);
            for j in [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().filter_map(|(dx, dy)| t.index(x + dx, y + dy)) {
                if !t.is_land(j) && body[j].is_none() {
                    body[j] = Some(own);
                    left.push(j);
                }
            }
        }
        sizes.push(size);
    }
    (body, sizes)
}

/// The segments, each with the one downstream of it.
struct Runs<'a> {
    segments: &'a [RiverSegment],
    next: Vec<Option<usize>>,
}

impl<'a> Runs<'a> {
    fn new(segments: &'a [RiverSegment]) -> Self {
        let key = |p: [f32; 2]| p.map(f32::to_bits);
        let starts: HashMap<_, _> = segments.iter().enumerate().map(|(i, s)| (key(s.p0), i)).collect();
        let next: Vec<Option<usize>> = segments.iter().enumerate().map(|(i, s)| starts.get(&key(s.p1)).copied().filter(|n| *n != i)).collect();
        Self { segments, next }
    }

    fn is_navigable(&self, i: usize) -> bool {
        let s = &self.segments[i];
        if width(s) < LEAST_WIDE_M || s.depth_m[0].min(s.depth_m[1]) < LEAST_DEEP_M {
            return false;
        }
        let (mut long, mut last) = (0.0, i);
        let mut at = Some(i);
        while let Some(n) = at.filter(|_| long < REACH_M) {
            long += length(&self.segments[n]);
            last = n;
            at = self.next[n];
        }
        let fall = f64::from(s.water_y_m[0] - self.segments[last].water_y_m[1]);
        // Near its mouth there is less than a reach left, and a small step there is no rapid.
        fall <= MOST_STEEP * long.max(REACH_M)
    }

    /// Lines along those of the segments that are among `own`, each with the segment it starts at
    /// and how wide it gets (m). The longest come first and go on to their mouth; others end where
    /// they meet one.
    fn stretches(&self, own: &[bool], in_water: impl Fn([f32; 2]) -> bool) -> Vec<(usize, Vec<DVec2>, f64)> {
        let fed: HashSet<usize> = (0..own.len()).filter(|i| own[*i]).filter_map(|i| self.next[i]).collect();
        let way = |head: usize| std::iter::successors(Some(head), |i| self.next[*i]).take_while(|i| own[*i]);
        let long = |head: usize| way(head).map(|i| length(&self.segments[i])).sum::<f64>();
        let mut heads: Vec<(usize, f64)> = (0..own.len()).filter(|i| own[*i] && !fed.contains(i)).map(|i| (i, long(i))).collect();
        heads.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut drawn = HashSet::new();
        let mut out = Vec::new();
        for (head, _) in heads {
            let (mut line, mut wide) = (vec![point(self.segments[head].p0)], 0.0_f64);
            for i in way(head) {
                line.push(point(self.segments[i].p1));
                wide = wide.max(width(&self.segments[i]));
                // A river's line goes on some way under the sea.
                if !drawn.insert(i) || in_water(self.segments[i].p1) {
                    break;
                }
            }
            if line.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() >= LEAST_LONG_M {
                out.push((head, line, wide));
            }
        }
        out
    }
}

fn point(p: [f32; 2]) -> DVec2 {
    DVec2::new(p[0].into(), p[1].into())
}

fn length(s: &RiverSegment) -> f64 {
    point(s.p0).distance(point(s.p1))
}

fn width(s: &RiverSegment) -> f64 {
    f64::from(s.half_width_m[0] + s.half_width_m[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdlod::{config::ScaleConfig, river_sdf::extract_river_network};

    #[test]
    fn boats_reach_the_sea_only_by_water_that_carries_them() {
        std::thread::scope(|s| {
            for preset in crate::world::PRESETS {
                s.spawn(move || {
                    let world = crate::world::generate(preset, 42, 4, 1, &crate::world::Shape::default()).unwrap();
                    let scale = ScaleConfig::default();
                    let segments = extract_river_network(&world, &scale, 65_536).0;
                    let ways = of_world(&world, scale.cell_m, &segments);
                    let t = &world.terrain;
                    assert!(ways.open.iter().enumerate().all(|(i, o)| o.is_none() || !t.is_land(i)));
                    assert!(ways.open.contains(&Some(true)), "{preset} has a sea");
                    let km = |reach: Reach| ways.rivers.iter().filter(|r| r.reach == reach).flat_map(|r| r.line.windows(2)).map(|w| w[0].distance(w[1])).sum::<f64>() / 1000.0;
                    let [sea, apart, rapids] = [Reach::Sea, Reach::Apart, Reach::Rapids].map(km);
                    // Some of the rivers, and not most of the streams.
                    let all = segments.iter().map(length).sum::<f64>() / 1000.0;
                    let said = format!("{preset}: {sea:.1} km from the sea, {apart:.1} apart, {rapids:.1} of rapids, {all:.1} in all");
                    println!("{said}");
                    assert!(sea > 1.0 && rapids > 1.0 && sea + apart < all / 5.0, "{said}");
                    // Each that is joined to the sea ends in it, or in another that is.
                    let own: Vec<&River> = ways.rivers.iter().filter(|r| r.reach == Reach::Sea).collect();
                    for r in &own {
                        let end = r.line[r.line.len() - 1];
                        let cell = (end / scale.cell_m).floor();
                        let near = (-1..=1).flat_map(|y| (-1..=1).map(move |x| (x, y))).filter_map(|(x, y)| t.index(cell.x as i64 + x, cell.y as i64 + y));
                        let in_sea = near.into_iter().any(|i| ways.open[i] == Some(true));
                        assert!(in_sea || own.iter().any(|o| !std::ptr::eq(*o, *r) && o.line.contains(&end)), "{preset}: {end}");
                    }
                    lanes_go_where_the_map_says(preset, &world, scale.cell_m, &ways);
                });
            }
        });
    }

    fn lanes_go_where_the_map_says(preset: &str, world: &World, cell_m: f64, ways: &Waterways) {
        let t = &world.terrain;
        let at = |i: usize| (DVec2::new((i % t.width) as f64, (i / t.width) as f64) + 0.5) * cell_m;
        let coast = |i: &usize| ways.open[*i] == Some(true) && [1, -1].iter().any(|d| t.index((i % t.width) as i64 + d, (i / t.width) as i64).is_some_and(|j| t.is_land(j)));
        let coast: Vec<DVec2> = (0..ways.open.len()).filter(coast).map(at).collect();
        // Harbours all round the coast, and the heads of rivers that boats reach from the sea.
        let mut places: Vec<DVec2> = coast.iter().step_by(coast.len() / 12).copied().collect();
        places.extend(ways.rivers.iter().filter(|r| r.reach == Reach::Sea).take(4).map(|r| r.line[0]));
        let (mut found, mut none, mut longest) = (0, 0, 0.0_f64);
        for (k, from) in places.iter().enumerate() {
            for to in &places[..k] {
                let lane = ways.waters.lane([*from, *to], 200.0, 0.0);
                assert_eq!(lane, ways.waters.lane([*from, *to], 200.0, 0.0), "the same every time");
                let Some(lane) = lane else {
                    none += 1;
                    continue;
                };
                found += 1;
                longest = longest.max(lane.metres);
                let ends = [lane.line[0], lane.line[lane.line.len() - 1]];
                assert!(ends[0].distance(*from) <= 200.0 && ends[1].distance(*to) <= 200.0);
                assert!(lane.metres + 1.0 >= ends[0].distance(ends[1]));
                assert!(lane.line.windows(2).all(|w| w[0].distance(w[1]) < 3.0 * cell_m), "{preset}: a leap over land");
            }
        }
        println!("{preset}: {found} lanes, {none} pairs with none, the longest {:.1} km", longest / 1000.0);
        assert!(found > 0, "{preset}");
        // A lake that no boat reaches from the sea.
        let apart = ways.open.iter().position(|o| *o == Some(false)).map(at);
        assert!(apart.is_none_or(|a| ways.waters.lane([a, coast[0]], 10.0, 0.0).is_none()), "{preset}: into a lake apart");
    }
}
