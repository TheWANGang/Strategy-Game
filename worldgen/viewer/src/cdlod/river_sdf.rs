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
/// Reference discharge for a full majestic mainstem river (power-law scaling below this).
const MAINSTEM_DISCHARGE: f32 = 2_400.0;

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
}

#[derive(Clone, Copy)]
struct Node {
    p: [f32; 2],
    hw: f32,
    depth: f32,
    y: f32,
    s_m: f32,
    curv: f32,
    hard: f32,
    sed: f32,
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
) -> (Vec<RiverSegment>, Vec<RiverMouth>) {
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
    let discharge = |i: usize| -> f32 { t.flow_accum[i] as f32 * runoff(i) };

    // One continuous network weighted by climate runoff: dry rills fall away naturally instead
    // of turning every valley into a full-size river.
    let in_network = |i: usize| {
        if (t.flags[i] & flags::IS_RIVER) != 0 && discharge(i) >= SPRING_DISCHARGE * 0.65 {
            return true;
        }
        t.is_land(i) && discharge(i) >= SPRING_DISCHARGE
    };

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
    // Relax high-frequency 45°/90° D8 grid kinks with 2 passes of non-shrinking Taubin smoothing
    // (lambda > 0 smooths zig-zags, mu < 0 restores broad meanders so rivers never pull taut
    // into straight strings between anchored confluences, preserving bends & point bars).
    let mut pos: Vec<[f32; 2]> = (0..w * h).map(centre).collect();
    let mut next_pos = pos.clone();
    for _ in 0..2 {
        for &w_step in &[0.36_f32, -0.37_f32] {
            for &i in &cells {
                let ni = next[i];
                let pr = trib[i];
                if pr != usize::MAX && ni != usize::MAX && in_deg[i] == 1 && in_network(ni) {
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
            let pa = centre(i);
            let pb = centre(ni);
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

    let node = |i: usize, y: f32, accum: u32, s_m: f32, curv: f32| {
        // Leopold & Maddock (1953) power-law hydraulic geometry driven by climate-weighted discharge:
        //   W ~ Q^0.50,  D ~ Q^0.38
        // Eliminates the "8 Hudsons joining the Hudson" look of logarithmic scaling: a brook with
        // 1/25th the discharge is genuinely 1/5th as wide!
        let q = (accum.max(1) as f32 * runoff(i)).max(1.0);
        let q_norm = (q / MAINSTEM_DISCHARGE).clamp(0.0, 1.8);
        let w_pow = q_norm.powf(0.50);
        let d_pow = q_norm.powf(0.38);

        let hard = rock_hardness(t.rock[i]);
        // Hard rock pinches rivers into narrow gorges; soft rock widens floodplains.
        let rock_w = 1.18 - 0.48 * hard;
        let flare = (-(y - sea).max(0.0) / 10.0).exp();
        let mouth_u = mouth_kind_of[i];
        let flare_gain = if mouth_u == RiverMouthKind::Estuary as u8 { 0.24 } else { 0.12 };

        let max_hw = scale.river_max_half_width_m * 0.72;
        let half_w = (max_hw * w_pow * rock_w * (1.0 + flare_gain * flare)).max(1.0);
        let depth = (scale.river_max_depth_m * d_pow * (1.0 - 0.38 * flare)).max(0.35);
        let sed_n = ((sed_accum[i] / (accum.max(1) as f32 * 0.35 + 1.0)) * 0.85).clamp(0.0, 0.92);
        Node {
            p: centre(i),
            hw: half_w,
            depth,
            y,
            s_m,
            curv,
            hard,
            sed: sed_n,
        }
    };

    // Mainstems first so capping trims only the smallest upstream rills without splitting edges.
    let mut out: Vec<RiverSegment> = Vec::new();
    for &i in &cells {
        if out.len() + SUBDIV > max_segments {
            break;
        }
        let ni = next[i];
        let pa = pos[i];
        let pb = pos[ni];
        let before = if trib[i] != usize::MAX {
            pos[trib[i]]
        } else {
            [2.0 * pa[0] - pb[0], 2.0 * pa[1] - pb[1]]
        };
        let after = if next[ni] != usize::MAX && in_network(ni) {
            pos[next[ni]]
        } else {
            [2.0 * pb[0] - pa[0], 2.0 * pb[1] - pa[1]]
        };
        let curv_a = signed_curvature(before, pa, pb);
        let curv_b = signed_curvature(pa, pb, after);

        let mut a = node(i, surface[i], t.flow_accum[i], arc_s[i], curv_a);
        a.p = pa;
        let edge_len = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
        let mut b = if in_network(ni) && !surface[ni].is_nan() {
            node(ni, surface[ni], t.flow_accum[ni], arc_s[i] + edge_len, curv_b)
        } else {
            node(ni, below_of[i], t.flow_accum[i], arc_s[i] + edge_len, curv_b)
        };
        b.p = pb;
        // Extend terminal mouths gently toward the actual water cell with subtle organic curve
        // (never leaving a dead-straight diagonal bank across the mouth).
        if !in_network(ni) {
            let dx = pb[0] - pa[0];
            let dz = pb[1] - pa[1];
            let l = (dx * dx + dz * dz).sqrt().max(1.0);
            let perp_x = -dz / l;
            let perp_z = dx / l;
            let sway = ((i as f32 * 0.73 + 1.2).sin() * 0.22) * cell;
            if !t.is_land(ni) {
                b.p = [
                    pb[0] + dx / l * cell * 0.50 + perp_x * sway,
                    pb[1] + dz / l * cell * 0.50 + perp_z * sway,
                ];
                b.y = sea;
            } else {
                // Find the lowest water neighbour right next to `ni` so the channel curves into the sea.
                let nx = ni % w;
                let ny = ni / w;
                let mut best_p = pb;
                let mut best_e = t.elevation_m[ni];
                for d in 0..8 {
                    if let Some(si) = t.index(nx as i64 + D8_DX[d], ny as i64 + D8_DY[d]) {
                        if !t.is_land(si) && t.elevation_m[si] < best_e {
                            best_e = t.elevation_m[si];
                            best_p = centre(si);
                        }
                    }
                }
                b.p = [best_p[0] + perp_x * sway * 0.5, best_p[1] + perp_z * sway * 0.5];
                b.y = sea;
            }
        }

        let hard_edge = (a.hard + b.hard) * 0.5;
        let mouth_code = mouth_kind_of[i] as f32;
        let sed_packed = ((a.sed + b.sed) * 0.5).clamp(0.0, 0.95) + mouth_code;

        let mut prev = a.p;
        for s in 1..=SUBDIV {
            let u = s as f32 / SUBDIV as f32;
            let q = if s == SUBDIV {
                b.p
            } else {
                catmull_rom(before, a.p, b.p, after, u)
            };
            let u0 = (s - 1) as f32 / SUBDIV as f32;
            let lerp = |x: f32, y: f32, k: f32| x + (y - x) * k;
            out.push(RiverSegment {
                p0: prev,
                p1: q,
                half_width_m: [lerp(a.hw, b.hw, u0), lerp(a.hw, b.hw, u)],
                depth_m: [lerp(a.depth, b.depth, u0), lerp(a.depth, b.depth, u)],
                water_y_m: [lerp(a.y, b.y, u0), lerp(a.y, b.y, u)],
                s_m: [lerp(a.s_m, b.s_m, u0), lerp(a.s_m, b.s_m, u)],
                curv: [lerp(a.curv, b.curv, u0), lerp(a.curv, b.curv, u)],
                meta: [hard_edge, sed_packed],
            });
            prev = q;
        }
    }
    (out, mouths)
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
    fn curvature_sign_flips_on_left_vs_right_bend() {
        let left = signed_curvature([0.0, 0.0], [10.0, 0.0], [10.0, 10.0]);
        let right = signed_curvature([0.0, 0.0], [10.0, 0.0], [10.0, -10.0]);
        assert!(left > 0.5 && right < -0.5);
    }
}
