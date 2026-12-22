//! Priority-Flood depression filling, connected water basin labeling,
//! D8 flow routing, flow accumulation, and river/estuary extraction.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};

use crate::grid::{D4_DX, D4_DY, D8_DX, D8_DY, WorldGrid, drain_dist};
use crate::types::{BasinInfo, WorldParams, cell_flags};

#[derive(Debug, Clone, Copy)]
struct HeapNode {
    elev: f32,
    idx: usize,
}

impl PartialEq for HeapNode {
    fn eq(&self, other: &Self) -> bool {
        self.elev.to_bits() == other.elev.to_bits() && self.idx == other.idx
    }
}

impl Eq for HeapNode {}

impl PartialOrd for HeapNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeapNode {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap: lower elevation pops first; tie-break by index for determinism.
        other
            .elev
            .total_cmp(&self.elev)
            .then_with(|| other.idx.cmp(&self.idx))
    }
}

/// Closed hollows deeper than this hold a lake; shallower ones have silted up to the level they
/// spill at, and lie as flat wet ground.
pub const LAKE_MIN_DEPTH_M: f32 = 3.0;
const COASTAL_LAKE_BUFFER_CELLS: i32 = 2;
const COASTAL_MINOR_LAKE_MAX_DEPTH_M: f32 = 24.0;

/// Runs Priority-Flood sink filling, assigns `water_level_m`, labels connected water basins
/// (ocean vs inland sea vs lake), computes D8 flow directions/accumulation, and flags rivers/coasts.
pub fn run_hydrology(grid: &mut WorldGrid, params: &WorldParams) -> (f32, u32) {
    let w = grid.width;
    let h = grid.height;
    let n = grid.len();

    // 1. Priority-Flood depression filling (Barnes et al.) to guarantee downhill drainage.
    let mut filled = vec![0.0_f32; n];
    let mut visited = vec![false; n];
    let mut heap = BinaryHeap::new();

    for i in 0..n {
        if !grid.is_land(i) {
            filled[i] = grid.sea_level_m;
            visited[i] = true;
            heap.push(HeapNode {
                elev: grid.sea_level_m,
                idx: i,
            });
        }
    }

    // Add map edges that are land so water can always drain off non-wrapping edges.
    for y in 0..h {
        for x in 0..w {
            let on_edge = grid.on_open_edge(x, y);
            let i = y * w + x;
            if on_edge && !visited[i] {
                visited[i] = true;
                filled[i] = grid.elevation_m[i];
                heap.push(HeapNode {
                    elev: filled[i],
                    idx: i,
                });
            }
        }
    }

    // Tiny Euclidean + gently meander-warped epsilon (`2 mm/cell`) guarantees flat filled basins
    // drain toward their spillway along natural curving paths without inflating filled levels.
    let meander = crate::noise::GradientNoise::new(params.seed ^ 0x517E_F10D);
    let eps = 0.002_f32;
    while let Some(node) = heap.pop() {
        let (x, y) = grid.coords(node.idx);
        for d in 0..8 {
            if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
                let ni = ny * w + nx;
                if visited[ni] {
                    continue;
                }
                visited[ni] = true;
                let e = grid.elevation_m[ni];
                let warp = 1.0
                    + 0.30 * meander.sample3(nx as f32 * 0.085, ny as f32 * 0.085, 0.37)
                    + 0.14 * meander.sample3(nx as f32 * 0.23 + 7.1, ny as f32 * 0.23 - 3.9, 1.81);
                let step_eps = eps * drain_dist(x, y, d, nx, ny) * warp.clamp(0.58, 1.45);
                filled[ni] = if e <= node.elev { node.elev + step_eps } else { e };
                heap.push(HeapNode {
                    elev: filled[ni],
                    idx: ni,
                });
            }
        }
    }

    // Any deep land depression filled significantly above its bed becomes an inland lake;
    // shallow micro-depressions (`<= LAKE_MIN_DEPTH_M`) are silted up to `filled_elev` so dry
    // streams never have to climb uphill out of sub-lake pits.
    for (i, &filled_elev) in filled.iter().enumerate() {
        let is_land = grid.is_land(i);
        let depth = filled_elev - grid.elevation_m[i];
        // Tiny shallow depressions just behind a coast become isolated circular ponds rather
        // than coherent lakes. Silt those back to their spill level; deeper basins (including
        // real coastal tarns) remain water.
        let coastal_minor_lake =
            if is_land && depth > LAKE_MIN_DEPTH_M && depth <= COASTAL_MINOR_LAKE_MAX_DEPTH_M {
                let (x, y) = grid.coords(i);
                (-COASTAL_LAKE_BUFFER_CELLS..=COASTAL_LAKE_BUFFER_CELLS).any(|dy| {
                    (-COASTAL_LAKE_BUFFER_CELLS..=COASTAL_LAKE_BUFFER_CELLS).any(|dx| {
                        dx * dx + dy * dy
                            <= COASTAL_LAKE_BUFFER_CELLS * COASTAL_LAKE_BUFFER_CELLS
                            && grid
                                .step(x, y, dx, dy)
                                .is_some_and(|(nx, ny)| !grid.is_land(ny * w + nx))
                    })
                })
            } else {
                false
            };
        if !is_land {
            grid.water_level_m[i] = grid.sea_level_m;
            grid.bathymetry_m[i] = (grid.sea_level_m - grid.elevation_m[i]).max(0.0);
        } else if depth > LAKE_MIN_DEPTH_M && !coastal_minor_lake {
            grid.water_level_m[i] = filled_elev;
            grid.bathymetry_m[i] = depth;
        } else {
            if depth > 0.0 {
                grid.elevation_m[i] = filled_elev;
            }
            grid.water_level_m[i] = grid.elevation_m[i];
            grid.bathymetry_m[i] = 0.0;
        }
    }
    grid.compute_slope();

    // 2. Label connected water basins (4-connected so diagonal land pinches don't leak water!).
    grid.basin_id.fill(0);
    let mut basins: Vec<BasinInfo> = Vec::new();
    let mut next_basin = 1u32;
    let mut q = VecDeque::new();

    for start in 0..n {
        if grid.basin_id[start] != 0 || grid.bathymetry_m[start] <= 0.0 {
            continue;
        }
        let is_sea_level = !grid.is_land(start);
        let id = next_basin;
        next_basin += 1;
        let mut cell_count = 0u32;
        let mut touch_border = false;
        let water_lvl = grid.water_level_m[start];

        grid.basin_id[start] = id;
        q.push_back(start);
        while let Some(cur) = q.pop_front() {
            cell_count += 1;
            let (cx, cy) = grid.coords(cur);
            if grid.on_open_edge(cx, cy) {
                touch_border = true;
            }
            for d in 0..4 {
                if let Some((nx, ny)) = grid.step(cx, cy, D4_DX[d], D4_DY[d]) {
                    let ni = ny * w + nx;
                    if grid.basin_id[ni] == 0
                        && grid.bathymetry_m[ni] > 0.0
                        && grid.is_land(ni) != is_sea_level
                    {
                        grid.basin_id[ni] = id;
                        q.push_back(ni);
                    }
                }
            }
        }

        basins.push(BasinInfo {
            id,
            is_ocean: is_sea_level,
            is_inland_sea: false,
            water_level_m: water_lvl,
            cell_count,
            touch_border,
        });
    }

    // Identify the largest ocean basin vs. inland seas (smaller enclosed sea-level basins).
    let max_ocean = basins
        .iter()
        .filter(|b| b.is_ocean)
        .map(|b| b.cell_count)
        .max()
        .unwrap_or(0);
    for b in &mut basins {
        if b.is_ocean && b.cell_count < max_ocean && b.cell_count >= 120 && !b.touch_border {
            b.is_inland_sea = true;
        }
    }
    let lake_count = basins.iter().filter(|b| !b.is_ocean).count() as u32;
    grid.basins = basins;

    // 3. D8 flow direction down the depression-filled surface, with gentle meander tie-breaking
    // on low-gradient floodplains (strictly downhill: `cur > filled[ni]` always holds).
    let cell_m = params.metres_per_cell.max(1.0);
    grid.flow_dir.fill(255);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !grid.is_land(i) {
                continue;
            }
            let cur = filled[i];
            let wx = meander.sample3(x as f32 * 0.07 + 11.3, y as f32 * 0.07 + 4.7, 2.9);
            let wy = meander.sample3(x as f32 * 0.07 - 8.1, y as f32 * 0.07 + 19.2, 5.1);
            let mut best_d = 255u8;
            let mut best_score = 0.0_f32;
            for d in 0..8 {
                if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
                    let ni = ny * w + nx;
                    if filled[ni] >= cur {
                        continue;
                    }
                    let dist = drain_dist(x, y, d, nx, ny);
                    let drop = (cur - filled[ni]) / dist;
                    let slope = drop / cell_m;
                    let flat_t = (1.0 - (slope / 0.035).clamp(0.0, 1.0)).powi(2);
                    let dir_bias = (D8_DX[d] as f32 * wx + D8_DY[d] as f32 * wy) / dist;
                    let score = drop * (1.0 + 0.24 * flat_t * dir_bias);
                    if score > best_score {
                        best_score = score;
                        best_d = d as u8;
                    }
                }
            }
            grid.flow_dir[i] = best_d;
        }
    }

    // 4. Accumulate flow in descending filled-elevation order.
    let mut order: Vec<usize> = (0..n).filter(|&i| grid.is_land(i)).collect();
    order.sort_by(|&a, &b| filled[b].total_cmp(&filled[a]).then_with(|| a.cmp(&b)));

    grid.flow_accum.fill(1);
    for &i in &order {
        let d = grid.flow_dir[i];
        if d == 255 {
            continue;
        }
        let (x, y) = grid.coords(i);
        if let Some((nx, ny)) = grid.step(x, y, D8_DX[d as usize], D8_DY[d as usize]) {
            let ni = ny * w + nx;
            grid.flow_accum[ni] = grid.flow_accum[ni].saturating_add(grid.flow_accum[i]);
        }
    }

    // 5. Flag land/coast/river/estuary cells.
    let river_threshold = (115.0 - params.river_density * 68.0).max(28.0) as u32;
    grid.flags.fill(0);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if grid.is_land(i) {
                grid.flags[i] |= cell_flags::IS_LAND;
                let mut near_sea = false;
                for d in 0..4 {
                    if let Some((nx, ny)) = grid.step(x, y, D4_DX[d], D4_DY[d]) {
                        if !grid.is_land(ny * w + nx) {
                            near_sea = true;
                            break;
                        }
                    }
                }
                if near_sea {
                    grid.flags[i] |= cell_flags::IS_COAST;
                }
                if grid.flow_accum[i] >= river_threshold && grid.bathymetry_m[i] <= 0.0 {
                    grid.flags[i] |= cell_flags::IS_RIVER;
                    if near_sea {
                        grid.flags[i] |= cell_flags::IS_ESTUARY;
                    }
                }
            }
        }
    }

    // 6. Verify what percentage of river cells successfully trace to sea/lake/edge.
    let mut river_total = 0u32;
    let mut river_reaches_water = 0u32;
    for i in 0..n {
        if (grid.flags[i] & cell_flags::IS_RIVER) == 0 {
            continue;
        }
        river_total += 1;
        let mut cur = i;
        let mut steps = 0usize;
        let mut reached = false;
        while steps < (w + h) * 2 {
            if !grid.is_land(cur) || grid.bathymetry_m[cur] > 0.0 {
                reached = true;
                break;
            }
            let d = grid.flow_dir[cur];
            if d == 255 {
                let (cx, cy) = grid.coords(cur);
                reached = grid.on_open_edge(cx, cy);
                break;
            }
            let (cx, cy) = grid.coords(cur);
            if let Some((nx, ny)) = grid.step(cx, cy, D8_DX[d as usize], D8_DY[d as usize]) {
                cur = ny * w + nx;
            } else {
                reached = true;
                break;
            }
            steps += 1;
        }
        if reached {
            river_reaches_water += 1;
        }
    }

    let pct = if river_total > 0 {
        (river_reaches_water as f32 / river_total as f32) * 100.0
    } else {
        100.0
    };
    (pct, lake_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::WorldPreset;

    #[test]
    fn shallow_coastal_pits_are_filled_but_deeper_tarns_remain() {
        let mut grid = WorldGrid::new(9, 9, false, false);
        grid.elevation_m.fill(100.0);
        for y in 0..grid.height {
            grid.elevation_m[y * grid.width + 8] = -100.0;
        }

        let shallow_coastal = 4 * grid.width + 6;
        let deep_coastal = 2 * grid.width + 6;
        let inland_tarn = 4 * grid.width + 4;
        grid.elevation_m[shallow_coastal] = 80.0;
        grid.elevation_m[deep_coastal] = 70.0;
        grid.elevation_m[inland_tarn] = 50.0;

        let mut params = WorldParams::from_preset(WorldPreset::Continents, 1, 1);
        params.width = grid.width as u32;
        params.height = grid.height as u32;
        run_hydrology(&mut grid, &params);

        assert_eq!(grid.bathymetry_m[shallow_coastal], 0.0);
        assert!(grid.bathymetry_m[deep_coastal] > 0.0);
        assert!(grid.bathymetry_m[inland_tarn] > 0.0);
    }
}
