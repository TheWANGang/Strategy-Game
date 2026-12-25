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
pub const STEP_M: f64 = 16.0;
/// Ground readings per step: 4 m apart, closer than the narrowest stream is wide.
const READS: usize = 4;
/// Steepest climb (rise over run).
const MAX_GRADE: f64 = 0.028;
/// Tightest curve a train will take (m).
pub const MIN_RADIUS_M: f64 = 96.0;
/// Ghost look in `RailInst.look[2]`: bit 16 marks a preview; bit 1 marks illegal.
pub const GHOST_OK: u32 = 0x1_0001;
pub const GHOST_BAD: u32 = 0x1_0002;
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Way {
    Earth = 0,
    Viaduct = 1,
    Tunnel = 2,
}

/// A station the player can place. First-draft sizes reuse the current platform and house.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StationKind {
    Small,
    MediumPassenger,
    MediumCargo,
    MediumHybrid,
    LargePassenger,
    LargeCargo,
}

impl StationKind {
    pub const ALL: [Self; 6] = [
        Self::Small,
        Self::MediumPassenger,
        Self::MediumCargo,
        Self::MediumHybrid,
        Self::LargePassenger,
        Self::LargeCargo,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::MediumPassenger => "Medium passenger",
            Self::MediumCargo => "Medium cargo",
            Self::MediumHybrid => "Medium hybrid",
            Self::LargePassenger => "Large passenger",
            Self::LargeCargo => "Large cargo",
        }
    }

    pub fn platform_m(self) -> f64 {
        match self {
            Self::Small => 64.0,
            Self::MediumPassenger | Self::MediumCargo | Self::MediumHybrid => PLATFORM_M,
            Self::LargePassenger | Self::LargeCargo => 192.0,
        }
    }

    /// Half the station track, including the throat past the platform (m).
    pub fn throat_m(self) -> f64 {
        self.platform_m() * 0.5 + 16.0
    }

    pub fn canopy(self) -> bool {
        matches!(
            self,
            Self::Small | Self::MediumPassenger | Self::MediumHybrid | Self::LargePassenger
        )
    }

    pub fn passenger(self) -> bool {
        matches!(
            self,
            Self::Small | Self::MediumPassenger | Self::MediumHybrid | Self::LargePassenger
        )
    }

    pub fn sheds(self) -> usize {
        match self {
            Self::Small | Self::MediumPassenger => 0,
            Self::MediumCargo | Self::MediumHybrid => 1,
            Self::LargePassenger => 0,
            Self::LargeCargo => 2,
        }
    }

    fn house(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Small => (14.0, 7.5, 5.0, 3.6),
            Self::MediumPassenger | Self::MediumHybrid => (23.0, 9.5, 6.2, 4.6),
            Self::MediumCargo => (18.0, 10.0, 5.4, 3.8),
            Self::LargePassenger => (32.0, 11.0, 7.0, 5.0),
            Self::LargeCargo => (24.0, 12.0, 6.0, 4.0),
        }
    }
}

/// A player station drawn from its own pose, with or without track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StationPad {
    pub pos: DVec2,
    /// Rail / ground height (m).
    pub y: f64,
    /// Heading, radians (0 = along +x).
    pub yaw: f32,
    pub kind: StationKind,
    pub seed: u32,
}

/// A station sitting on a line, `s` metres from its start.
#[derive(Debug, Clone, Copy)]
pub struct StationOnLine {
    pub s: f64,
    pub kind: StationKind,
    pub seed: u32,
}

/// Player override of one stretch, as fractions of the line (0..1).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StretchOverride {
    pub from: f32,
    pub to: f32,
    pub way: Option<Way>,
    /// Rail level in millimetres, if the player set one.
    pub level_mm: Option<i32>,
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
    /// Water on the stretch about each point, so a later override can reclassify ways.
    pub wet: Vec<bool>,
    /// Stations on this line. Empty on an auto-planned line means the two end stations.
    pub stations: Vec<StationOnLine>,
    /// True when `stations` is the player's list, even if it is empty.
    pub placed: bool,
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

    fn piece(
        &self,
        s0: f64,
        s1: f64,
        origin: &FloatingOrigin,
        anchor: [f32; 3],
        kind: Kind,
    ) -> RailInst {
        let mid = (s0 + s1) * 0.5;
        let half = (s1 - s0) * 0.5;
        let (a, m, b) = (self.at(s0), self.at(mid), self.at(s1));
        let (da, db) = (m - a, b - m);
        let (ta, tb) = (da.z.atan2(da.x), db.z.atan2(db.x));
        let turn = (tb - ta + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        let l = origin.to_local(m);
        RailInst {
            pos_yaw: [l.x, l.y, l.z, (ta + turn * 0.5) as f32],
            run: [
                (s1 - s0) as f32,
                ((b.y - a.y) / (2.0 * half)) as f32,
                (turn / half) as f32,
                mid as f32,
            ],
            anchor: [anchor[0], anchor[1], anchor[2], 2.0],
            look: [kind as u32, 0, 0, 0],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Railways {
    pub lines: Vec<Line>,
    /// Player stations, drawn from their pose so they show before any track is laid.
    pub pads: Vec<StationPad>,
    /// Ghost station under the pointer while placing.
    pub preview: Option<StationPad>,
    /// Ghost track under the pointer, with earthworks, before it is laid.
    pub ghost: Option<GhostTrack>,
}

/// A line shown before it is committed.
#[derive(Debug, Clone)]
pub struct GhostTrack {
    pub line: Line,
    pub illegal: bool,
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
    flatten_ends: bool,
}

impl Survey {
    /// Lines joining the settlements that land connects, shortest first (a spanning tree).
    pub fn new(world: &World, cell_m: f64, towns: &[Settlement]) -> Self {
        let mut pairs: Vec<(usize, usize)> = (0..towns.len())
            .flat_map(|a| (a + 1..towns.len()).map(move |b| (a, b)))
            .collect();
        pairs.sort_by(|p, q| {
            let d = |(a, b): (usize, usize)| towns[a].hearth.distance_squared(towns[b].hearth);
            d(*p).total_cmp(&d(*q))
        });
        let mut group: Vec<usize> = (0..towns.len()).collect();
        let mut field = CostField::new(world, cell_m, towns);
        let mut paths = Vec::new();
        for (a, b) in pairs {
            if group[a] == group[b] {
                continue;
            }
            let Some(cells) = field.way(&towns[a], &towns[b]) else {
                continue;
            };
            field.occupy(&cells);
            paths.push(ease(&cells, cell_m));
            let (from, to) = (group[b], group[a]);
            group
                .iter_mut()
                .filter(|g| **g == from)
                .for_each(|g| *g = to);
        }
        Self {
            paths,
            flatten_ends: true,
        }
    }

    /// Authored centrelines, already in world metres. Ends are not flattened until stations are placed.
    pub fn from_centrelines(paths: Vec<Vec<DVec2>>) -> Self {
        let paths = paths
            .into_iter()
            .filter(|p| p.len() >= 2)
            .map(|p| resample(&p, STEP_M))
            .filter(|p| p.len() >= 2)
            .collect();
        Self {
            paths,
            flatten_ends: false,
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
            lines.push(level_line(points, g, self.flatten_ends));
        }
        Railways {
            lines,
            ..Default::default()
        }
    }
}

/// Gives a centreline its rail level and what carries it, from `READS` readings a step.
fn measured_step(points: &[DVec2]) -> f64 {
    if points.len() < 2 {
        return STEP_M;
    }
    let total: f64 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    (total / (points.len() - 1) as f64).max(1.0)
}

fn level_line(points: Vec<DVec2>, read: &[[f32; 4]], flatten_ends: bool) -> Line {
    let n = points.len();
    let step = measured_step(&points);
    // Each point answers for the ground up to its neighbours: the lowest of it, and the
    // highest water on it.
    let about = |i: usize| {
        &read[(i * READS).saturating_sub(READS - 1)..(i * READS + READS).min(read.len())]
    };
    let ground: Vec<f64> = (0..n)
        .map(|i| {
            about(i)
                .iter()
                .map(|r| r[0] as f64)
                .fold(f64::MAX, f64::min)
        })
        .collect();
    let water: Vec<Option<f64>> = (0..n)
        .map(|i| {
            about(i)
                .iter()
                .filter(|r| r[1] > r[0] && r[1] > -1.0e4)
                .map(|r| r[1] as f64)
                .reduce(f64::max)
        })
        .collect();
    let wet = |i: usize| water[i].is_some();
    // The land the line crosses: over water the banks count, not the bed.
    let land: Vec<f64> = (0..n)
        .map(|i| water[i].map_or(read[i * READS][0] as f64, |y| y + WATER_CLEAR_M))
        .collect();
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
    if flatten_ends && n > 2 * flat + 2 {
        let start = level[flat];
        level[..flat].fill(start);
        let end = level[n - 1 - flat];
        level[n - flat..].fill(end);
    }
    // Clear of the water, on approaches of the allowed grade.
    let clear: Vec<f64> = (0..n)
        .map(|i| if wet(i) { land[i] } else { -1.0e4 })
        .collect();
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
                if let Some(l) =
                    last.filter(|l| i - l <= 4 && way[l + 1..i].iter().all(|w| *w == Way::Earth))
                {
                    way[l + 1..i].fill(kind);
                }
                last = Some(i);
            }
        }
    }
    let wet: Vec<bool> = (0..n).map(wet).collect();
    Line {
        points,
        step,
        level,
        ground,
        way,
        wet,
        stations: Vec::new(),
        placed: !flatten_ends,
    }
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
    if p.len() < 2 {
        return p.to_vec();
    }
    let total: f64 = p.windows(2).map(|w| w[0].distance(w[1])).sum();
    let n = (total / step).round().max(1.0) as usize;
    let ds = total / n as f64;
    let mut out = Vec::with_capacity(n + 1);
    let (mut i, mut from) = (0, 0.0);
    for k in 0..=n {
        let s = k as f64 * ds;
        while i + 2 < p.len() && from + p[i].distance(p[i + 1]) < s {
            from += p[i].distance(p[i + 1]);
            i += 1;
        }
        let d = p[i].distance(p[i + 1]).max(1e-9);
        out.push(p[i].lerp(p[i + 1], ((s - from) / d).min(1.0)));
    }
    out[0] = p[0];
    *out.last_mut().unwrap() = *p.last().unwrap();
    out
}

/// A cell path as a line a train could take: sharp turns eased over some 300 m.
fn ease(cells: &[DVec2], cell_m: f64) -> Vec<DVec2> {
    let p = resample(
        &cells.iter().map(|c| *c * cell_m).collect::<Vec<_>>(),
        STEP_M,
    );
    let x = blur(&p.iter().map(|q| q.x).collect::<Vec<_>>(), 15.0);
    let y = blur(&p.iter().map(|q| q.y).collect::<Vec<_>>(), 15.0);
    let q: Vec<DVec2> = x
        .into_iter()
        .zip(y)
        .map(|(x, y)| DVec2::new(x, y))
        .collect();
    resample(&q, STEP_M)
}

/// Catmull-Rom through the handles, then the stored 16 m step.
pub fn spline_centres(handles: &[DVec2]) -> Vec<DVec2> {
    if handles.len() < 2 {
        return handles.to_vec();
    }
    if handles.len() == 2 {
        return resample(handles, STEP_M);
    }
    let n = handles.len();
    let p = |k: i64| handles[k.clamp(0, n as i64 - 1) as usize];
    let mut dense = Vec::new();
    for i in 0..n - 1 {
        let (a, b, c, d) = (
            p(i as i64 - 1),
            p(i as i64),
            p(i as i64 + 1),
            p(i as i64 + 2),
        );
        let steps = ((c - b).length() / 4.0).ceil().max(1.0) as usize;
        for k in 0..steps {
            let t = k as f64 / steps as f64;
            let v = b * 2.0
                + (c - a) * t
                + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t * t
                + (b * 3.0 - a - c * 3.0 + d) * t * t * t;
            dense.push(v * 0.5);
        }
    }
    dense.push(*handles.last().unwrap());
    resample(&dense, STEP_M)
}

/// Least-cost way between two world points, eased like a planned line. None if land does not join them.
pub fn route_between(
    world: &World,
    cell_m: f64,
    towns: &[Settlement],
    from: DVec2,
    to: DVec2,
) -> Option<Vec<DVec2>> {
    if from.distance(to) <= cell_m {
        let mut path = resample(&[from, to], STEP_M);
        if path.len() < 2 {
            return Some(vec![from, to]);
        }
        path[0] = from;
        *path.last_mut().unwrap() = to;
        return Some(path);
    }
    let field = CostField::new(world, cell_m, towns);
    let cells = field.way_between(from, to)?;
    // Cell centres sit up to half a cell off the true ends. Keep the exact
    // endpoints and drop centres that would fold the line back through them.
    let mut pts = vec![from / cell_m];
    for c in cells {
        let p = c * cell_m;
        if p.distance(from) < cell_m || p.distance(to) < cell_m {
            continue;
        }
        if pts
            .last()
            .is_some_and(|q| (*q * cell_m).distance(p) < STEP_M)
        {
            continue;
        }
        pts.push(c);
    }
    if pts.last().is_none_or(|q| (*q * cell_m).distance(to) > 1.0) {
        pts.push(to / cell_m);
    }
    let mut path = ease(&pts, cell_m);
    if path.len() < 2 {
        return Some(vec![from, to]);
    }
    path[0] = from;
    *path.last_mut().unwrap() = to;
    Some(path)
}

/// Level a centreline from the world map, without waiting for the drawn-ground read.
pub fn level_from_world(world: &World, cell_m: f64, points: Vec<DVec2>) -> Line {
    let points = if points.len() >= 2 {
        resample(&points, STEP_M)
    } else {
        points
    };
    let n = points.len();
    let step = measured_step(&points);
    if n < 2 {
        return Line {
            points,
            step,
            level: vec![0.0; n],
            ground: vec![0.0; n],
            way: Vec::new(),
            wet: Vec::new(),
            stations: Vec::new(),
            placed: true,
        };
    }
    let mut read = Vec::with_capacity((n - 1) * READS + 1);
    for w in points.windows(2) {
        for k in 0..READS {
            read.push(cpu_read(
                world,
                cell_m,
                w[0].lerp(w[1], k as f64 / READS as f64),
            ));
        }
    }
    read.push(cpu_read(world, cell_m, *points.last().unwrap()));
    let mut line = level_line(points, &read, false);
    line.placed = true;
    line
}

fn cpu_read(world: &World, cell_m: f64, p: DVec2) -> [f32; 4] {
    let t = &world.terrain;
    let g = crate::view::ground_m(world, cell_m, p.x, p.y) as f32;
    let cx = (p.x / cell_m).floor() as i64;
    let cz = (p.y / cell_m).floor() as i64;
    let wet = t
        .index(cx, cz)
        .is_some_and(|i| !t.is_land(i) || t.flags[i] & crate::world::flags::IS_RIVER != 0);
    if wet {
        let water = t
            .index(cx, cz)
            .map(|i| t.water_level_m[i])
            .unwrap_or(t.sea_level_m)
            .max(g);
        [g, water, 0.0, 0.0]
    } else {
        [g, -1.0e5, 1.0e4, 0.0]
    }
}

/// Why a drafted line cannot be laid, if it cannot.
pub fn path_illegal(line: &Line, no_land: bool) -> Option<&'static str> {
    if no_land {
        return Some("No land way between those places");
    }
    if line.points.len() < 2 {
        return Some("A line needs two ends");
    }
    if tightest_radius(&line.points) < MIN_RADIUS_M {
        return Some("Curve too tight");
    }
    // The laid rail is what has to keep the grade; earthworks and structures take the ground.
    for i in 1..line.level.len() {
        if (line.level[i] - line.level[i - 1]).abs() / line.step > MAX_GRADE * 1.05 {
            return Some("Too steep for this distance");
        }
    }
    None
}

pub fn tightest_radius(points: &[DVec2]) -> f64 {
    let mut best = f64::MAX;
    // Measure over ~48 m so 16 m samples do not invent a tight curve from a small kink.
    let stride = 3.min(points.len().saturating_sub(1) / 2).max(1);
    if points.len() < stride * 2 + 1 {
        return best;
    }
    for i in stride..points.len() - stride {
        let a = points[i] - points[i - stride];
        let b = points[i + stride] - points[i];
        let (la, lb) = (a.length(), b.length());
        if la < 1e-6 || lb < 1e-6 {
            continue;
        }
        let turn = (b.y.atan2(b.x) - a.y.atan2(a.x) + std::f64::consts::PI)
            .rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        if turn.abs() < 1e-4 {
            continue;
        }
        best = best.min(((la + lb) * 0.5) / turn.abs());
    }
    best
}

impl Line {
    /// Stations drawn on this line: the player's, or the two ends of an auto-planned line.
    pub fn drawn_stations(&self) -> Vec<StationOnLine> {
        if self.placed {
            return self.stations.clone();
        }
        if self.points.len() < 24 {
            return Vec::new();
        }
        let len = self.length();
        vec![
            StationOnLine {
                s: 8.0 + PLATFORM_M * 0.5,
                kind: StationKind::MediumPassenger,
                seed: 1,
            },
            StationOnLine {
                s: (len - 8.0 - PLATFORM_M * 0.5).max(0.0),
                kind: StationKind::MediumPassenger,
                seed: 2,
            },
        ]
    }

    fn station_at(&self, s: f64) -> Option<StationOnLine> {
        self.drawn_stations()
            .into_iter()
            .find(|st| (st.s - s).abs() <= st.kind.platform_m() * 0.5 + 8.0)
    }
}

/// Apply the player's stretch overrides to a levelled line, as a committed edge would.
pub fn apply_place_overrides(line: &mut Line, overrides: &[StretchOverride]) {
    if overrides.is_empty() || line.points.len() < 2 {
        return;
    }
    if overrides.iter().any(|o| o.level_mm.is_some()) {
        apply_overrides(line, overrides);
        classify_ways(line, overrides);
    } else {
        for ov in overrides {
            let Some(way) = ov.way else { continue };
            let n = line.points.len();
            let i0 = ((ov.from.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 2);
            let i1 = ((ov.to.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 1);
            let (a, b) = (i0.min(i1), i0.max(i1).max(i0 + 1));
            line.way[a..b.min(n - 1)].fill(way);
        }
    }
}

/// After survey: put the player's stations on, flatten them, apply overrides, reclassify ways.
pub fn finish_built(
    mut railways: Railways,
    stations: &[Vec<StationOnLine>],
    overrides: &[Vec<StretchOverride>],
) -> Railways {
    for (i, line) in railways.lines.iter_mut().enumerate() {
        line.placed = true;
        line.stations = stations.get(i).cloned().unwrap_or_default();
        flatten_stations(line);
        let over = overrides.get(i).map(Vec::as_slice).unwrap_or(&[]);
        if over.iter().any(|o| o.level_mm.is_some()) {
            apply_overrides(line, over);
            classify_ways(line, over);
        } else {
            for ov in over {
                let Some(way) = ov.way else { continue };
                let n = line.points.len();
                if n < 2 {
                    continue;
                }
                let i0 = ((ov.from.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 2);
                let i1 = ((ov.to.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 1);
                let (a, b) = (i0.min(i1), i0.max(i1).max(i0 + 1));
                line.way[a..b.min(n - 1)].fill(way);
            }
        }
    }
    railways
}

fn flatten_stations(line: &mut Line) {
    let n = line.points.len();
    if n < 3 {
        return;
    }
    for st in line.stations.clone() {
        let half = st.kind.platform_m() * 0.5 + 30.0;
        let i0 = ((st.s - half) / line.step).floor().max(0.0) as usize;
        let i1 = ((st.s + half) / line.step).ceil().min((n - 1) as f64) as usize;
        if i1 <= i0 {
            continue;
        }
        let mid = ((st.s / line.step).round() as usize).min(n - 1);
        let y = line.level[mid];
        line.level[i0..=i1].fill(y);
    }
    grade_limit(line);
}

fn grade_limit(line: &mut Line) {
    let n = line.level.len();
    let grade = MAX_GRADE * line.step;
    for i in 1..n {
        line.level[i] = line.level[i].clamp(line.level[i - 1] - grade, line.level[i - 1] + grade);
    }
    for i in (0..n.saturating_sub(1)).rev() {
        line.level[i] = line.level[i].clamp(line.level[i + 1] - grade, line.level[i + 1] + grade);
    }
}

fn apply_overrides(line: &mut Line, overrides: &[StretchOverride]) {
    let n = line.points.len();
    if n < 2 {
        return;
    }
    for ov in overrides {
        let i0 = ((ov.from.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 1);
        let i1 = ((ov.to.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 1);
        let (a, b) = (i0.min(i1), i0.max(i1));
        if let Some(mm) = ov.level_mm {
            let y = mm as f64 / 1000.0;
            line.level[a..=b].fill(y);
        }
    }
    if overrides.iter().any(|o| o.level_mm.is_some()) {
        grade_limit(line);
        flatten_stations(line);
    }
}

fn classify_ways(line: &mut Line, overrides: &[StretchOverride]) {
    let n = line.points.len();
    if n < 2 {
        return;
    }
    for i in 0..n - 1 {
        let fill = (line.level[i] - line.ground[i]).max(line.level[i + 1] - line.ground[i + 1]);
        let cut = (line.ground[i] - line.level[i]).min(line.ground[i + 1] - line.level[i + 1]);
        let wet = line.wet.get(i).copied().unwrap_or(false)
            || line.wet.get(i + 1).copied().unwrap_or(false);
        line.way[i] = if fill > MAX_FILL_M || wet {
            Way::Viaduct
        } else if cut > MAX_CUT_M {
            Way::Tunnel
        } else {
            Way::Earth
        };
    }
    for ov in overrides {
        let Some(way) = ov.way else { continue };
        let i0 = ((ov.from.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 2);
        let i1 = ((ov.to.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 1);
        let (a, b) = (i0.min(i1), i0.max(i1).max(i0 + 1));
        line.way[a..b.min(n - 1)].fill(way);
    }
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
        // Not through the villages or their fields.
        for st in towns {
            let r = st.radius() + 30.0;
            let c = st.hearth / cell_m;
            let k = (r / cell_m).ceil() as i64 + 1;
            for y in c.y as i64 - k..=c.y as i64 + k {
                for x in c.x as i64 - k..=c.x as i64 + k {
                    let p = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                    if x >= 0
                        && y >= 0
                        && x < w as i64
                        && y < h as i64
                        && (p - c).length() * cell_m < r
                    {
                        height[y as usize * w + x as usize] = f32::NAN;
                    }
                }
            }
        }
        Self {
            w,
            h,
            cell_m,
            height,
            extra,
        }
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
                let d = DVec2::new(x as f64 + 0.5, y as f64 + 0.5).distance(c / self.cell_m)
                    * self.cell_m;
                if d > r + 40.0 && d < r + 190.0 && !self.height[i].is_nan() {
                    out.push(i);
                }
            }
        }
        out
    }

    /// Cheapest way from one village's edge to another's (cell centres, in cells).
    fn way(&self, from: &Settlement, to: &Settlement) -> Option<Vec<DVec2>> {
        use std::{cmp::Reverse, collections::BinaryHeap};
        // Eight neighbours and the knight's moves between them, for sixteen headings.
        const MOVES: [(i64, i64); 16] = [
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
            (2, 1),
            (1, 2),
            (-1, 2),
            (-2, 1),
            (-2, -1),
            (-1, -2),
            (1, -2),
            (2, -1),
        ];
        let goal: std::collections::HashSet<usize> = self.ring(to).into_iter().collect();
        let mut cost = vec![f32::INFINITY; self.w * self.h];
        let mut back = vec![u32::MAX; self.w * self.h];
        let mut open = BinaryHeap::new();
        let end = to.hearth / self.cell_m;
        let left = |i: usize| {
            let p = DVec2::new((i % self.w) as f64 + 0.5, (i / self.w) as f64 + 0.5);
            ((p - end).length() - (to.radius() + 190.0) / self.cell_m).max(0.0) as f32
        };
        // Costs are finite and positive, so their bits order as they do.
        for i in self.ring(from) {
            cost[i] = 0.0;
            open.push(Reverse((left(i).to_bits(), i)));
        }
        while let Some(Reverse((_, i))) = open.pop() {
            if goal.contains(&i) {
                let mut path = Vec::new();
                let mut k = i;
                loop {
                    path.push(DVec2::new(
                        (k % self.w) as f64 + 0.5,
                        (k / self.w) as f64 + 0.5,
                    ));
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
                if self.height[j].is_nan() {
                    continue;
                }
                let len = ((dx * dx + dy * dy) as f32).sqrt();
                let grade = (self.height[j] - self.height[i]).abs() / (len * self.cell_m as f32);
                let steep = (grade / MAX_GRADE as f32).powi(2).min(60.0);
                let c = cost[i] + len * (1.0 + steep) + self.extra[j];
                if c < cost[j] {
                    cost[j] = c;
                    back[j] = i as u32;
                    open.push(Reverse(((c + left(j)).to_bits(), j)));
                }
            }
        }
        None
    }

    /// Least-cost cells between two world points (cell centres). Start and end may sit in a village.
    fn way_between(&self, from: DVec2, to: DVec2) -> Option<Vec<DVec2>> {
        use std::{cmp::Reverse, collections::BinaryHeap};
        const MOVES: [(i64, i64); 16] = [
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
            (2, 1),
            (1, 2),
            (-1, 2),
            (-2, 1),
            (-2, -1),
            (-1, -2),
            (1, -2),
            (2, -1),
        ];
        let cell = |p: DVec2| {
            let x = (p.x / self.cell_m).floor().clamp(0.0, (self.w - 1) as f64) as usize;
            let y = (p.y / self.cell_m).floor().clamp(0.0, (self.h - 1) as f64) as usize;
            y * self.w + x
        };
        let nearest = |i: usize| {
            if !self.height[i].is_nan() {
                return Some(i);
            }
            let (cx, cy) = ((i % self.w) as i64, (i / self.w) as i64);
            let mut best = None;
            for r in 1..8_i64 {
                for dy in -r..=r {
                    for dx in -r..=r {
                        let (x, y) = (cx + dx, cy + dy);
                        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
                            continue;
                        }
                        let j = y as usize * self.w + x as usize;
                        if !self.height[j].is_nan() {
                            best = Some(j);
                            break;
                        }
                    }
                    if best.is_some() {
                        break;
                    }
                }
                if best.is_some() {
                    break;
                }
            }
            best
        };
        let (Some(start), Some(goal)) = (nearest(cell(from)), nearest(cell(to))) else {
            return None;
        };
        let mut cost = vec![f32::INFINITY; self.w * self.h];
        let mut back = vec![u32::MAX; self.w * self.h];
        let mut open = BinaryHeap::new();
        let end = DVec2::new((goal % self.w) as f64 + 0.5, (goal / self.w) as f64 + 0.5);
        let left = |i: usize| {
            let p = DVec2::new((i % self.w) as f64 + 0.5, (i / self.w) as f64 + 0.5);
            (p - end).length() as f32
        };
        cost[start] = 0.0;
        open.push(Reverse((left(start).to_bits(), start)));
        while let Some(Reverse((_, i))) = open.pop() {
            if i == goal {
                let mut path = Vec::new();
                let mut k = i;
                loop {
                    path.push(DVec2::new(
                        (k % self.w) as f64 + 0.5,
                        (k / self.w) as f64 + 0.5,
                    ));
                    if back[k] == u32::MAX {
                        break;
                    }
                    k = back[k] as usize;
                }
                path.reverse();
                return (path.len() >= 2).then_some(path);
            }
            let (x, y) = ((i % self.w) as i64, (i / self.w) as i64);
            for (dx, dy) in MOVES {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= self.w as i64 || ny >= self.h as i64 {
                    continue;
                }
                let j = ny as usize * self.w + nx as usize;
                if self.height[j].is_nan() && j != goal {
                    continue;
                }
                if self.height[j].is_nan() {
                    continue;
                }
                let len = ((dx * dx + dy * dy) as f32).sqrt();
                let grade = (self.height[j] - self.height[i]).abs() / (len * self.cell_m as f32);
                let steep = (grade / MAX_GRADE as f32).powi(2).min(60.0);
                let c = cost[i] + len * (1.0 + steep) + self.extra[j];
                if c < cost[j] {
                    cost[j] = c;
                    back[j] = i as u32;
                    open.push(Reverse(((c + left(j)).to_bits(), j)));
                }
            }
        }
        None
    }
}

fn station_houses(c: DVec2, yaw: f32, kind: StationKind, seed: u32) -> Vec<settlement::House> {
    let along = DVec2::new((yaw as f64).cos(), (yaw as f64).sin());
    let across = DVec2::new(-along.y, along.x);
    let (length, width, wall_m, roof_m) = kind.house();
    let house =
        |pos: DVec2, length: f32, width: f32, wall_m: f32, roof_m: f32, seed: u32, door: bool| {
            settlement::House {
                kind: settlement::Kind::Building,
                pos,
                yaw,
                length,
                width,
                wall_m,
                roof_m,
                door_side: -1.0,
                roof: settlement::Roof::Tile,
                wall: settlement::Wall::Stone,
                grown: settlement::Grown::Fruit,
                trim: settlement::Trim::NONE,
                hip: 0.35,
                age: 0.1,
                chimney: door,
                door,
                seed,
                span: settlement::Span {
                    from: 0.0,
                    until: 2.0,
                },
                built: 1.0,
                ruin: 0.0,
            }
        };
    let mut out = vec![house(
        c + across * 15.5,
        length,
        width,
        wall_m,
        roof_m,
        seed,
        true,
    )];
    for s in 0..kind.sheds() {
        let along_off = (s as f64 - (kind.sheds() as f64 - 1.0) * 0.5) * 18.0;
        out.push(house(
            c + across * 28.0 + along * along_off,
            16.0,
            8.0,
            4.4,
            3.2,
            hash(seed, s as u32 + 9),
            false,
        ));
    }
    out
}

fn pad_piece(pad: &StationPad, s0: f64, s1: f64, origin: &FloatingOrigin, kind: Kind) -> RailInst {
    let along = DVec2::new((pad.yaw as f64).cos(), (pad.yaw as f64).sin());
    let mid = (s0 + s1) * 0.5;
    let m = pad.pos + along * mid;
    let l = origin.to_local(DVec3::new(m.x, pad.y, m.y));
    RailInst {
        pos_yaw: [l.x, l.y, l.z, pad.yaw],
        run: [(s1 - s0) as f32, 0.0, 0.0, mid as f32],
        anchor: [l.x, l.y, l.z, 2.0],
        look: [kind as u32, 0, 0, 0],
    }
}

fn push_line_segs(line: &Line, segs: &mut Vec<[f32; 10]>) {
    let n = line.points.len();
    if n < 2 {
        return;
    }
    for i in 0..n - 1 {
        let (a, b) = (line.points[i], line.points[i + 1]);
        segs.push([
            a.x as f32,
            a.y as f32,
            b.x as f32,
            b.y as f32,
            line.level[i] as f32,
            line.level[i + 1] as f32,
            FORMATION_HALF_M,
            FORMATION_HALF_M,
            line.way[i] as u32 as f32,
            FORMATION_HALF_M,
        ]);
    }
}

fn draw_line_solids(
    line: &Line,
    origin: &FloatingOrigin,
    near_by: &dyn Fn(DVec3, f64) -> bool,
    px: f32,
    out: &mut Drawn,
    ghost: u32,
    poles: bool,
) {
    let n = line.points.len();
    if n < 2 {
        return;
    }
    let join = ((px as f64 * 8.0 / STEP_M).log2().ceil().clamp(0.0, 4.0)).exp2() as usize;
    let local = |s: f64| origin.to_local(line.at(s)).to_array();
    for i in (0..n - 1).step_by(join) {
        let j = (i + join).min(n - 1);
        let (s0, s1) = (i as f64 * line.step, j as f64 * line.step);
        if !near_by(line.at(s0), 300.0) {
            continue;
        }
        let hidden = line.way[i..j].iter().all(|w| *w == Way::Tunnel);
        if !hidden {
            let mut p = line.piece(
                s0,
                s1,
                origin,
                local(((i / 16) * 16) as f64 * line.step),
                Kind::Track,
            );
            p.look[2] = ghost;
            out.solids.push(p);
        }
    }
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
                let mut p = line.piece(
                    a,
                    a + line.step,
                    origin,
                    local(((k / 16) * 16) as f64 * line.step),
                    Kind::Viaduct,
                );
                let deep =
                    (line.level[k] - line.ground[k]).max(line.level[k + 1] - line.ground[k + 1]);
                p.anchor[3] = deep.max(2.0) as f32 + 7.0;
                p.run[3] -= s0 as f32;
                p.look[2] = ghost;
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
                    p.look[2] = ghost;
                    out.solids.push(p);
                }
            }
        }
        i = end;
    }
    let _ = poles;
}

fn draw_pad(
    pad: &StationPad,
    origin: &FloatingOrigin,
    near_by: &dyn Fn(DVec3, f64) -> bool,
    out: &mut Drawn,
) {
    let plat = pad.kind.platform_m();
    let centre = DVec3::new(pad.pos.x, pad.y, pad.pos.y);
    if !near_by(centre, 300.0) {
        return;
    }
    let half = pad.kind.throat_m();
    let mut s = -half;
    while s < half - 0.5 {
        let s1 = (s + STEP_M).min(half);
        out.solids.push(pad_piece(pad, s, s1, origin, Kind::Track));
        s = s1;
    }
    let parts = 4;
    for k in 0..parts {
        let len = plat / parts as f64;
        let a = -plat * 0.5 + k as f64 * len;
        let mut p = pad_piece(pad, a, a + len, origin, Kind::Platform);
        p.look[1] = if k == 0 {
            1
        } else if k == parts - 1 {
            2
        } else if pad.kind.canopy() {
            0
        } else {
            3
        };
        out.solids.push(p);
    }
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
            (0..7)
                .map(|k| [COAL, LOGS, BOX, COAL, BOX][hash(seed, k) as usize % 5])
                .collect()
        } else {
            vec![VAN, COACH, COACH, COACH]
        };
        Self {
            s0,
            s1,
            phase: (hash(seed, 77) % 1000) as f64 / 1000.0,
            goods,
            cars,
            seed,
        }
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
        if back {
            (b - x, -v, pull)
        } else {
            (a + x, v, pull)
        }
    }

    fn draw(
        &self,
        line: &Line,
        time_s: f64,
        origin: &FloatingOrigin,
        near: &dyn Fn(DVec3) -> bool,
        out: &mut Drawn,
    ) {
        let (mid, _, _) = self.motion(time_s);
        if !near(line.at(mid)) {
            return;
        }
        let mut at = mid - self.length() * 0.5;
        let livery = self.goods as u32;
        let head = [
            (Kind::Loco, livery, ENGINE_M),
            (Kind::Tender, livery, TENDER_M),
        ];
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
            let riders = if *kind == Kind::Coach && *variant == 0 {
                self.riders(k as u32, time_s)
            } else {
                (0, 0)
            };
            out.solids.push(RailInst {
                pos_yaw: [l.x, l.y, l.z, (flip * d.z).atan2(flip * d.x) as f32],
                run: [
                    *len as f32,
                    (flip * d.y / run) as f32,
                    0.0,
                    (flip * c) as f32,
                ],
                anchor: [l.x, l.y, l.z, 0.6],
                look: [
                    *kind as u32,
                    *variant | riders.0 << 8,
                    hash(self.seed, k as u32) & 0xffff,
                    riders.1,
                ],
            });
        }
    }

    /// Steam left behind by the engine that leads, puff by puff, where the engine was then.
    fn steam(
        &self,
        line: &Line,
        time_s: f64,
        origin: &FloatingOrigin,
        near: &dyn Fn(DVec3) -> bool,
        out: &mut Drawn,
    ) {
        if !near(line.at(self.motion(time_s).0)) {
            return;
        }
        let newest = (time_s / PUFF_EVERY_S).floor();
        for k in 0..(PUFF_LIFE_S / PUFF_EVERY_S) as i64 {
            let born = (newest - k as f64) * PUFF_EVERY_S;
            let age_s = time_s - born;
            let (mid, v, pull) = self.motion(born);
            // The engine at the end it is heading for; at rest, the one that brought it in.
            let ahead = if v == 0.0 {
                if mid > (self.s0 + self.s1) * 0.5 {
                    1.0
                } else {
                    -1.0
                }
            } else {
                v.signum()
            };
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
                + DVec3::new(
                    0.57 * blow + (r0 - 0.5) * (0.6 + age_s * 1.1),
                    up + (r1 - 0.5) * (0.3 + age_s * 0.9),
                    -0.82 * blow + (hash(id, 9) % 100) as f64 * 0.01 * (0.6 + age_s * 1.1),
                );
            let a = age_s / life;
            let grow = 0.6 + (1.2 + 1.5 * pull) * (1.0 - (-age_s * 0.7).exp());
            let r = grow
                * (0.8 - 0.25 * pull + (0.5 + 0.4 * pull) * r1)
                * (1.0 - a).sqrt()
                * (0.72 + 0.28 * pull);
            let l = origin.to_local(c);
            out.puffs.push(Puff {
                centre: [l.x, l.y, l.z, r as f32],
                age: [a as f32, r0 as f32, pull as f32, 0.0],
            });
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
        let (_, middle) = self
            .train
            .coaches()
            .nth((seat / BAYS) as usize)
            .expect("a seat is in a coach");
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
        self.cars
            .iter()
            .enumerate()
            .filter_map(move |(k, (kind, variant, len))| {
                at += len;
                (*kind == Kind::Coach && *variant == 0).then_some((k as u32 + 2, at - len * 0.5))
            })
    }

    fn rider(&self, run: i64, seat: u32) -> Option<u32> {
        let id = hash(hash(self.seed ^ 0x51ED, run as i32 as u32), seat / BAYS)
            .wrapping_add(seat % BAYS * 0x1_0001);
        (hash(id, 3) % 100 < 58).then_some(id)
    }

    /// Whether the end it halts at after `run` has a platform.
    fn has_platform(&self, run: i64, line: &Line) -> bool {
        let s = if run.rem_euclid(2) == 0 {
            self.s1
        } else {
            self.s0
        };
        line.station_at(s).is_some_and(|st| st.kind.passenger())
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
        let Some(coach) = self.coaches().position(|c| c.0 == k) else {
            return (0, 0);
        };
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
        (
            seated,
            hash(hash(self.seed ^ 0x51ED, aboard as i32 as u32), coach as u32),
        )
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
                (
                    line,
                    Train::new(k as f64 * s, (k + 1) as f64 * s, i as u32 * 2 + k),
                )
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
                    let run_before = if train.has_platform(run - 1, line) {
                        run - 1
                    } else {
                        run - 2
                    };
                    // `stations`: the building's middle, and its door's bay.
                    let halt = if end { b } else { a };
                    let exit = line.station_at(halt).map(|st| st.s).unwrap_or(if end {
                        line.length() - PLATFORM_M * 0.5
                    } else {
                        PLATFORM_M * 0.5
                    }) + 1.9;
                    let middle = halt;
                    visit(&Call {
                        line,
                        train: &train,
                        run,
                        run_before,
                        stops_s,
                        middle,
                        exit,
                    });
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
            let stations = line.drawn_stations();
            let half = |i: usize| {
                let s = i as f64 * line.step;
                let mut t: f32 = 0.0;
                for st in &stations {
                    let d = (s - st.s).abs();
                    let reach = st.kind.platform_m() * 0.5 + 70.0;
                    t = t.max(((reach - d) / 60.0).clamp(0.0, 1.0) as f32);
                }
                FORMATION_HALF_M + (STATION_HALF_M - FORMATION_HALF_M) * t * t * (3.0 - 2.0 * t)
            };
            for i in 0..n - 1 {
                let (a, b) = (line.points[i], line.points[i + 1]);
                segs.push([
                    a.x as f32,
                    a.y as f32,
                    b.x as f32,
                    b.y as f32,
                    line.level[i] as f32,
                    line.level[i + 1] as f32,
                    half(i),
                    half(i + 1),
                    line.way[i] as u32 as f32,
                    FORMATION_HALF_M,
                ]);
            }
        }
        if let Some(ghost) = &self.ghost {
            push_line_segs(&ghost.line, &mut segs);
        }
        for pad in &self.pads {
            let along = DVec2::new((pad.yaw as f64).cos(), (pad.yaw as f64).sin());
            let half_len = pad.kind.throat_m();
            let a = pad.pos - along * half_len;
            let b = pad.pos + along * half_len;
            segs.push([
                a.x as f32,
                a.y as f32,
                b.x as f32,
                b.y as f32,
                pad.y as f32,
                pad.y as f32,
                STATION_HALF_M,
                STATION_HALF_M,
                Way::Earth as u32 as f32,
                STATION_HALF_M,
            ]);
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
        segs.iter()
            .for_each(|s| out.extend(s.iter().map(|v| v.to_bits())));
        out
    }

    /// The buildings beside the platforms, drawn as houses.
    pub fn stations(&self) -> Vec<settlement::House> {
        let mut out = Vec::new();
        for (k, line) in self.lines.iter().enumerate() {
            if line.placed {
                continue;
            }
            for st in line.drawn_stations() {
                let mid = st.s.clamp(4.0, (line.length() - 4.0).max(4.0));
                let (a, b) = (line.at(mid - 4.0), line.at(mid + 4.0));
                let d = b - a;
                let along = DVec2::new(d.x, d.z).normalize_or_zero();
                let c = DVec2::new((a.x + b.x) * 0.5, (a.z + b.z) * 0.5);
                let yaw = along.y.atan2(along.x) as f32;
                out.extend(station_houses(c, yaw, st.kind, hash(k as u32, st.seed)));
            }
        }
        for pad in self.pads.iter().chain(self.preview.iter()) {
            out.extend(station_houses(pad.pos, pad.yaw, pad.kind, pad.seed));
        }
        out
    }

    /// After lines are levelled, sit connected pads on the rail.
    pub fn snap_pad_heights(&mut self) {
        for pad in &mut self.pads {
            let mut best = (f64::MAX, pad.y);
            let along = DVec2::new((pad.yaw as f64).cos(), (pad.yaw as f64).sin());
            let throat = pad.kind.throat_m();
            for line in &self.lines {
                for s in [0.0, line.length()] {
                    let p = line.at(s);
                    let end = DVec2::new(p.x, p.z);
                    for sign in [-1.0, 1.0] {
                        let port = pad.pos + along * (sign * throat);
                        let d = end.distance(port);
                        if d < best.0 {
                            best = (d, p.y);
                        }
                    }
                }
                for st in &line.stations {
                    let p = line.at(st.s);
                    let d = DVec2::new(p.x, p.z).distance(pad.pos);
                    if d < best.0 {
                        best = (d, p.y);
                    }
                }
            }
            if best.0 < 12.0 {
                pad.y = best.1;
            }
        }
    }

    /// Everything within `reach_m` of `target`, in local metres, for an art pixel of `px` m.
    pub fn draw(
        &self,
        target: DVec3,
        reach_m: f64,
        px: f32,
        time_s: f64,
        origin: &FloatingOrigin,
    ) -> Drawn {
        let near_by = |p: DVec3, more: f64| {
            DVec2::new(p.x - target.x, p.z - target.z).length() < reach_m + more
        };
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
                    out.solids
                        .push(line.piece(s0, s1, origin, anchor, Kind::Track));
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
                        let deep = (line.level[k] - line.ground[k])
                            .max(line.level[k + 1] - line.ground[k + 1]);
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
                            let mut p =
                                line.piece(s - 1.0, s + 1.0, origin, local(s), Kind::Portal);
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
            if !line.placed {
                for st in line.drawn_stations() {
                    let plat = st.kind.platform_m();
                    let mid =
                        st.s.clamp(plat * 0.5, (line.length() - plat * 0.5).max(plat * 0.5));
                    let parts = 4;
                    for k in 0..parts {
                        let len = plat / parts as f64;
                        let a = mid - plat * 0.5 + k as f64 * len;
                        if near_by(line.at(a), 300.0) {
                            let mut p = line.piece(a, a + len, origin, local(mid), Kind::Platform);
                            // The outer two carry the ramps down. Middle cargo pieces have no canopy.
                            p.look[1] = if k == 0 {
                                1
                            } else if k == parts - 1 {
                                2
                            } else if st.kind.canopy() {
                                0
                            } else {
                                3
                            };
                            out.solids.push(p);
                        }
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
        for pad in self.pads.iter().chain(self.preview.iter()) {
            draw_pad(pad, origin, &near_by, &mut out);
        }
        if let Some(ghost) = &self.ghost {
            let mark = if ghost.illegal { GHOST_BAD } else { GHOST_OK };
            draw_line_solids(&ghost.line, origin, &near_by, px, &mut out, mark, false);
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
            "rail-station" => self
                .pads
                .first()
                .map(|p| DVec3::new(p.pos.x, p.y, p.pos.y))
                .or_else(|| {
                    self.lines.first().and_then(|l| {
                        l.drawn_stations()
                            .first()
                            .map(|st| l.at(st.s))
                            .or_else(|| Some(l.at(PLATFORM_M * 0.5)))
                    })
                }),
            "rail-viaduct" => best(&|l, i| is(l, i, Way::Viaduct) * (l.level[i] - l.ground[i])),
            "rail-cutting" => best(&|l, i| is(l, i, Way::Earth) * (l.ground[i] - l.level[i])),
            "rail-bank" => best(&|l, i| is(l, i, Way::Earth) * (l.level[i] - l.ground[i])),
            "rail-tunnel" => {
                best(&|l, i| (l.way[i] == Way::Tunnel && l.way[i - 1] == Way::Earth) as u32 as f64)
            }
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

    fn hilly(n: usize) -> Line {
        let points = (0..n).map(|i| DVec2::new(i as f64 * STEP_M, 0.0)).collect();
        let read: Vec<[f32; 4]> = (0..(n - 1) * READS + 1)
            .map(|i| {
                [
                    100.0 + 30.0 * (i as f32 / READS as f32 * 0.05).sin(),
                    -1.0e5,
                    1.0e4,
                    0.0,
                ]
            })
            .collect();
        level_line(points, &read, true)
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
            let points = (0..200)
                .map(|i| DVec2::new(i as f64 * STEP_M, 0.0))
                .collect();
            let read: Vec<[f32; 4]> = (0..199 * READS + 1)
                .map(|i| {
                    if (from..to).contains(&i) {
                        [8.0, 11.0, -5.0, 0.0]
                    } else {
                        [11.5, -1.0e5, 40.0, 0.0]
                    }
                })
                .collect();
            let l = level_line(points, &read, true);
            for i in from / READS..to.div_ceil(READS) {
                assert!(l.level[i] > 11.0 + 2.0, "level {} at {i}", l.level[i]);
                assert_eq!(l.way[i], Way::Viaduct);
            }
        }
    }

    /// Whoever is in a window when a train leaves one platform gets off at the next.
    #[test]
    fn riders_stay_who_they_are() {
        let mut line = hilly(200);
        line.stations = line.drawn_stations();
        let railways = Railways {
            lines: vec![line],
            ..Default::default()
        };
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
    fn a_station_pad_draws_without_a_line() {
        let pad = StationPad {
            pos: DVec2::new(100.0, 200.0),
            y: 12.0,
            yaw: 0.4,
            kind: StationKind::MediumCargo,
            seed: 3,
        };
        let railways = Railways {
            pads: vec![pad],
            ..Default::default()
        };
        let origin = super::super::config::FloatingOrigin {
            origin_m: DVec3::ZERO,
        };
        let drawn = railways.draw(DVec3::new(100.0, 12.0, 200.0), 400.0, 1.0, 0.0, &origin);
        assert!(
            drawn
                .solids
                .iter()
                .any(|s| s.look[0] == Kind::Platform as u32)
        );
        assert!(drawn.solids.iter().any(|s| s.look[0] == Kind::Track as u32));
        assert_eq!(
            railways.stations().len(),
            1 + StationKind::MediumCargo.sheds()
        );
        assert!(!railways.ground_words((2000.0, 2000.0)).is_empty());
    }

    #[test]
    fn a_ghost_line_draws_tinted_and_marks_the_ground() {
        let mut line = hilly(24);
        line.placed = true;
        let railways = Railways {
            ghost: Some(GhostTrack {
                line,
                illegal: true,
            }),
            ..Default::default()
        };
        let origin = super::super::config::FloatingOrigin {
            origin_m: DVec3::ZERO,
        };
        let drawn = railways.draw(DVec3::new(80.0, 100.0, 0.0), 400.0, 1.0, 0.0, &origin);
        assert!(drawn.solids.iter().any(|s| s.look[2] == GHOST_BAD));
        assert!(drawn.solids.iter().any(|s| s.look[0] == Kind::Track as u32));
        assert!(railways.ground_words((2000.0, 2000.0))[3] > 0);
    }

    #[test]
    fn a_tight_kink_or_a_steep_end_is_illegal() {
        let kink: Vec<_> = (0..8)
            .map(|i| DVec2::new(i as f64 * 16.0, 0.0))
            .chain((1..8).map(|i| DVec2::new(7.0 * 16.0, i as f64 * 16.0)))
            .collect();
        assert!(tightest_radius(&kink) < MIN_RADIUS_M);
        let mut steep = hilly(12);
        steep.placed = true;
        for i in 0..steep.level.len() {
            steep.level[i] = i as f64 * 2.0;
        }
        assert_eq!(
            path_illegal(&steep, false),
            Some("Too steep for this distance")
        );
        let mut flat = hilly(20);
        flat.placed = true;
        for y in &mut flat.ground {
            *y = 100.0;
        }
        assert!(path_illegal(&flat, false).is_none());
    }

    #[test]
    fn a_built_stretch_can_be_forced_to_a_viaduct() {
        let mut line = hilly(40);
        line.placed = true;
        let over = [StretchOverride {
            from: 0.2,
            to: 0.4,
            way: Some(Way::Viaduct),
            level_mm: None,
        }];
        let railways = finish_built(
            Railways {
                lines: vec![line],
                ..Default::default()
            },
            &[vec![]],
            &[over.to_vec()],
        );
        let way = &railways.lines[0].way;
        let i0 = (0.2 * (way.len() as f32)).round() as usize;
        let i1 = (0.4 * (way.len() as f32)).round() as usize;
        assert!(
            way[i0..i1.min(way.len())]
                .iter()
                .all(|w| *w == Way::Viaduct)
        );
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
                assert!(
                    (s - last).abs() <= TOP_SPEED * 0.05 + 1e-6,
                    "jump at {k}: {last} -> {s} ({v})"
                );
                last = s;
            }
        }
    }
}
