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

use super::room::{self, Ease, Lie, Room};
use super::config::FloatingOrigin;
use super::crossings::Mover;
use super::waits::Openings;
use super::works::{Item, Layer};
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
/// How far the earthworks reach to either side of the line (m).
const REACH_M: f32 = 64.0;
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
    /// One of a lift bridge's towers.
    Tower = 9,
    Signal = 10,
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
    /// Stretches (m along) with a canal under them, where no pier may stand.
    pub spans: Vec<(f64, f64)>,
    pub lifts: Vec<Lift>,
}

/// A bridge whose iron span rises between towers to let tall boats under.
#[derive(Debug, Clone)]
pub struct Lift {
    a: f64,
    b: f64,
    /// How far the span rises (m).
    raise: f64,
    when: Openings,
}

/// Seconds the span takes to rise or to come down.
const LIFT_S: f64 = 14.0;
/// How far from the span a train is held (m), at the signal.
const HOLD_M: f64 = 22.0;

impl Lift {
    fn new(a: f64, b: f64, deck_m: f64, p: &super::canal::Passage) -> Self {
        let when = Openings::new(&p.boats, LIFT_S, 3.0 * LIFT_S);
        Self { a, b, raise: (p.top + 5.0 - deck_m).max(6.0), when }
    }

    /// How far open it stands: 0 shut, 1 up.
    fn open(&self, time_s: f64) -> f64 {
        self.when.open(time_s)
    }
}

impl Line {
    /// Whether the line lies on the ground, cut or banked, at step `j`.
    pub fn on_earth(&self, j: usize) -> bool {
        self.way.get(j) == Some(&Way::Earth)
    }

    /// How far the rails lie over the ground as it was at `s` (m; below 0 in a cutting).
    pub fn height(&self, s: f64) -> f64 {
        let i = ((s / self.step) as usize).min(self.level.len() - 2);
        let mean = |v: &[f64]| (v[i] + v[i + 1]) * 0.5;
        mean(&self.level) - mean(&self.ground)
    }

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

    /// `s0..s1` without the spans that lift.
    fn fixed(&self, s0: f64, s1: f64) -> Vec<(f64, f64)> {
        let mut out = Vec::new();
        let mut at = s0;
        for l in self.lifts.iter().filter(|l| l.b > s0 && l.a < s1) {
            if l.a > at {
                out.push((at, l.a));
            }
            at = at.max(l.b);
        }
        if s1 > at {
            out.push((at, s1));
        }
        out
    }

    /// Runs of points carried one way: start, end, way.
    fn runs(&self) -> Vec<(f64, f64, Way)> {
        let mut out: Vec<(f64, f64, Way)> = Vec::new();
        for (i, w) in self.way.iter().enumerate() {
            let end = (i + 1) as f64 * self.step;
            match out.last_mut() {
                Some(r) if r.2 == *w => r.1 = end,
                _ => out.push((end - self.step, end, *w)),
            }
        }
        out
    }

    /// The parts of a viaduct from `s0` to `s1`: start, end, and whether it is an iron span.
    fn bays(&self, s0: f64, s1: f64) -> Vec<(f64, f64, bool)> {
        let mut out = Vec::new();
        let mut at = s0;
        for (a, b) in self.spans.iter().map(|(a, b)| (a.max(s0), b.min(s1))).filter(|(a, b)| b - a > 1.0) {
            if a - at > 0.5 {
                out.push((at, a, false));
            }
            // A pool too wide for one girder takes several.
            let n = ((b - a) / 150.0).ceil();
            out.extend((0..n as usize).map(|k| (a + (b - a) * k as f64 / n, a + (b - a) * (k + 1) as f64 / n, true)));
            at = b;
        }
        if s1 - at > 0.5 {
            out.push((at, s1, false));
        }
        out
    }

    /// A lift bridge as it stands: span and track at their height, towers, signals.
    fn draw_lift(&self, lift: &Lift, time_s: f64, origin: &FloatingOrigin, out: &mut Drawn) {
        let up = lift.open(time_s) * lift.raise;
        // One girder, however long: a joint would need a tower in the water.
        let long = lift.b - lift.a;
        let n = (long / self.step).ceil();
        let mut anchor = origin.to_local(self.at(lift.a)).to_array();
        anchor[1] += up as f32;
        for k in 0..n as usize {
            let (p0, p1) = (lift.a + long * k as f64 / n, lift.a + long * (k + 1) as f64 / n);
            for kind in [Kind::Track, Kind::Viaduct] {
                let mut p = self.piece(p0, p1, origin, anchor, kind);
                p.pos_yaw[1] += up as f32;
                if kind as u32 == Kind::Viaduct as u32 {
                    p.anchor[3] = 4.0;
                    p.run[3] -= lift.a as f32;
                    p.look[1] = 1;
                    p.look[3] = (long as f32).to_bits();
                }
                out.solids.push(p);
            }
        }
        // The towers stand on the banks.
        for s in [lift.a - 2.8, lift.b + 2.8] {
            let i = ((s / self.step) as usize).min(self.ground.len() - 2);
            let mut p = self.piece(s - 2.0, s + 2.0, origin, origin.to_local(self.at(s)).to_array(), Kind::Tower);
            p.run[1] = 0.0;
            p.run[2] = 0.0;
            p.anchor[3] = (self.level[i] - self.ground[i].min(self.ground[i + 1])).max(4.0) as f32 + 6.0;
            p.look[1] = (lift.raise as f32).to_bits();
            p.look[3] = (up as f32).to_bits();
            out.solids.push(p);
        }
        for (s, turned) in [(lift.a - HOLD_M + 5.0, false), (lift.b + HOLD_M - 5.0, true)] {
            let mut p = self.piece(s - 0.5, s + 0.5, origin, origin.to_local(self.at(s)).to_array(), Kind::Signal);
            if turned {
                p.pos_yaw[3] += std::f32::consts::PI;
            }
            p.run[1] = 0.0;
            p.anchor[3] = 3.0;
            // Its arm falls once the span is down.
            p.look[1] = (up == 0.0) as u32;
            out.solids.push(p);
        }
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
    /// The trains, each on the line of that number.
    trains: Vec<(usize, Train)>,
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
}

/// The steepest a line is led along the land (its rails may climb a little more, `MAX_GRADE`).
const LED_GRADE: f64 = 0.018;
/// The tightest curve a line takes (m).
const RADIUS_M: f64 = 200.0;
/// What a cell away from any river costs more.
const OFF_VALLEY: f32 = 0.35;
/// And one that a canal runs through or beside.
const BY_CANAL: f32 = 5.0;

impl Survey {
    /// Lines joining the settlements that land connects, shortest first (a spanning tree).
    /// `canals`: lines they cross as seldom as they can, with half the width of each.
    pub fn new(world: &World, cell_m: f64, towns: &[Settlement], canals: &[(Vec<DVec2>, f64)]) -> Self {
        let mut pairs: Vec<(usize, usize)> =
            (0..towns.len()).flat_map(|a| (a + 1..towns.len()).map(move |b| (a, b))).collect();
        pairs.sort_by(|p, q| {
            let d = |(a, b): (usize, usize)| towns[a].hearth.distance_squared(towns[b].hearth);
            d(*p).total_cmp(&d(*q))
        });
        let mut group: Vec<usize> = (0..towns.len()).collect();
        let mut field = CostField::new(world, cell_m, towns);
        let mut room = Room::default();
        for (line, half) in canals {
            field.shun(line);
            room.add(line, *half);
        }
        let land = settlement::Land::bare(world, cell_m);
        let mut paths = Vec::new();
        for (a, b) in pairs {
            if group[a] == group[b] {
                continue;
            }
            let Some(cells) = field.way(&towns[a], &towns[b]) else { continue };
            field.occupy(&cells);
            let mut path = ease(&cells, cell_m);
            let free = room::held_ends(&path, PLATFORM_M + 90.0);
            let height = |p: DVec2| field.open(p).then(|| land.height(p));
            let ease = Ease { half: FORMATION_HALF_M as f64, gap: 26.0, bend: 110.0, most: 320.0, radius: RADIUS_M };
            let lie = Lie { height: &height, grade: LED_GRADE, strict: 1.0, takes: 1.0 };
            room.ease(&mut path, &ease, Some(&lie), |k| free[k]);
            paths.push(resample(&path, STEP_M));
            let (from, to) = (group[b], group[a]);
            group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
        }
        Self { paths }
    }

    /// Eases the lines off what they run beside, but for their stations.
    pub fn give_room(&mut self, room: &Room) {
        for path in &mut self.paths {
            let free = room::held_ends(path, PLATFORM_M + 90.0);
            let ease = Ease { half: FORMATION_HALF_M as f64, gap: 26.0, bend: 110.0, most: 90.0, radius: RADIUS_M };
            room.ease(path, &ease, None, |k| free[k]);
            *path = resample(path, STEP_M);
        }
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
    pub fn level(self, read: &[[f32; 4]]) -> Railways {
        let mut at = 0;
        let mut lines = Vec::new();
        for points in self.paths {
            let count = (points.len() - 1) * READS + 1;
            let g = &read[at..at + count];
            at += count;
            lines.push(level_line(points, g));
        }
        Railways { lines, trains: Vec::new() }
    }
}

/// Gives a centreline its rail level and what carries it, from `READS` readings a step.
fn level_line(points: Vec<DVec2>, read: &[[f32; 4]]) -> Line {
    let n = points.len();
    let step = STEP_M;
    // Each point answers for the ground up to its neighbours: the lowest of it, and the
    // highest water on it.
    let about = |i: usize| &read[(i * READS).saturating_sub(READS - 1)..(i * READS + READS).min(read.len())];
    let ground: Vec<f64> = (0..n).map(|i| about(i).iter().map(|r| r[0] as f64).fold(f64::MAX, f64::min)).collect();
    let water: Vec<Option<f64>> = (0..n)
        .map(|i| about(i).iter().filter(|r| r[1] > r[0] && r[1] > -1.0e4).map(|r| r[1] as f64).reduce(f64::max))
        .collect();
    let wet = |i: usize| water[i].is_some();
    // The land the line crosses: over water the banks count, not the bed.
    let land: Vec<f64> =
        (0..n).map(|i| water[i].map_or(read[i * READS][0] as f64, |y| y + WATER_CLEAR_M)).collect();
    // The level midway between the lowest and the highest line of the allowed grade that
    // stay over and under the ground: it has that grade everywhere and balances cut and fill.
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
    let (hi, lo) = (reach(&eased, 1.0), reach(&eased, -1.0));
    let mut level: Vec<f64> = hi.iter().zip(&lo).map(|(a, b)| (a + b) * 0.5).collect();
    // Stations stand level.
    let flat = ((PLATFORM_M + 60.0) / step) as usize;
    if n > 2 * flat + 2 {
        let start = level[flat];
        level[..flat].fill(start);
        let end = level[n - 1 - flat];
        level[n - flat..].fill(end);
    }
    // Clear of the water, on approaches of the allowed grade.
    let clear: Vec<f64> = (0..n).map(|i| if wet(i) { land[i] } else { -1.0e4 }).collect();
    let clear = reach(&clear, 1.0);
    for i in 0..n {
        level[i] = level[i].max(clear[i]);
    }
    let level = blur(&level, 3.0);
    let mut way: Vec<Way> = (0..n - 1)
        .map(|i| {
            let fill = (level[i] - ground[i]).max(level[i + 1] - ground[i + 1]);
            let cut = (land[i] - level[i]).min(land[i + 1] - level[i + 1]);
            if fill > MAX_FILL_M || wet(i) || wet(i + 1) {
                Way::Viaduct
            } else if cut > MAX_CUT_M {
                Way::Tunnel
            } else {
                Way::Earth
            }
        })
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
    Line { points, step, level, ground, way, spans: Vec::new(), lifts: Vec::new() }
}

/// Gaussian smoothing along a line, `sigma` in samples; the ends hold.
pub(super) fn blur(v: &[f64], sigma: f64) -> Vec<f64> {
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

pub(super) fn resample(p: &[DVec2], step: f64) -> Vec<DVec2> {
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

/// A cell path as a line a train could take: sharp turns eased over some 200 m.
fn ease(cells: &[DVec2], cell_m: f64) -> Vec<DVec2> {
    let p = resample(&cells.iter().map(|c| *c * cell_m).collect::<Vec<_>>(), STEP_M);
    let x = blur(&p.iter().map(|q| q.x).collect::<Vec<_>>(), 9.0);
    let y = blur(&p.iter().map(|q| q.y).collect::<Vec<_>>(), 9.0);
    let q: Vec<DVec2> = x.into_iter().zip(y).map(|(x, y)| DVec2::new(x, y)).collect();
    resample(&q, STEP_M)
}

/// What it costs to build over each world cell.
struct CostField {
    w: usize,
    h: usize,
    cell_m: f64,
    /// Ground height; NaN where no line may go.
    height: Vec<f32>,
    extra: Vec<f32>,
}

impl CostField {
    fn new(world: &World, cell_m: f64, towns: &[Settlement]) -> Self {
        let t = &world.terrain;
        let (w, h) = (t.width, t.height);
        let mut height = vec![f32::NAN; w * h];
        let mut extra = vec![0.0; w * h];
        for i in 0..w * h {
            if t.is_land(i) {
                height[i] = t.elevation_m[i];
            }
            if t.flags[i] & flags::IS_RIVER != 0 {
                extra[i] = 3.0;
            }
        }
        // A river has made the easy way through the hills: a line keeps to its valley.
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let near = (-3..=3).any(|dy| {
                    (-3..=3).any(|dx| {
                        let (x, y) = (x + dx, y + dy);
                        x >= 0 && y >= 0 && x < w as i64 && y < h as i64 && t.flags[y as usize * w + x as usize] & flags::IS_RIVER != 0
                    })
                });
                extra[y as usize * w + x as usize] += if near { 0.0 } else { OFF_VALLEY };
            }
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
                        height[y as usize * w + x as usize] = f32::NAN;
                    }
                }
            }
        }
        Self { w, h, cell_m, height, extra }
    }

    /// Whether a line may lie at a world point.
    fn open(&self, p: DVec2) -> bool {
        let c = (p / self.cell_m).floor();
        c.x >= 1.0 && c.y >= 1.0 && c.x < self.w as f64 - 1.0 && c.y < self.h as f64 - 1.0 && !self.height[c.y as usize * self.w + c.x as usize].is_nan()
    }

    /// A canal's own cells and those beside it cost more, each once.
    fn shun(&mut self, line: &[DVec2]) {
        let mut cells = std::collections::BTreeSet::new();
        for p in line {
            let c = (*p / self.cell_m).floor();
            for (dx, dy) in (-1..=1).flat_map(|y| (-1..=1).map(move |x| (x, y))) {
                let (x, y) = (c.x as i64 + dx, c.y as i64 + dy);
                if x >= 0 && y >= 0 && x < self.w as i64 && y < self.h as i64 {
                    cells.insert(y as usize * self.w + x as usize);
                }
            }
        }
        cells.into_iter().for_each(|i| self.extra[i] += BY_CANAL);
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
                if d > r + 40.0 && d < r + 190.0 && !self.height[i].is_nan() {
                    out.push(i);
                }
            }
        }
        out
    }

    /// Cheapest way from one village's edge to another's (cell centres, in cells). It turns only
    /// little by little: a train cannot climb a hill by hairpins.
    fn way(&self, from: &Settlement, to: &Settlement) -> Option<Vec<DVec2>> {
        use std::{cmp::Reverse, collections::BinaryHeap};
        // Eight neighbours and the knight's moves between them, in the order of their headings.
        const MOVES: [(i64, i64); 16] = [
            (1, 0), (2, 1), (1, 1), (1, 2), (0, 1), (-1, 2), (-1, 1), (-2, 1),
            (-1, 0), (-2, -1), (-1, -1), (-1, -2), (0, -1), (1, -2), (1, -1), (2, -1),
        ];
        // What a turn costs, by how many headings on it goes.
        const TURNS: [(usize, f32); 5] = [(0, 0.0), (1, 0.15), (15, 0.15), (2, 0.9), (14, 0.9)];
        let goal: std::collections::HashSet<usize> = self.ring(to).into_iter().collect();
        // By cell and the heading it was reached on.
        let mut cost = vec![f32::INFINITY; self.w * self.h * 16];
        let mut back = vec![u32::MAX; self.w * self.h * 16];
        let mut open = BinaryHeap::new();
        let end = to.hearth / self.cell_m;
        let left = |i: usize| {
            let p = DVec2::new((i % self.w) as f64 + 0.5, (i / self.w) as f64 + 0.5);
            ((p - end).length() - (to.radius() + 190.0) / self.cell_m).max(0.0) as f32
        };
        // Costs are finite and positive, so their bits order as they do.
        for i in self.ring(from) {
            for d in 0..16 {
                cost[i * 16 + d] = 0.0;
                open.push(Reverse((left(i).to_bits(), i * 16 + d)));
            }
        }
        while let Some(Reverse((f, at))) = open.pop() {
            let i = at / 16;
            if f32::from_bits(f) > cost[at] + left(i) {
                continue;
            }
            if goal.contains(&i) {
                let mut path = Vec::new();
                let mut k = at;
                loop {
                    path.push(DVec2::new((k / 16 % self.w) as f64 + 0.5, (k / 16 / self.w) as f64 + 0.5));
                    if back[k] == u32::MAX {
                        break;
                    }
                    k = back[k] as usize;
                }
                path.reverse();
                return (path.len() > 8).then_some(path);
            }
            let (x, y) = ((i % self.w) as i64, (i / self.w) as i64);
            for (turn, bend) in TURNS {
                let d = (at + turn) % 16;
                let (dx, dy) = MOVES[d];
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= self.w as i64 || ny >= self.h as i64 {
                    continue;
                }
                let j = ny as usize * self.w + nx as usize;
                if self.height[j].is_nan() {
                    continue;
                }
                let len = ((dx * dx + dy * dy) as f32).sqrt();
                let grade = (self.height[j] - self.height[i]).abs() / (len * self.cell_m as f32);
                let steep = (grade / LED_GRADE as f32).powi(2).min(250.0);
                let c = cost[at] + len * (1.0 + steep) + self.extra[j] + bend;
                if c < cost[j * 16 + d] {
                    cost[j * 16 + d] = c;
                    back[j * 16 + d] = at as u32;
                    open.push(Reverse(((c + left(j)).to_bits(), j * 16 + d)));
                }
            }
        }
        None
    }
}

pub(super) fn hash(a: u32, b: u32) -> u32 {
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

/// One run from rest to rest: when it starts, and from where to where the train's middle goes.
#[derive(Debug, Clone, Copy)]
struct Run {
    t: f64,
    x0: f64,
    x1: f64,
}

/// A train working to and fro on one stretch, with an engine at either end.
#[derive(Debug, Clone)]
struct Train {
    s0: f64,
    s1: f64,
    /// Its timetable, over and over: the clock at its start, how long it is, the runs.
    from_s: f64,
    period: f64,
    runs: Vec<Run>,
    /// Where its middle stands at either end, and when it comes to rest there and leaves again,
    /// by the timetable's clock: at the far end first, then turn about.
    ends: (f64, f64),
    halts: Vec<(f64, f64)>,
    goods: bool,
    cars: Vec<Vehicle>,
    seed: u32,
}

impl Train {
    fn new(s0: f64, s1: f64, seed: u32, lifts: &[Lift]) -> Self {
        let goods = seed & 1 == 1;
        let cars = if goods {
            (0..7).map(|k| [COAL, LOGS, BOX, COAL, BOX][hash(seed, k) as usize % 5]).collect()
        } else {
            vec![VAN, COACH, COACH, COACH]
        };
        let (runs, halts) = (Vec::new(), Vec::new());
        let mut o = Self { s0, s1, from_s: 0.0, period: 1.0, runs, ends: (0.0, 0.0), halts, goods, cars, seed };
        o.plan(lifts);
        o.halts = o.list_halts();
        o
    }

    fn length(&self) -> f64 {
        2.0 * (ENGINE_M + TENDER_M) + self.cars.iter().map(|c| c.2).sum::<f64>()
    }

    fn dwell(&self) -> f64 {
        if self.goods { DWELL_S } else { BOARDING_S }
    }

    fn top(&self, dist: f64) -> f64 {
        TOP_SPEED.min((dist * ACCEL).sqrt()) * if self.goods { 0.8 } else { 1.0 }
    }

    /// Seconds a run of `dist` m takes.
    fn takes(&self, dist: f64) -> f64 {
        let top = self.top(dist);
        if top > 0.0 { dist / top + top / ACCEL } else { 0.0 }
    }

    /// How far such a run has come after `t` s, how fast it goes and how hard the engine pulls.
    fn run_at(&self, dist: f64, t: f64) -> (f64, f64, f64) {
        let (top, run) = (self.top(dist), self.takes(dist));
        let ramp = top / ACCEL;
        if t >= run {
            (dist, 0.0, 0.0)
        } else if t < ramp {
            (0.5 * ACCEL * t * t, ACCEL * t, 1.0)
        } else if t > run - ramp {
            let r = run - t;
            (dist - 0.5 * ACCEL * r * r, ACCEL * r, 0.1)
        } else {
            (0.5 * ACCEL * ramp * ramp + top * (t - ramp), top, 0.55)
        }
    }

    /// Lays out the timetable: to and fro with a stop at each end, held at the signal of any
    /// bridge that is not down for the whole of the train's crossing.
    fn plan(&mut self, lifts: &[Lift]) {
        let phase = (hash(self.seed, 77) % 1000) as f64 / 1000.0;
        let half = self.length() * 0.5 + 6.0;
        let (mut a, mut b) = (self.s0 + half, self.s1 - half);
        let lifts: Vec<&Lift> = lifts.iter().filter(|l| l.b > self.s0 && l.a < self.s1).collect();
        // It never rests on a bridge.
        for l in &lifts {
            if a + half + HOLD_M > l.a && a - half < l.b {
                a = l.b + HOLD_M + half;
            }
        }
        for l in lifts.iter().rev() {
            if b + half > l.a && b - half - HOLD_M < l.b {
                b = l.a - HOLD_M - half;
            }
        }
        let lifts: Vec<&Lift> = lifts.into_iter().filter(|l| l.a > a && l.b < b).collect();
        self.runs = vec![Run { t: 0.0, x0: a, x1: a }];
        self.ends = (a, b);
        if b <= a {
            return;
        }
        let there = self.takes(b - a) + self.dwell();
        if lifts.is_empty() {
            self.period = 2.0 * there;
            self.from_s = -phase * self.period;
            self.runs = vec![Run { t: 0.0, x0: a, x1: b }, Run { t: there, x0: b, x1: a }];
            return;
        }
        // The bridges' openings come round together after this long.
        let longest = lifts.iter().map(|l| l.when.period).fold(0.0, f64::max);
        let mut all = longest;
        while lifts.iter().any(|l| (all / l.when.period).fract() > 1e-6) {
            all += longest;
        }
        self.from_s = -phase * all;
        for times in 1..=4 {
            self.period = all * times as f64;
            let trips = self.trips(a, b, &lifts, self.dwell());
            if trips.0 == 0 {
                continue;
            }
            // What is left over lengthens the stops, as far as every trip still fits.
            let spare = (self.period - trips.2) / (2.0 * trips.0 as f64);
            let eased = [0.9, 0.6, 0.3].iter().map(|f| self.trips(a, b, &lifts, self.dwell() + spare * f));
            let best = eased.into_iter().find(|t| t.0 == trips.0);
            self.runs = best.unwrap_or(trips).1;
            return;
        }
    }

    fn list_halts(&self) -> Vec<(f64, f64)> {
        let (a, b) = self.ends;
        let mut out = Vec::new();
        for (k, r) in self.runs.iter().enumerate() {
            // Not the stops on the way, at a signal.
            if r.x0 != r.x1 && (r.x1 == a || r.x1 == b) {
                let next = self.runs.get(k + 1).map_or(self.period + self.runs[0].t, |n| n.t);
                out.push((r.t + self.takes((r.x1 - r.x0).abs()), next));
            }
        }
        out
    }

    /// As many trips there and back as the period holds: their number, runs, and end.
    fn trips(&self, a: f64, b: f64, lifts: &[&Lift], dwell: f64) -> (u32, Vec<Run>, f64) {
        let mut best = (0, Vec::new(), 0.0);
        let mut runs = Vec::new();
        let mut t = 0.0;
        loop {
            for (x0, x1) in [(a, b), (b, a)] {
                match self.travel(t, x0, x1, lifts, &mut runs) {
                    Some(end) if end + dwell <= self.period => t = end + dwell,
                    _ => return best,
                }
            }
            best = (best.0 + 1, runs.clone(), t);
        }
    }

    /// Adds the runs that bring the train from `x0` to `x1`, starting no sooner than `t`;
    /// returns when it arrives.
    fn travel(&self, mut t: f64, mut x0: f64, x1: f64, lifts: &[&Lift], runs: &mut Vec<Run>) -> Option<f64> {
        let half = self.length() * 0.5;
        let dir = (x1 - x0).signum();
        while t < self.period {
            let dist = (x1 - x0).abs();
            // The first bridge that would be open while the train is on it.
            let held = (0..=(self.takes(dist) * 2.0) as usize).find_map(|k| {
                let after = k as f64 * 0.5;
                let x = x0 + dir * self.run_at(dist, after).0;
                lifts.iter().find(|l| x + half > l.a - 6.0 && x - half < l.b + 6.0 && l.open(self.from_s + t + after) > 0.0)
            });
            let Some(l) = held else {
                runs.push(Run { t, x0, x1 });
                return Some(t + self.takes(dist));
            };
            let stop = if dir > 0.0 { l.a - HOLD_M - half } else { l.b + HOLD_M + half };
            if (stop - x0) * dir > 1.0 {
                t = self.travel(t, x0, stop, lifts, runs)?;
                x0 = stop;
            } else {
                t += 1.0; // at the signal already: wait
            }
        }
        None
    }

    /// Where the train's middle is, how fast it goes and how hard its engine pulls (0..1).
    fn motion(&self, time_s: f64) -> (f64, f64, f64) {
        let t = (time_s - self.from_s).rem_euclid(self.period);
        let k = self.runs.partition_point(|r| r.t <= t).max(1) - 1;
        let r = self.runs[k];
        let dir = if r.x1 < r.x0 { -1.0 } else { 1.0 };
        let (x, v, pull) = self.run_at((r.x1 - r.x0).abs(), t - r.t);
        (r.x0 + dir * x, dir * v, pull)
    }

    /// When it waits at `lift`'s signals: from, to (s on the clock).
    fn holds(&self, lift: &Lift) -> Vec<(f64, f64)> {
        let half = self.length() * 0.5;
        let stops = [lift.a - HOLD_M - half, lift.b + HOLD_M + half];
        let at = |w: &[Run]| {
            let end = w[0].t + self.takes((w[0].x1 - w[0].x0).abs());
            let from = (end + self.from_s).rem_euclid(self.period);
            stops.iter().any(|s| (s - w[0].x1).abs() < 0.5).then_some((from, from + w[1].t - end))
        };
        self.runs.windows(2).filter_map(at).collect()
    }

    /// Which way it goes, or went last.
    fn ahead(&self, time_s: f64) -> f64 {
        let t = (time_s - self.from_s).rem_euclid(self.period);
        let r = self.runs[self.runs.partition_point(|r| r.t <= t).max(1) - 1];
        if r.x1 < r.x0 { -1.0 } else { 1.0 }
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
            // The engine that leads; at rest, the one that brought it in.
            let ahead = self.ahead(born);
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
    pub leaves_s: f64,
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

    /// The run that ends at the halt at or after `time_s`, and when that halt begins and ends.
    fn next_halt(&self, time_s: f64) -> (i64, f64, f64) {
        let t = time_s - self.from_s;
        let cycle = (t / self.period).floor() as i64;
        // The last halt of a cycle may run on into the next.
        for c in cycle - 1..=cycle + 1 {
            let start = c as f64 * self.period;
            if let Some(k) = self.halts.iter().position(|h| start + h.1 > t) {
                let (stops, leaves) = self.halts[k];
                let run = c * self.halts.len() as i64 + k as i64;
                return (run, self.from_s + start + stops, self.from_s + start + leaves);
            }
        }
        (0, f64::INFINITY, f64::INFINITY)
    }

    /// The seats taken in the coach that is vehicle `k`, as bits, and what their riders' ids
    /// count from. Those who board at a halt appear as they climb in.
    fn riders(&self, k: u32, time_s: f64) -> (u32, u32) {
        let Some(coach) = self.coaches().position(|c| c.0 == k) else { return (0, 0) };
        let (run, stops, _) = self.next_halt(time_s);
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
    /// Keeps the piers out of what lies under the lines: `under` says where none may stand.
    pub fn span(&mut self, under: impl Fn(DVec2) -> bool) {
        for line in &mut self.lines {
            let mut spans: Vec<(f64, f64)> = Vec::new();
            for k in 0..=(line.length() / 2.0) as usize {
                let s = k as f64 * 2.0;
                let p = line.at(s);
                if under(DVec2::new(p.x, p.z)) {
                    match spans.last_mut() {
                        Some(r) if s - r.1 < 20.0 => r.1 = s,
                        _ => spans.push((s, s)),
                    }
                }
            }
            line.spans = spans;
        }
    }

    /// Settles which bridges open and when (`passage`: when tall boats pass under a deck), and
    /// times the trains by them.
    pub fn timetable(&mut self, passage: impl Fn(&[DVec2]) -> Option<super::canal::Passage>) {
        self.trains.clear();
        for (i, line) in self.lines.iter_mut().enumerate() {
            let mut lifts: Vec<Lift> = Vec::new();
            for (s0, s1, _) in line.runs().into_iter().filter(|r| r.2 == Way::Viaduct) {
                let mut iron: Vec<(f64, f64)> = Vec::new();
                for (a, b, _) in line.bays(s0, s1).into_iter().filter(|b| b.2) {
                    match iron.last_mut() {
                        Some(r) if a - r.1 < 0.01 => r.1 = b,
                        _ => iron.push((a, b)),
                    }
                }
                for (a, b) in iron {
                    let deck: Vec<DVec2> = (0..=((b - a) / 4.0) as usize)
                        .map(|k| line.at(a + k as f64 * 4.0))
                        .map(|p| DVec2::new(p.x, p.z))
                        .collect();
                    let low = line.at(a).y.min(line.at(b).y);
                    lifts.extend(passage(&deck).map(|p| Lift::new(a, b, low, &p)));
                }
            }
            line.lifts = lifts;
            let n = (line.length() / SECTION_M).round().max(1.0);
            for k in 0..n as u32 {
                let s = line.length() / n;
                let train = Train::new(k as f64 * s, (k + 1) as f64 * s, i as u32 * 2 + k, &line.lifts);
                self.trains.push((i, train));
            }
        }
    }

    /// When trains are about the place `s` m along line `l`: what the gates of a level crossing
    /// there go by. `near_m`: from the train's nearest end.
    pub fn passing(&self, l: usize, s: f64, near_m: f64) -> Vec<Openings> {
        let of = |t: &Train| {
            let half = t.length() * 0.5;
            if s < t.s0 - near_m || s > t.s1 + near_m {
                return None;
            }
            let near = |time_s: f64| (s - t.motion(t.from_s + time_s).0).abs() < half + near_m + 12.0;
            let mut busy: Vec<(f64, f64)> = Vec::new();
            for time_s in (0..t.period as usize).map(|k| k as f64).filter(|k| near(*k)) {
                match busy.last_mut() {
                    Some(b) if time_s - b.1 < 1.5 => b.1 = time_s,
                    _ => busy.push((time_s, time_s)),
                }
            }
            // (By the clock, not the train's own timetable.)
            let from = t.from_s.rem_euclid(t.period);
            let clock = busy.iter().flat_map(|b| [(b.0 + from, b.1 + from), (b.0 + from - t.period, b.1 + from - t.period)]);
            let busy: Vec<(f64, f64)> = clock.filter(|b| b.1 > 0.0 && b.0 < t.period).collect();
            (!busy.is_empty()).then(|| Openings::new(&[(t.period, busy)], 1.0, 4.0))
        };
        self.trains.iter().filter(|(k, _)| *k == l).filter_map(|(_, t)| of(t)).collect()
    }

    /// Where the trains are, in short parts, for what opens by them.
    pub fn movers(&self, time_s: f64, out: &mut Vec<Mover>) {
        for (l, t) in &self.trains {
            let (mid, half) = (t.motion(time_s).0, t.length() * 0.5);
            let at = |s: f64| {
                let p = self.lines[*l].at(s.clamp(0.0, self.lines[*l].length()));
                DVec2::new(p.x, p.z)
            };
            out.extend((-1..=1).map(|k| {
                let c = mid + f64::from(k) * half * 2.0 / 3.0;
                Mover::new(Layer::Rail, *l, at(c - half / 3.0), at(c + half / 3.0))
            }));
        }
    }

    fn trains(&self) -> impl Iterator<Item = (&Line, &Train)> + '_ {
        self.trains.iter().map(|(i, t)| (&self.lines[*i], t))
    }

    /// Every halt of a passenger train at a platform between `from_s` and `to_s`.
    pub fn calls(&self, from_s: f64, to_s: f64, visit: &mut dyn FnMut(&Call)) {
        for (line, train) in self.trains() {
            if train.goods || line.points.len() < 24 {
                continue;
            }
            let (a, b) = train.ends;
            let mut at = from_s;
            loop {
                let (run, stops_s, leaves_s) = train.next_halt(at);
                if stops_s > to_s {
                    break;
                }
                if train.has_platform(run, line) {
                    let end = run.rem_euclid(2) == 0;
                    let run_before = if train.has_platform(run - 1, line) { run - 1 } else { run - 2 };
                    // `stations`: the building's middle, and its door's bay.
                    let exit = if end { line.length() - PLATFORM_M * 0.5 } else { PLATFORM_M * 0.5 } + 1.9;
                    let middle = if end { b } else { a };
                    visit(&Call { line, train, run, run_before, stops_s, leaves_s, middle, exit });
                }
                at = leaves_s + 0.5;
            }
        }
    }

    /// The lines for the ground shaders (rail_ground.wgsl), stretch by stretch.
    pub fn stretches(&self, out: &mut Vec<Item>) {
        for (l, line) in self.lines.iter().enumerate() {
            let n = line.points.len();
            // The strip widens toward a station, on the platform's side, over some 60 m.
            let half = |i: usize| {
                let from_end = i.min(n - 1 - i) as f64 * line.step;
                let t = ((PLATFORM_M + 70.0 - from_end) / 60.0).clamp(0.0, 1.0) as f32;
                FORMATION_HALF_M + (STATION_HALF_M - FORMATION_HALF_M) * t * t * (3.0 - 2.0 * t)
            };
            for i in 0..n - 1 {
                let (a, b) = (line.points[i], line.points[i + 1]);
                let words = vec![
                    a.x as f32, a.y as f32, b.x as f32, b.y as f32,
                    line.level[i] as f32, line.level[i + 1] as f32, half(i), half(i + 1),
                    line.way[i] as u32 as f32, FORMATION_HALF_M,
                    ((line.ground[i] + line.ground[i + 1]) * 0.5) as f32, l as f32,
                ];
                out.push(Item { layer: Layer::Rail, reach_m: f64::from(REACH_M), words });
            }
        }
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
                    for (s0, s1) in line.fixed(s0, s1) {
                        out.solids.push(line.piece(s0, s1, origin, anchor, Kind::Track));
                    }
                }
            }
            // Structures: whole runs of one way.
            let mut i = 0;
            while i < n - 1 {
                let way = line.way[i];
                let end = i + line.way[i..].iter().take_while(|w| **w == way).count();
                let (s0, s1) = (i as f64 * line.step, end as f64 * line.step);
                if way == Way::Viaduct {
                    // Masonry, with an iron span wherever a canal passes under.
                    for (a, b, iron) in line.bays(s0, s1) {
                        if iron && line.lifts.iter().any(|l| a >= l.a - 0.1 && b <= l.b + 0.1) {
                            continue; // drawn with what moves
                        }
                        let bay = if iron { b - a } else { (b - a) / ((b - a) / 15.0).round().max(1.0) };
                        for k in (a / line.step) as usize..(b / line.step).ceil() as usize {
                            let (p0, p1) = (a.max(k as f64 * line.step), b.min((k + 1) as f64 * line.step));
                            if p1 - p0 < 0.01 || !near_by(line.at(p0), 300.0) {
                                continue;
                            }
                            let anchor = local(((k / 16) * 16) as f64 * line.step);
                            let mut p = line.piece(p0, p1, origin, anchor, Kind::Viaduct);
                            let k = k.min(n - 2);
                            let deep = (line.level[k] - line.ground[k]).max(line.level[k + 1] - line.ground[k + 1]);
                            p.anchor[3] = if iron { 4.0 } else { deep.max(2.0) as f32 + 7.0 };
                            // Arches are counted from the structure's own end.
                            p.run[3] -= a as f32;
                            p.look[1] = iron as u32;
                            p.look[3] = (bay as f32).to_bits();
                            out.solids.push(p);
                        }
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
        for line in &self.lines {
            for lift in line.lifts.iter().filter(|l| near_by(line.at(l.a), 400.0)) {
                line.draw_lift(lift, time_s, origin, &mut out);
            }
        }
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
        if let Some(k) = tag.strip_prefix("rail-lift") {
            let k = k.trim_start_matches(':').parse().unwrap_or(0);
            let mut lifts = self.lines.iter().flat_map(|l| l.lifts.iter().map(move |x| l.at((x.a + x.b) * 0.5)));
            return lifts.nth(k);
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
            .enumerate()
            .map(|(i, l)| {
                let of = |w: Way| l.way.iter().filter(|x| **x == w).count() as f64 * l.step;
                let lifts: Vec<String> = l
                    .lifts
                    .iter()
                    .map(|x| {
                        let p = l.at((x.a + x.b) * 0.5);
                        let ups: Vec<String> = x.when.ups.iter().take(4).map(|u| format!("{:.0}-{:.0}", u.0, u.1)).collect();
                        let held = self.trains.iter().filter(|(k, _)| *k == i).flat_map(|(_, t)| t.holds(x));
                        let held: Vec<String> = held.take(4).map(|h| format!("{:.0}-{:.0}", h.0, h.1)).collect();
                        format!(
                            ", lift bridge at {:.0},{:.0} up {} of {:.0} s, trains held {}",
                            p.x,
                            p.z,
                            ups.join(" "),
                            x.when.period,
                            held.join(" ")
                        )
                    })
                    .collect();
                format!(
                    "{:.1} km ({:.0} m viaduct, {:.0} m tunnel{})",
                    l.length() / 1000.0,
                    of(Way::Viaduct),
                    of(Way::Tunnel),
                    lifts.concat()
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

    #[test]
    fn no_pier_stands_in_a_canal() {
        let mut r = Railways { lines: vec![hilly(120)], trains: Vec::new() };
        r.span(|p| (400.0..470.0).contains(&p.x));
        let bays = r.lines[0].bays(300.0, 700.0);
        assert!(bays.windows(2).all(|w| w[0].1 == w[1].0));
        assert!(bays.iter().all(|b| b.2 || b.1 <= 402.0 || b.0 >= 466.0));
        assert_eq!(bays.iter().filter(|b| b.2).count(), 1);
    }

    fn hilly(n: usize) -> Line {
        let points = (0..n).map(|i| DVec2::new(i as f64 * STEP_M, 0.0)).collect();
        let read: Vec<[f32; 4]> = (0..(n - 1) * READS + 1)
            .map(|i| [100.0 + 30.0 * (i as f32 / READS as f32 * 0.05).sin(), -1.0e5, 1.0e4, 0.0])
            .collect();
        level_line(points, &read)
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
            let l = level_line(points, &read);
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
        let mut railways = Railways { lines: vec![line], trains: Vec::new() };
        railways.timetable(|_| None);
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
            let t = Train::new(500.0, 4000.0, seed, &[]);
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

    #[test]
    fn trains_wait_for_an_open_bridge() {
        let boats = vec![(1200.0, vec![(100.0, 190.0), (700.0, 800.0)]), (1800.0, vec![(900.0, 960.0)])];
        let lift = Lift::new(2000.0, 2090.0, 10.0, &super::super::canal::Passage { top: 30.0, boats });
        assert_eq!(lift.when.period, 3600.0);
        for seed in 0..12 {
            let t = Train::new(500.0, 4000.0, seed, std::slice::from_ref(&lift));
            assert!(t.runs.len() > 2, "train {seed} never crosses");
            let half = t.length() * 0.5;
            let (mut was, mut crossed) = (t.motion(0.0).0, 0);
            for k in 1..(t.period * 4.0) as usize {
                let now = k as f64 * 0.25;
                let s = t.motion(now).0;
                assert!((s - was).abs() <= TOP_SPEED * 0.25 + 1e-6, "jump at {now}: {was} -> {s}");
                let on = s + half > lift.a && s - half < lift.b;
                assert!(!on || lift.open(now) == 0.0, "train {seed} on an open bridge at {now}");
                crossed += (was < 2045.0 && s >= 2045.0) as u32;
                was = s;
            }
            assert!(crossed > 0);
            // Who boards and alights goes by the halts: the train stands still at every one, at
            // either end by turns, and long enough.
            let mut at = -50.0;
            for _ in 0..t.halts.len() * 2 + 1 {
                let (run, stops, leaves) = t.next_halt(at);
                assert!(leaves > at && leaves - stops >= t.dwell() - 1e-6);
                let end = if run.rem_euclid(2) == 0 { t.ends.1 } else { t.ends.0 };
                for now in [stops + 0.01, leaves - 0.01] {
                    assert!((t.motion(now).0 - end).abs() < 0.01, "not at the platform at {now}");
                }
                assert_eq!(t.next_halt(leaves + 0.01).0, run + 1);
                at = leaves + 0.01;
            }
        }
    }
}
