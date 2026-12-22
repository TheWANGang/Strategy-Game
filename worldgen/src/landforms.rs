//! Landform evolution: turns the broad tectonic shape into land carved by rivers.
//!
//! Noise terrain looks like crumpled paper because every hill has the same texture.
//! Real land is organised by drainage: every slope leads to a valley, valleys join into
//! branching networks, and big rivers flow through broad flat floors. Rock hardness
//! decides the shapes in between: hard beds hold scarps and crags, soft beds wear into
//! open vales.
//!
//! This pass uses the stream power law of fluvial erosion (Whipple & Tucker 1999) in its
//! steady state, as in "Large Scale Terrain Generation from Tectonic Uplift and Fluvial
//! Erosion" (Cordonnier et al. 2016) and "Physically-based analytical erosion for fast
//! terrain generation" (Tzathas et al. 2024). At equilibrium, uplift `U` balances
//! erosion `K A^m S`, so the channel slope is `S = U / (K A^m)`: steep where the
//! drainage area `A` is small, gentle along big rivers. Starting from the outlets, the
//! height of every cell follows from its receiver's height. The drainage tree depends on
//! the heights, so the two are iterated a few times until they agree.
//!
//! On top of that come: hillslopes limited to the angle each rock can hold (cliffs in
//! hard rock, gentle slumps in clay), alluvial valley floors along large rivers, and a
//! little fine relief.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::geology::Geology;
use crate::grid::{D8_DIST, D8_DX, D8_DY, WorldGrid, drain_dist};
use crate::noise::{GradientNoise, Rng};
use crate::fmath::DetMath;

/// Drainage area exponent `m` of the stream power law (`n` = 1).
const M_EXP: f32 = 0.45;
/// Drainage area (cells) above which a cell carries a permanent channel.
pub const CHANNEL_CELLS: u32 = 24;

#[derive(Clone, Copy)]
struct Node {
    h: f32,
    i: usize,
}
impl PartialEq for Node {
    fn eq(&self, o: &Self) -> bool {
        self.h == o.h && self.i == o.i
    }
}
impl Eq for Node {}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        // Min-heap on height, ties broken by index for determinism.
        o.h.total_cmp(&self.h).then_with(|| o.i.cmp(&self.i))
    }
}

/// Drainage tree over a heightfield: each land cell's receiver and a downstream-first order.
#[derive(Debug, Clone)]
pub struct Drainage {
    /// Receiver cell, or `usize::MAX` for outlets (sea, map edge).
    pub receiver: Vec<usize>,
    /// Distance to the receiver in cells (`drain_dist`).
    pub dist: Vec<f32>,
    /// Cells ordered so every receiver comes before its donors.
    pub order: Vec<usize>,
    /// Upstream area in cells, including the cell itself.
    pub area: Vec<u32>,
}

/// Route water over `h` (depressions are routed across their spill point).
/// `is_outlet` marks cells that drain out of the world (sea).
pub fn route(grid: &WorldGrid, h: &[f32], is_outlet: &[bool]) -> Drainage {
    let w = grid.width;
    let n = grid.len();
    let mut filled = vec![0.0_f32; n];
    let mut done = vec![false; n];
    let mut receiver = vec![usize::MAX; n];
    let mut dist = vec![1.0_f32; n];
    let mut order = Vec::with_capacity(n);
    let mut heap = BinaryHeap::new();
    for i in 0..n {
        let (x, y) = (i % w, i / w);
        let edge = grid.on_open_edge(x, y);
        if is_outlet[i] || edge {
            done[i] = true;
            filled[i] = h[i];
            heap.push(Node { h: h[i], i });
        }
    }
    while let Some(Node { h: fh, i }) = heap.pop() {
        order.push(i);
        let (x, y) = (i % w, i / w);
        for d in 0..8 {
            if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
                let ni = ny * w + nx;
                if done[ni] {
                    continue;
                }
                done[ni] = true;
                filled[ni] = h[ni].max(fh + 1e-3);
                heap.push(Node {
                    h: filled[ni],
                    i: ni,
                });
            }
        }
    }
    // Steepest descent on the filled surface. Every lower neighbour was popped earlier,
    // so `order` stays downstream-first.
    for &i in &order {
        if is_outlet[i] {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let mut best = usize::MAX;
        let mut best_s = 0.0_f32;
        let mut best_d = 1.0;
        for d in 0..8 {
            if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
                let ni = ny * w + nx;
                let run = drain_dist(x, y, d, nx, ny);
                let s = (filled[i] - filled[ni]) / run;
                if s > best_s {
                    best_s = s;
                    best = ni;
                    best_d = run;
                }
            }
        }
        receiver[i] = best;
        dist[i] = best_d;
    }
    let mut area = vec![1u32; n];
    for &i in order.iter().rev() {
        let r = receiver[i];
        if r != usize::MAX {
            area[r] += area[i];
        }
    }
    Drainage {
        receiver,
        dist,
        order,
        area,
    }
}

/// Evolve the land in `grid.elevation_m` (already in metres, sea level 0) into a
/// drainage-organised landscape. Sea cells are left as they are.
pub fn evolve(
    grid: &mut WorldGrid,
    geology: &Geology,
    target_peak_m: f32,
    cell_m: f32,
    glacial_legacy: f32,
    seed: u64,
) {
    let n = grid.len();
    let w = grid.width;
    let h_rows = grid.height;
    let aspect = w as f32 / h_rows as f32;
    let mut rng = Rng::from_seed(seed ^ 0x1A4D_F042);
    let jitter_noise = GradientNoise::new(rng.derive_seed(1));
    let fine_noise = GradientNoise::new(rng.derive_seed(2));

    let macro_h = grid.elevation_m.clone();
    let is_sea: Vec<bool> = macro_h.iter().map(|&e| e < 0.0).collect();

    // 1. Uplift from the macro shape: blur away the fine noise, keep mountains and plains.
    let mut uplift: Vec<f32> = macro_h.iter().map(|&e| e.max(0.0)).collect();
    for _ in 0..3 {
        uplift = box_blur(grid, &uplift, 2);
    }
    let max_u = uplift.iter().cloned().fold(1e-3_f32, f32::max);
    for (u, sea) in uplift.iter_mut().zip(&is_sea) {
        // Concave curve: broad lowlands with low uplift, mountain belts with high.
        *u = if *sea {
            0.0
        } else {
            0.08 + (*u / max_u).dpowf(1.35)
        };
    }

    // A small static jitter breaks the grid's ties so channels wander naturally.
    let freq = (h_rows as f32 / 12.0).max(2.0);
    let jitter: Vec<f32> = (0..n)
        .map(|i| {
            let u = ((i % w) as f32 + 0.5) / w as f32;
            let v = ((i / w) as f32 + 0.5) / h_rows as f32;
            jitter_noise.fbm_map(u, v, freq, aspect, 4, 2.0, 0.55, grid.wrap())
        })
        .collect();

    let cell_area = cell_m * cell_m;
    let mut h = macro_h.clone();
    let mut scale = target_peak_m * 0.02; // uplift-to-erodibility ratio, calibrated below
    let iterations = 14;
    let mut drainage = route(grid, &h, &is_sea);
    for it in 0..iterations {
        let mut routed = h.clone();
        let jamp = target_peak_m * 0.01 * (1.0 - it as f32 / iterations as f32);
        for i in 0..n {
            if !is_sea[i] {
                routed[i] += jitter[i] * jamp;
            }
        }
        drainage = route(grid, &routed, &is_sea);

        let mut next = h.clone();
        for &i in &drainage.order {
            if is_sea[i] {
                continue;
            }
            let r = drainage.receiver[i];
            let base = if r == usize::MAX {
                0.0
            } else {
                next[r].max(0.0)
            };
            let rock = geology.rock_at(i, h[i]);
            let a = drainage.area[i] as f32 * cell_area;
            let s_channel = scale * uplift[i] / rock.erodibility() * a.dpowf(-M_EXP);
            let s = s_channel.min(rock.critical_slope());
            next[i] = base + s * drainage.dist[i] * cell_m + 0.05;
        }

        // Calibrate so the highest land lands near the target height.
        let mut land: Vec<f32> = next
            .iter()
            .zip(&is_sea)
            .filter(|(_, s)| !**s)
            .map(|(e, _)| *e)
            .collect();
        if !land.is_empty() {
            let k = ((land.len() - 1) as f32 * 0.995) as usize;
            land.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
            let p = land[k].max(1.0);
            let ratio = (target_peak_m / p).clamp(0.25, 4.0);
            scale *= ratio.dpowf(0.8);
            if it + 1 < iterations {
                // Blend toward the new surface; settles the drainage tree.
                for i in 0..n {
                    if !is_sea[i] {
                        h[i] = 0.5 * h[i] + 0.5 * next[i] * ratio.dpowf(0.8);
                    }
                }
                continue;
            }
        }
        h = next;
    }

    // 2. Ice-age glaciers: troughs, overdeepened rock basins and kettle holes.
    if glacial_legacy > 0.05 {
        drainage = route(grid, &h, &is_sea);
        glaciate(
            grid,
            &mut h,
            &drainage,
            &is_sea,
            target_peak_m,
            glacial_legacy,
            seed,
        );
    }

    // 2b. Stripping: on flat-lying beds, soft rock is worn off the hard bed beneath,
    //    leaving organic broken benches and plateau edges (noise-modulated so bedding
    //    planes never stamp ruler-straight diagonal lines across hillsides).
    let strip_noise = GradientNoise::new(rng.derive_seed(3));
    for &i in &drainage.order {
        if is_sea[i] || !geology.flat_lying(i) {
            continue;
        }
        if let Some(top) = geology.hard_top_below(i, h[i]) {
            let r = drainage.receiver[i];
            let floor = if r == usize::MAX {
                0.0
            } else {
                h[r].max(0.0) + 0.05
            };
            let u = ((i % w) as f32 + 0.5) / w as f32;
            let v = ((i / w) as f32 + 0.5) / h_rows as f32;
            let sn = strip_noise.fbm_map(u, v, 16.0, aspect, 3, 2.0, 0.5, grid.wrap()) * 0.5 + 0.5;
            // Vary residual thickness organically between 25% and 88% so benches fray naturally.
            let keep = 0.25 + 0.63 * sn * sn;
            let stripped = top + (h[i] - top) * keep;
            h[i] = stripped.max(floor).min(h[i]);
        }
    }

    // 3. Alluvial valley floors: big, gentle rivers lie in flat floodplains a few
    //    hundred metres to a couple of kilometres wide. Steep rivers stay in gorges.
    valley_floors(grid, &mut h, &drainage, &is_sea, cell_m, seed);

    // 4. Hillslope creep: soft rock rounds off, hard rock keeps its edges.
    for _ in 0..3 {
        let prev = h.clone();
        for i in 0..n {
            if is_sea[i] {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let mut sum = 0.0;
            let mut cnt = 0.0;
            for d in 0..8 {
                if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
                    let ni = ny * w + nx;
                    sum += prev[ni].max(0.0);
                    cnt += 1.0;
                }
            }
            if cnt > 0.0 {
                let k = (geology.rock_at(i, prev[i]).erodibility() * 0.18).clamp(0.03, 0.35);
                h[i] = prev[i] + k * (sum / cnt - prev[i]);
                h[i] = h[i].max(0.5);
            }
        }
    }

    // 5. Fine relief: knolls and hummocks a few metres high, rougher on hard rock.
    let ffreq = (h_rows as f32 / 4.0).max(4.0);
    for i in 0..n {
        if is_sea[i] {
            continue;
        }
        let u = ((i % w) as f32 + 0.5) / w as f32;
        let v = ((i / w) as f32 + 0.5) / h_rows as f32;
        let rough = 1.0 / geology.rock_at(i, h[i]).erodibility().max(0.3);
        let n = fine_noise.fbm_map(u, v, ffreq, aspect, 3, 2.0, 0.5, grid.wrap());
        let amp = (target_peak_m * 0.006 * rough * (h[i] / 40.0).min(1.0)).max(1.2);
        h[i] = (h[i] + n * amp).max(0.5);
    }

    grid.elevation_m = h;
}

/// Carve the marks of former valley glaciers. Ice gathered above the former snowline
/// (equilibrium line) and flowed down the river valleys, deepening and widening them
/// into U-shaped troughs. It scoured unevenly, leaving rock basins that now hold
/// ribbon lakes and tarns, and dumped moraine where it melted, leaving kettle holes.
fn glaciate(
    grid: &WorldGrid,
    h: &mut [f32],
    drainage: &Drainage,
    is_sea: &[bool],
    peak_m: f32,
    legacy: f32,
    seed: u64,
) {
    let n = grid.len();
    let w = grid.width;
    let rows = grid.height;
    let aspect = w as f32 / rows as f32;
    let mut rng = Rng::from_seed(seed ^ 0x61AC_1E00);
    let scour = GradientNoise::new(rng.derive_seed(1));
    let kettle = GradientNoise::new(rng.derive_seed(2));
    let ela = peak_m * (1.0 - 0.62 * legacy.clamp(0.0, 1.0));
    let terminus = ela * (1.0 - 0.95 * legacy.clamp(0.0, 1.0));
    // Ice accumulation: cells upstream that lay above the snowline.
    let mut ice = vec![0.0_f32; n];
    for &i in drainage.order.iter().rev() {
        if h[i] > ela {
            ice[i] += 1.0;
        }
        let r = drainage.receiver[i];
        if r != usize::MAX {
            ice[r] += ice[i];
        }
    }
    let min_ice = 12.0;
    let mut bed = h.to_vec();
    let mut glacier = vec![false; n];
    let sfreq = (rows as f32 / 10.0).max(3.0);
    for &i in &drainage.order {
        if is_sea[i] || ice[i] < min_ice || h[i] < terminus {
            continue;
        }
        glacier[i] = true;
        let u = ((i % w) as f32 + 0.5) / w as f32;
        let v = ((i / w) as f32 + 0.5) / rows as f32;
        // Uneven scour along the trough makes closed rock basins.
        let sc = 0.55
            + 0.45
                * scour
                    .fbm_map(u, v, sfreq, aspect, 2, 2.0, 0.5, grid.wrap())
                    .abs()
                * 2.0;
        let depth = (ice[i].sqrt() * 4.0 * legacy * sc).min(peak_m * 0.18);
        bed[i] = (h[i] - depth).max(if legacy > 0.9 { -60.0 } else { 0.5 });
    }
    // Widen into a U: neighbours within the trough half-width fall toward the bed.
    let mut tr = vec![usize::MAX; n];
    let mut td = vec![0.0_f32; n];
    for i in 0..n {
        if glacier[i] {
            tr[i] = i;
        }
    }
    for _ in 0..6 {
        let prev_tr = tr.clone();
        let prev_td = td.clone();
        for i in 0..n {
            if is_sea[i] || glacier[i] {
                continue;
            }
            let (x, y) = (i % w, i / w);
            for d in 0..8 {
                if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
                    let ni = ny * w + nx;
                    let c = prev_tr[ni];
                    if c == usize::MAX {
                        continue;
                    }
                    let nd = prev_td[ni] + D8_DIST[d];
                    let half = 1.0 + 0.22 * ice[c].sqrt();
                    if nd <= half && (tr[i] == usize::MAX || ice[c] > ice[tr[i]]) {
                        tr[i] = c;
                        td[i] = nd;
                    }
                }
            }
        }
    }
    for i in 0..n {
        if is_sea[i] {
            continue;
        }
        if glacier[i] {
            h[i] = bed[i];
            continue;
        }
        let c = tr[i];
        if c == usize::MAX {
            continue;
        }
        let half = 1.0 + 0.22 * ice[c].sqrt();
        let t = (td[i] / half).clamp(0.0, 1.0);
        let wall = bed[c] + (h[i] - bed[c]) * t * t;
        h[i] = h[i].min(wall);
    }
    // Kettle holes and hummocky moraine ONLY on genuinely gentle lowland till plains
    // (never punching isolated 1-cell circular crater pits halfway up steep rocky hillsides!).
    let kfreq = (rows as f32 / 5.5).max(6.0);
    let src_h = h.to_vec();
    for i in 0..n {
        if is_sea[i] || src_h[i] > terminus.max(peak_m * 0.22) || glacier[i] {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let mut max_diff = 0.0_f32;
        let mut near_sea = false;
        // Keep kettle basins well back from the coast. A one-cell land buffer was not enough:
        // a single punched depression just behind a headland became a perched circular pond
        // encircled by the coast's natural scarps.
        for dy in -3..=3 {
            for dx in -3..=3 {
                if dx * dx + dy * dy > 9 {
                    continue;
                }
                if let Some((nx, ny)) = grid.step(x, y, dx, dy) {
                    if is_sea[ny * w + nx] {
                        near_sea = true;
                        break;
                    }
                }
            }
            if near_sea {
                break;
            }
        }
        for d in 0..8 {
            if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
                let ni = ny * w + nx;
                max_diff = max_diff.max((src_h[ni] - src_h[i]).abs());
            }
        }
        // Require a gentle till plain (`max_diff < 9 m` per cell) back from immediate sea cliffs.
        if near_sea || max_diff > 9.0 {
            continue;
        }
        let flat_w = 1.0 - (max_diff / 9.0);
        let u = (x as f32 + 0.5) / w as f32;
        let v = (y as f32 + 0.5) / rows as f32;
        let k = kettle.fbm_map(u, v, kfreq, aspect, 2, 2.0, 0.5, grid.wrap());
        let thr = 0.62 - 0.18 * legacy;
        if k > thr && src_h[i] > 5.0 {
            h[i] -= ((k - thr) * 24.0 * legacy * flat_w).min(src_h[i] - 2.5);
        }
    }
}

/// Flatten valley floors along gentle rivers.
fn valley_floors(
    grid: &WorldGrid,
    h: &mut [f32],
    drainage: &Drainage,
    is_sea: &[bool],
    cell_m: f32,
    seed: u64,
) {
    let n = grid.len();
    let w = grid.width;
    let h_rows = grid.height;
    let aspect = w as f32 / h_rows as f32;
    let fp_noise = GradientNoise::new(seed ^ 0xFA11_E401);
    let wrap = grid.wrap();
    // Nearest channel downstream, its area, and the flow-path distance to it.
    let mut ch = vec![usize::MAX; n];
    let mut path = vec![0.0_f32; n];
    for &i in &drainage.order {
        if is_sea[i] {
            continue;
        }
        if drainage.area[i] >= CHANNEL_CELLS {
            ch[i] = i;
            path[i] = 0.0;
        } else {
            let r = drainage.receiver[i];
            if r != usize::MAX && !is_sea[r] {
                ch[i] = ch[r];
                path[i] = path[r] + drainage.dist[i];
            }
        }
    }
    // Lateral spread: a floodplain belongs to the biggest channel within reach, not only
    // to the one it drains into. Relax a few times over neighbours.
    let w = grid.width;
    let mut fp_ch = ch.clone();
    let mut fp_d = path.clone();
    for _ in 0..12 {
        let mut changed = false;
        for i in 0..n {
            if is_sea[i] {
                continue;
            }
            let (x, y) = (i % w, i / w);
            for d in 0..8 {
                if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
                    let ni = ny * w + nx;
                    let c = fp_ch[ni];
                    if c == usize::MAX {
                        continue;
                    }
                    let nd = fp_d[ni] + D8_DIST[d];
                    let cur = fp_ch[i];
                    let better = cur == usize::MAX
                        || drainage.area[c] > drainage.area[cur]
                            && nd <= floodplain_halfwidth(drainage.area[c]);
                    if better && nd <= floodplain_halfwidth(drainage.area[c]) {
                        fp_ch[i] = c;
                        fp_d[i] = nd;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    for i in 0..n {
        let c = fp_ch[i];
        if c == usize::MAX || is_sea[i] {
            continue;
        }
        let half = floodplain_halfwidth(drainage.area[c]);
        if half < 1.0 {
            continue;
        }
        // Only gentle rivers build floodplains.
        let r = drainage.receiver[c];
        let s = if r != usize::MAX {
            (h[c] - h[r].max(0.0)) / (drainage.dist[c] * cell_m)
        } else {
            0.0
        };
        if s > 0.03 {
            continue;
        }
        let u = ((i % w) as f32 + 0.5) / w as f32;
        let v = ((i / w) as f32 + 0.5) / h_rows as f32;
        let fn1 = fp_noise.fbm_map(u, v, 14.0, aspect, 3, 2.0, 0.5, wrap) * 0.5 + 0.5;
        let fn2 = fp_noise.fbm_map(u + 0.37, v + 0.19, 28.0, aspect, 2, 2.0, 0.5, wrap);
        // Noise-warp the floodplain half-width & distance so D8 chamfer octagons become
        // natural curving valley contours.
        let local_half = (half * (0.62 + 0.76 * fn1)).max(0.8);
        let d_eff = (fp_d[i] + fn2 * 1.15).max(0.0);
        let t = (d_eff / local_half).clamp(0.0, 1.0);
        if t >= 1.0 {
            continue;
        }
        // Gentle rising valley floor blending smoothly into flanking slopes (no sharp flat cut).
        let floor = h[c] + d_eff * cell_m * 0.006;
        let blend = t * t * (3.0 - 2.0 * t);
        let target = floor * (1.0 - blend) + h[i] * blend;
        if target < h[i] {
            h[i] = target;
        }
    }
}

/// Half-width (cells) of the floodplain of a channel draining `area` cells.
pub fn floodplain_halfwidth(area: u32) -> f32 {
    if area < CHANNEL_CELLS * 4 {
        return 0.0;
    }
    (0.3 * (area as f32).sqrt()).min(9.0)
}

fn box_blur(grid: &WorldGrid, src: &[f32], r: i32) -> Vec<f32> {
    let w = grid.width;
    let h = grid.height;
    let mut out = vec![0.0; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            let mut c = 0.0;
            for dy in -r..=r {
                for dx in -r..=r {
                    if let Some((nx, ny)) = grid.step(x, y, dx, dy) {
                        s += src[ny * w + nx];
                        c += 1.0;
                    }
                }
            }
            out[y * w + x] = s / c;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Down an even slope water runs the way the slope falls, whichever way that is, and not
    /// dead straight along the nearest grid direction.
    #[test]
    fn water_runs_down_an_even_slope_not_along_the_grid() {
        let n = 160;
        let grid = WorldGrid::new(n, n, false, false);
        let none = vec![false; n * n];
        for turn in 0..16 {
            let fall = turn as f32 / 16.0 * std::f32::consts::TAU;
            let (fx, fy) = (fall.cos(), fall.sin());
            let h: Vec<f32> = (0..n * n)
                .map(|i| 1_000.0 - (i % n) as f32 * fx - (i / n) as f32 * fy)
                .collect();
            let d = route(&grid, &h, &none);
            let (mut across, mut along) = (0.0_f32, 0.0_f32);
            let mut longest = 0;
            for start in 0..100 {
                let mut i = (75 + start / 10) * n + 75 + start % 10;
                let (mut last, mut run) = (usize::MAX, 0);
                for _ in 0..50 {
                    let to = d.receiver[i];
                    let (dx, dy) = (
                        (to % n) as f32 - (i % n) as f32,
                        (to / n) as f32 - (i / n) as f32,
                    );
                    along += dx * fx + dy * fy;
                    across += dy * fx - dx * fy;
                    let step = to.wrapping_sub(i);
                    run = if step == last { run + 1 } else { 1 };
                    (last, i) = (step, to);
                    longest = longest.max(run);
                }
            }
            let off = across.atan2(along).to_degrees();
            assert!(off.abs() < 12.0, "turn {turn}: {off} degrees off the fall");
            assert!(longest < 25, "turn {turn}: {longest} steps dead straight");
        }
    }
}
