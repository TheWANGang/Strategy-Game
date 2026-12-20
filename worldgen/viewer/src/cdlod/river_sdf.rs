//! Rivers as smooth reaches, for analytical SDF carving (ADR 0029).
//!
//! The flow tree (`flow_dir`, `flow_accum`) is turned into continuous curves: each cell-to-cell
//! edge is a Catmull-Rom piece through its neighbours along the flow, cut into short straight
//! segments for the shader. Everything about a river is then read off three numbers per point:
//!
//! * discharge (`flow_accum`) sets width and depth (hydraulic geometry), so a tributary widens
//!   to the width of the river it joins and a spring starts as a thread;
//! * the surface height never rises downstream and ends at the level of the water it flows
//!   into, so a river always runs downhill and meets the sea exactly;
//! * lowlands flare: the closer the surface is to sea level, the wider and shallower the
//!   channel, which is what makes an estuary without a special case.
//!
//! The shader cuts the terrain down to this surface (`tile_synth.wgsl`).

use crate::world::{World, flags};

use super::config::ScaleConfig;

/// D8 offsets matching `worldgen/src/hydrology.rs`: E, SE, S, SW, W, NW, N, NE.
const D8_DX: [i64; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
const D8_DY: [i64; 8] = [0, 1, 1, 1, 0, -1, -1, -1];

/// Straight pieces per cell-to-cell edge.
const SUBDIV: usize = 3;
/// Least surface drop per cell, so the water always runs downhill (m).
const MIN_DROP_M: f32 = 0.08;
/// Accumulation at which a river starts (smallest drawn river).
const SPRING_ACCUM: f32 = 28.0;

/// Flat GPU record for one river polyline segment (`40 bytes`).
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
}

#[derive(Clone, Copy)]
struct Node {
    p: [f32; 2],
    hw: f32,
    depth: f32,
    y: f32,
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

/// Extract river segments, mainstems first, never splitting an edge when capping.
pub fn extract_river_segments(
    world: &World,
    scale: &ScaleConfig,
    max_segments: usize,
) -> Vec<RiverSegment> {
    let t = &world.terrain;
    let w = t.width;
    let h = t.height;
    let cell = scale.cell_m as f32;
    let relief = scale.relief_scale;
    let sea = t.sea_level_m * relief;
    let is_river = |i: usize| t.flags[i] & flags::IS_RIVER != 0;
    let centre = |i: usize| [((i % w) as f32 + 0.5) * cell, ((i / w) as f32 + 0.5) * cell];

    // Downstream cell of each river cell (skipping the wrap seam), and its biggest tributary.
    let mut next = vec![usize::MAX; w * h];
    let mut trib = vec![usize::MAX; w * h];
    let mut cells: Vec<usize> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !is_river(i) {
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

    // Surface height, downstream first: follows the land, never rises downstream, and the
    // last river cell sits just above the water it drains into.
    cells.sort_by(|&a, &b| t.flow_accum[b].cmp(&t.flow_accum[a]));
    let mut surface = vec![f32::NAN; w * h];
    let mut below_of = vec![sea; w * h];
    for &i in &cells {
        let ni = next[i];
        let below = if is_river(ni) && !surface[ni].is_nan() {
            surface[ni]
        } else if t.water_level_m[ni].is_finite() && t.water_level_m[ni] > f32::MIN * 0.5 {
            t.water_level_m[ni].max(t.sea_level_m) * relief
        } else {
            sea
        };
        let land = t.elevation_m[i].max(0.0) * relief - 0.5;
        below_of[i] = below;
        surface[i] = land.max(below + MIN_DROP_M);
    }

    let node = |i: usize, y: f32, accum: u32| {
        let a = (accum.max(1) as f32).ln();
        let k = (a / 9.0).clamp(0.0, 1.0);
        // A spring is a thread; a river is its full width by about e^2 times the threshold.
        let spring = (0.12 + 0.88 * (a - SPRING_ACCUM.ln()) / 2.0).clamp(0.12, 1.0);
        // Lowlands flare, and the flare is shallow.
        let flare = (-(y - sea).max(0.0) / 6.0).exp();
        let half_w = scale.river_min_half_width_m
            + (scale.river_max_half_width_m - scale.river_min_half_width_m) * k;
        let depth = 2.6 + (scale.river_max_depth_m - 2.6) * k;
        Node {
            p: centre(i),
            hw: (half_w * 0.5 * spring * (1.0 + 0.7 * flare)).max(2.0),
            depth: (depth * spring * (1.0 - 0.45 * flare)).max(1.0),
            y,
        }
    };

    // Mainstems first, so that capping removes whole small edges rather than splitting any.
    let mut out: Vec<RiverSegment> = Vec::new();
    for &i in &cells {
        if out.len() + SUBDIV > max_segments {
            break;
        }
        let ni = next[i];
        let a = node(i, surface[i], t.flow_accum[i]);
        let b = if is_river(ni) && !surface[ni].is_nan() {
            node(ni, surface[ni], t.flow_accum[ni])
        } else {
            // The mouth: the channel runs on into the water at the water's level.
            node(ni, below_of[i], t.flow_accum[i])
        };
        let before = if trib[i] != usize::MAX {
            centre(trib[i])
        } else {
            [2.0 * a.p[0] - b.p[0], 2.0 * a.p[1] - b.p[1]]
        };
        let after = if next[ni] != usize::MAX && is_river(ni) {
            centre(next[ni])
        } else {
            [2.0 * b.p[0] - a.p[0], 2.0 * b.p[1] - a.p[1]]
        };
        let mut prev = a.p;
        for s in 1..=SUBDIV {
            let u = s as f32 / SUBDIV as f32;
            let q = if s == SUBDIV { b.p } else { catmull_rom(before, a.p, b.p, after, u) };
            let u0 = (s - 1) as f32 / SUBDIV as f32;
            let lerp = |x: f32, y: f32, k: f32| x + (y - x) * k;
            out.push(RiverSegment {
                p0: prev,
                p1: q,
                half_width_m: [lerp(a.hw, b.hw, u0), lerp(a.hw, b.hw, u)],
                depth_m: [lerp(a.depth, b.depth, u0), lerp(a.depth, b.depth, u)],
                water_y_m: [lerp(a.y, b.y, u0), lerp(a.y, b.y, u)],
            });
            prev = q;
        }
    }
    out
}
