//! Compact GPU river segment extraction for analytical SDF carving (ADR 0029).
//!
//! Reads `IS_RIVER`, `flow_dir`, `flow_accum`, `slope`, and `elevation_m` from `World.terrain`
//! and emits flat `RiverSegment` records in canonical world metres — including upstream
//! headwater tapering (`taper_p0`) and natural shallow gravel ford reaches.

use crate::world::{World, flags};

use super::config::ScaleConfig;

/// D8 offsets matching `worldgen/src/hydrology.rs`: E, SE, S, SW, W, NW, N, NE.
const D8_DX: [i64; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
const D8_DY: [i64; 8] = [0, 1, 1, 1, 0, -1, -1, -1];

/// Flat GPU record for one river polyline segment (`32 bytes`, 16-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RiverSegment {
    /// Start point (canonical world metres, XZ).
    pub p0: [f32; 2],
    /// End point (canonical world metres, XZ).
    pub p1: [f32; 2],
    /// Downstream channel half-width in metres.
    pub half_width_m: f32,
    /// Bed carve depth below surrounding bank in metres.
    pub depth_m: f32,
    /// Water surface elevation in metres.
    pub water_y_m: f32,
    /// Packed `taper_p0 + (is_ford ? 2.0 : 0.0)`:
    /// - `taper_p0` in `[0.16, 1.0]` tapers headwater springs cleanly instead of blunt stubs.
    /// - `+2.0` marks straight, gently graded riffle reaches that form natural wading fords.
    pub meta: f32,
}

/// Extract river segments sorted by discharge (largest first) and capped cleanly so the
/// storage buffer stays tiny (< 2 MB, far below WebGPU's 128 MB guaranteed minimum).
pub fn extract_river_segments(
    world: &World,
    scale: &ScaleConfig,
    max_segments: usize,
) -> Vec<RiverSegment> {
    let t = &world.terrain;
    let w = t.width;
    let h = t.height;
    let cell = scale.cell_m as f32;

    let mut segs: Vec<(u32, RiverSegment)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if (t.flags[i] & flags::IS_RIVER) == 0 {
                continue;
            }
            let d = t.flow_dir[i] as usize;
            if d >= 8 {
                continue;
            }
            let Some(ni) = t.index(x as i64 + D8_DX[d], y as i64 + D8_DY[d]) else {
                continue;
            };
            let nx = ni % w;
            let ny = ni / w;
            // Skip wrap-around seam segments so SDF never streaks across the whole map.
            if (nx as i64 - x as i64).abs() > 1 {
                continue;
            }

            // Check whether any upstream river neighbour flows into `(x, y)`.
            let mut has_upstream_river = false;
            for dir in 0..8 {
                let ux = x as i64 - D8_DX[dir];
                let uy = y as i64 - D8_DY[dir];
                if let Some(ui) = t.index(ux, uy) {
                    if (t.flags[ui] & flags::IS_RIVER) != 0 && t.flow_dir[ui] as usize == dir {
                        has_upstream_river = true;
                        break;
                    }
                }
            }

            let accum = t.flow_accum[i].max(1);
            // Smooth logarithmic river width curve from mountain spring to estuary.
            let k = ((accum as f32).ln() / 9.0).clamp(0.0, 1.0);
            let half_w = scale.river_min_half_width_m
                + (scale.river_max_half_width_m - scale.river_min_half_width_m) * k;
            let depth = 2.6 + (scale.river_max_depth_m - 2.6) * k;
            let e0 = t.elevation_m[i].max(0.0);
            let e1 = t.elevation_m[ni].max(0.0);
            let water_y = ((e0 + e1) * 0.5) * scale.relief_scale - 0.5;

            let taper_p0 = if !has_upstream_river {
                0.15
            } else if k < 0.25 {
                0.68
            } else {
                0.90
            };

            // Geomorphological ford rule: straight reach + gentle grade (< 8 m per 100 m cell) + non-estuary width.
            let straight = t.flow_dir[ni] as usize == d;
            let gentle_grade = (e0 - e1).abs() < 8.5;
            let ford_candidate = has_upstream_river
                && straight
                && gentle_grade
                && k > 0.10
                && k < 0.72
                && ((x ^ (y * 7)) & 1 == 0);
            let meta = taper_p0 + if ford_candidate { 2.0 } else { 0.0 };

            segs.push((
                accum,
                RiverSegment {
                    p0: [(x as f32 + 0.5) * cell, (y as f32 + 0.5) * cell],
                    p1: [(nx as f32 + 0.5) * cell, (ny as f32 + 0.5) * cell],
                    half_width_m: half_w,
                    depth_m: depth,
                    water_y_m: water_y,
                    meta,
                },
            ));
        }
    }

    // Prioritize highest-discharge mainstems if capping.
    if segs.len() > max_segments {
        segs.sort_by(|a, b| b.0.cmp(&a.0));
        segs.truncate(max_segments);
    }
    segs.into_iter().map(|(_, s)| s).collect()
}
