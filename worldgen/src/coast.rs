//! Coasts and places.
//!
//! After the land has been raised and carved by rivers, the sea finishes it:
//!
//! 1. **Specks go.** Land too small to stand on (a few cells of noise) sinks; real islands
//!    are made on purpose below.
//! 2. **Waves cut the coast by rock.** Exposed coasts retreat where the rock is soft and low,
//!    and hold where it is hard: bays open in clay and chalk, headlands and cliffs stand in
//!    granite and basalt. Nothing is drawn; the shape comes from rock and exposure.
//! 3. **The sea floor is a shelf.** Depth follows distance from land: a shallow shelf of
//!    varying width, then a slope down to the deep. No shoals in mid-ocean.
//! 4. **Places are made where the land nearly offers them.** Each kind of place searches the
//!    coast for a site that already fits and strengthens its causes there:
//!    - a *harbour* drowns the lower valley of a big river (a ria): narrow mouth, wide sheltered
//!      water, land all round and a river inland;
//!    - a *lagoon* builds a sand bar parallel to a low, soft, gently shelving coast, with one
//!      inlet;
//!    - an *archipelago* carries a ridge that runs into the sea on as a chain of shrinking
//!      islands with low shores.
//!
//! Sizes are in metres, so the same rules work on a 100 m regional grid and a coarse world.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::geology::Rock;
use crate::grid::{D4_DX, D4_DY, D8_DX, D8_DY, WorldGrid};
use crate::landforms;
use crate::noise::{GradientNoise, Rng};
use crate::types::WorldParams;
use crate::fmath::DetMath;

/// A place the generator made on purpose, for play.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub kind: PlaceKind,
    pub x: usize,
    pub y: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    Harbour,
    Lagoon,
    Archipelago,
    LoneHill,
    Mesa,
    CraterLake,
    SeaStacks,
    Waterfall,
    Gorge,
}

impl PlaceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Harbour => "harbour",
            Self::Lagoon => "lagoon",
            Self::Archipelago => "archipelago",
            Self::LoneHill => "lone hill",
            Self::Mesa => "mesa",
            Self::CraterLake => "crater lake",
            Self::SeaStacks => "sea stacks",
            Self::Waterfall => "waterfall",
            Self::Gorge => "gorge",
        }
    }
}

const SQRT2: f32 = std::f32::consts::SQRT_2;

pub fn shape_coasts(grid: &mut WorldGrid, params: &WorldParams, seed: u64) -> Vec<Place> {
    let mut rng = Rng::from_seed(seed ^ 0xC0A5_7A11);
    let cell_m = params.metres_per_cell.max(1.0);
    remove_specks(grid, cell_m);
    cut_coasts(grid, cell_m, rng.derive_seed(1));
    let cliff_of = shape_shores(grid, cell_m);
    shape_sea_floor(grid, params, cell_m, rng.derive_seed(2), &cliff_of);
    let mut places = Vec::new();
    make_harbours(grid, cell_m, &mut rng, &mut places);
    make_lagoons(grid, cell_m, &mut rng, &mut places);
    make_archipelagos(grid, cell_m, &mut rng, &mut places);
    // Clean up any isolated 1-cell specks created by lagoon bars or archipelago satellite islets.
    remove_specks(grid, cell_m);
    places
}

fn hash01(a: u64, b: u64) -> f32 {
    let mut z = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

#[derive(PartialEq)]
struct Node(f32, usize);
impl Eq for Node {}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0)
    }
}

/// Distance in cells (8-neighbour, diagonal sqrt 2) from every cell to the nearest cell where
/// `source` holds.
fn distance_from(grid: &WorldGrid, source: impl Fn(usize) -> bool) -> Vec<f32> {
    let n = grid.len();
    let w = grid.width;
    let mut d = vec![f32::MAX; n];
    let mut heap = BinaryHeap::new();
    for (i, di) in d.iter_mut().enumerate() {
        if source(i) {
            *di = 0.0;
            heap.push(Node(0.0, i));
        }
    }
    while let Some(Node(c, i)) = heap.pop() {
        if c > d[i] {
            continue;
        }
        let (x, y) = (i % w, i / w);
        for k in 0..8 {
            if let Some((nx, ny)) = grid.step(x, y, D8_DX[k], D8_DY[k]) {
                let j = ny * w + nx;
                let nc = c + if k % 2 == 1 { SQRT2 } else { 1.0 };
                if nc < d[j] {
                    d[j] = nc;
                    heap.push(Node(nc, j));
                }
            }
        }
    }
    d
}

/// Like `distance_from`, also giving the nearest source cell.
fn distance_and_source(grid: &WorldGrid, source: impl Fn(usize) -> bool) -> (Vec<f32>, Vec<Option<usize>>) {
    let n = grid.len();
    let w = grid.width;
    let mut d = vec![f32::MAX; n];
    let mut from = vec![None; n];
    let mut heap = BinaryHeap::new();
    for i in 0..n {
        if source(i) {
            d[i] = 0.0;
            from[i] = Some(i);
            heap.push(Node(0.0, i));
        }
    }
    while let Some(Node(c, i)) = heap.pop() {
        if c > d[i] {
            continue;
        }
        let (x, y) = (i % w, i / w);
        for k in 0..8 {
            if let Some((nx, ny)) = grid.step(x, y, D8_DX[k], D8_DY[k]) {
                let j = ny * w + nx;
                let nc = c + if k % 2 == 1 { SQRT2 } else { 1.0 };
                if nc < d[j] {
                    d[j] = nc;
                    from[j] = from[i];
                    heap.push(Node(nc, j));
                }
            }
        }
    }
    (d, from)
}

fn land(grid: &WorldGrid, i: usize) -> bool {
    grid.elevation_m[i] >= 0.0
}

/// Sink land patches smaller than about a third of a square kilometre (at least 3 cells), and
/// fill water patches as small to their lowest rim: ground below sea level that the sea does
/// not reach is a hollow, and hollows that small have long since silted up.
fn remove_specks(grid: &mut WorldGrid, cell_m: f32) {
    let min_cells = ((0.3e6 / (cell_m * cell_m)) as usize).max(3);
    for (patch, _) in small_patches(grid, min_cells, true) {
        for i in patch {
            grid.elevation_m[i] = -3.0;
        }
    }
    for (patch, rim) in small_patches(grid, min_cells, false) {
        let level = rim.iter().map(|&j| grid.elevation_m[j]).fold(f32::MAX, f32::min);
        for i in patch {
            grid.elevation_m[i] = level;
        }
    }
}

/// Patches (4-neighbour) of land, or of water, of fewer than `min_cells`, each with the cells
/// round it.
fn small_patches(grid: &WorldGrid, min_cells: usize, of_land: bool) -> Vec<(Vec<usize>, Vec<usize>)> {
    let w = grid.width;
    let mut seen = vec![false; grid.len()];
    let mut found = Vec::new();
    for s in 0..grid.len() {
        if seen[s] || land(grid, s) != of_land {
            continue;
        }
        seen[s] = true;
        let (mut patch, mut rim) = (vec![s], Vec::new());
        let mut k = 0;
        while k < patch.len() {
            let (x, y) = (patch[k] % w, patch[k] / w);
            k += 1;
            for d in 0..4 {
                if let Some((nx, ny)) = grid.step(x, y, D4_DX[d], D4_DY[d]) {
                    let j = ny * w + nx;
                    if land(grid, j) != of_land {
                        rim.push(j);
                    } else if !seen[j] {
                        seen[j] = true;
                        patch.push(j);
                    }
                }
            }
        }
        if patch.len() < min_cells && !rim.is_empty() {
            found.push((patch, rim));
        }
    }
    found
}

/// Share of open water seen from a coastal cell, out to a few kilometres: a proxy for fetch.
fn exposure(grid: &WorldGrid, i: usize, cell_m: f32) -> f32 {
    let w = grid.width;
    let (x, y) = (i % w, i / w);
    let reach = (4000.0 / cell_m).clamp(2.0, 40.0);
    let mut sea = 0;
    let mut total = 0;
    for a in 0..16 {
        let ang = a as f32 / 16.0 * std::f32::consts::TAU;
        for r in [0.25_f32, 0.5, 1.0] {
            let dx = (ang.dcos() * reach * r).round() as i32;
            let dy = (ang.dsin() * reach * r).round() as i32;
            total += 1;
            match grid.step(x, y, dx, dy) {
                Some((nx, ny)) => {
                    if !land(grid, ny * w + nx) {
                        sea += 1;
                    }
                }
                None => sea += 1,
            }
        }
    }
    sea as f32 / total as f32
}

/// Waves wear the coast back where the rock is soft and low, and stop at hard rock.
fn cut_coasts(grid: &mut WorldGrid, cell_m: f32, seed: u64) {
    let w = grid.width;
    let n = grid.len();
    let h_rows = grid.height;
    let aspect = w as f32 / h_rows as f32;
    let wrap = grid.wrap();
    // Weak zones (joints, faults, softer lenses) at cove scale: neighbouring cells give way
    // together, so the sea opens coves and leaves headlands instead of nibbling single cells.
    let weak_noise = GradientNoise::new(seed ^ 0x5EA_C0E);
    let cove_freq = (w as f32 * cell_m / 1800.0).max(2.0);
    let weak: Vec<f32> = (0..n)
        .map(|i| {
            let u = ((i % w) as f32 + 0.5) / w as f32;
            let v = ((i / w) as f32 + 0.5) / h_rows as f32;
            weak_noise.fbm_map(u, v, cove_freq, aspect, 2, 2.0, 0.5, wrap) * 0.5 + 0.5
        })
        .collect();
    let steps = (300.0 / cell_m).round().clamp(1.0, 3.0) as u64;
    for step in 0..steps {
        let mut cut = Vec::new();
        for i in 0..n {
            if !land(grid, i) {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let on_coast = (0..4).any(|k| {
                grid.step(x, y, D4_DX[k], D4_DY[k])
                    .is_some_and(|(nx, ny)| !land(grid, ny * w + nx))
            });
            if !on_coast {
                continue;
            }
            let soft = Rock::from_u8(grid.rock[i]).erodibility() / 2.1;
            let low = 1.0 / (1.0 + grid.elevation_m[i].max(0.0) / 25.0);
            let e = exposure(grid, i, cell_m);
            // Squared softness: clay and chalk give way, everything harder mostly stands.
            let p = (e * e * e * 1.6 * soft * soft * low).clamp(0.0, 0.45);
            // Mostly the weak zone decides, a little per-cell chance keeps edges ragged.
            let chance = 0.8 * (1.0 - weak[i]) + 0.2 * hash01(seed ^ step, i as u64);
            if chance < p * 1.3 {
                cut.push((i, e));
            }
        }
        for (i, e) in cut {
            grid.elevation_m[i] = -(1.5 + 4.0 * e);
        }
    }
}

/// Sea floor from distance to land: a shelf of varying width, then a slope to the deep.
fn shape_sea_floor(grid: &mut WorldGrid, params: &WorldParams, cell_m: f32, seed: u64, cliff_of: &[f32]) {
    let w = grid.width;
    let h = grid.height;
    let aspect = w as f32 / h as f32;
    let noise = GradientNoise::new(seed);
    let (d, src) = distance_and_source(grid, |i| land(grid, i));
    // Character of the nearest shore, blurred along the sea so cliff and beach stretches
    // hand over gradually (a hard switch draws streaks out to sea).
    let n = grid.len();
    let mut cs: Vec<f32> = (0..n)
        .map(|i| src[i].map_or(0.3, |j| if cliff_of[j] >= 0.0 { cliff_of[j] } else { 0.3 }))
        .collect();
    let r = (600.0 / cell_m).clamp(1.0, 6.0) as i32;
    for _ in 0..3 {
        let prev = cs.clone();
        for i in 0..n {
            if land(grid, i) {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let (mut sum, mut k) = (0.0, 0.0);
            for dy in -r..=r {
                for dx in -r..=r {
                    if let Some((nx, ny)) = grid.step(x, y, dx, dy) {
                        sum += prev[ny * w + nx];
                        k += 1.0;
                    }
                }
            }
            cs[i] = sum / k;
        }
    }
    let abyss = 4000.0 * params.relief.max(0.1);
    let wrap = grid.wrap();
    for i in 0..grid.len() {
        if land(grid, i) {
            continue;
        }
        let u = ((i % w) as f32 + 0.5) / w as f32;
        let v = ((i / w) as f32 + 0.5) / h as f32;
        let broad = noise.fbm_map(u, v, 2.5, aspect, 3, 2.0, 0.5, wrap) * 0.5 + 0.5;
        let fine = noise.fbm_map(u + 0.37, v + 0.11, 9.0, aspect, 3, 2.0, 0.5, wrap);
        let shelf_m = 3000.0 + broad * 22_000.0;
        let slope_m = 15_000.0;
        // Off cliffs the floor falls away fast (the shelf is squeezed toward the shore); off
        // beaches it stays shallow for longer. Distance is rescaled, so depth still only
        // grows going out to sea: no trenches or holes.
        let c = cs[i];
        let reach_m = 2500.0;
        let d_raw = d[i] * cell_m;
        let squeeze = 0.45 + 0.55 * smooth01(0.0, 0.2, c) + 8.0 * smooth01(0.2, 1.0, c);
        let dm = d_raw * (1.0 + (squeeze - 1.0) * reach_m / (reach_m + d_raw));
        let shelf_depth = 130.0_f32.min(abyss * 0.5);
        let depth = if dm < shelf_m {
            // Start the shallow shelf smoothly at 0.2 m (never a 2.0 m vertical cliff step at dm=0
            // that creates a dark 1-dab pencil line along flat sandy beaches!).
            0.2 + (shelf_depth - 0.2) * (dm / shelf_m).dpowf(0.85)
        } else {
            let t = ((dm - shelf_m) / slope_m).clamp(0.0, 1.0);
            shelf_depth + (abyss - shelf_depth) * t * t * (3.0 - 2.0 * t)
        };
        grid.elevation_m[i] = -(depth * (1.0 + 0.12 * fine)).max(0.2);
    }
}

/// Cells within `r` cells of (cx, cy), with their distance in cells.
fn disc(grid: &WorldGrid, cx: usize, cy: usize, r: f32) -> Vec<(usize, f32)> {
    let w = grid.width;
    let ri = r.ceil() as i32;
    let mut out = Vec::new();
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            let d = ((dx * dx + dy * dy) as f32).sqrt();
            if d > r {
                continue;
            }
            if let Some((x, y)) = grid.step(cx, cy, dx, dy) {
                out.push((y * w + x, d));
            }
        }
    }
    out
}

fn far_from(grid: &WorldGrid, places: &[Place], x: usize, y: usize, min_cells: f32) -> bool {
    places.iter().all(|p| {
        grid.dist_sq(p.x as f32, p.y as f32, x as f32, y as f32) > min_cells * min_cells
    })
}

fn land_km2(grid: &WorldGrid, cell_m: f32) -> f32 {
    let cells = (0..grid.len()).filter(|&i| land(grid, i)).count();
    cells as f32 * cell_m * cell_m / 1e6
}

/// Drown the lower valley of the best big rivers: an organic ria harbour.
/// Width, floor depth, and shoreline edges are noise-warped and smoothly blended into the
/// surrounding valley sides — no overlapping geometric circles or abrupt cliff shelves.
fn make_harbours(grid: &mut WorldGrid, cell_m: f32, rng: &mut Rng, places: &mut Vec<Place>) {
    let n = grid.len();
    let w = grid.width;
    let h_rows = grid.height;
    let aspect = w as f32 / h_rows as f32;
    let warp_noise = GradientNoise::new(rng.derive_seed(11));
    let outlet: Vec<bool> = (0..n).map(|i| !land(grid, i)).collect();
    let dr = landforms::route(grid, &grid.elevation_m, &outlet);
    // The main donor of each cell, to walk a river upstream.
    let mut donor = vec![usize::MAX; n];
    for i in 0..n {
        let r = dr.receiver[i];
        if r != usize::MAX && (donor[r] == usize::MAX || dr.area[i] > dr.area[donor[r]]) {
            donor[r] = i;
        }
    }
    let want = ((land_km2(grid, cell_m) / 1500.0).round() as usize).clamp(1, 4);
    let min_area = ((20e6 / (cell_m * cell_m)) as u32).max(6);
    let len_cells = (5000.0 / cell_m).clamp(2.0, 40.0) as usize;
    let mut mouths: Vec<(f32, usize)> = (0..n)
        .filter(|&i| {
            land(grid, i) && dr.receiver[i] != usize::MAX && !land(grid, dr.receiver[i])
                && dr.area[i] >= min_area
        })
        .map(|i| {
            let mut c = i;
            for _ in 0..len_cells {
                if donor[c] == usize::MAX {
                    break;
                }
                c = donor[c];
            }
            let (x, y) = (c % w, c / w);
            let around = disc(grid, x, y, (1500.0 / cell_m).max(2.0));
            let rim = around.iter().map(|&(j, _)| grid.elevation_m[j]).fold(0.0, f32::max);
            let depth = (rim - grid.elevation_m[c]).max(0.0);
            ((dr.area[i] as f32).sqrt() * (10.0 + depth), i)
        })
        .collect();
    mouths.sort_by(|a, b| b.0.total_cmp(&a.0));
    let spacing = (15_000.0 / cell_m).max(4.0);
    let wrap = grid.wrap();
    for &(_, mouth) in &mouths {
        if places.iter().filter(|p| p.kind == PlaceKind::Harbour).count() >= want {
            break;
        }
        let (mx, my) = (mouth % w, mouth / w);
        if !far_from(grid, places, mx, my, spacing) {
            continue;
        }
        let mut path = vec![mouth];
        while path.len() < len_cells {
            let d = donor[*path.last().unwrap()];
            if d == usize::MAX {
                break;
            }
            path.push(d);
        }
        if path.len() < 2 {
            continue;
        }
        let last = (path.len() - 1) as f32;
        for (k, &c) in path.iter().enumerate() {
            let s = k as f32 / last;
            // Funnel smoothly open at the sea mouth (s = 0), tapering naturally upstream (s -> 1).
            let bell = (1.0 - s).dpowf(0.85) * (0.75 + 0.45 * (std::f32::consts::PI * s).dsin());
            let hw_m = 220.0 + 780.0 * bell;
            let depth = 3.5 + 11.5 * (1.0 - s);
            let (cx, cy) = (c % w, c / w);
            for (j, d) in disc(grid, cx, cy, (hw_m * 1.45 / cell_m).max(1.0)) {
                let (jx, jy) = (j % w, j / w);
                let u = (jx as f32 + 0.5) / w as f32;
                let v = (jy as f32 + 0.5) / h_rows as f32;
                let wn = warp_noise.fbm_map(u, v, 14.0, aspect, 3, 2.0, 0.5, wrap);
                let local_hw = hw_m * (0.70 + 0.55 * (wn * 0.5 + 0.5));
                let t = (d * cell_m / local_hw).min(1.0);
                if t >= 1.0 {
                    continue;
                }
                // Smooth cosine trough: zero hard circular cliff cutoff.
                let smooth_t = 0.5 + 0.5 * (t * std::f32::consts::PI).dcos();
                let target = -depth * smooth_t;
                // Blend gently into higher valley flanks instead of binary `< 25 + 40*t`.
                let bank_fade = (1.0 - ((grid.elevation_m[j] - 8.0) / 52.0).clamp(0.0, 1.0)).dpowf(1.5);
                if bank_fade > 0.01 {
                    let blended = grid.elevation_m[j] + (target - grid.elevation_m[j]) * smooth_t * bank_fade;
                    if blended < grid.elevation_m[j] {
                        grid.elevation_m[j] = blended;
                    }
                }
            }
        }
        let head = path[path.len() / 2];
        places.push(Place {
            kind: PlaceKind::Harbour,
            x: head % w,
            y: head / w,
        });
    }
}

/// Raise a sand bar off a low, soft, gently shelving coast, with one inlet: a lagoon.
fn make_lagoons(grid: &mut WorldGrid, cell_m: f32, rng: &mut Rng, places: &mut Vec<Place>) {
    let n = grid.len();
    let w = grid.width;
    let want = ((land_km2(grid, cell_m) / 2500.0).round() as usize).clamp(1, 3);
    if cell_m > 500.0 {
        return; // a lagoon is finer than this grid; fine tiles make them
    }
    let off_cells = 500.0 / cell_m;
    let radius = (4000.0 / cell_m).max(3.0);
    let mut sites: Vec<(f32, usize)> = (0..n)
        .filter(|&i| land(grid, i) && grid.elevation_m[i] < 12.0)
        .filter(|&i| {
            let (x, y) = (i % w, i / w);
            (0..4).any(|k| {
                grid.step(x, y, D4_DX[k], D4_DY[k])
                    .is_some_and(|(nx, ny)| !land(grid, ny * w + nx))
            })
        })
        .map(|i| {
            let (x, y) = (i % w, i / w);
            // Low land behind, shallow sea in front, soft rock: the more, the better.
            let near = disc(grid, x, y, radius);
            let low_land = near
                .iter()
                .filter(|&&(j, _)| land(grid, j) && grid.elevation_m[j] < 15.0)
                .count() as f32;
            let shallow = near
                .iter()
                .filter(|&&(j, _)| !land(grid, j) && grid.elevation_m[j] > -12.0)
                .count() as f32;
            let soft = Rock::from_u8(grid.rock[i]).erodibility();
            (low_land.min(shallow) * soft, i)
        })
        .collect();
    sites.sort_by(|a, b| b.0.total_cmp(&a.0));
    let spacing = (12_000.0 / cell_m).max(radius * 2.0);
    let mut made = 0;
    for &(score, site) in &sites {
        if made >= want || score <= 0.0 {
            break;
        }
        let (sx, sy) = (site % w, site / w);
        if !far_from(grid, places, sx, sy, spacing) {
            continue;
        }
        // Fit the local coastline as a line: its direction (principal axis of the coastal
        // cells) and the seaward normal. The bar runs parallel to it, bowed a little seaward,
        // so it is one clean curve whatever the coast's small wiggles.
        let area = disc(grid, sx, sy, radius);
        let rel = |j: usize| {
            (
                grid.delta_x(sx as f32, (j % w) as f32),
                grid.delta_y(sy as f32, (j / w) as f32),
            )
        };
        let coast_cells: Vec<(f32, f32)> = area
            .iter()
            .filter(|&&(j, _)| land(grid, j) && to_land_sea_adjacent(grid, j))
            .map(|&(j, _)| rel(j))
            .collect();
        if coast_cells.len() < 3 {
            continue;
        }
        let k = coast_cells.len() as f32;
        let (mx, my) = coast_cells.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0 / k, s.1 + p.1 / k));
        let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
        for &(x, y) in &coast_cells {
            sxx += (x - mx) * (x - mx);
            sxy += (x - mx) * (y - my);
            syy += (y - my) * (y - my);
        }
        let theta = 0.5 * (2.0 * sxy).datan2(sxx - syy);
        let t = (theta.dcos(), theta.dsin());
        let mut nrm = (-t.1, t.0);
        let (mut ox, mut oy) = (0.0, 0.0);
        for &(j, _) in &area {
            if !land(grid, j) {
                let (x, y) = rel(j);
                ox += x - mx;
                oy += y - my;
            }
        }
        if ox * nrm.0 + oy * nrm.1 < 0.0 {
            nrm = (-nrm.0, -nrm.1);
        }
        let half_len = radius * 0.85;
        let inlet_at = rng.range_f32(-0.5, 0.5) * half_len;
        // A second, smaller break so the bar reads as barrier islands, not a wall.
        let gap2 = rng.range_f32(-0.8, 0.8) * half_len;
        let inlet_w = (200.0 / cell_m).max(0.8);
        let bar_half = (140.0 / cell_m).max(0.9);
        let rels: Vec<(usize, f32, f32)> = area
            .iter()
            .map(|&(j, _)| {
                let (x, y) = rel(j);
                (j, x, y)
            })
            .collect();
        let bar_noise = GradientNoise::new(rng.derive_seed(17));
        let h_rows = grid.height;
        let aspect = w as f32 / h_rows as f32;
        let wrap = grid.wrap();
        for (j, x, y) in rels {
            if land(grid, j) {
                continue;
            }
            let (x, y) = (x - mx, y - my);
            let along = x * t.0 + y * t.1;
            let out = x * nrm.0 + y * nrm.1;
            if along.abs() > half_len {
                continue;
            }
            let u = ((j % w) as f32 + 0.5) / w as f32;
            let v = ((j / w) as f32 + 0.5) / h_rows as f32;
            let wn = bar_noise.fbm_map(u, v, 18.0, aspect, 3, 2.0, 0.5, wrap);
            let wn2 = bar_noise.fbm_map(u + 0.41, v + 0.19, 36.0, aspect, 2, 2.0, 0.5, wrap);
            let s = along / half_len;
            // Organic wave-curved barrier island line (never a dead-straight parabola).
            let bar = off_cells * (0.72 + 0.55 * (1.0 - s * s)) + wn * 1.85 + wn2 * 0.65;
            let local_half = bar_half * (0.75 + 0.55 * (wn2 * 0.5 + 0.5));
            let d_bar = (out - bar).abs();
            // Soft cosine gap taper at inlets instead of hard rectangular cutouts.
            let g1 = ((along - inlet_at).abs() / (inlet_w * 1.35)).clamp(0.0, 1.0);
            let g2 = ((along - gap2).abs() / (inlet_w * 0.9)).clamp(0.0, 1.0);
            let inlet_keep = (g1 * g1 * (3.0 - 2.0 * g1)).min(g2 * g2 * (3.0 - 2.0 * g2));
            let end_taper = (1.0 - s * s).max(0.0).sqrt();
            if out < bar - local_half {
                let calm_floor = -1.6 - 0.8 * (wn * 0.5 + 0.5);
                grid.elevation_m[j] = grid.elevation_m[j].max(calm_floor);
            } else if d_bar <= local_half * 1.4 && inlet_keep > 0.05 {
                let prof = 1.0 - (d_bar / (local_half * 1.4)).clamp(0.0, 1.0);
                let crest = (prof * prof) * (1.2 + 0.9 * end_taper) * inlet_keep;
                if crest > 0.35 {
                    grid.elevation_m[j] = grid.elevation_m[j].max(crest * 1.4 - 0.35);
                }
            }
        }
        places.push(Place {
            kind: PlaceKind::Lagoon,
            x: sx,
            y: sy,
        });
        made += 1;
    }
}

/// Carry a ridge that runs into the sea on as a chain of shrinking islands.
fn make_archipelagos(grid: &mut WorldGrid, cell_m: f32, rng: &mut Rng, places: &mut Vec<Place>) {
    let n = grid.len();
    let w = grid.width;
    let want = ((land_km2(grid, cell_m) / 4000.0).round() as usize).clamp(1, 2);
    let to_land = distance_from(grid, |i| land(grid, i));
    // Headlands: high coastal ground with open shelf beyond. The chain heads from the high
    // ground behind out to sea.
    let look = (2000.0 / cell_m).max(2.0);
    let mut sites: Vec<(f32, usize, f32, f32)> = Vec::new();
    for i in 0..n {
        if !land(grid, i) || grid.elevation_m[i] < 20.0 {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let coast = (0..4).any(|k| {
            grid.step(x, y, D4_DX[k], D4_DY[k])
                .is_some_and(|(nx, ny)| !land(grid, ny * w + nx))
        });
        if !coast {
            continue;
        }
        // Seaward direction: mean offset to sea cells nearby.
        let (mut sx, mut sy, mut c) = (0.0, 0.0, 0.0);
        for (j, _) in disc(grid, x, y, look) {
            if !land(grid, j) {
                sx += grid.delta_x(x as f32, (j % w) as f32);
                sy += grid.delta_y(y as f32, (j / w) as f32);
                c += 1.0;
            }
        }
        if c < 1.0 {
            continue;
        }
        let l = (sx * sx + sy * sy).sqrt().max(1e-3);
        sites.push((grid.elevation_m[i] * (l / c), i, sx / l, sy / l));
    }
    sites.sort_by(|a, b| b.0.total_cmp(&a.0));
    let spacing = (20_000.0 / cell_m).max(8.0);
    let mut made = 0;
    for &(_, site, dx0, dy0) in &sites {
        if made >= want {
            break;
        }
        let (sx, sy) = (site % w, site / w);
        if !far_from(grid, places, sx, sy, spacing) {
            continue;
        }
        let count = rng.range_usize(4, 9);
        let step_m = rng.range_f32(1800.0, 3200.0);
        let mut r_m = rng.range_f32(700.0, 1300.0);
        let mut peak = rng.range_f32(40.0, 110.0);
        let (mut px, mut py) = (sx as f32, sy as f32);
        let mut heading = dy0.datan2(dx0);
        let mut placed = 0;
        for k in 0..count {
            heading += rng.range_f32(-0.3, 0.3);
            // Uneven spacing and size: chains bunch and thin out.
            let s = step_m / cell_m * rng.range_f32(0.6, 1.4) * if k == 0 { 0.8 } else { 1.0 };
            px += heading.dcos() * s;
            py += heading.dsin() * s;
            // On a bounded map the chain ends at the frame.
            let margin = 0.06;
            let (fw, fh) = (w as f32, grid.height as f32);
            if (!grid.wrap_x && (px < fw * margin || px > fw * (1.0 - margin)))
                || (!grid.wrap_y && (py < fh * margin || py > fh * (1.0 - margin)))
            {
                break;
            }
            let (cx, cy) = (px.round().rem_euclid(fw) as usize, py.round().rem_euclid(fh) as usize);
            let ci = cy * w + cx;
            // Stay on the shelf, off other land.
            if land(grid, ci) || to_land[ci] * cell_m > 15_000.0 {
                break;
            }
            let size = rng.range_f32(0.6, 1.3);
            // The main island, long along the chain, plus a few islets beside it.
            let mut bits = vec![(px, py, r_m * size, peak * size, 1.8_f32)];
            for _ in 0..rng.range_usize(0, 4) {
                let a = rng.range_f32(0.0, std::f32::consts::TAU);
                let d = r_m * size * rng.range_f32(1.2, 2.2) / cell_m;
                bits.push((px + a.dcos() * d, py + a.dsin() * d, r_m * size * rng.range_f32(0.2, 0.4), peak * 0.3, 1.2));
            }
            for (bx, by, rr_m, pk, stretch) in bits {
                let (bxi, byi) = (
                    bx.round().rem_euclid(w as f32) as usize,
                    by.round().rem_euclid(grid.height as f32) as usize,
                );
                let r = (rr_m / cell_m).max(1.55);
                let wob = rng.range_f32(0.0, 100.0);
                let (ca, sa) = (heading.dcos(), heading.dsin());
                for (j, _) in disc(grid, bxi, byi, r * stretch * 2.2) {
                    let dx = grid.delta_x(bx, (j % w) as f32);
                    let dy = grid.delta_y(by, (j / w) as f32);
                    // Elongated along the chain.
                    let al = (dx * ca + dy * sa) / stretch;
                    let ac = -dx * sa + dy * ca;
                    let d = (al * al + ac * ac).sqrt();
                    let ang = ac.datan2(al);
                    let edge = r * (1.0 + 0.22 * (ang * 3.0 + wob).dsin() + 0.1 * (ang * 7.0 + wob * 1.7).dsin());
                    let t = d / edge;
                    // Low shores on a shallow bank: a broad rise to a modest summit.
                    let z = if t < 1.0 {
                        pk * (1.0 - t * t).powi(2) - 2.0
                    } else {
                        // A shallow bank that blends back into the sea floor around it.
                        let f = ((t - 1.0) / 1.2).clamp(0.0, 1.0);
                        let f = f * f * (3.0 - 2.0 * f);
                        -2.0 * (1.0 - f) + grid.elevation_m[j] * f
                    };
                    if z > grid.elevation_m[j] {
                        grid.elevation_m[j] = z;
                    }
                }
            }
            placed += 1;
            r_m *= 0.85;
            peak *= 0.88;
        }
        if placed >= 2 {
            places.push(Place {
                kind: PlaceKind::Archipelago,
                x: sx,
                y: sy,
            });
            made += 1;
        }
    }
}

fn to_land_sea_adjacent(grid: &WorldGrid, i: usize) -> bool {
    let w = grid.width;
    let (x, y) = (i % w, i / w);
    (0..4).any(|k| {
        grid.step(x, y, D4_DX[k], D4_DY[k])
            .is_some_and(|(nx, ny)| !land(grid, ny * w + nx))
    })
}

/// Each shore gets a profile from its rock, exposure and the height of the land behind:
/// hard, exposed, high shores stand as cliffs dropping into deep water; soft, low, sheltered
/// ones get a beach that shelves gently. Without this every shore is the same gentle ramp.
fn shape_shores(grid: &mut WorldGrid, cell_m: f32) -> Vec<f32> {
    let n = grid.len();
    let w = grid.width;
    let outlet: Vec<bool> = (0..n).map(|i| !land(grid, i)).collect();
    let sea_dist = distance_from(grid, |i| !land(grid, i));
    let dr = landforms::route(grid, &grid.elevation_m, &outlet);
    // Rivers keep their mouths: never raise a cell that drains a real catchment.
    let stream_area = ((2e6 / (cell_m * cell_m)) as u32).max(3);
    let behind = (300.0 / cell_m).clamp(1.0, 3.0) as i32;
    let src = grid.elevation_m.clone();
    let mut cliff_of = vec![-1.0_f32; n];
    for i in 0..n {
        if !land(grid, i) || !to_land_sea_adjacent(grid, i) {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let mut rise = src[i];
        for dy in -behind..=behind {
            for dx in -behind..=behind {
                if let Some((nx, ny)) = grid.step(x, y, dx, dy) {
                    rise = rise.max(src[ny * w + nx]);
                }
            }
        }
        // Maximum height of immediate inland neighbours (`sea_dist > sea_dist[i]`): a wave-cut
        // sea cliff exposes the face of the land behind it, never raising a freestanding coastal
        // parapet wall higher than the ground immediately inland (which trapped circular crater
        // ponds and coast-parallel trenches behind headlands!).
        let di = sea_dist[i];
        let mut inland_max = src[i];
        for k in 0..8 {
            if let Some((nx, ny)) = grid.step(x, y, D8_DX[k], D8_DY[k]) {
                let ni = ny * w + nx;
                if land(grid, ni) && sea_dist[ni] > di + 0.2 {
                    inland_max = inland_max.max(src[ni]);
                }
            }
        }
        let rock = Rock::from_u8(grid.rock[i]);
        let hold = smooth01(0.5, 1.4, rock.critical_slope());
        let e = exposure(grid, i, cell_m);
        let cliff = hold * smooth01(0.15, 0.5, e) * smooth01(12.0, 60.0, rise);
        cliff_of[i] = cliff;
        if cliff > 0.25 && dr.area[i] < stream_area {
            // Cliff top: rises steeply from the sea up toward (never above) the land behind it.
            let top = (rise * (0.45 + 0.4 * cliff)).min(inland_max * 0.96);
            if top > grid.elevation_m[i] {
                grid.elevation_m[i] = top;
            }
        } else if cliff < 0.16 && dr.area[i] < stream_area {
            // Soft, low, sheltered shore: shelve gently toward sea level as a walkable beach.
            let beach_t = 1.0 - smooth01(0.02, 0.16, cliff);
            let cur = grid.elevation_m[i];
            let target = grid.sea_level_m + (1.0 + 0.07 * (rise - grid.sea_level_m).max(0.0)).min(3.2);
            if cur > target {
                grid.elevation_m[i] = (cur + (target - cur) * (0.78 * beach_t)).max(grid.sea_level_m + 0.45);
            }
        }
    }
    cliff_of
}

fn smooth01(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
