//! Railways: a stand-in for the game's industrial-age lines (ADR 0020), as a layer of its own
//! over the generated world.
//!
//! A line is planned the way a surveyor would: a least-cost way between two settlements over
//! the world's cells, eased into curves; the drawn ground read back along it; then a level
//! that never climbs steeper than `MAX_GRADE`. Where the ground differs from that level the
//! line is carried: earthworks (rail_ground.wgsl cuts and fills the drawn ground), a viaduct
//! over water and deep valleys, a tunnel under high ground. What is drawn on it (track,
//! structures, trains) are solids traced like the houses (rail_fields.wgsl, art/railway.wgsl).
//!
//! Trains are a pure function of time, so a frame can be drawn again from its clock.

use glam::{DVec2, DVec3};

use super::config::FloatingOrigin;
use super::settlement::{self, Settlement};
use crate::world::{World, flags};

/// Spacing of the stored centreline (m): one track piece at the closest zoom.
const STEP_M: f64 = 16.0;
/// Ground readings per step: 4 m apart, closer than the narrowest stream is wide.
const READS: usize = 4;
/// Steepest climb (rise over run).
const MAX_GRADE: f64 = 0.028;
/// Half the levelled strip (m, as drawn: twice true size, like everything on the ground), and
/// at a station, where it also carries the platform and the building.
const FORMATION_HALF_M: f32 = 5.6;
const STATION_HALF_M: f32 = 22.0;
/// Fill deeper than this becomes a viaduct, a cut deeper than this a tunnel (m).
const MAX_FILL_M: f64 = 7.0;
const MAX_CUT_M: f64 = 13.0;
/// Clear height over water (m).
const WATER_CLEAR_M: f64 = 5.0;
/// Relative route-cost surcharge per cell of bridge or viaduct.
const BRIDGE_COST: f32 = 240.0;
/// Additional surcharge per cell-width of viaduct height.
const VIADUCT_HEIGHT_COST: f32 = 4_000.0;
const TUNNEL_COST: f32 = 80.0;
const PROFILE_REFINEMENT_BASE_ROUNDS: usize = 16;
const PROFILE_REFINEMENT_ROUNDS: usize = 64;
const PROFILE_REFINEMENT_VIADUCT_SHARE: f64 = 0.75;
const BEACH_COST: f32 = 2.5;
/// Cost of shallow excavation or fill, per unit of relief relative to cell width.
const EARTHWORK_COST: f32 = 18.0;
/// Extra cost per cell-width of grade that would need to be removed by earthworks.
const EXCESS_GRADE_COST: f32 = 4.0;
/// How far the earthworks reach to either side of the line (m).
const REACH_M: f32 = 64.0;
const BIN_M: f64 = 128.0;
const PLATFORM_M: f64 = 128.0;
/// Each train works a stretch of about this length between two halts.
const SECTION_M: f64 = 3_200.0;
const TOP_SPEED: f64 = 21.0;
const ACCEL: f64 = 0.55;
/// How long goods stand at a halt, and passengers, who have to get off and on.
const DWELL_S: f64 = 9.0;
pub const BOARDING_S: f64 = 26.0;
/// Steam: seconds between puffs and a puff's life.
const PUFF_EVERY_S: f64 = 0.075;
const PUFF_LIFE_S: f64 = 6.5;

/// What a piece of line is carried by. Keep in step with `WAY_*` in rail_ground.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Earth = 0,
    Viaduct = 1,
    Tunnel = 2,
}

/// What an instance is. Keep in step with `RAIL_*` in art/railway.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Track = 0,
    Viaduct = 1,
    Portal = 2,
    Platform = 3,
    Pole = 4,
    Loco = 5,
    Tender = 6,
    Coach = 7,
    Wagon = 8,
}

/// One solid, in floating-origin local metres. Keep in step with `RailF` in rail_fields.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RailInst {
    /// Middle of the piece at rail level, and its heading (radians, 0 = along +x).
    pub pos_yaw: [f32; 4],
    /// Length, rise per metre, curvature (1/m, + = turning toward +z from +x), distance along
    /// the line at the middle (for a train: distance rolled).
    pub run: [f32; 4],
    /// Where the piece's dab grid is anchored; how far the solid reaches down.
    pub anchor: [f32; 4],
    /// Kind, variant, seed; arch span as f32 bits.
    pub look: [u32; 4],
}

/// A ball of steam: centre and radius; age 0..1, seed, whiteness.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Puff {
    pub centre: [f32; 4],
    pub age: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct Line {
    /// Centreline every `step` metres.
    pub points: Vec<DVec2>,
    pub step: f64,
    /// Rail level at each point (m).
    pub level: Vec<f64>,
    /// The lowest ground about each point as it was (m).
    pub ground: Vec<f64>,
    /// How each stretch between two points is carried.
    pub way: Vec<Way>,
}

impl Line {
    pub fn length(&self) -> f64 {
        (self.points.len().max(1) - 1) as f64 * self.step
    }

    /// Position (y = rail level) at distance `s`.
    pub fn at(&self, s: f64) -> DVec3 {
        let n = self.points.len();
        let q = (s / self.step).clamp(0.0, (n - 1) as f64);
        let i = (q.floor() as usize).min(n - 2);
        let t = q - i as f64;
        let p = |k: i64| self.points[(i as i64 + k).clamp(0, n as i64 - 1) as usize];
        // Catmull-Rom through the stored points.
        let (a, b, c, d) = (p(-1), p(0), p(1), p(2));
        let v = b * 2.0
            + (c - a) * t
            + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t * t
            + (b * 3.0 - a - c * 3.0 + d) * t * t * t;
        let y = self.level[i] * (1.0 - t) + self.level[i + 1] * t;
        DVec3::new(v.x * 0.5, y, v.y * 0.5)
    }

    fn piece(&self, s0: f64, s1: f64, origin: &FloatingOrigin, anchor: [f32; 3], kind: Kind) -> RailInst {
        let mid = (s0 + s1) * 0.5;
        let half = (s1 - s0) * 0.5;
        let (a, m, b) = (self.at(s0), self.at(mid), self.at(s1));
        let (da, db) = (m - a, b - m);
        let (ta, tb) = (da.z.atan2(da.x), db.z.atan2(db.x));
        let turn = (tb - ta + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        let l = origin.to_local(m);
        RailInst {
            pos_yaw: [l.x, l.y, l.z, (ta + turn * 0.5) as f32],
            run: [(s1 - s0) as f32, ((b.y - a.y) / (2.0 * half)) as f32, (turn / half) as f32, mid as f32],
            anchor: [anchor[0], anchor[1], anchor[2], 2.0],
            look: [kind as u32, 0, 0, 0],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Railways {
    pub lines: Vec<Line>,
}

/// Everything of the railways that a view shows.
#[derive(Default)]
pub struct Drawn {
    /// Track and structures first, then `still` onward the trains.
    pub solids: Vec<RailInst>,
    pub still: usize,
    pub puffs: Vec<Puff>,
}

/// Lines laid out but not yet levelled: they wait for the ground read along them.
pub struct Survey {
    paths: Vec<Vec<DVec2>>,
    cell_m: f64,
}

impl Survey {
    /// Settlement pairs are considered shortest-first; each takes its least-cost land route.
    pub(super) fn new(
        world: &World,
        cell_m: f64,
        towns: &[Settlement],
        drawn_ground: Option<&super::river_level::GroundHeights>,
    ) -> Self {
        let mut pairs: Vec<(usize, usize)> =
            (0..towns.len()).flat_map(|a| (a + 1..towns.len()).map(move |b| (a, b))).collect();
        pairs.sort_by(|p, q| {
            let d = |(a, b): (usize, usize)| towns[a].hearth.distance_squared(towns[b].hearth);
            d(*p).total_cmp(&d(*q))
        });
        let mut group: Vec<usize> = (0..towns.len()).collect();
        let mut field = CostField::new(world, cell_m, towns, drawn_ground);
        let mut paths = Vec::new();
        for (a, b) in pairs {
            if group[a] == group[b] {
                continue;
            }
            let Some(cells) = field.way(&towns[a], &towns[b]) else { continue };
            field.occupy(&cells);
            let points = ease(&cells, cell_m);
            paths.push(points);
            let (from, to) = (group[b], group[a]);
            group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
        }
        Self { paths, cell_m }
    }

    /// Where to read the drawn ground.
    pub fn probes(&self) -> Vec<[f32; 2]> {
        let mut out = Vec::new();
        for path in &self.paths {
            for w in path.windows(2) {
                out.extend((0..READS).map(|k| w[0].lerp(w[1], k as f64 / READS as f64)));
            }
            out.extend(path.last());
        }
        out.iter().map(|p| [p.x as f32, p.y as f32]).collect()
    }

    /// Sets the levels from the ground read at `probes`: x bed, y water level, z bank distance.
    pub(super) fn level(
        self,
        read: &[[f32; 4]],
        drawn_ground: Option<&super::river_level::GroundHeights>,
    ) -> Railways {
        let mut at = 0;
        let mut lines = Vec::new();
        for points in self.paths {
            let mut g = Vec::with_capacity((points.len() - 1) * READS + 1);
            for span in points.windows(2) {
                for k in 0..READS {
                    let p = span[0].lerp(span[1], k as f64 / READS as f64);
                    g.push(route_ground_read(read[at], p, drawn_ground));
                    at += 1;
                }
            }
            g.push(route_ground_read(read[at], *points.last().expect("a route has points"), drawn_ground));
            at += 1;
            let line = level_line(points, &g, self.cell_m);
            lines.push(line);
        }
        Railways { lines }
    }
}

fn route_ground_read(
    mut sample: [f32; 4],
    p: DVec2,
    drawn_ground: Option<&super::river_level::GroundHeights>,
) -> [f32; 4] {
    if sample[1] <= sample[0] {
        if let Some(y) = drawn_ground.and_then(|ground| ground.at(p)) {
            sample[0] = y as f32;
        }
    }
    sample
}

/// Gives a centreline its rail level and what carries it, from `READS` readings a step.
fn level_line(points: Vec<DVec2>, read: &[[f32; 4]], cell_m: f64) -> Line {
    let n = points.len();
    let step = STEP_M;
    // Each point stands for a stretch of ground: average the fine relief in that stretch but
    // keep the highest water level, so a narrow rough patch does not force a whole viaduct.
    let about = |i: usize| &read[(i * READS).saturating_sub(READS - 1)..(i * READS + READS).min(read.len())];
    let ground: Vec<f64> = (0..n)
        .map(|i| about(i).iter().map(|r| r[0] as f64).sum::<f64>() / about(i).len() as f64)
        .collect();
    let water: Vec<Option<f64>> = (0..n)
        .map(|i| about(i).iter().filter(|r| r[1] > r[0] && r[1] > -1.0e4).map(|r| r[1] as f64).reduce(f64::max))
        .collect();
    let wet = |i: usize| water[i].is_some();
    // The land the line crosses: over water the banks count, not the bed.
    let land: Vec<f64> = (0..n).map(|i| water[i].map_or(ground[i], |y| y + WATER_CLEAR_M)).collect();
    // Constant blends of these grade-feasible envelopes also obey the grade limit. Try several
    // blends and keep the one with the least construction cost.
    let grade = MAX_GRADE * step;
    let reach = |v: &[f64], up: f64| {
        let mut e: Vec<f64> = v.iter().map(|y| y * up).collect();
        for i in 1..n {
            e[i] = e[i].max(e[i - 1] - grade);
        }
        for i in (0..n - 1).rev() {
            e[i] = e[i].max(e[i + 1] - grade);
        }
        e.iter().map(|y| y * up).collect::<Vec<f64>>()
    };
    let eased = blur(&land, 6.0);
    let (mut hi, mut lo) = (reach(&eased, 1.0), reach(&eased, -1.0));
    let flat = ((PLATFORM_M + 60.0) / step) as usize;
    // Clear of the water, on approaches of the allowed grade.
    let clear: Vec<f64> = (0..n).map(|i| if wet(i) { land[i] } else { -1.0e4 }).collect();
    let clear = reach(&clear, 1.0);
    let fill_bias = (MAX_CUT_M - MAX_FILL_M) * 0.5;
    for i in 0..n {
        lo[i] = lo[i] - fill_bias;
        hi[i] = hi[i] - fill_bias;
        lo[i] = lo[i].max(clear[i]);
        hi[i] = hi[i].max(clear[i]);
    }
    let mut best: Option<(f32, Line)> = None;
    for mix in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let mut level: Vec<f64> = lo
            .iter()
            .zip(&hi)
            .map(|(low, high)| low + (high - low) * mix)
            .collect();
        // Stations stand level.
        if n > 2 * flat + 2 {
            let start = level[flat];
            level[..flat].fill(start);
            let end = level[n - 1 - flat];
            level[n - flat..].fill(end);
        }
        let mut level = blur(&level, 3.0);
        optimize_profile(&mut level, &lo, &hi, &clear, &ground, &land, &water, flat, cell_m);
        let mut way: Vec<Way> = (0..n - 1)
            .map(|i| classify_segment(level[i], level[i + 1], ground[i], ground[i + 1], land[i], land[i + 1], wet(i), wet(i + 1)))
            .collect();
        // A structure is built whole: short gaps of earth between two of a kind join them.
        for kind in [Way::Viaduct, Way::Tunnel] {
            let mut last: Option<usize> = None;
            for i in 0..way.len() {
                if way[i] == kind {
                    if let Some(l) = last.filter(|l| i - l <= 4 && way[l + 1..i].iter().all(|w| *w == Way::Earth)) {
                        way[l + 1..i].fill(kind);
                    }
                    last = Some(i);
                }
            }
        }
        let line = Line {
            points: points.clone(),
            step,
            level,
            ground: ground.clone(),
            way,
        };
        let cost = line_construction_cost(&line, cell_m);
        if best.as_ref().map_or(true, |(best_cost, _)| cost < *best_cost) {
            best = Some((cost, line));
        }
    }
    best.expect("at least one grade-feasible profile").1
}

fn line_construction_cost(line: &Line, cell_m: f64) -> f32 {
    (0..line.way.len())
        .map(|i| line_construction_surcharge(line, i, cell_m))
        .sum::<f32>()
        * (line.step / cell_m) as f32
}

fn line_construction_surcharge(line: &Line, i: usize, cell_m: f64) -> f32 {
    segment_construction_surcharge(
        line.way[i],
        line.level[i],
        line.level[i + 1],
        line.ground[i],
        line.ground[i + 1],
        cell_m,
    )
}

fn classify_segment(level_a: f64, level_b: f64, ground_a: f64, ground_b: f64, land_a: f64, land_b: f64, wet_a: bool, wet_b: bool) -> Way {
    let fill = (level_a - ground_a).max(level_b - ground_b);
    let cut = (land_a - level_a).min(land_b - level_b);
    if fill > MAX_FILL_M || wet_a || wet_b {
        Way::Viaduct
    } else if cut > MAX_CUT_M {
        Way::Tunnel
    } else {
        Way::Earth
    }
}

fn segment_construction_surcharge(way: Way, level_a: f64, level_b: f64, ground_a: f64, ground_b: f64, cell_m: f64) -> f32 {
    match way {
        Way::Viaduct => {
            let height = (level_a - ground_a).max(level_b - ground_b).max(0.0);
            BRIDGE_COST + height as f32 / cell_m as f32 * VIADUCT_HEIGHT_COST
        }
        Way::Tunnel => TUNNEL_COST,
        Way::Earth => {
            let depth = (level_a - ground_a).abs().max((level_b - ground_b).abs());
            depth as f32 / cell_m as f32 * EARTHWORK_COST
        }
    }
}

fn optimize_profile(
    level: &mut [f64],
    lo: &[f64],
    hi: &[f64],
    clear: &[f64],
    ground: &[f64],
    land: &[f64],
    water: &[Option<f64>],
    flat: usize,
    cell_m: f64,
) {
    let n = level.len();
    let grade = MAX_GRADE * STEP_M;
    let station_flat = n > 2 * flat + 2;
    for _ in 0..4 {
        for i in (1..n - 1).chain((1..n - 1).rev()) {
            if station_flat && (i < flat || i >= n - flat) {
                continue;
            }
            let mut low = lo[i].max(clear[i]);
            let mut high = hi[i].max(clear[i]);
            low = low.max(level[i - 1] - grade).max(level[i + 1] - grade);
            high = high.min(level[i - 1] + grade).min(level[i + 1] + grade);
            if low > high {
                continue;
            }

            let candidates = [
                low,
                high,
                level[i],
                ground[i],
                ground[i] + MAX_FILL_M,
                land[i] - MAX_CUT_M,
            ];
            let mut best_level = level[i];
            let mut best_cost = profile_vertex_cost(i, level[i], level, ground, land, water, cell_m);
            for candidate in candidates {
                let candidate = candidate.clamp(low, high);
                let cost = profile_vertex_cost(i, candidate, level, ground, land, water, cell_m);
                if cost < best_cost {
                    best_cost = cost;
                    best_level = candidate;
                }
            }
            level[i] = best_level;
        }
    }
}

fn profile_vertex_cost(i: usize, candidate: f64, level: &[f64], ground: &[f64], land: &[f64], water: &[Option<f64>], cell_m: f64) -> f32 {
    let mut cost = 0.0;
    if i > 0 {
        let way = classify_segment(level[i - 1], candidate, ground[i - 1], ground[i], land[i - 1], land[i], water[i - 1].is_some(), water[i].is_some());
        cost += segment_construction_surcharge(way, level[i - 1], candidate, ground[i - 1], ground[i], cell_m);
    }
    if i + 1 < level.len() {
        let way = classify_segment(candidate, level[i + 1], ground[i], ground[i + 1], land[i], land[i + 1], water[i].is_some(), water[i + 1].is_some());
        cost += segment_construction_surcharge(way, candidate, level[i + 1], ground[i], ground[i + 1], cell_m);
    }
    cost
}

/// Gaussian smoothing along a line, `sigma` in samples; the ends hold.
fn blur(v: &[f64], sigma: f64) -> Vec<f64> {
    let r = (sigma * 3.0).ceil() as i64;
    let n = v.len() as i64;
    (0..n)
        .map(|i| {
            let (mut sum, mut wsum) = (0.0, 0.0);
            // The window narrows toward an end, so the end keeps its place.
            let r = r.min(i).min(n - 1 - i);
            for k in -r..=r {
                let w = (-(k * k) as f64 / (2.0 * sigma * sigma)).exp();
                sum += v[(i + k) as usize] * w;
                wsum += w;
            }
            sum / wsum
        })
        .collect()
}

fn resample(p: &[DVec2], step: f64) -> Vec<DVec2> {
    let total: f64 = p.windows(2).map(|w| w[0].distance(w[1])).sum();
    let n = (total / step).floor().max(1.0) as usize;
    let mut out = Vec::with_capacity(n + 1);
    let (mut i, mut from) = (0, 0.0);
    for k in 0..=n {
        let s = k as f64 * step;
        while i + 2 < p.len() && from + p[i].distance(p[i + 1]) < s {
            from += p[i].distance(p[i + 1]);
            i += 1;
        }
        let d = p[i].distance(p[i + 1]).max(1e-9);
        out.push(p[i].lerp(p[i + 1], ((s - from) / d).min(1.0)));
    }
    out
}

/// A cell path as a line a train could take: sharp turns eased over some 300 m.
fn ease(cells: &[DVec2], cell_m: f64) -> Vec<DVec2> {
    let p = resample(&cells.iter().map(|c| *c * cell_m).collect::<Vec<_>>(), STEP_M);
    let x = blur(&p.iter().map(|q| q.x).collect::<Vec<_>>(), 15.0);
    let y = blur(&p.iter().map(|q| q.y).collect::<Vec<_>>(), 15.0);
    let q: Vec<DVec2> = x.into_iter().zip(y).map(|(x, y)| DVec2::new(x, y)).collect();
    resample(&q, STEP_M)
}

/// What it costs to build over each world cell.
struct CostField<'a> {
    w: usize,
    h: usize,
    cell_m: f64,
    drawn_ground: Option<&'a super::river_level::GroundHeights>,
    /// Raw ground and the water surface where one is present (`-1e5` otherwise).
    ground: Vec<f32>,
    water: Vec<f32>,
    /// Surface height, raised to clear water; NaN where a settlement must be avoided.
    height: Vec<f32>,
    /// Whether a cell can hold a station at the end of a line.
    land: Vec<bool>,
    /// Construction cost per unit of distance through each cell.
    extra: Vec<f32>,
}

impl<'a> CostField<'a> {
    fn new(
        world: &World,
        cell_m: f64,
        towns: &[Settlement],
        drawn_ground: Option<&'a super::river_level::GroundHeights>,
    ) -> Self {
        let t = &world.terrain;
        let (w, h) = (t.width, t.height);
        let mut ground = vec![0.0; w * h];
        let mut water = vec![-1.0e5; w * h];
        let mut height = vec![0.0; w * h];
        let mut land = vec![false; w * h];
        let mut extra = vec![0.0; w * h];
        for i in 0..w * h {
            land[i] = t.is_land(i);
            let river = t.flags[i] & (flags::IS_RIVER | flags::IS_ESTUARY) != 0;
            ground[i] = t.elevation_m[i];
            if !land[i] || river || t.water_level_m[i] > ground[i] {
                water[i] = if river {
                    t.water_level_m[i].max(ground[i] + 0.1)
                } else {
                    t.water_level_m[i]
                };
            }
            let p = DVec2::new(((i % w) as f64 + 0.5) * cell_m, ((i / w) as f64 + 0.5) * cell_m);
            let route_ground = if land[i] && water[i] <= ground[i] {
                drawn_ground.and_then(|g| g.at(p)).unwrap_or(f64::from(ground[i])) as f32
            } else {
                ground[i]
            };
            height[i] = if water[i] > route_ground {
                water[i] + WATER_CLEAR_M as f32
            } else {
                route_ground
            };
            let relief = if land[i] { local_relief(t, i) } else { 0.0 };
            extra[i] = construction_cost(land[i], t.flags[i], relief, cell_m as f32);
        }
        // Not through the villages or their fields.
        for st in towns {
            let r = st.radius() + 30.0;
            let c = st.hearth / cell_m;
            let k = (r / cell_m).ceil() as i64 + 1;
            for y in c.y as i64 - k..=c.y as i64 + k {
                for x in c.x as i64 - k..=c.x as i64 + k {
                    let p = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                    if x >= 0 && y >= 0 && x < w as i64 && y < h as i64 && (p - c).length() * cell_m < r {
                        let i = y as usize * w + x as usize;
                        if land[i] {
                            height[i] = f32::NAN;
                        }
                    }
                }
            }
        }
        Self { w, h, cell_m, drawn_ground, ground, water, height, land, extra }
    }

    /// Later lines keep off this one.
    fn occupy(&mut self, cells: &[DVec2]) {
        for c in cells {
            for dy in -2..=2_i64 {
                for dx in -2..=2_i64 {
                    let (x, y) = (c.x as i64 + dx, c.y as i64 + dy);
                    if x >= 0 && y >= 0 && x < self.w as i64 && y < self.h as i64 {
                        self.extra[y as usize * self.w + x as usize] += 12.0;
                    }
                }
            }
        }
    }

    /// Cells just outside a village, where a station can stand.
    fn ring(&self, st: &Settlement) -> Vec<usize> {
        let r = st.radius();
        let c = st.hearth;
        let k = ((r + 260.0) / self.cell_m) as i64 + 1;
        let (cx, cy) = ((c.x / self.cell_m) as i64, (c.y / self.cell_m) as i64);
        let mut out = Vec::new();
        for y in (cy - k).max(0)..=(cy + k).min(self.h as i64 - 1) {
            for x in (cx - k).max(0)..=(cx + k).min(self.w as i64 - 1) {
                let i = y as usize * self.w + x as usize;
                let d = DVec2::new(x as f64 + 0.5, y as f64 + 0.5).distance(c / self.cell_m) * self.cell_m;
                if d > r + 40.0
                    && d < r + 190.0
                    && self.land[i]
                    && self.height[i].is_finite()
                {
                    out.push(i);
                }
            }
        }
        out
    }

    /// Cheapest way from one village's edge to another's (cell centres, in cells).
    fn way(&mut self, from: &Settlement, to: &Settlement) -> Option<Vec<DVec2>> {
        let (starts, ends) = (self.ring(from), self.ring(to));
        self.route_with_profile_refinement(&starts, &ends)
    }

    fn route_with_profile_refinement(
        &self,
        starts: &[usize],
        ends: &[usize],
    ) -> Option<Vec<DVec2>> {
        self.refine_path(starts, ends, self.route(starts, ends)?)
    }

    fn refine_path(
        &self,
        starts: &[usize],
        ends: &[usize],
        mut path: Vec<DVec2>,
    ) -> Option<Vec<DVec2>> {
        let mut profile_cost = vec![0.0; self.extra.len()];
        let mut best = path.clone();
        let mut best_cost = f32::INFINITY;
        for round in 0..PROFILE_REFINEMENT_ROUNDS {
            let points = ease(&path, self.cell_m);
            let line = self.estimate_line(&points);
            let cost = self.profile_cost(&line);
            if cost < best_cost {
                best_cost = cost;
                best.clone_from(&path);
            }
            if round + 1 == PROFILE_REFINEMENT_BASE_ROUNDS {
                let best_line = self.estimate_line(&ease(&best, self.cell_m));
                let viaduct_m = best_line.way.iter().filter(|w| **w == Way::Viaduct).count() as f64 * best_line.step;
                if viaduct_m / best_line.length() <= PROFILE_REFINEMENT_VIADUCT_SHARE {
                    break;
                }
            }
            self.price_profile(&points, &line, &mut profile_cost);
            let Some(next) = self.route_with_profile(starts, ends, &profile_cost) else {
                break;
            };
            if next == path {
                break;
            }
            path = next;
        }
        let points = ease(&path, self.cell_m);
        let final_line = self.estimate_line(&points);
        if self.profile_cost(&final_line) < best_cost {
            best = path;
        }
        Some(best)
    }

    /// Cheapest route between sets of cells, with construction priced along each move.
    fn route(&self, starts: &[usize], ends: &[usize]) -> Option<Vec<DVec2>> {
        self.route_with_profile(starts, ends, &[])
    }

    fn route_with_profile(
        &self,
        starts: &[usize],
        ends: &[usize],
        profile_cost: &[f32],
    ) -> Option<Vec<DVec2>> {
        use std::{cmp::Reverse, collections::BinaryHeap};
        // Eight neighbours and the knight's moves between them, for sixteen headings.
        const MOVES: [(i64, i64); 16] = [
            (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1),
            (2, 1), (1, 2), (-1, 2), (-2, 1), (-2, -1), (-1, -2), (1, -2), (2, -1),
        ];
        let goal: std::collections::HashSet<usize> = ends.iter().copied().collect();
        if goal.is_empty() || starts.is_empty() {
            return None;
        }
        let mut cost = vec![f32::INFINITY; self.w * self.h];
        let mut back = vec![u32::MAX; self.w * self.h];
        let mut open = BinaryHeap::new();
        let (min_x, max_x, min_y, max_y) = ends.iter().fold(
            (self.w as f32, 0.0_f32, self.h as f32, 0.0_f32),
            |(min_x, max_x, min_y, max_y), &end| {
                let x = (end % self.w) as f32 + 0.5;
                let y = (end / self.w) as f32 + 0.5;
                (min_x.min(x), max_x.max(x), min_y.min(y), max_y.max(y))
            },
        );
        let left = |i: usize| -> f32 {
            let x = (i % self.w) as f32 + 0.5;
            let y = (i / self.w) as f32 + 0.5;
            let dx = (min_x - x).max(0.0) + (x - max_x).max(0.0);
            let dy = (min_y - y).max(0.0) + (y - max_y).max(0.0);
            (dx * dx + dy * dy).sqrt()
        };
        // Costs are finite and positive, so their bits order as they do.
        for &i in starts {
            if i >= cost.len() || !self.height[i].is_finite() {
                continue;
            }
            cost[i] = 0.0;
            open.push(Reverse((left(i).to_bits(), i)));
        }
        while let Some(Reverse((priority, i))) = open.pop() {
            if f32::from_bits(priority) > cost[i] + left(i) {
                continue;
            }
            if goal.contains(&i) {
                let mut path = Vec::new();
                let mut k = i;
                loop {
                    path.push(DVec2::new((k % self.w) as f64 + 0.5, (k / self.w) as f64 + 0.5));
                    if back[k] == u32::MAX {
                        break;
                    }
                    k = back[k] as usize;
                }
                path.reverse();
                return (path.len() > 8).then_some(path);
            }
            let (x, y) = ((i % self.w) as i64, (i / self.w) as i64);
            for (dx, dy) in MOVES {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= self.w as i64 || ny >= self.h as i64 {
                    continue;
                }
                let j = ny as usize * self.w + nx as usize;
                if !self.height[j].is_finite() {
                    continue;
                }
                let len = ((dx * dx + dy * dy) as f32).sqrt();
                let Some((construction, rise)) = self.edge_cost(i, dx, dy, profile_cost) else {
                    continue;
                };
                let grade = rise / (len * self.cell_m as f32);
                let steep = (grade / MAX_GRADE as f32).powi(2).min(60.0);
                let grade_excess = rise - MAX_GRADE as f32 * len * self.cell_m as f32;
                let earthwork = grade_excess.max(0.0) / self.cell_m as f32 * EXCESS_GRADE_COST;
                let c = cost[i] + len * (1.0 + steep + construction) + earthwork;
                if c < cost[j] {
                    cost[j] = c;
                    back[j] = i as u32;
                    open.push(Reverse(((c + left(j)).to_bits(), j)));
                }
            }
        }
        None
    }

    /// Average costs over touched cells, but measure grade only along the move's centreline.
    /// The side cells at a grid-corner crossing still prevent moves skipping structures or towns.
    fn edge_cost(&self, i: usize, dx: i64, dy: i64, profile_cost: &[f32]) -> Option<(f32, f32)> {
        let (x0, y0) = ((i % self.w) as i64, (i / self.w) as i64);
        let mut touched = [usize::MAX; 16];
        let mut count = 0;
        let mut total = 0.0;
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        let mut add = |x: i64, y: i64, for_grade: bool| -> bool {
            if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
                return false;
            }
            let cell = y as usize * self.w + x as usize;
            if !self.height[cell].is_finite() {
                return false;
            }
            if !touched[..count].contains(&cell) {
                touched[count] = cell;
                count += 1;
                total += self.extra[cell] + profile_cost.get(cell).copied().unwrap_or(0.0);
            }
            if for_grade {
                low = low.min(self.height[cell]);
                high = high.max(self.height[cell]);
            }
            true
        };
        if !add(x0, y0, true) {
            return None;
        }
        let (mut x, mut y) = (x0, y0);
        let (mut ix, mut iy) = (0_i64, 0_i64);
        let (nx, ny) = (dx.abs(), dy.abs());
        let (sx, sy) = (dx.signum(), dy.signum());
        while ix < nx || iy < ny {
            if ix == nx {
                y += sy;
                iy += 1;
            } else if iy == ny {
                x += sx;
                ix += 1;
            } else {
                let x_cross = (1 + 2 * ix) * ny;
                let y_cross = (1 + 2 * iy) * nx;
                if x_cross == y_cross {
                    if !add(x + sx, y, false) || !add(x, y + sy, false) {
                        return None;
                    }
                    x += sx;
                    y += sy;
                    ix += 1;
                    iy += 1;
                } else if x_cross < y_cross {
                    x += sx;
                    ix += 1;
                } else {
                    y += sy;
                    iy += 1;
                }
            }
            if !add(x, y, true) {
                return None;
            }
        }
        Some((total / count as f32, high - low))
    }

    fn estimate_line(&self, points: &[DVec2]) -> Line {
        let read = self.terrain_samples(points);
        level_line(points.to_vec(), &read, self.cell_m)
    }

    fn terrain_samples(&self, points: &[DVec2]) -> Vec<[f32; 4]> {
        let mut read = Vec::with_capacity((points.len() - 1) * READS + 1);
        for span in points.windows(2) {
            for k in 0..READS {
                read.push(self.terrain_read(span[0].lerp(span[1], k as f64 / READS as f64)));
            }
        }
        read.push(self.terrain_read(*points.last().expect("a route has at least two points")));
        read
    }

    fn terrain_read(&self, p: DVec2) -> [f32; 4] {
        let x = (p.x / self.cell_m).floor() as i64;
        let y = (p.y / self.cell_m).floor() as i64;
        let x = x.clamp(0, self.w as i64 - 1) as usize;
        let y = y.clamp(0, self.h as i64 - 1) as usize;
        let i = y * self.w + x;
        let ground = if self.land[i] && self.water[i] <= self.ground[i] {
            self.drawn_ground.and_then(|g| g.at(p)).unwrap_or(f64::from(self.ground[i])) as f32
        } else {
            self.ground[i]
        };
        [ground, self.water[i], 0.0, 0.0]
    }

    fn profile_cost(&self, line: &Line) -> f32 {
        (line.length() / self.cell_m) as f32 + line_construction_cost(line, self.cell_m)
    }

    fn profile_surcharge(&self, line: &Line, i: usize) -> f32 {
        line_construction_surcharge(line, i, self.cell_m)
    }

    fn price_profile(&self, points: &[DVec2], line: &Line, profile_cost: &mut [f32]) {
        // Count each costly corridor once per candidate, then penalize revisits across searches.
        let mut candidate_cost = vec![0.0; profile_cost.len()];
        for i in 0..line.way.len() {
            let surcharge = self.profile_surcharge(line, i);
            if surcharge <= 0.0 {
                continue;
            }
            self.spread_profile_cost(
                points[i].lerp(points[i + 1], 0.5),
                surcharge,
                &mut candidate_cost,
            );
        }
        for (total, candidate) in profile_cost.iter_mut().zip(candidate_cost) {
            *total += candidate;
        }
    }

    fn spread_profile_cost(&self, p: DVec2, surcharge: f32, profile_cost: &mut [f32]) {
        let (cx, cy) = ((p.x / self.cell_m).floor() as i64, (p.y / self.cell_m).floor() as i64);
        for dy in -2..=2_i64 {
            for dx in -2..=2_i64 {
                let (x, y) = (cx + dx, cy + dy);
                if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
                    continue;
                }
                let distance = ((dx * dx + dy * dy) as f32).sqrt();
                if distance > 2.5 {
                    continue;
                }
                let i = y as usize * self.w + x as usize;
                if self.height[i].is_finite() {
                    profile_cost[i] = profile_cost[i].max(surcharge * (1.0 - distance / 3.0));
                }
            }
        }
    }
}

/// Local prominence estimates the cut/fill a grade-limited line would need before ground
/// is read back along the final, smoothed route.
fn local_relief(t: &crate::world::Terrain, i: usize) -> f32 {
    let (x, y) = ((i % t.width) as i64, (i / t.width) as i64);
    let mut sum = 0.0;
    let mut count = 0;
    for dy in -1..=1 {
        for dx in -1..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            if let Some(j) = t.index(x + dx, y + dy).filter(|&j| t.is_land(j)) {
                sum += t.elevation_m[j];
                count += 1;
            }
        }
    }
    if count == 0 {
        0.0
    } else {
        t.elevation_m[i] - sum / count as f32
    }
}

fn construction_cost(is_land: bool, cell_flags: u8, relief_m: f32, cell_m: f32) -> f32 {
    if !is_land {
        return BRIDGE_COST;
    }
    let mut cost = if cell_flags & (flags::IS_RIVER | flags::IS_ESTUARY) != 0 {
        BRIDGE_COST
    } else {
        0.0
    };
    if cell_flags & flags::IS_COAST != 0 {
        cost += BEACH_COST;
    }
    if cell_flags & (flags::IS_RIVER | flags::IS_ESTUARY) == 0 {
        if relief_m > MAX_CUT_M as f32 {
            cost += TUNNEL_COST;
        } else if relief_m > 0.0 {
            cost += relief_m / cell_m * EARTHWORK_COST;
        }
    }
    cost
}

fn hash(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 13)
}

/// A vehicle of a train: what it is, its look, its length over the buffers (m).
type Vehicle = (Kind, u32, f64);

const COACH: Vehicle = (Kind::Coach, 0, 23.0);
const VAN: Vehicle = (Kind::Coach, 1, 17.0);
const COAL: Vehicle = (Kind::Wagon, 0, 13.0);
const LOGS: Vehicle = (Kind::Wagon, 1, 15.0);
const BOX: Vehicle = (Kind::Wagon, 2, 13.5);
const ENGINE_M: f64 = 19.0;
const TENDER_M: f64 = 10.5;

/// A train working to and fro on one stretch, with an engine at either end.
struct Train {
    s0: f64,
    s1: f64,
    phase: f64,
    goods: bool,
    cars: Vec<Vehicle>,
    seed: u32,
}

impl Train {
    fn new(s0: f64, s1: f64, seed: u32) -> Self {
        let goods = seed & 1 == 1;
        let cars = if goods {
            (0..7).map(|k| [COAL, LOGS, BOX, COAL, BOX][hash(seed, k) as usize % 5]).collect()
        } else {
            vec![VAN, COACH, COACH, COACH]
        };
        Self { s0, s1, phase: (hash(seed, 77) % 1000) as f64 / 1000.0, goods, cars, seed }
    }

    fn length(&self) -> f64 {
        2.0 * (ENGINE_M + TENDER_M) + self.cars.iter().map(|c| c.2).sum::<f64>()
    }

    /// Where its middle stands at either halt.
    fn halts(&self) -> (f64, f64) {
        let half = self.length() * 0.5 + 6.0;
        (self.s0 + half, self.s1 - half)
    }

    /// Its top speed, how long it takes to reach it, and how long the way takes.
    fn pace(&self) -> (f64, f64, f64) {
        let (a, b) = self.halts();
        let dist = (b - a).max(0.0);
        let top = TOP_SPEED.min((dist * ACCEL).sqrt()) * if self.goods { 0.8 } else { 1.0 };
        let ramp = top / ACCEL;
        (top, ramp, if top > 0.0 { dist / top + ramp } else { 0.0 })
    }

    fn dwell(&self) -> f64 {
        if self.goods { DWELL_S } else { BOARDING_S }
    }

    /// Where the train's middle is, how fast it goes and how hard its engine pulls (0..1).
    fn motion(&self, time_s: f64) -> (f64, f64, f64) {
        let (a, b) = self.halts();
        let dist = (b - a).max(0.0);
        let (top, ramp, run) = self.pace();
        let leg = run + self.dwell();
        let t = (time_s + self.phase * 2.0 * leg).rem_euclid(2.0 * leg);
        let (back, t) = (t >= leg, t % leg);
        let (x, v, pull) = if t >= run {
            (dist, 0.0, 0.0)
        } else if t < ramp {
            (0.5 * ACCEL * t * t, ACCEL * t, 1.0)
        } else if t > run - ramp {
            let r = run - t;
            (dist - 0.5 * ACCEL * r * r, ACCEL * r, 0.1)
        } else {
            (0.5 * ACCEL * ramp * ramp + top * (t - ramp), top, 0.55)
        };
        if back { (b - x, -v, pull) } else { (a + x, v, pull) }
    }

    fn draw(&self, line: &Line, time_s: f64, origin: &FloatingOrigin, near: &dyn Fn(DVec3) -> bool, out: &mut Drawn) {
        let (mid, _, _) = self.motion(time_s);
        if !near(line.at(mid)) {
            return;
        }
        let mut at = mid - self.length() * 0.5;
        let livery = self.goods as u32;
        let head = [(Kind::Loco, livery, ENGINE_M), (Kind::Tender, livery, TENDER_M)];
        let all = head.iter().chain(&self.cars).chain(head.iter().rev());
        let last = self.cars.len() + 2;
        for (k, (kind, variant, len)) in all.enumerate() {
            let c = at + len * 0.5;
            at += len;
            // Carried on its two bogies, so it cuts the corner of a curve as a stiff body does.
            let (p, q) = (line.at(c - len * 0.32), line.at(c + len * 0.32));
            let m = (p + q) * 0.5;
            let d = q - p;
            let run = (d.x * d.x + d.z * d.z).sqrt().max(1e-6);
            // The leading engine faces back down the line, the other one up it.
            let turned = k < 2;
            debug_assert!(k < 2 || k < last || matches!(kind, Kind::Loco | Kind::Tender));
            let l = origin.to_local(m);
            let flip = if turned { -1.0 } else { 1.0 };
            let riders = if *kind == Kind::Coach && *variant == 0 { self.riders(k as u32, time_s) } else { (0, 0) };
            out.solids.push(RailInst {
                pos_yaw: [l.x, l.y, l.z, (flip * d.z).atan2(flip * d.x) as f32],
                run: [*len as f32, (flip * d.y / run) as f32, 0.0, (flip * c) as f32],
                anchor: [l.x, l.y, l.z, 0.6],
                look: [*kind as u32, *variant | riders.0 << 8, hash(self.seed, k as u32) & 0xffff, riders.1],
            });
        }
    }

    /// Steam left behind by the engine that leads, puff by puff, where the engine was then.
    fn steam(&self, line: &Line, time_s: f64, origin: &FloatingOrigin, near: &dyn Fn(DVec3) -> bool, out: &mut Drawn) {
        if !near(line.at(self.motion(time_s).0)) {
            return;
        }
        let newest = (time_s / PUFF_EVERY_S).floor();
        for k in 0..(PUFF_LIFE_S / PUFF_EVERY_S) as i64 {
            let born = (newest - k as f64) * PUFF_EVERY_S;
            let age_s = time_s - born;
            let (mid, v, pull) = self.motion(born);
            // The engine at the end it is heading for; at rest, the one that brought it in.
            let ahead = if v == 0.0 { if mid > (self.s0 + self.s1) * 0.5 { 1.0 } else { -1.0 } } else { v.signum() };
            let id = (newest as i64 - k) as u32;
            let r0 = (hash(self.seed, id) & 1023) as f64 / 1023.0;
            let r1 = (hash(self.seed ^ 0x55, id) & 1023) as f64 / 1023.0;
            // Working hard the exhaust beats: four blasts a turn of the wheels, run together at
            // speed. Coasting it drifts out as one thin ribbon, sooner gone.
            let life = PUFF_LIFE_S * (0.55 + 0.45 * pull);
            if age_s >= life {
                continue;
            }
            let beat = 0.65 + 0.45 * pull * (mid * 0.55).sin();
            // At rest it only simmers.
            if (v == 0.0 && r0 > 0.12) || r0 > 0.35 + beat {
                continue;
            }
            let s = mid + ahead * (self.length() * 0.5 - ENGINE_M * CHIMNEY_AT);
            let p = line.at(s);
            // Thrown up, then slowed by the air and carried off on the wind (prop_fields WIND).
            let up = 8.6 + (4.0 + 8.0 * pull) * (1.0 - (-age_s * 1.5).exp()) + 0.9 * age_s;
            let blow = 3.4 * (age_s - (1.0 - (-age_s * 1.2).exp()) / 1.2);
            // It leaves with the engine's own speed and drops back as the air stops it.
            let carry = v * 0.35 * (1.0 - (-age_s * 2.5).exp()) / 2.5;
            let ahead_p = line.at(s + v.signum());
            let dir = (ahead_p - p).normalize_or_zero();
            let c = p
                + dir * carry
                + DVec3::new(0.57 * blow + (r0 - 0.5) * (0.6 + age_s * 1.1), up + (r1 - 0.5) * (0.3 + age_s * 0.9), -0.82 * blow + (hash(id, 9) % 100) as f64 * 0.01 * (0.6 + age_s * 1.1));
            let a = age_s / life;
            let grow = 0.6 + (1.2 + 1.5 * pull) * (1.0 - (-age_s * 0.7).exp());
            let r = grow * (0.8 - 0.25 * pull + (0.5 + 0.4 * pull) * r1) * (1.0 - a).sqrt() * (0.72 + 0.28 * pull);
            let l = origin.to_local(c);
            out.puffs.push(Puff { centre: [l.x, l.y, l.z, r as f32], age: [a as f32, r0 as f32, pull as f32, 0.0] });
        }
    }
}

/// The compartments of a coach (`coach_paint` in art/railway.wgsl) and how long each is (m).
pub const BAYS: u32 = 6;
const BAY_M: f64 = 3.4;

/// A passenger train at a platform, for whoever moves the passengers.
pub struct Call<'a> {
    pub line: &'a Line,
    train: &'a Train,
    /// The run that ends here, counted from the start of time, and the one that left last
    /// from a platform before it: who that carried gets off here.
    pub run: i64,
    pub run_before: i64,
    pub stops_s: f64,
    /// Along the line: the middle of the train as it stands, and the station's door.
    middle: f64,
    pub exit: f64,
}

impl Call<'_> {
    /// Who has the seat by the window of compartment `seat`, if anybody travels in it, when
    /// the train leaves at the end of `run`.
    pub fn rider(&self, run: i64, seat: u32) -> Option<u32> {
        self.train.rider(run, seat)
    }

    pub fn seats(&self) -> u32 {
        self.train.coaches().count() as u32 * BAYS
    }

    /// Where along the line the door of a compartment stands.
    pub fn door(&self, seat: u32) -> f64 {
        let (_, middle) = self.train.coaches().nth((seat / BAYS) as usize).expect("a seat is in a coach");
        self.middle + middle + (f64::from(seat % BAYS) + 0.5 - f64::from(BAYS) * 0.5) * BAY_M
    }

    /// When whoever has `seat` climbs in, and whoever had it is down on the platform.
    pub fn boards_s(&self, seat: u32) -> f64 {
        self.stops_s + BOARDS_AFTER_S + f64::from(hash(seat, 5) % 100) * 0.05
    }

    pub fn alights_s(&self, seat: u32) -> f64 {
        self.stops_s + ALIGHTS_AFTER_S + f64::from(hash(seat, 6) % 100) * 0.03
    }
}

const ALIGHTS_AFTER_S: f64 = 1.2;
const BOARDS_AFTER_S: f64 = 8.0;

impl Train {
    /// Each passenger coach: which vehicle of the train, and its middle from the train's (m).
    fn coaches(&self) -> impl Iterator<Item = (u32, f64)> + '_ {
        let mut at = -self.length() * 0.5 + ENGINE_M + TENDER_M;
        self.cars.iter().enumerate().filter_map(move |(k, (kind, variant, len))| {
            at += len;
            (*kind == Kind::Coach && *variant == 0).then_some((k as u32 + 2, at - len * 0.5))
        })
    }

    fn rider(&self, run: i64, seat: u32) -> Option<u32> {
        let id = hash(hash(self.seed ^ 0x51ED, run as i32 as u32), seat / BAYS).wrapping_add(seat % BAYS * 0x1_0001);
        (hash(id, 3) % 100 < 58).then_some(id)
    }

    /// Whether the end it halts at after `run` has a platform.
    fn has_platform(&self, run: i64, line: &Line) -> bool {
        if run.rem_euclid(2) == 0 { self.s1 >= line.length() - 1.0 } else { self.s0 <= 1.0 }
    }

    /// The run that ends at the halt at or after `time_s`, and when that halt begins.
    fn next_halt(&self, time_s: f64) -> (i64, f64) {
        let (_, _, run_s) = self.pace();
        let leg = run_s + self.dwell();
        let shift = self.phase * 2.0 * leg;
        let run = ((time_s + shift) / leg).floor() as i64;
        (run, run as f64 * leg + run_s - shift)
    }

    /// The seats taken in the coach that is vehicle `k`, as bits, and what their riders' ids
    /// count from. Those who board at a halt appear as they climb in.
    fn riders(&self, k: u32, time_s: f64) -> (u32, u32) {
        let Some(coach) = self.coaches().position(|c| c.0 == k) else { return (0, 0) };
        let (run, stops) = self.next_halt(time_s);
        let since = time_s - stops;
        // During a halt first the old riders leave, then the new come.
        let aboard = if since > BOARDS_AFTER_S { run } else { run - 1 };
        let mut seated = 0;
        for bay in 0..BAYS {
            let seat = coach as u32 * BAYS + bay;
            let there = if since > BOARDS_AFTER_S {
                since > BOARDS_AFTER_S + f64::from(hash(seat, 5) % 100) * 0.05 + 0.6
            } else {
                since < ALIGHTS_AFTER_S + f64::from(hash(seat, 6) % 100) * 0.03
            };
            seated |= u32::from(there && self.rider(aboard, seat).is_some()) << bay;
        }
        (seated, hash(hash(self.seed ^ 0x51ED, aboard as i32 as u32), coach as u32))
    }
}

/// How far behind its front the engine's chimney stands (share of its length); keep in step
/// with `CHIMNEY_AT` in art/railway.wgsl.
const CHIMNEY_AT: f64 = 0.16;

impl Railways {
    fn trains(&self) -> impl Iterator<Item = (&Line, Train)> + '_ {
        self.lines.iter().enumerate().flat_map(|(i, line)| {
            let n = (line.length() / SECTION_M).round().max(1.0);
            (0..n as u32).map(move |k| {
                let s = line.length() / n;
                (line, Train::new(k as f64 * s, (k + 1) as f64 * s, i as u32 * 2 + k))
            })
        })
    }

    /// Every halt of a passenger train at a platform between `from_s` and `to_s`.
    pub fn calls(&self, from_s: f64, to_s: f64, visit: &mut dyn FnMut(&Call)) {
        for (line, train) in self.trains() {
            if train.goods || line.points.len() < 24 {
                continue;
            }
            let (a, b) = train.halts();
            let mut at = from_s;
            loop {
                let (run, stops_s) = train.next_halt(at);
                if stops_s > to_s {
                    break;
                }
                let leaves_s = stops_s + train.dwell();
                if train.has_platform(run, line) {
                    let end = run.rem_euclid(2) == 0;
                    let run_before = if train.has_platform(run - 1, line) { run - 1 } else { run - 2 };
                    // `stations`: the building's middle, and its door's bay.
                    let exit = if end { line.length() - PLATFORM_M * 0.5 } else { PLATFORM_M * 0.5 } + 1.9;
                    let middle = if end { b } else { a };
                    visit(&Call { line, train: &train, run, run_before, stops_s, middle, exit });
                }
                at = leaves_s + 1.0;
            }
        }
    }

    /// The line's marks on the ground for the shaders (rail_ground.wgsl): a coarse grid of
    /// bins, then the segments they list.
    /// `[bins x, bins z, first segment word, segments]`, bin offsets, bin lists, segments
    /// (`x0 z0 x1 z1 level0 level1 half0 half1 way other-half`: half the strip's width on the
    /// platform's side at each end and on the other side; f32 bits).
    pub fn ground_words(&self, world_m: (f64, f64)) -> Vec<u32> {
        let mut segs: Vec<[f32; 10]> = Vec::new();
        for line in &self.lines {
            let n = line.points.len();
            // The strip widens toward a station, on the platform's side, over some 60 m.
            let half = |i: usize| {
                let from_end = i.min(n - 1 - i) as f64 * line.step;
                let t = ((PLATFORM_M + 70.0 - from_end) / 60.0).clamp(0.0, 1.0) as f32;
                FORMATION_HALF_M + (STATION_HALF_M - FORMATION_HALF_M) * t * t * (3.0 - 2.0 * t)
            };
            for i in 0..n - 1 {
                let (a, b) = (line.points[i], line.points[i + 1]);
                segs.push([
                    a.x as f32, a.y as f32, b.x as f32, b.y as f32,
                    line.level[i] as f32, line.level[i + 1] as f32, half(i), half(i + 1),
                    line.way[i] as u32 as f32, FORMATION_HALF_M,
                ]);
            }
        }
        if segs.is_empty() {
            return vec![0, 0, 4, 0];
        }
        let nx = (world_m.0 / BIN_M).ceil() as usize;
        let nz = (world_m.1 / BIN_M).ceil() as usize;
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nx * nz];
        for (i, s) in segs.iter().enumerate() {
            let cell = |v: f32, n: usize| ((v as f64 / BIN_M).floor().max(0.0) as usize).min(n - 1);
            for z in cell(s[1].min(s[3]) - REACH_M, nz)..=cell(s[1].max(s[3]) + REACH_M, nz) {
                for x in cell(s[0].min(s[2]) - REACH_M, nx)..=cell(s[0].max(s[2]) + REACH_M, nx) {
                    bins[z * nx + x].push(i as u32);
                }
            }
        }
        let listed: usize = bins.iter().map(Vec::len).sum();
        let first = 4 + nx * nz + 1 + listed;
        let mut out = vec![nx as u32, nz as u32, first as u32, segs.len() as u32];
        let mut at = (4 + nx * nz + 1) as u32;
        for b in &bins {
            out.push(at);
            at += b.len() as u32;
        }
        out.push(at);
        bins.iter().for_each(|b| out.extend_from_slice(b));
        segs.iter().for_each(|s| out.extend(s.iter().map(|v| v.to_bits())));
        out
    }

    /// The buildings beside the platforms, drawn as houses.
    pub fn stations(&self) -> Vec<settlement::House> {
        let mut out = Vec::new();
        for (k, line) in self.lines.iter().enumerate() {
            for end in [0.0, line.length()] {
                let mid = (end - PLATFORM_M * 0.5 * (end * 2.0 / line.length() - 1.0)).clamp(0.0, line.length());
                let (a, b) = (line.at(mid - 4.0), line.at(mid + 4.0));
                let d = b - a;
                let along = DVec2::new(d.x, d.z).normalize_or_zero();
                let across = DVec2::new(-along.y, along.x);
                let c = DVec2::new((a.x + b.x) * 0.5, (a.z + b.z) * 0.5);
                out.push(settlement::House {
                    kind: settlement::Kind::Building,
                    pos: c + across * 15.5,
                    yaw: along.y.atan2(along.x) as f32,
                    length: 23.0,
                    width: 9.5,
                    wall_m: 6.2,
                    roof_m: 4.6,
                    door_side: -1.0,
                    roof: settlement::Roof::Tile,
                    wall: settlement::Wall::Stone,
                    grown: settlement::Grown::Fruit,
                    trim: settlement::Trim::NONE,
                    hip: 0.35,
                    age: 0.1,
                    chimney: true,
                    door: true,
                    seed: hash(k as u32, end as u32),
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
        let near_by = |p: DVec3, more: f64| DVec2::new(p.x - target.x, p.z - target.z).length() < reach_m + more;
        let mut out = Drawn::default();
        // A piece spans at least some eight art pixels: longer ones as the view widens.
        let join = ((px as f64 * 8.0 / STEP_M).log2().ceil().clamp(0.0, 4.0)).exp2() as usize;
        for (li, line) in self.lines.iter().enumerate() {
            let n = line.points.len();
            let local = |s: f64| origin.to_local(line.at(s)).to_array();
            for i in (0..n - 1).step_by(join) {
                let j = (i + join).min(n - 1);
                let (s0, s1) = (i as f64 * line.step, j as f64 * line.step);
                if !near_by(line.at(s0), 300.0) {
                    continue;
                }
                // Pieces share a dab grid in runs of 16, so the rails run on unbroken.
                let anchor = local(((i / 16) * 16) as f64 * line.step);
                let hidden = line.way[i..j].iter().all(|w| *w == Way::Tunnel);
                if !hidden {
                    out.solids.push(line.piece(s0, s1, origin, anchor, Kind::Track));
                }
            }
            // Structures: whole runs of one way.
            let mut i = 0;
            while i < n - 1 {
                let way = line.way[i];
                let end = i + line.way[i..].iter().take_while(|w| **w == way).count();
                let (s0, s1) = (i as f64 * line.step, end as f64 * line.step);
                if way == Way::Viaduct {
                    let bay = (s1 - s0) / ((s1 - s0) / 15.0).round().max(1.0);
                    for k in i..end {
                        let a = k as f64 * line.step;
                        if !near_by(line.at(a), 300.0) {
                            continue;
                        }
                        let anchor = local(((k / 16) * 16) as f64 * line.step);
                        let mut p = line.piece(a, a + line.step, origin, anchor, Kind::Viaduct);
                        let deep = (line.level[k] - line.ground[k]).max(line.level[k + 1] - line.ground[k + 1]);
                        p.anchor[3] = deep.max(2.0) as f32 + 7.0;
                        // Arches are counted from the structure's own end.
                        p.run[3] -= s0 as f32;
                        p.look[3] = (bay as f32).to_bits();
                        out.solids.push(p);
                    }
                }
                if way == Way::Tunnel {
                    for (s, dir, open) in [(s0, 1.0, i > 0), (s1, -1.0, end < n - 1)] {
                        if open && near_by(line.at(s), 300.0) {
                            let mut p = line.piece(s - 1.0, s + 1.0, origin, local(s), Kind::Portal);
                            if dir < 0.0 {
                                p.pos_yaw[3] += std::f32::consts::PI;
                                p.run[1] = -p.run[1];
                            }
                            out.solids.push(p);
                        }
                    }
                }
                i = end;
            }
            if n < 24 {
                continue;
            }
            for end in [0.0, line.length()] {
                let mid = if end == 0.0 { 8.0 + PLATFORM_M * 0.5 } else { end - 8.0 - PLATFORM_M * 0.5 };
                let parts = 4;
                for k in 0..parts {
                    let len = PLATFORM_M / parts as f64;
                    let a = mid - PLATFORM_M * 0.5 + k as f64 * len;
                    if near_by(line.at(a), 300.0) {
                        let mut p = line.piece(a, a + len, origin, local(mid), Kind::Platform);
                        // The outer two carry the ramps down.
                        p.look[1] = [1, 0, 0, 2][k];
                        out.solids.push(p);
                    }
                }
            }
            // Telegraph poles, while a pole is worth a pixel.
            if px < 1.6 {
                for k in 0..(line.length() / 48.0) as usize {
                    let s = 24.0 + k as f64 * 48.0;
                    let on = line.way[((s / line.step) as usize).min(n - 2)];
                    if on != Way::Earth || !near_by(line.at(s), 60.0) {
                        continue;
                    }
                    let mut p = line.piece(s - 0.5, s + 0.5, origin, [0.0; 3], Kind::Pole);
                    p.look[2] = hash(li as u32, k as u32) & 0xffff;
                    p.anchor = [p.pos_yaw[0], p.pos_yaw[1], p.pos_yaw[2], 1.5];
                    out.solids.push(p);
                }
            }
        }
        out.still = out.solids.len();
        for (line, train) in self.trains() {
            let near = |p: DVec3| near_by(p, train.length());
            train.draw(line, time_s, origin, &near, &mut out);
            if px < 14.0 {
                train.steam(line, time_s, origin, &near, &mut out);
            }
        }
        out
    }

    /// Where a line is worth looking at, for the headless tools: `rail`, `rail-station`,
    /// `rail-viaduct`, `rail-cutting`, `rail-tunnel`, `rail-train`.
    /// `rail-train:2` is the third train; trains are looked for where they are at `time_s`.
    pub fn site(&self, tag: &str, time_s: f64) -> Option<DVec3> {
        if let Some(k) = tag.strip_prefix("rail-train:").and_then(|k| k.parse().ok()) {
            return self.trains().nth(k).map(|(l, t)| l.at(t.motion(time_s).0));
        }
        let best = |score: &dyn Fn(&Line, usize) -> f64| {
            self.lines
                .iter()
                .flat_map(|l| (8..l.points.len().saturating_sub(8)).map(move |i| (l, i)))
                .map(|(l, i)| (score(l, i), l.at(i as f64 * l.step)))
                .filter(|(v, _)| *v > 0.0)
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, p)| p)
        };
        let is = |l: &Line, i: usize, w: Way| (l.way[i] == w) as u32 as f64;
        match tag {
            "rail-station" => self.lines.first().map(|l| l.at(PLATFORM_M * 0.5)),
            "rail-viaduct" => best(&|l, i| is(l, i, Way::Viaduct) * (l.level[i] - l.ground[i])),
            "rail-cutting" => best(&|l, i| is(l, i, Way::Earth) * (l.ground[i] - l.level[i])),
            "rail-bank" => best(&|l, i| is(l, i, Way::Earth) * (l.level[i] - l.ground[i])),
            "rail-tunnel" => best(&|l, i| {
                (l.way[i] == Way::Tunnel && l.way[i - 1] == Way::Earth) as u32 as f64
            }),
            "rail-train" => self.trains().next().map(|(l, t)| l.at(t.motion(time_s).0)),
            "rail" => self.lines.first().map(|l| l.at(l.length() * 0.5)),
            _ => None,
        }
    }

    pub fn summary(&self) -> String {
        self.lines
            .iter()
            .map(|l| {
                let of = |w: Way| l.way.iter().filter(|x| **x == w).count() as f64 * l.step;
                format!(
                    "{:.1} km ({:.0} m viaduct, {:.0} m tunnel)",
                    l.length() / 1000.0,
                    of(Way::Viaduct),
                    of(Way::Tunnel)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
            + &self.first_calls()
    }

    /// When passenger trains first stand at each platform, for the headless tools' clock.
    fn first_calls(&self) -> String {
        let mut out = String::from("; first at a platform:");
        self.calls(0.0, 600.0, &mut |c| {
            let door = c.line.at(c.exit);
            out += &format!(" {:.0} s at {:.0},{:.0};", c.stops_s, door.x, door.z);
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_cost_field(w: usize, h: usize) -> CostField<'static> {
        CostField {
            w,
            h,
            cell_m: 100.0,
            drawn_ground: None,
            ground: vec![0.0; w * h],
            water: vec![-1.0e5; w * h],
            height: vec![0.0; w * h],
            land: vec![true; w * h],
            extra: vec![0.0; w * h],
        }
    }

    fn cell(w: usize, x: usize, y: usize) -> usize {
        y * w + x
    }

    #[test]
    fn corner_touched_cells_do_not_add_a_false_grade() {
        let mut field = flat_cost_field(3, 3);
        field.height[cell(3, 1, 0)] = 100.0;
        field.height[cell(3, 0, 1)] = 100.0;

        let (_, rise) = field.edge_cost(cell(3, 0, 0), 1, 1, &[]).unwrap();
        assert_eq!(rise, 0.0);
    }

    fn hilly(n: usize) -> Line {
        let points = (0..n).map(|i| DVec2::new(i as f64 * STEP_M, 0.0)).collect();
        let read: Vec<[f32; 4]> = (0..(n - 1) * READS + 1)
            .map(|i| [100.0 + 30.0 * (i as f32 / READS as f32 * 0.05).sin(), -1.0e5, 1.0e4, 0.0])
            .collect();
        level_line(points, &read, 100.0)
    }

    #[test]
    fn routes_avoid_expensive_bridge_crossings() {
        let (w, h) = (23, 11);
        let mut field = flat_cost_field(w, h);
        for x in 5..=17 {
            field.extra[cell(w, x, 5)] = construction_cost(false, 0, 0.0, 100.0);
        }
        let path = field.route(&[cell(w, 1, 5)], &[cell(w, 21, 5)]).unwrap();
        assert!(
            path.iter().all(|p| {
                let (x, y) = (p.x.floor() as usize, p.y.floor() as usize);
                !(5..=17).contains(&x) || y != 5
            }),
            "route crosses the bridge band: {path:?}"
        );
    }

    #[test]
    fn routes_avoid_expensive_tunnels() {
        let (w, h) = (23, 11);
        let mut field = flat_cost_field(w, h);
        for x in 5..=17 {
            field.extra[cell(w, x, 5)] =
                construction_cost(true, 0, MAX_CUT_M as f32 + 1.0, 100.0);
        }
        let path = field.route(&[cell(w, 1, 5)], &[cell(w, 21, 5)]).unwrap();
        assert!(
            path.iter().all(|p| {
                let (x, y) = (p.x.floor() as usize, p.y.floor() as usize);
                !(5..=17).contains(&x) || y != 5
            }),
            "route crosses the tunnel band: {path:?}"
        );
    }

    #[test]
    fn routes_can_bridge_water_when_no_land_crossing_exists() {
        let (w, h) = (23, 11);
        let mut field = flat_cost_field(w, h);
        for y in 0..h {
            let i = cell(w, 11, y);
            field.land[i] = false;
            field.extra[i] = construction_cost(false, 0, 0.0, 100.0);
        }
        let path = field.route(&[cell(w, 1, 5)], &[cell(w, 21, 5)]).unwrap();
        assert!(
            path.iter().any(|p| p.x.floor() == 11.0),
            "route did not build across water: {path:?}"
        );
    }

    #[test]
    fn routes_wind_through_a_low_mountain_pass() {
        let (w, h) = (23, 13);
        let mut field = flat_cost_field(w, h);
        for y in 0..h {
            let i = cell(w, 11, y);
            field.height[i] = 90.0;
            field.extra[i] = construction_cost(true, 0, 90.0, 100.0);
        }
        field.height[cell(w, 11, 2)] = 0.0;
        field.extra[cell(w, 11, 2)] = construction_cost(true, 0, -90.0, 100.0);

        let path = field.route(&[cell(w, 1, 6)], &[cell(w, 21, 6)]).unwrap();
        assert!(
            path.iter().any(|p| p.x.floor() == 11.0 && p.y.floor() == 2.0),
            "route does not use the low pass: {path:?}"
        );
    }

    #[test]
    fn profile_refinement_prefers_a_ground_route_around_a_low_corridor() {
        let (w, h) = (25, 11);
        let mut field = flat_cost_field(w, h);
        field.ground.fill(100.0);
        field.height.fill(100.0);
        for x in 5..=19 {
            let i = cell(w, x, 5);
            field.ground[i] = 0.0;
            field.height[i] = 0.0;
        }

        let direct: Vec<_> = (1..=23).map(|x| DVec2::new(x as f64 + 0.5, 5.5)).collect();
        let direct_line = field.estimate_line(&ease(&direct, field.cell_m));
        let path = field
            .refine_path(&[cell(w, 1, 5)], &[cell(w, 23, 5)], direct)
            .unwrap();
        let line = field.estimate_line(&ease(&path, field.cell_m));
        let structure_length = |line: &Line| {
            line.way
                .iter()
                .filter(|way| matches!(way, Way::Viaduct | Way::Tunnel))
                .count() as f64
                * line.step
        };
        let direct_cost = field.profile_cost(&direct_line);
        let route_cost = field.profile_cost(&line);

        assert!(
            structure_length(&direct_line) > 500.0,
            "test corridor should require a substantial structure"
        );
        assert!(
            route_cost < direct_cost * 0.25,
            "refinement should choose a lower-cost route: {:.1} vs {:.1}",
            route_cost,
            direct_cost
        );
        assert!(
            line.length() > direct_line.length(),
            "ground route should wind beyond the direct route: {:.0} m vs {:.0} m",
            line.length(),
            direct_line.length()
        );
    }

    #[test]
    fn construction_costs_distinguish_land_cuttings_tunnels_and_bridges() {
        let plain = construction_cost(true, 0, 0.0, 100.0);
        let cutting = construction_cost(true, 0, 8.0, 100.0);
        let tunnel = construction_cost(true, 0, MAX_CUT_M as f32 + 1.0, 100.0);
        let bridge = construction_cost(false, 0, 0.0, 100.0);

        assert!(plain < cutting && cutting < tunnel);
        assert!(plain < bridge);
        assert!(tunnel < bridge);
        assert!(
            segment_construction_surcharge(Way::Viaduct, 110.0, 110.0, 0.0, 0.0, 100.0)
                > segment_construction_surcharge(Way::Viaduct, 10.0, 10.0, 0.0, 0.0, 100.0)
        );
        assert_eq!(construction_cost(true, 0, -20.0, 100.0), plain);
        assert!(construction_cost(true, flags::IS_RIVER, 0.0, 100.0) > plain);
        assert!(construction_cost(true, flags::IS_COAST, 0.0, 100.0) > plain);
    }

    #[test]
    fn a_line_never_climbs_past_its_grade() {
        let l = hilly(600);
        for w in l.level.windows(2) {
            assert!((w[1] - w[0]).abs() / l.step <= MAX_GRADE * 1.001);
        }
    }

    /// However narrow the stream, and wherever between two points it runs.
    #[test]
    fn a_line_clears_the_water_it_crosses() {
        for (from, to) in [(380, 420), (401, 402), (402, 404)] {
            let points = (0..200).map(|i| DVec2::new(i as f64 * STEP_M, 0.0)).collect();
            let read: Vec<[f32; 4]> = (0..199 * READS + 1)
                .map(|i| if (from..to).contains(&i) { [8.0, 11.0, -5.0, 0.0] } else { [11.5, -1.0e5, 40.0, 0.0] })
                .collect();
            let l = level_line(points, &read, 100.0);
            for i in from / READS..to.div_ceil(READS) {
                assert!(l.level[i] > 11.0 + 2.0, "level {} at {i}", l.level[i]);
                assert_eq!(l.way[i], Way::Viaduct);
            }
        }
    }

    /// Whoever is in a window when a train leaves one platform gets off at the next.
    #[test]
    fn riders_stay_who_they_are() {
        let line = hilly(200);
        let railways = Railways { lines: vec![line] };
        let mut left: Option<(i64, Vec<Option<u32>>)> = None;
        let mut calls = 0;
        railways.calls(0.0, 3_000.0, &mut |c| {
            let on: Vec<_> = (0..c.seats()).map(|s| c.rider(c.run, s)).collect();
            assert!(on.iter().flatten().count() > 4);
            let (seated, base) = c.train.riders(4, c.stops_s + BOARDING_S - 0.5);
            for bay in 0..BAYS {
                let there = (seated >> bay & 1 == 1).then_some(base.wrapping_add(bay * 0x1_0001));
                let coach = c.train.coaches().position(|k| k.0 == 4).unwrap() as u32;
                assert_eq!(there, on[(coach * BAYS + bay) as usize]);
            }
            if let Some((run, was)) = left.replace((c.run, on)) {
                assert_eq!(run, c.run_before);
                let off: Vec<_> = (0..c.seats()).map(|s| c.rider(c.run_before, s)).collect();
                assert_eq!(was, off);
            }
            calls += 1;
        });
        assert!(calls > 3, "{calls} calls");
    }

    #[test]
    fn trains_run_smoothly_and_stay_on_their_stretch() {
        for seed in 0..4 {
            let t = Train::new(500.0, 4000.0, seed);
            let half = t.length() * 0.5;
            let mut last = t.motion(0.0).0;
            for k in 1..20_000 {
                let (s, v, _) = t.motion(k as f64 * 0.05);
                assert!(s - half >= 500.0 && s + half <= 4000.0);
                assert!((s - last).abs() <= TOP_SPEED * 0.05 + 1e-6, "jump at {k}: {last} -> {s} ({v})");
                last = s;
            }
        }
    }
}
