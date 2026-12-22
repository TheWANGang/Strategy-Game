//! Rivers as one continuous network from the smallest stream/rill to the sea (ADR 0029).
//!
//! The flow tree (`flow_dir`, `flow_accum`, `rock`, `elevation_m`, `water_level_m`) is turned
//! into smooth Catmull-Rom reaches cut into short GPU segments:
//!
//! * **One network:** accumulation down to `SPRING_ACCUM = 5.0` gives brooks, streams and rills
//!   the exact same hydraulic geometry (width and depth shrinking smoothly toward zero) as great
//!   rivers. Nothing pops: a stream appears once it spans a fraction of an art pixel.
//! * **Shape & geology:** each node carries cumulative arc-length `s_m` (for pools and riffles),
//!   signed bend curvature `curv` (for cut banks outside and gravel/sand bars inside bends),
//!   bedrock hardness (narrow rapids/falls in hard rock; wide levees/floodplains in soft rock),
//!   and sediment supply.
//! * **River mouths:** where a river meets the sea, the balance of sediment, tides/shelter, and
//!   wave exposure classifies the mouth as a `Delta`, `Estuary`, or `Barred` spit mouth.

use crate::world::{World, flags};

use super::config::ScaleConfig;

/// D8 offsets matching `worldgen/src/hydrology.rs`: E, SE, S, SW, W, NW, N, NE.
pub(super) const D8_DX: [i64; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
pub(super) const D8_DY: [i64; 8] = [0, 1, 1, 1, 0, -1, -1, -1];

/// Straight pieces per cell-to-cell edge.
const SUBDIV: usize = 3;
/// Least surface drop per cell, so the water always runs downhill (m).
const MIN_DROP_M: f32 = 0.06;
/// Minimum climate-weighted discharge (`flow_accum * runoff`) where a stream enters the network.
const SPRING_DISCHARGE: f32 = 14.0;

/// River mouth morphology driven by the balance of sediment, tides/shelter, and waves.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiverMouthKind {
    /// Sediment wins: branching distributary lobes building shallow new land.
    Delta = 1,
    /// Tides/shelter win: funnel-shaped estuary with mudflats and salt marsh.
    Estuary = 2,
    /// Waves win: mouth barred by a sand spit pushed along the coast by drift.
    Barred = 3,
}

/// Summary of a classified river mouth, usable by both presentation and gameplay (fords, harbours).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct RiverMouth {
    pub x: usize,
    pub y: usize,
    pub kind: RiverMouthKind,
    pub discharge: u32,
    pub sediment: f32,
}

/// Flat GPU record for one river polyline segment (`64 bytes`, 16-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RiverSegment {
    /// Start point (canonical world metres, XZ).
    pub p0: [f32; 2],
    /// End point (canonical world metres, XZ).
    pub p1: [f32; 2],
    /// Channel half-width at each end (m).
    pub half_width_m: [f32; 2],
    /// Channel depth below the surface at each end (m).
    pub depth_m: [f32; 2],
    /// Water surface height at each end (m).
    pub water_y_m: [f32; 2],
    /// Cumulative downstream arc-length at each end (m), driving pools & riffles.
    pub s_m: [f32; 2],
    /// Signed bend curvature at each end (`-1..1`; `+` = curves left, `-` = curves right).
    pub curv: [f32; 2],
    /// `x`: bedrock hardness `0..1` (average along edge), `y`: packed `sediment (0..0.95) + mouth_kind`.
    pub meta: [f32; 2],
    /// Foam floating on the water at each end (`RiverLevels::drift_foam`).
    pub foam: [f32; 2],
}

#[derive(Debug, Clone, Copy)]
struct Node {
    p: [f32; 2],
    /// Bankfull discharge (m^3/s).
    q: f32,
    hw: f32,
    depth: f32,
    y: f32,
    s_m: f32,
    curv: f32,
    hard: f32,
    sed: f32,
}

/// The stream network as points along each stream's line, for setting its water level from
/// the ground the renderer draws there (mod.rs `settle_river_levels`).
///
/// A stream's water lies on its own bed: at each point the level is the lowest ground across
/// the channel, less a little, and it never rises downstream (where the ground along the line
/// rises, the stream has cut through it, so the level carries on from upstream). It is not
/// hung from cell elevations: the ground drawn between cell centres can lie tens of metres off
/// them, and water hung from them stood above its banks. The points are a few metres apart,
/// and the segments drawn from them break wherever the level bends off a straight run, so the
/// water follows a long profile that steepens and eases within a cell.
#[derive(Debug, Clone, Default)]
pub struct RiverLevels {
    edges: Vec<Edge>,
    /// Ground probes along every edge, in edge order.
    pub nodes: Vec<LevelNode>,
}

/// One cell-to-cell reach: a Catmull-Rom curve and what its two ends carry.
#[derive(Debug, Clone)]
struct Edge {
    a: Node,
    b: Node,
    meta: [f32; 2],
    /// Its points from `a` (u = 0) to `b` (u = 1), evenly in `u`.
    nodes: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
pub struct LevelNode {
    /// On the stream's line (canonical world metres, XZ).
    pub p: [f32; 2],
    /// Downstream unit direction, for probing across the channel.
    pub dir: [f32; 2],
    pub hw: f32,
    /// Bankfull discharge (m^3/s), for the depth at the settled fall.
    pub q: f32,
    /// Rock hardness (0..1): how steep a fall can stand.
    pub hard: f32,
    /// The next point downstream, or `u32::MAX` at an outlet.
    pub down: u32,
    /// Upstream-first rank: a point's donors all rank below it.
    pub rank: u64,
    /// The level of the lake or sea this point is an outlet into (fixed), else NaN.
    pub outlet: f32,
}

/// How far from its line a stream's water may spread (m; `surf_reach` in synth.wgsl). Its
/// level is read across the same width, so it never stands over ground lower than itself.
fn water_reach(hw: f32) -> f32 {
    hw * 1.5 + 0.5
}

/// Probes per point, across the water's reach: the centre and both edges.
pub const PROBES_PER_NODE: usize = 3;
const PROBE_ACROSS: [f32; PROBES_PER_NODE] = [0.0, -1.0, 1.0];
/// Points along a stream about this far apart (m).
const PROBE_STEP_M: f32 = 4.0;
/// A drawn segment breaks where the settled level leaves its straight run by more than this (m).
const LEVEL_TOL_M: f32 = 0.2;

/// How long foam floats before it breaks up (s).
const FOAM_LIFE_S: f32 = 15.0;
/// Foam a full cascade makes, in layers over its own water per second.
const FOAM_MADE_PER_S: f32 = 0.05;

/// Speed of a stream's water (m/s): `v_carry` in synth.wgsl (Manning, roughness after Jarrett).
fn stream_speed(depth: f32, slope: f32) -> f32 {
    let (h, s) = (depth.max(0.05), slope.max(0.0005));
    let n = (0.39 * s.powf(0.38) * h.powf(-0.16)).max(0.025);
    (h.powf(0.6667) * s.sqrt() / n).clamp(0.1, 7.0)
}

impl RiverLevels {
    /// The cells the streams' lines run through (with repeats).
    pub fn cells<'a>(&'a self, world: &'a World, cell_m: f32) -> impl Iterator<Item = usize> + 'a {
        self.nodes.iter().filter_map(move |n| {
            world.terrain.index((n.p[0] / cell_m).floor() as i64, (n.p[1] / cell_m).floor() as i64)
        })
    }

    /// Where to read the ground: `PROBES_PER_NODE` points a node, across its channel.
    pub fn probe_points(&self) -> Vec<[f32; 2]> {
        let mut out = Vec::with_capacity(self.nodes.len() * PROBES_PER_NODE);
        for n in &self.nodes {
            let side = [-n.dir[1], n.dir[0]];
            for k in PROBE_ACROSS {
                let r = k * water_reach(n.hw);
                out.push([n.p[0] + side[0] * r, n.p[1] + side[1] * r]);
            }
        }
        out
    }

    /// Water level per point from the ground read at `probe_points` (same order).
    pub fn settle(&self, ground: &[f32]) -> Vec<f32> {
        let n = self.nodes.len();
        assert_eq!(ground.len(), n * PROBES_PER_NODE);
        // An outlet holds its water's level only where that water is drawn. Elsewhere (a
        // sea cell the smooth ground stands far above) the stream stays on the ground.
        let outlet: Vec<f32> = (0..n)
            .map(|i| {
                let level = self.nodes[i].outlet;
                if ground[i * PROBES_PER_NODE] <= level + 0.05 { level } else { f32::NAN }
            })
            .collect();
        // On the ground: the lowest of the cross-section, less a hand's breadth (at bankfull
        // a stream runs just below its banks).
        let mut y: Vec<f32> = (0..n)
            .map(|i| {
                let g = ground[i * PROBES_PER_NODE..(i + 1) * PROBES_PER_NODE]
                    .iter()
                    .copied()
                    .fold(f32::INFINITY, f32::min);
                if outlet[i].is_finite() { outlet[i] } else { g - 0.1 }
            })
            .collect();
        // Downhill all the way: upstream first, each point lowers the next one down to its
        // own level less the least fall.
        let mut order: Vec<u32> = (0..n as u32).collect();
        order.sort_by_key(|&i| self.nodes[i as usize].rank);
        for &i in &order {
            let nd = &self.nodes[i as usize];
            if nd.down != u32::MAX && !outlet[nd.down as usize].is_finite() {
                let dn = &self.nodes[nd.down as usize];
                let len = ((dn.p[0] - nd.p[0]).powi(2) + (dn.p[1] - nd.p[1]).powi(2)).sqrt();
                let least = MIN_DROP_M * len / 100.0;
                y[nd.down as usize] = y[nd.down as usize].min(y[i as usize] - least);
            }
        }
        // No lower than the lake or sea the stream runs into: there that water backs up.
        let mut base = vec![f32::NAN; n];
        for &i in order.iter().rev() {
            let nd = &self.nodes[i as usize];
            base[i as usize] = if outlet[i as usize].is_finite() {
                outlet[i as usize]
            } else if nd.down != u32::MAX {
                base[nd.down as usize]
            } else {
                f32::NAN
            };
        }
        for i in 0..n {
            if base[i].is_finite() {
                y[i] = y[i].max(base[i]);
            }
        }
        // A fall wears back upstream by stream power: big rivers grade gorges back to gentle
        // ramps, while tiny headwater brooks (`q < 1 m^3/s`) lack the erosive power to saw deep
        // slots back into coastal cliffs and instead tumble over them as natural cascades.
        for &i in order.iter().rev() {
            let nd = &self.nodes[i as usize];
            if nd.down != u32::MAX && !outlet[i as usize].is_finite() {
                let dn = &self.nodes[nd.down as usize];
                let len = ((dn.p[0] - nd.p[0]).powi(2) + (dn.p[1] - nd.p[1]).powi(2)).sqrt();
                let steepest = (0.4 + 2.0 * nd.hard) + 2.2 / (1.0 + nd.q * 0.85);
                y[i as usize] = y[i as usize].min(y[nd.down as usize] + steepest * len);
            }
        }
        y
    }

    /// Foam afloat at each point, in layers over the water (patches lie at random, so it covers
    /// `1 - exp(-foam)`), from the settled levels. Bubbles beaten in by steep broken water rise
    /// and float off on the current until they break up. Streams that meet add their foam, and
    /// it crowds where the water slows or narrows.
    fn drift_foam(&self, y: &[f32]) -> Vec<f32> {
        let n = self.nodes.len();
        let mut order: Vec<u32> = (0..n as u32).collect();
        order.sort_by_key(|&i| self.nodes[i as usize].rank);
        let mut flux = vec![0.0_f32; n]; // m^2 of foam passing per second
        let mut foam = vec![0.0_f32; n];
        for &i in &order {
            let i = i as usize;
            let nd = &self.nodes[i];
            if nd.down == u32::MAX {
                continue;
            }
            let (j, dn) = (nd.down as usize, &self.nodes[nd.down as usize]);
            let len = ((dn.p[0] - nd.p[0]).powi(2) + (dn.p[1] - nd.p[1]).powi(2)).sqrt().max(0.5);
            let slope = (y[i] - y[j]).max(0.0) / len;
            let width = 2.0 * nd.hw;
            let v = stream_speed(flow_depth(nd.q, width, slope), slope);
            foam[i] = (flux[i] / (v * width)).min(1.5);
            // Steps and broken water start at a fall of about 3%, and fill the stream by 12%.
            let t = ((slope - 0.025) / 0.095).clamp(0.0, 1.0);
            let made = FOAM_MADE_PER_S * t * t * (3.0 - 2.0 * t);
            let kept = (-len / (v * FOAM_LIFE_S)).exp();
            let settled = made * FOAM_LIFE_S * v * width;
            flux[j] += settled + (flux[i] - settled) * kept;
            if dn.down == u32::MAX {
                foam[j] = (flux[j] / (v * width)).min(1.5);
            }
        }
        foam
    }

    /// The segments to draw: each edge in `SUBDIV` pieces along its curve, and with settled
    /// `levels` also broken wherever the level bends off a straight run (Douglas-Peucker on
    /// the long profile), up to `max_segments` in all (mainstems first).
    pub fn segments(&self, levels: Option<&[f32]>, max_segments: usize) -> Vec<RiverSegment> {
        let mut out = Vec::new();
        let foam = levels.map(|y| self.drift_foam(y));
        let mut budget = max_segments.saturating_sub(self.edges.len() * SUBDIV);
        for e in &self.edges {
            let k = e.nodes.len() - 1;
            let mut cuts: Vec<usize> = (0..=SUBDIV).map(|j| j * k / SUBDIV).collect();
            if let Some(y) = levels {
                let s: Vec<f32> = {
                    let mut acc = 0.0;
                    let mut v = vec![0.0];
                    for w in e.nodes.windows(2) {
                        let (p, q) = (self.nodes[w[0] as usize].p, self.nodes[w[1] as usize].p);
                        acc += ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt();
                        v.push(acc);
                    }
                    v
                };
                let yv: Vec<f32> = e.nodes.iter().map(|&n| y[n as usize]).collect();
                let mut extra = Vec::new();
                for j in 0..SUBDIV {
                    simplify(&s, &yv, cuts[j], cuts[j + 1], LEVEL_TOL_M, &mut extra);
                }
                let take = extra.len().min(budget);
                budget -= take;
                // Keep the largest departures when the budget runs short.
                extra.sort_by(|a, b| b.1.total_cmp(&a.1));
                cuts.extend(extra[..take].iter().map(|x| x.0));
                cuts.sort_unstable();
                cuts.dedup();
            }
            let lerp = |x: f32, y: f32, k: f32| x + (y - x) * k;
            let (a, b) = (&e.a, &e.b);
            for w in cuts.windows(2) {
                let (i0, i1) = (w[0], w[1]);
                let (u0, u1) = (i0 as f32 / k as f32, i1 as f32 / k as f32);
                let (n0, n1) = (&self.nodes[e.nodes[i0] as usize], &self.nodes[e.nodes[i1] as usize]);
                let (water, depth) = match levels {
                    Some(y) => {
                        let (y0, y1) = (y[e.nodes[i0] as usize], y[e.nodes[i1] as usize]);
                        let len = ((n1.p[0] - n0.p[0]).powi(2) + (n1.p[1] - n0.p[1]).powi(2)).sqrt().max(0.5);
                        let slope = (y0 - y1).max(0.0) / len;
                        ([y0, y1], [flow_depth(n0.q, 2.0 * n0.hw, slope), flow_depth(n1.q, 2.0 * n1.hw, slope)])
                    }
                    None => (
                        [lerp(a.y, b.y, u0), lerp(a.y, b.y, u1)],
                        [lerp(a.depth, b.depth, u0), lerp(a.depth, b.depth, u1)],
                    ),
                };
                out.push(RiverSegment {
                    p0: n0.p,
                    p1: n1.p,
                    half_width_m: [n0.hw, n1.hw],
                    depth_m: depth,
                    water_y_m: water,
                    s_m: [lerp(a.s_m, b.s_m, u0), lerp(a.s_m, b.s_m, u1)],
                    curv: [lerp(a.curv, b.curv, u0), lerp(a.curv, b.curv, u1)],
                    meta: e.meta,
                    foam: foam.as_ref().map_or([0.0; 2], |f| [f[e.nodes[i0] as usize], f[e.nodes[i1] as usize]]),
                });
            }
        }
        out
    }
}

/// Douglas-Peucker on the profile `(s, y)` between `i0` and `i1`: the points where it leaves
/// the straight run by more than `tol`, with how far.
fn simplify(s: &[f32], y: &[f32], i0: usize, i1: usize, tol: f32, out: &mut Vec<(usize, f32)>) {
    if i1 <= i0 + 1 {
        return;
    }
    let (s0, s1, y0, y1) = (s[i0], s[i1], y[i0], y[i1]);
    let mut best = (i0, 0.0_f32);
    for i in i0 + 1..i1 {
        let t = if s1 > s0 { (s[i] - s0) / (s1 - s0) } else { 0.5 };
        let d = (y[i] - (y0 + (y1 - y0) * t)).abs();
        if d > best.1 {
            best = (i, d);
        }
    }
    if best.1 > tol {
        out.push(best);
        simplify(s, y, i0, best.0, tol, out);
        simplify(s, y, best.0, i1, tol, out);
    }
}

/// Bankfull discharge (m^3/s) of a catchment of `area_km2`: `Q = 1.5 r A`, with `r` the
/// climate's runoff relative to a humid temperate basin (dry basins carry far less). At 1 km^2
/// this is Dunne and Leopold's (1978) regional curve. Their curve then grows as `A^0.75`, as a
/// storm rarely wets a whole great basin at once; these basins are small enough to be wet all
/// over, so flow keeps step with the land it drains.
pub(super) fn bankfull_q(area_km2: f32, runoff: f32) -> f32 {
    1.5 * runoff * area_km2.max(1e-4)
}

/// How many times the river's own flow the tide drives through a mouth of `kind`: most in a
/// sheltered estuary, little past a delta's shoals or a wave-built bar.
fn tide_at_mouth(kind: u8) -> f32 {
    if kind == RiverMouthKind::Estuary as u8 {
        22.0
    } else if kind == RiverMouthKind::Delta as u8 {
        5.0
    } else if kind == RiverMouthKind::Barred as u8 {
        3.0
    } else {
        0.0
    }
}

/// The tide's flow (m^3/s) in a river of flow `q`, `dist_m` upstream of its mouth and `rise_m`
/// above the sea. The channel carries river and tide together, so it widens and deepens
/// towards the sea for the same reason it does downstream of a confluence. Estuaries narrow
/// exponentially inland (Savenije 2005), here by a factor e over 15 river widths, and the
/// tide climbs only a few metres.
fn tidal_q(q: f32, kind: u8, dist_m: f32, rise_m: f32) -> f32 {
    let reach = 15.0 * bankfull_width(q).max(0.1);
    q * tide_at_mouth(kind) * (-2.0 * dist_m / reach - rise_m.max(0.0) / 3.0).exp()
}

/// Bankfull width (m): `w = 4 Q^0.5` (Leopold and Maddock 1953; Lacey's exponent). No
/// minimum: a channel head is a rill.
pub(super) fn bankfull_width(q: f32) -> f32 {
    4.0 * q.max(0.0).sqrt()
}

/// Flow depth (m) at bankfull discharge `q` in a channel `width` wide falling at `slope`:
/// continuity, `Q = w d v`, with Manning's `v = d^(2/3) S^(1/2) / n`. Steep streams are rough
/// (Jarrett 1984: `n = 0.39 S^0.38 R^-0.16`, with `R ~ d`), so they run shallow and fast;
/// gentle rivers take `n = 0.03`.
pub(super) fn flow_depth(q: f32, width: f32, slope: f32) -> f32 {
    let s = slope.clamp(0.0005, 1.5);
    let w = width.max(0.1);
    let jarrett = (0.39 * q / (w * s.powf(0.12))).powf(1.0 / 1.827);
    let manning = (q * 0.03 / (w * s.sqrt())).powf(0.6);
    jarrett.max(manning).max(0.02)
}

/// Relative bedrock hardness in `[0.0, 1.0]` (1.0 = granite/basalt, 0.0 = soft shale/clay).
fn rock_hardness(rock_u8: u8) -> f32 {
    match rock_u8 {
        0 => 1.00, // Granite
        2 => 0.96, // Basalt
        4 => 0.80, // Limestone
        3 => 0.68, // Sandstone
        1 => 0.64, // Schist
        5 => 0.34, // Chalk
        _ => 0.08, // Shale / clay
    }
}

fn catmull_rom(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let t2 = t * t;
    let t3 = t2 * t;
    let f = |a: f32, b: f32, c: f32, d: f32| {
        0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
            + (3.0 * b - a - 3.0 * c + d) * t3)
    };
    [f(p0[0], p1[0], p2[0], p3[0]), f(p0[1], p1[1], p2[1], p3[1])]
}

/// Signed turn curvature from `prev -> curr -> next`, normalized into `[-1, 1]`.
fn signed_curvature(prev: [f32; 2], curr: [f32; 2], next: [f32; 2]) -> f32 {
    let v0 = [curr[0] - prev[0], curr[1] - prev[1]];
    let v1 = [next[0] - curr[0], next[1] - curr[1]];
    let l0 = (v0[0] * v0[0] + v0[1] * v0[1]).sqrt();
    let l1 = (v1[0] * v1[0] + v1[1] * v1[1]).sqrt();
    if l0 < 1e-3 || l1 < 1e-3 {
        return 0.0;
    }
    let cross = (v0[0] * v1[1] - v0[1] * v1[0]) / (l0 * l1);
    let dot = (v0[0] * v1[0] + v0[1] * v1[1]) / (l0 * l1);
    let angle = cross.atan2(dot);
    (angle / 1.1).clamp(-1.0, 1.0)
}

/// Estimate open-water wave exposure (0 = sheltered bay/ria, 1 = open exposed sea) around a mouth.
fn coastal_exposure(world: &World, x: usize, y: usize) -> f32 {
    let t = &world.terrain;
    let mut sea = 0u32;
    let mut total = 0u32;
    for a in 0..12 {
        let ang = a as f32 / 12.0 * std::f32::consts::TAU;
        for r in [3.0_f32, 7.0, 12.0] {
            let nx = x as i64 + (ang.cos() * r).round() as i64;
            let ny = y as i64 + (ang.sin() * r).round() as i64;
            total += 1;
            match t.index(nx, ny) {
                Some(i) if !t.is_land(i) => sea += 1,
                None => sea += 1,
                _ => {}
            }
        }
    }
    sea as f32 / total.max(1) as f32
}

/// Classify a river mouth from the balance of sediment supply, tidal/ria shelter, and wave fetch.
fn classify_mouth(sediment: f32, exposure: f32, discharge: u32, slope_near: f32) -> RiverMouthKind {
    // High sediment load on a gentle coast beats waves -> branching delta.
    let delta_score = sediment * 1.45 + (discharge as f32).ln() * 0.12 - exposure * 0.65;
    // Open exposed coast with moderate/low sediment -> waves bar the mouth with a spit.
    let wave_score = exposure * 1.55 - sediment * 0.45 + slope_near * 0.4;
    // Sheltered / ria mouth with lower sediment -> funnel estuary with mudflats & marsh.
    let tide_score = (1.0 - exposure) * 1.25 + (1.0 - sediment) * 0.55 - slope_near * 0.8;

    if delta_score >= wave_score && delta_score >= tide_score {
        RiverMouthKind::Delta
    } else if wave_score >= tide_score {
        RiverMouthKind::Barred
    } else {
        RiverMouthKind::Estuary
    }
}

/// Extract continuous river segments and classified mouths, mainstems first.
pub fn extract_river_network(
    world: &World,
    scale: &ScaleConfig,
    max_segments: usize,
) -> (Vec<RiverSegment>, Vec<RiverMouth>, RiverLevels) {
    let t = &world.terrain;
    let w = t.width;
    let h = t.height;
    let cell = scale.cell_m as f32;
    let relief = scale.relief_scale;
    let sea = t.sea_level_m * relief;
    let centre = |i: usize| [((i % w) as f32 + 0.5) * cell, ((i / w) as f32 + 0.5) * cell];

    // Climate-dependent runoff proxy: wet catchments carry lively streams; dry basins fall off sharply.
    let runoff = |i: usize| -> f32 {
        let m = t.moisture[i].clamp(0.0, 1.0);
        0.18 + 1.22 * m * m
    };
    // A stream carries the runoff of all the land above it, so it only grows downstream and
    // runs until it meets water. (Taking the whole catchment at the local cell's moisture made
    // streams shrink and die on entering drier ground.)
    let mut carried: Vec<f32> = (0..w * h).map(runoff).collect();
    let mut network: Vec<bool> = vec![false; w * h];
    let mut upstream_first: Vec<usize> = (0..w * h).filter(|&i| t.is_land(i)).collect();
    upstream_first.sort_by_key(|&i| t.flow_accum[i]);
    for &i in &upstream_first {
        let start = if (t.flags[i] & flags::IS_RIVER) != 0 { SPRING_DISCHARGE * 0.65 } else { SPRING_DISCHARGE };
        network[i] |= carried[i] >= start;
        let d = t.flow_dir[i] as usize;
        if d >= 8 {
            continue;
        }
        if let Some(ni) = t.index((i % w) as i64 + D8_DX[d], (i / w) as i64 + D8_DY[d]) {
            carried[ni] += carried[i];
            network[ni] |= network[i] && t.is_land(ni);
        }
    }
    let in_network = |i: usize| network[i];

    let mut next = vec![usize::MAX; w * h];
    let mut trib = vec![usize::MAX; w * h];
    let mut cells: Vec<usize> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !in_network(i) {
                continue;
            }
            let d = t.flow_dir[i] as usize;
            if d >= 8 {
                continue;
            }
            let Some(ni) = t.index(x as i64 + D8_DX[d], y as i64 + D8_DY[d]) else {
                continue;
            };
            if ((ni % w) as i64 - x as i64).abs() > 1 {
                continue;
            }
            next[i] = ni;
            cells.push(i);
        }
    }
    for &i in &cells {
        let ni = next[i];
        if trib[ni] == usize::MAX || t.flow_accum[i] > t.flow_accum[trib[ni]] {
            trib[ni] = i;
        }
    }

    // Count incoming donors per cell so confluences & springs stay anchored during smoothing.
    let mut in_deg = vec![0u8; w * h];
    for &i in &cells {
        let ni = next[i];
        if ni != usize::MAX {
            in_deg[ni] = in_deg[ni].saturating_add(1);
        }
    }
    // Spatially coherent low-frequency sub-cell meander offsets break collinear 0°/45°/90° grid
    // runs smoothly without uncorrelated cell-to-cell jumps (which bent short headwater rills
    // into hairpin loops!).
    let cell_hash = |ix: i32, iy: i32, salt: u32| -> f32 {
        let mut h_u = (ix as u32)
            .wrapping_mul(0x9E37_79B1)
            ^ (iy as u32).wrapping_mul(0x85EB_CA77)
            ^ salt.wrapping_mul(0xC2B2_AE3D);
        h_u ^= h_u >> 15;
        h_u = h_u.wrapping_mul(0x2C1B_3C6D);
        h_u ^= h_u >> 12;
        (h_u >> 8) as f32 / 16_777_216.0
    };
    let smooth_offset = |idx: usize, salt: u32| -> f32 {
        let fx = (idx % w) as f32 * 0.42 + 0.17;
        let fy = (idx / w) as f32 * 0.42 + 0.31;
        let ix = fx.floor() as i32;
        let iy = fy.floor() as i32;
        let tx = fx - fx.floor();
        let ty = fy - fy.floor();
        let sx = tx * tx * (3.0 - 2.0 * tx);
        let sy = ty * ty * (3.0 - 2.0 * ty);
        let a = cell_hash(ix, iy, salt);
        let b = cell_hash(ix + 1, iy, salt);
        let c = cell_hash(ix, iy + 1, salt);
        let d = cell_hash(ix + 1, iy + 1, salt);
        let ab = a + (b - a) * sx;
        let cd = c + (d - c) * sx;
        (ab + (cd - ab) * sy) - 0.5
    };
    let mut pos: Vec<[f32; 2]> = (0..w * h)
        .map(|idx| {
            let c = centre(idx);
            if !t.is_land(idx) || t.bathymetry_m[idx] > 0.0 {
                c
            } else {
                let amp = cell * 0.56;
                [c[0] + smooth_offset(idx, 17) * amp, c[1] + smooth_offset(idx, 31) * amp]
            }
        })
        .collect();
    let mut next_pos = pos.clone();
    for _ in 0..3 {
        for &w_step in &[0.40_f32, -0.41_f32] {
            for &i in &cells {
                let ni = next[i];
                let pr = trib[i];
                let dominant_trunk = pr != usize::MAX
                    && (in_deg[i] == 1
                        || t.flow_accum[pr].saturating_mul(5)
                            >= t.flow_accum[i].saturating_mul(3));
                if dominant_trunk && ni != usize::MAX && in_network(ni) {
                    let a = pos[pr];
                    let c = pos[i];
                    let b = pos[ni];
                    let mx = 0.5 * (a[0] + b[0]) - c[0];
                    let mz = 0.5 * (a[1] + b[1]) - c[1];
                    next_pos[i] = [c[0] + w_step * mx, c[1] + w_step * mz];
                } else {
                    next_pos[i] = pos[i];
                }
            }
            std::mem::swap(&mut pos, &mut next_pos);
        }
    }

    // Surface height & downstream accumulation order.
    cells.sort_by(|&a, &b| t.flow_accum[b].cmp(&t.flow_accum[a]));
    let mut surface = vec![f32::NAN; w * h];
    let mut below_of = vec![sea; w * h];
    let mut is_mouth_cell = vec![false; w * h];
    for &i in &cells {
        let ni = next[i];
        let drains_to_net = in_network(ni) && !surface[ni].is_nan();
        let below = if drains_to_net {
            surface[ni]
        } else if t.water_level_m[ni].is_finite() && t.water_level_m[ni] > f32::MIN * 0.5 {
            is_mouth_cell[i] = !t.is_land(ni);
            t.water_level_m[ni].max(t.sea_level_m) * relief
        } else {
            is_mouth_cell[i] = !t.is_land(ni);
            sea
        };
        let land = t.elevation_m[i].max(0.0) * relief - 0.35;
        below_of[i] = below;
        surface[i] = land.max(below + MIN_DROP_M);
    }

    // Sediment supply accumulates upstream-to-downstream (erodibility * local slope * small area weight).
    let mut sed_accum = vec![0.0_f32; w * h];
    let mut arc_s = vec![0.0_f32; w * h];
    // Upstream-first order (reverse of downstream sort).
    for &i in cells.iter().rev() {
        let hard = rock_hardness(t.rock[i]);
        let erod = 1.0 - hard * 0.72;
        let sl = (surface[i] - below_of[i]).max(0.0) / cell;
        let local_sed = erod * (0.15 + sl * 4.5);
        sed_accum[i] += local_sed;
        let ni = next[i];
        if ni != usize::MAX && in_network(ni) {
            sed_accum[ni] += sed_accum[i] * 0.78;
            // Along the line as drawn, so the pattern of pools runs on through every cell.
            let (pa, pb) = (pos[i], pos[ni]);
            let seg_len = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
            let candidate_s = arc_s[i] + seg_len;
            if candidate_s > arc_s[ni] {
                arc_s[ni] = candidate_s;
            }
        }
    }

    // Classify sea mouths.
    let mut mouth_kind_of = vec![0u8; w * h];
    let mut mouths: Vec<RiverMouth> = Vec::new();
    for &i in &cells {
        if !is_mouth_cell[i] || t.flow_accum[i] < 18 {
            continue;
        }
        let mx = i % w;
        let my = i / w;
        let sed_n = ((sed_accum[i] / (t.flow_accum[i].max(1) as f32 * 0.35 + 1.0)) * 0.85).clamp(0.05, 0.95);
        let exp = coastal_exposure(world, mx, my);
        let slope_near = (surface[i] - below_of[i]).max(0.0) / cell;
        let kind = classify_mouth(sed_n, exp, t.flow_accum[i], slope_near);
        mouth_kind_of[i] = kind as u8;
        mouths.push(RiverMouth {
            x: mx,
            y: my,
            kind,
            discharge: t.flow_accum[i],
            sediment: sed_n,
        });
    }

    // The mouth each stream runs out by, and how far off it is along the line (downstream
    // cells come first in `cells`).
    let mut to_sea = vec![(0u8, 0.0_f32); w * h];
    for &i in &cells {
        let ni = next[i];
        let d = ((pos[ni][0] - pos[i][0]).powi(2) + (pos[ni][1] - pos[i][1]).powi(2)).sqrt();
        to_sea[i] = if mouth_kind_of[i] != 0 { (mouth_kind_of[i], d) } else { (to_sea[ni].0, to_sea[ni].1 + d) };
    }

    let node = |i: usize, y: f32, accum: u32, s_m: f32, curv: f32, (mouth, sea_m): (u8, f32)| {
        // Bankfull hydraulic geometry from the catchment (see `bankfull_q`): width grows
        // continuously from the channel head, depth comes from the reach's fall. Near the sea
        // the tide's flow adds to the river's.
        let area_km2 = accum.max(1) as f32 * cell * cell * 1e-6;
        let q = bankfull_q(area_km2, carried[i] / t.flow_accum[i].max(1) as f32);
        let q = q + tidal_q(q, mouth, sea_m, y - sea);
        let hard = rock_hardness(t.rock[i]);
        // Hard rock pinches rivers into narrow gorges; soft rock widens floodplains.
        let rock_w = 1.18 - 0.48 * hard;
        let width = bankfull_width(q) * rock_w;
        let half_w = 0.5 * width;
        let slope = if surface[i].is_finite() { (surface[i] - below_of[i]).max(0.0) / cell } else { 0.0 };
        let depth = flow_depth(q, width, slope);
        let sed_n = ((sed_accum[i] / (accum.max(1) as f32 * 0.35 + 1.0)) * 0.85).clamp(0.0, 0.92);
        Node {
            p: centre(i),
            q,
            hw: half_w,
            depth,
            y,
            s_m,
            curv,
            hard,
            sed: sed_n,
        }
    };

    // The nearest cell to the water cell `from`, over water, with water on every side; in a
    // creek too narrow for one, the cell with the most.
    let wet = |i: usize| !t.is_land(i) || t.bathymetry_m[i] > 0.0;
    let open_water = |from: usize| {
        let round = |c: usize| {
            (0..8).filter_map(move |d| {
                let j = t.index((c % w) as i64 + D8_DX[d], (c / w) as i64 + D8_DY[d])?;
                (((j % w) as i64 - (c % w) as i64).abs() <= 1).then_some(j)
            })
        };
        let mut reached = vec![from];
        let mut best = (0, from);
        let mut k = 0;
        while k < reached.len() && reached.len() < 200 && wet(from) {
            let c = reached[k];
            k += 1;
            let sides = round(c).filter(|&j| wet(j)).count();
            if sides > best.0 {
                best = (sides, c);
            }
            if sides == 8 {
                break;
            }
            for j in round(c) {
                if wet(j) && !reached.contains(&j) {
                    reached.push(j);
                }
            }
        }
        best.1
    };

    // Mainstems first so capping trims only the smallest upstream rills without splitting edges.
    let mut levels = RiverLevels::default();
    let mut cell_node = vec![u32::MAX; w * h];
    for &i in &cells {
        if (levels.edges.len() + 1) * SUBDIV > max_segments {
            break;
        }
        let ni = next[i];
        let pa = pos[i];
        let pb = pos[ni];
        let before = if trib[i] != usize::MAX {
            pos[trib[i]]
        } else {
            let dx = pb[0] - pa[0];
            let dz = pb[1] - pa[1];
            let sway = smooth_offset(i, 73) * 0.42;
            [pa[0] - dx + (-dz) * sway, pa[1] - dz + dx * sway]
        };
        let after = if next[ni] != usize::MAX && in_network(ni) {
            pos[next[ni]]
        } else {
            [2.0 * pb[0] - pa[0], 2.0 * pb[1] - pa[1]]
        };
        let curv_a = signed_curvature(before, pa, pb);
        let curv_b = signed_curvature(pa, pb, after);

        let mut a = node(i, surface[i], t.flow_accum[i], arc_s[i], curv_a, to_sea[i]);
        a.p = pa;
        let edge_len = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
        let mut b = if in_network(ni) && !surface[ni].is_nan() {
            node(ni, surface[ni], t.flow_accum[ni], arc_s[i] + edge_len, curv_b, to_sea[ni])
        } else {
            node(ni, below_of[i], t.flow_accum[i], arc_s[i] + edge_len, curv_b, (mouth_kind_of[i], 0.0))
        };
        b.p = pb;
        // A river runs on until it is in open water: down the bed of the lake or sea it
        // enters, to a cell with water all round. (The smooth ground can still stand dry at
        // the first water cell; a river that ended there stopped short of the shore.)
        if !in_network(ni) {
            let sway = ((i as f32 * 0.73 + 1.2).sin() * 0.22) * cell;
            let c = open_water(ni);
            let (dx, dz) = (centre(c)[0] - pa[0], centre(c)[1] - pa[1]);
            let l = (dx * dx + dz * dz).sqrt().max(1.0);
            // Only water ends the network, and `b.y` is already that water's level: a lake's,
            // or the sea's.
            b.p = [
                centre(c)[0] + dx / l * cell * 0.50 - dz / l * sway,
                centre(c)[1] + dz / l * cell * 0.50 + dx / l * sway,
            ];
        }

        let hard_edge = (a.hard + b.hard) * 0.5;
        let mouth_code = mouth_kind_of[i] as f32;
        let sed_packed = ((a.sed + b.sed) * 0.5).clamp(0.0, 0.95) + mouth_code;

        // The edge's points: the cell's own (shared with the edge coming in), points every few
        // metres along the curve, then the next cell's (or, at a lake or the sea, an outlet
        // at that water's level).
        let curve = |u: f32| if u >= 1.0 { b.p } else { catmull_rom(before, a.p, b.p, after, u) };
        let mut len_est = 0.0;
        for j in 0..8 {
            let (p, q) = (curve(j as f32 / 8.0), curve((j + 1) as f32 / 8.0));
            len_est += ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt();
        }
        let k = ((len_est / PROBE_STEP_M / SUBDIV as f32).ceil() as usize).max(1) * SUBDIV;
        let rank = |c: usize, j: usize| t.flow_accum[c] as u64 * 4096 + j as u64;
        let level_node = |lv: &mut RiverLevels, u: f32, rank: u64, outlet: f32| {
            let p = curve(u);
            let (p0, p1) = (curve((u - 0.02).max(0.0)), curve((u + 0.02).min(1.0)));
            let (dx, dz) = (p1[0] - p0[0], p1[1] - p0[1]);
            let l = (dx * dx + dz * dz).sqrt().max(1e-3);
            let lerp = |x: f32, y: f32| x + (y - x) * u;
            lv.nodes.push(LevelNode {
                p,
                dir: [dx / l, dz / l],
                hw: lerp(a.hw, b.hw),
                q: lerp(a.q, b.q),
                hard: lerp(a.hard, b.hard),
                down: u32::MAX,
                rank,
                outlet,
            });
            (lv.nodes.len() - 1) as u32
        };
        if cell_node[i] == u32::MAX {
            cell_node[i] = level_node(&mut levels, 0.0, rank(i, 0), f32::NAN);
        }
        let mut nodes = vec![cell_node[i]];
        for j in 1..k {
            nodes.push(level_node(&mut levels, j as f32 / k as f32, rank(i, j), f32::NAN));
        }
        let end_node = if in_network(ni) && !surface[ni].is_nan() {
            if cell_node[ni] == u32::MAX {
                cell_node[ni] = level_node(&mut levels, 1.0, rank(ni, 0), f32::NAN);
            }
            cell_node[ni]
        } else {
            // A sink on dry land has no water to back up from: the stream just ends there.
            level_node(&mut levels, 1.0, u64::MAX, if wet(ni) { b.y } else { f32::NAN })
        };
        nodes.push(end_node);
        for w in nodes.windows(2) {
            levels.nodes[w[0] as usize].down = w[1];
        }
        levels.edges.push(Edge { a, b, meta: [hard_edge, sed_packed], nodes });
    }
    let out = levels.segments(None, max_segments);
    (out, mouths, levels)
}

/// Where the stream through network point `p` is drawn: the CPU mirror of `river_warp` in
/// synth.wgsl (streams wander at every scale from 230 m down).
#[cfg(not(target_arch = "wasm32"))]
pub fn drawn_at(p: [f32; 2]) -> [f32; 2] {
    fn hash2(x: i32, y: i32, salt: u32) -> f32 {
        let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
            ^ (y as u32).wrapping_mul(0x85EB_CA77)
            ^ salt.wrapping_mul(0x27D4_EB2F);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 12;
        (h >> 8) as f32 / 16_777_216.0
    }
    fn vnoise(x: f32, y: f32, salt: u32) -> f32 {
        let (ix, iy) = (x.floor() as i32, y.floor() as i32);
        let sm = |f: f32| f * f * (3.0 - 2.0 * f);
        let (sx, sy) = (sm(x - x.floor()), sm(y - y.floor()));
        let row = |j: i32| {
            let (a, b) = (hash2(ix, j, salt), hash2(ix + 1, j, salt));
            a + (b - a) * sx
        };
        row(iy) + (row(iy + 1) - row(iy)) * sy
    }
    fn gnoise(x: f32, y: f32, salt: u32) -> f32 {
        let (ix, iy) = (x.floor() as i32, y.floor() as i32);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let sm = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        let at = |i: i32, j: i32| {
            let a = hash2(ix + i, iy + j, salt) * std::f32::consts::TAU;
            a.cos() * (fx - i as f32) + a.sin() * (fy - j as f32)
        };
        let row = |j: i32| at(0, j) + (at(1, j) - at(0, j)) * sm(fx);
        (0.5 + 0.75 * (row(0) + (row(1) - row(0)) * sm(fy))).clamp(0.0, 1.0)
    }
    let warp = |x: [f32; 2]| {
        let (u, v) = (x[0] / 230.0, x[1] / 230.0);
        let mut w = [(vnoise(u, v, 51) - 0.5) * 38.0, (vnoise(u + 13.7, v + 7.3, 53) - 0.5) * 38.0];
        let mut lam = 80.0;
        for k in 0..3 {
            for (i, w) in w.iter_mut().enumerate() {
                *w += (gnoise(x[0] / lam, x[1] / lam, 55 + k * 2 + i as u32) - 0.5) * lam * 0.22;
            }
            lam *= 0.36;
        }
        w
    };
    let mut x = p;
    for _ in 0..5 {
        let w = warp(x);
        x = [p[0] - w[0], p[1] - w[1]];
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouth_classifier_separates_delta_estuary_and_barred() {
        assert_eq!(classify_mouth(0.85, 0.30, 500, 0.01), RiverMouthKind::Delta);
        assert_eq!(classify_mouth(0.20, 0.15, 220, 0.01), RiverMouthKind::Estuary);
        assert_eq!(classify_mouth(0.20, 0.88, 120, 0.03), RiverMouthKind::Barred);
    }

    #[test]
    fn levels_lie_on_the_ground_and_fall_downstream() {
        // Four points down one stream: a dip, a rise across the line, then a drawn outlet.
        let node = |x: f32, down: u32, rank: u64, outlet: f32| LevelNode {
            p: [x, 0.0], dir: [1.0, 0.0], hw: 1.0, q: 1.0, hard: 0.8, down, rank, outlet,
        };
        let lv = RiverLevels {
            edges: Vec::new(),
            nodes: vec![node(0.0, 1, 0, f32::NAN), node(4.0, 2, 1, f32::NAN), node(8.0, 3, 2, f32::NAN), node(12.0, u32::MAX, 3, 0.0)],
        };
        let across = |g: [f32; 4]| g.iter().flat_map(|&v| [v + 1.0, v, v + 2.0]).collect::<Vec<f32>>();
        let y = lv.settle(&across([10.0, 5.0, 7.0, -3.0]));
        assert!((y[0] - 9.9).abs() < 1e-3 && (y[1] - 4.9).abs() < 1e-3);
        assert!(y[2] < y[1] && y[3] == 0.0, "cuts through the rise, ends at the sea: {y:?}");
        // The same outlet where the drawn ground stands far above its water: no plunge to it.
        let y = lv.settle(&across([80.0, 78.0, 76.0, 75.0]));
        assert!((y[3] - 74.9).abs() < 1e-3, "{y:?}");
    }

    #[test]
    fn foam_drifts_out_of_a_cascade_and_fades() {
        // 40 m of cascade, then a gentle reach, points 4 m apart.
        let n = 60;
        let nodes = (0..n)
            .map(|i| LevelNode {
                p: [i as f32 * 4.0, 0.0],
                dir: [1.0, 0.0],
                hw: 3.0,
                q: 6.0,
                hard: 0.5,
                down: if i + 1 < n { i + 1 } else { u32::MAX },
                rank: i as u64,
                outlet: f32::NAN,
            })
            .collect();
        let y: Vec<f32> = (0..n).map(|i| if i < 10 { 60.0 - 0.8 * i as f32 } else { 52.0 - 0.02 * (i - 10) as f32 }).collect();
        let foam = RiverLevels { edges: Vec::new(), nodes }.drift_foam(&y);
        assert_eq!(foam[0], 0.0);
        assert!(foam[9] > foam[2], "it builds up down the cascade");
        assert!(foam[13] > 0.05, "it floats on past the last fall: {}", foam[13]);
        assert!((12..58).all(|i| foam[i + 1] < foam[i]), "and only fades from there: {foam:?}");
        assert!(foam[58] < 0.5 * foam[12]);
    }

    #[test]
    fn streams_widen_with_discharge_and_run_shallow_when_steep() {
        let (small, big) = (bankfull_width(bankfull_q(0.14, 1.0)), bankfull_width(bankfull_q(24.0, 1.0)));
        assert!((1.5..3.5).contains(&small) && (20.0..30.0).contains(&big), "{small} {big}");
        assert!(flow_depth(1.0, 4.0, 0.5) < flow_depth(1.0, 4.0, 0.001));
    }

    #[test]
    fn the_tide_widens_and_deepens_a_river_towards_its_mouth() {
        let q = bankfull_q(40.0, 1.0);
        let at = |kind: RiverMouthKind, dist: f32| {
            let q = q + tidal_q(q, kind as u8, dist, 0.0);
            (bankfull_width(q), flow_depth(q, bankfull_width(q), 0.001))
        };
        let (sea, mid, inland) =
            (at(RiverMouthKind::Estuary, 0.0), at(RiverMouthKind::Estuary, 400.0), at(RiverMouthKind::Estuary, 3000.0));
        assert!(sea.0 > 1.5 * mid.0 && mid.0 > 1.5 * inland.0, "{sea:?} {mid:?} {inland:?}");
        assert!(sea.1 > mid.1 && mid.1 > inland.1, "{sea:?} {mid:?} {inland:?}");
        assert!((inland.0 - bankfull_width(q)).abs() < 0.5);
        assert!(at(RiverMouthKind::Barred, 0.0).0 < 0.5 * sea.0);
    }

    #[test]
    fn curvature_sign_flips_on_left_vs_right_bend() {
        let left = signed_curvature([0.0, 0.0], [10.0, 0.0], [10.0, 10.0]);
        let right = signed_curvature([0.0, 0.0], [10.0, 0.0], [10.0, -10.0]);
        assert!(left > 0.5 && right < -0.5);
    }
}
