//! Parcels: small natural areas of land and water, the units game state is built on.
//!
//! Seeds are scattered on a jittered grid (sparser in deserts, ice and high mountains, and
//! much sparser at sea), then grow together by cheapest path. Leaving a river costs a lot
//! and climbing costs in proportion to the height gained, so borders settle along rivers and
//! ridges. Land and water never share a parcel. Small leftovers merge into a neighbour.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use crate::grid::{D4_DX, D4_DY, D8_DX, D8_DY, WorldGrid};
use crate::types::{BiomeId, ParcelEdge, ParcelEdgeKind, ParcelInfo, cell_flags};

const LAND_SPACING: usize = 10;
const WATER_SPACING: usize = 20;
const MIN_LAND_CELLS: u32 = 28;
const MIN_WATER_CELLS: u32 = 60;
const NONE: u32 = u32::MAX;

fn hash(mut v: u64) -> u64 {
    v ^= v >> 33;
    v = v.wrapping_mul(0xff51_afd7_ed55_8ccd);
    v ^= v >> 33;
    v = v.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    v ^ (v >> 33)
}

/// Accumulation below which a cell holds no stream (hydrology's smallest river threshold).
const SPRING_ACCUM: f32 = 28.0;
/// Cost per square root of discharge to enter a wet cell.
const WADE_COST: f32 = 14.0;

fn land(grid: &WorldGrid, i: usize) -> bool {
    grid.flags[i] & cell_flags::IS_LAND != 0
}

fn river(grid: &WorldGrid, i: usize) -> bool {
    grid.flags[i] & cell_flags::IS_RIVER != 0
}

/// Cost of stepping from cell `i` to its neighbour `j` (`diagonal` or not), or `None`
/// across land and water. A little noise per cell keeps borders from running dead straight.
fn step_cost(grid: &WorldGrid, i: usize, j: usize, diagonal: bool, salt: u64) -> Option<u32> {
    if land(grid, i) != land(grid, j) {
        return None;
    }
    let base = if diagonal { 14 } else { 10 } + (hash(salt ^ j as u64) % 6) as u32;
    if !land(grid, i) {
        return Some(base);
    }
    // One rule for every border: stepping costs what it takes to climb, plus what it takes to
    // wade through the water in the cell entered. Water in a cell is the discharge above a
    // spring (its width goes as the square root), so a stream is nearly free to cross and a
    // big river is a wall; borders settle along ridges and big rivers with no case for either.
    let climb = (grid.elevation_m[j] - grid.elevation_m[i]).abs() / 15.0;
    let water = (grid.flow_accum[j] as f32 - SPRING_ACCUM).max(0.0).sqrt() * WADE_COST;
    Some(base + climb.min(400.0) as u32 + water as u32)
}

fn neighbours(grid: &WorldGrid, i: usize) -> impl Iterator<Item = usize> + '_ {
    let (x, y) = grid.coords(i);
    (0..4).filter_map(move |k| {
        grid.step(x, y, D4_DX[k], D4_DY[k])
            .map(|(nx, ny)| grid.idx(nx, ny))
    })
}

/// Partition the grid into parcels, writing `grid.parcel_id`.
pub fn build_parcels(grid: &mut WorldGrid, seed: u64) -> (Vec<ParcelInfo>, Vec<ParcelEdge>) {
    let n = grid.len();
    let mut owner = vec![NONE; n];
    let mut seeds: Vec<usize> = Vec::new();
    let salt = hash(seed ^ 0x9a5c_e15d);

    // Scatter seeds: one candidate per block, kept or dropped by what the land is like.
    for (spacing, want_land) in [(LAND_SPACING, true), (WATER_SPACING, false)] {
        for by in (0..grid.height).step_by(spacing) {
            for bx in (0..grid.width).step_by(spacing) {
                let h = hash(salt ^ ((by as u64) << 32 | bx as u64) ^ spacing as u64);
                let x = (bx + (h % spacing as u64) as usize).min(grid.width - 1);
                let y = (by + ((h >> 16) % spacing as u64) as usize).min(grid.height - 1);
                let i = grid.idx(x, y);
                if land(grid, i) != want_land {
                    continue;
                }
                let sparse = matches!(
                    grid.biome_id[i],
                    BiomeId::Desert | BiomeId::PolarIce | BiomeId::Tundra | BiomeId::Alpine
                );
                if want_land && sparse && (h >> 40) % 3 != 0 {
                    continue;
                }
                seeds.push(i);
            }
        }
    }

    // Grow all seeds together by cheapest path; ties go to the lower cell index.
    let mut cost = vec![u32::MAX; n];
    let mut heap = BinaryHeap::new();
    let push_seed =
        |i: usize, id: u32, owner: &mut Vec<u32>, cost: &mut Vec<u32>, heap: &mut BinaryHeap<_>| {
            owner[i] = id;
            cost[i] = 0;
            heap.push(Reverse((0u32, i)));
        };
    for (k, &i) in seeds.iter().enumerate() {
        if owner[i] == NONE {
            push_seed(i, k as u32, &mut owner, &mut cost, &mut heap);
        }
    }
    let mut next = seeds.len();
    let mut scan = 0;
    loop {
        while let Some(Reverse((c, i))) = heap.pop() {
            if c > cost[i] {
                continue;
            }
            let (x, y) = grid.coords(i);
            for k in 0..8 {
                let Some((nx, ny)) = grid.step(x, y, D8_DX[k], D8_DY[k]) else {
                    continue;
                };
                let j = grid.idx(nx, ny);
                let Some(step) = step_cost(grid, i, j, k % 2 == 1, salt) else {
                    continue;
                };
                let nc = c + step;
                if nc < cost[j] {
                    cost[j] = nc;
                    owner[j] = owner[i];
                    heap.push(Reverse((nc, j)));
                }
            }
        }
        // Cells no seed reached (small islands and lakes) start parcels of their own.
        while scan < n && owner[scan] != NONE {
            scan += 1;
        }
        if scan == n {
            break;
        }
        seeds.push(scan);
        push_seed(scan, next as u32, &mut owner, &mut cost, &mut heap);
        next += 1;
    }

    // Merge parcels that came out too small into the neighbour they share most border with.
    let mut size = vec![0u32; next];
    for &o in &owner {
        size[o as usize] += 1;
    }
    let mut shared: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for i in 0..n {
        for j in neighbours(grid, i) {
            if owner[i] != owner[j] && land(grid, i) == land(grid, j) {
                *shared.entry((owner[i], owner[j])).or_default() += 1;
            }
        }
    }
    let mut parent: Vec<u32> = (0..next as u32).collect();
    let find = |parent: &Vec<u32>, mut p: u32| {
        while parent[p as usize] != p {
            p = parent[p as usize];
        }
        p
    };
    for p in 0..next as u32 {
        let min = if land(grid, seeds[p as usize]) {
            MIN_LAND_CELLS
        } else {
            MIN_WATER_CELLS
        };
        let root = find(&parent, p);
        if root != p || size[p as usize] >= min {
            continue;
        }
        let best = shared
            .range((p, 0)..=(p, u32::MAX))
            .map(|(&(_, q), &len)| (find(&parent, q), len))
            .filter(|&(q, _)| q != p)
            .max_by_key(|&(q, len)| (len, Reverse(q)));
        if let Some((q, _)) = best {
            parent[p as usize] = q;
            size[q as usize] += size[p as usize];
        }
    }

    // Number the surviving parcels in the order their first cell appears.
    let mut renumber = vec![NONE; next];
    let mut count = 0u32;
    for (i, &own) in owner.iter().enumerate().take(n) {
        let r = find(&parent, own) as usize;
        if renumber[r] == NONE {
            renumber[r] = count;
            count += 1;
        }
        grid.parcel_id[i] = renumber[r];
    }

    let mut infos: Vec<ParcelInfo> = (0..count)
        .map(|id| ParcelInfo {
            id,
            water: false,
            cells: 0,
            x: 0,
            y: 0,
            mean_elevation_m: 0.0,
        })
        .collect();
    for (r, &id) in renumber.iter().enumerate() {
        if id != NONE {
            let (x, y) = grid.coords(seeds[r]);
            let info = &mut infos[id as usize];
            info.x = x as u16;
            info.y = y as u16;
            info.water = !land(grid, seeds[r]);
        }
    }
    for i in 0..n {
        let info = &mut infos[grid.parcel_id[i] as usize];
        info.cells += 1;
        info.mean_elevation_m += grid.elevation_m[i];
    }
    for info in &mut infos {
        info.mean_elevation_m /= info.cells.max(1) as f32;
    }

    // Borders between parcels, and what lies along them.
    #[derive(Default)]
    struct Border {
        length: u32,
        river: u32,
        coast: bool,
        height: f32,
    }
    let mut borders: BTreeMap<(u32, u32), Border> = BTreeMap::new();
    for i in 0..n {
        let (x, y) = grid.coords(i);
        for k in 0..2 {
            // East and south neighbours only, so each cell side counts once.
            let Some((nx, ny)) = grid.step(x, y, D4_DX[k], D4_DY[k]) else {
                continue;
            };
            let j = grid.idx(nx, ny);
            let (a, b) = (grid.parcel_id[i], grid.parcel_id[j]);
            if a == b {
                continue;
            }
            let e = borders.entry((a.min(b), a.max(b))).or_default();
            e.length += 1;
            e.river += u32::from(river(grid, i) || river(grid, j));
            e.coast |= land(grid, i) != land(grid, j);
            e.height += grid.elevation_m[i].max(grid.elevation_m[j]);
        }
    }
    let edges = borders
        .into_iter()
        .map(|((a, b), e)| {
            let (pa, pb) = (&infos[a as usize], &infos[b as usize]);
            let kind = if pa.water && pb.water {
                ParcelEdgeKind::Sea
            } else if e.coast {
                ParcelEdgeKind::Coast
            } else if e.river * 3 >= e.length {
                ParcelEdgeKind::River
            } else if e.height / e.length as f32
                > pa.mean_elevation_m.max(pb.mean_elevation_m) + 120.0
            {
                ParcelEdgeKind::Ridge
            } else {
                ParcelEdgeKind::Open
            };
            ParcelEdge {
                a,
                b,
                kind,
                length: e.length,
            }
        })
        .collect();
    (infos, edges)
}
