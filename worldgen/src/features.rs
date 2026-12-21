//! Feature recognition and strategic graph compilation:
//! extracts harbours, river mouths, straits, mountain passes, inland hubs, sea zones,
//! pruned A* routes (with exact pixel polylines), candidate canal isthmuses, and
//! multi-era fair starting sites.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet, VecDeque};
use std::f32::consts::TAU;

use crate::grid::{D4_DX, D4_DY, D8_DIST, D8_DX, D8_DY, WorldGrid};
use crate::types::{
    CandidateCanal, Place, PlaceKind, ResourceSummary, Route, RouteKind, StartSite,
    ValidationReport, WorldParams, cell_flags, resource_bits,
};
use crate::fmath::DetMath;

#[derive(Debug, Clone)]
pub struct ExtractedWorld {
    pub places: Vec<Place>,
    pub routes: Vec<Route>,
    pub candidate_canals: Vec<CandidateCanal>,
    pub starts: Vec<StartSite>,
    pub validation: ValidationReport,
}

#[derive(Debug, Clone, Copy)]
struct CostNode {
    cost: f32,
    idx: usize,
}

impl PartialEq for CostNode {
    fn eq(&self, other: &Self) -> bool {
        self.cost.to_bits() == other.cost.to_bits() && self.idx == other.idx
    }
}
impl Eq for CostNode {}
impl PartialOrd for CostNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for CostNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.idx.cmp(&self.idx))
    }
}

/// Compile features, graph edges, candidate canals, and start fairness from a finished grid.
pub fn extract_features(
    grid: &mut WorldGrid,
    params: &WorldParams,
    attempt: u32,
) -> ExtractedWorld {
    let mut places: Vec<Place> = Vec::new();
    let mut next_id = 0u32;

    // 1. Harbours & River Mouths.
    let mut harbour_candidates: Vec<(f32, usize, bool)> = Vec::new();
    let w = grid.width;

    for y in margin_rows(grid, 6) {
        for x in 0..w {
            let i = y * w + x;
            if (grid.flags[i] & cell_flags::IS_COAST) == 0 {
                continue;
            }
            if grid.temperature_c[i] < -1.0 || grid.elevation_m[i] > 280.0 {
                continue;
            }
            let is_estuary = (grid.flags[i] & cell_flags::IS_ESTUARY) != 0;
            let shelter = harbour_shelter_score(grid, x, y);
            let flat_bonus = ((140.0 - grid.slope[i]).max(0.0) / 140.0) * 18.0;
            let estuary_bonus = if is_estuary { 10.0 } else { 0.0 };
            let total = shelter * 62.0 + flat_bonus + estuary_bonus;
            if total >= 34.0 {
                harbour_candidates.push((total, i, is_estuary));
            }
        }
    }
    harbour_candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let min_harbour_dist = (w as f32 / 24.0).max(16.0);
    let max_harbours = 28usize;
    let max_estuaries = 14usize;
    let mut harbour_pts: Vec<(usize, usize)> = Vec::new();
    let mut estuary_count = 0usize;
    for (score, i, is_estuary) in harbour_candidates {
        if harbour_pts.len() >= max_harbours {
            break;
        }
        if is_estuary && estuary_count >= max_estuaries {
            continue;
        }
        let (x, y) = grid.coords(i);
        if too_close(grid, x, y, &harbour_pts, min_harbour_dist) {
            continue;
        }
        let basin_id = adjacent_sea_basin(grid, x, y);
        let res = gather_resources(grid, x, y, 11);
        let norm_score = score.clamp(0.0, 100.0).round() as u16;
        let capacity = (2 + (norm_score / 18)).min(10);
        grid.flags[i] |= cell_flags::IS_HARBOUR_SITE;
        harbour_pts.push((x, y));
        if is_estuary {
            estuary_count += 1;
        }
        places.push(Place {
            id: next_id,
            kind: if is_estuary {
                PlaceKind::RiverMouth
            } else {
                PlaceKind::Harbour
            },
            x: x as u16,
            y: y as u16,
            elevation_m: grid.elevation_m[i],
            basin_id,
            capacity,
            score: norm_score,
            resources: res,
        });
        next_id += 1;
    }

    // 2. Straits (water pinch points separating broader water bodies).
    let mut strait_candidates: Vec<(f32, usize)> = Vec::new();
    for y in margin_rows(grid, 8) {
        for x in 0..w {
            let i = y * w + x;
            if grid.is_land(i) || grid.bathymetry_m[i] <= 0.0 || grid.temperature_c[i] < -1.5 {
                continue;
            }
            if let Some(score) = strait_score(grid, x, y) {
                strait_candidates.push((score, i));
            }
        }
    }
    strait_candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut strait_pts: Vec<(usize, usize)> = Vec::new();
    let min_strait_dist = (w as f32 / 18.0).max(20.0);
    for (score, i) in strait_candidates {
        if strait_pts.len() >= 10 {
            break;
        }
        let (x, y) = grid.coords(i);
        if too_close(grid, x, y, &strait_pts, min_strait_dist) {
            continue;
        }
        grid.flags[i] |= cell_flags::IS_STRAIT;
        strait_pts.push((x, y));
        places.push(Place {
            id: next_id,
            kind: PlaceKind::Strait,
            x: x as u16,
            y: y as u16,
            elevation_m: grid.elevation_m[i],
            basin_id: grid.basin_id[i],
            capacity: 6,
            score: score.clamp(0.0, 100.0).round() as u16,
            resources: gather_resources(grid, x, y, 8),
        });
        next_id += 1;
    }

    // 3. Mountain passes (saddle points between lowland flanks).
    let mut pass_candidates: Vec<(f32, usize)> = Vec::new();
    for y in margin_rows(grid, 8) {
        for x in 0..w {
            let i = y * w + x;
            if !grid.is_land(i) || grid.elevation_m[i] < 450.0 || grid.elevation_m[i] > 2400.0 {
                continue;
            }
            if let Some(score) = pass_score(grid, x, y) {
                pass_candidates.push((score, i));
            }
        }
    }
    pass_candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut pass_pts: Vec<(usize, usize)> = Vec::new();
    let min_pass_dist = (w as f32 / 18.0).max(22.0);
    for (score, i) in pass_candidates {
        if pass_pts.len() >= 12 {
            break;
        }
        let (x, y) = grid.coords(i);
        if too_close(grid, x, y, &pass_pts, min_pass_dist) {
            continue;
        }
        grid.flags[i] |= cell_flags::IS_PASS;
        pass_pts.push((x, y));
        places.push(Place {
            id: next_id,
            kind: PlaceKind::Pass,
            x: x as u16,
            y: y as u16,
            elevation_m: grid.elevation_m[i],
            basin_id: 0,
            capacity: 3,
            score: score.clamp(0.0, 100.0).round() as u16,
            resources: gather_resources(grid, x, y, 9),
        });
        next_id += 1;
    }

    // 4. Inland hubs (fertile plains, river valleys, resource pockets far from coasts).
    let mut existing_land: Vec<(usize, usize)> = places
        .iter()
        .filter(|p| p.kind != PlaceKind::Strait)
        .map(|p| (p.x as usize, p.y as usize))
        .collect();
    let mut inland_candidates: Vec<(f32, usize)> = Vec::new();
    for y in margin_rows(grid, 8) {
        for x in 0..w {
            let i = y * w + x;
            if !grid.is_land(i) || grid.bathymetry_m[i] > 0.0 || grid.elevation_m[i] > 1400.0 {
                continue;
            }
            if grid.temperature_c[i] < 0.0 {
                continue;
            }
            let r = grid.resource_mask[i];
            let mut val = 0.0_f32;
            if (r & resource_bits::FOOD) != 0 {
                val += 18.0;
            }
            if (r & resource_bits::TIMBER) != 0 {
                val += 10.0;
            }
            if (r & resource_bits::IRON) != 0 {
                val += 16.0;
            }
            if (r & resource_bits::COAL) != 0 {
                val += 14.0;
            }
            if (r & resource_bits::OIL) != 0 {
                val += 14.0;
            }
            if (grid.flags[i] & cell_flags::IS_RIVER) != 0 {
                val += 20.0 + (grid.flow_accum[i] as f32).dln().min(8.0) * 2.5;
            }
            if val >= 28.0 {
                inland_candidates.push((val, i));
            }
        }
    }
    inland_candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let min_inland_dist = (w as f32 / 19.0).max(20.0);
    let mut inland_added = 0usize;
    for (score, i) in inland_candidates {
        if inland_added >= 18 {
            break;
        }
        let (x, y) = grid.coords(i);
        if too_close(grid, x, y, &existing_land, min_inland_dist) {
            continue;
        }
        existing_land.push((x, y));
        inland_added += 1;
        places.push(Place {
            id: next_id,
            kind: PlaceKind::InlandHub,
            x: x as u16,
            y: y as u16,
            elevation_m: grid.elevation_m[i],
            basin_id: 0,
            capacity: 4,
            score: score.clamp(0.0, 100.0).round() as u16,
            resources: gather_resources(grid, x, y, 10),
        });
        next_id += 1;
    }

    // 5. Open sea zone anchors for readable ocean lanes.
    let mut sea_pts: Vec<(usize, usize)> = strait_pts.clone();
    let min_sea_dist = (w as f32 / 9.0).max(40.0);
    for y in margin_rows(grid, 20).step_by(12) {
        for x in (16..w.saturating_sub(16)).step_by(16) {
            let i = y * w + x;
            if grid.is_land(i) || grid.temperature_c[i] < -1.0 || grid.bathymetry_m[i] < 180.0 {
                continue;
            }
            if too_close(grid, x, y, &sea_pts, min_sea_dist) {
                continue;
            }
            if too_close(grid, x, y, &harbour_pts, 18.0) {
                continue;
            }
            if sea_pts.len() >= 22 {
                break;
            }
            sea_pts.push((x, y));
            places.push(Place {
                id: next_id,
                kind: PlaceKind::SeaZone,
                x: x as u16,
                y: y as u16,
                elevation_m: grid.elevation_m[i],
                basin_id: grid.basin_id[i],
                capacity: 12,
                score: 50,
                resources: ResourceSummary::default(),
            });
            next_id += 1;
        }
    }

    // 6. Build strategic routes (land, sea, river) with real pixel polylines.
    let routes = build_routes(grid, &places);

    // 7. Recognize candidate canal corridors (narrow low isthmuses).
    let candidate_canals = detect_candidate_canals(grid);

    // 8. Pick starting sites & run ADR 0019 fairness/connectivity validation.
    let (starts, validation) = select_and_validate_starts(grid, params, &places, &routes, attempt);

    ExtractedWorld {
        places,
        routes,
        candidate_canals,
        starts,
        validation,
    }
}

fn too_close(grid: &WorldGrid, x: usize, y: usize, pts: &[(usize, usize)], min_dist: f32) -> bool {
    let md2 = min_dist * min_dist;
    pts.iter()
        .any(|&(px, py)| grid.dist_sq(x as f32, y as f32, px as f32, py as f32) < md2)
}

fn adjacent_sea_basin(grid: &WorldGrid, x: usize, y: usize) -> u32 {
    for d in 0..8 {
        if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
            let ni = ny * grid.width + nx;
            if !grid.is_land(ni) && grid.basin_id[ni] != 0 {
                return grid.basin_id[ni];
            }
        }
    }
    0
}

/// Measure coastal shelter in [0, 1] by casting 16 rays and checking nearby land shielding.
fn harbour_shelter_score(grid: &WorldGrid, x: usize, y: usize) -> f32 {
    let mut land_hits = 0.0_f32;
    let mut sea_exit = false;
    let rays = 16usize;
    for r in 0..rays {
        let ang = (r as f32 / rays as f32) * TAU;
        let dx = ang.dcos();
        let dy = ang.dsin();
        let mut hit = false;
        for dist in 2..=10 {
            let sx = (x as f32 + dx * dist as f32).round() as i32;
            let sy = (y as f32 + dy * dist as f32).round() as i32;
            let sy = if grid.wrap_y {
                sy.rem_euclid(grid.height as i32)
            } else if sy < 0 || sy >= grid.height as i32 {
                break;
            } else {
                sy
            };
            let wx = if grid.wrap_x {
                sx.rem_euclid(grid.width as i32)
            } else if sx < 0 || sx >= grid.width as i32 {
                break;
            } else {
                sx
            };
            let si = sy as usize * grid.width + wx as usize;
            if grid.is_land(si) {
                hit = true;
                land_hits += if dist <= 5 { 1.0 } else { 0.65 };
                break;
            }
        }
        if !hit {
            sea_exit = true;
        }
    }
    if !sea_exit {
        return 0.0; // Enclosed puddle — not a useful harbour.
    }
    // Ideal harbour is sheltered ~55%-82% around, with an open channel out.
    let frac = land_hits / rays as f32;
    if frac < 0.25 {
        frac * 0.9
    } else if frac <= 0.85 {
        0.55 + ((frac - 0.25) / 0.60) * 0.45
    } else {
        (1.0 - (frac - 0.85) * 2.5).max(0.25)
    }
}

/// Detect narrow water channels pinched between two opposite shores.
fn strait_score(grid: &WorldGrid, x: usize, y: usize) -> Option<f32> {
    let axes = [
        (1.0_f32, 0.0_f32),
        (0.0, 1.0),
        (0.707, 0.707),
        (0.707, -0.707),
    ];
    let mut best: Option<f32> = None;

    for &(ax, ay) in &axes {
        let mut d_pos = 0usize;
        let mut d_neg = 0usize;
        for step in 1..=9 {
            if d_pos == 0 && hits_land(grid, x, y, ax * step as f32, ay * step as f32) {
                d_pos = step;
            }
            if d_neg == 0 && hits_land(grid, x, y, -ax * step as f32, -ay * step as f32) {
                d_neg = step;
            }
        }
        if d_pos == 0 || d_neg == 0 || d_pos + d_neg > 11 || d_pos + d_neg < 3 {
            continue;
        }
        // Check perpendicular axis stays open water for meaningful stretch!
        let (px, py) = (-ay, ax);
        let mut open_p = 0usize;
        let mut open_n = 0usize;
        for step in 1..=14 {
            if !hits_land(grid, x, y, px * step as f32, py * step as f32) {
                open_p = step;
            } else {
                break;
            }
        }
        for step in 1..=14 {
            if !hits_land(grid, x, y, -px * step as f32, -py * step as f32) {
                open_n = step;
            } else {
                break;
            }
        }
        if open_p >= 9 && open_n >= 9 {
            let width = (d_pos + d_neg) as f32;
            let s = (100.0 - width * 6.5).clamp(25.0, 98.0);
            if best.is_none_or(|b| s > b) {
                best = Some(s);
            }
        }
    }
    best
}

/// Detect mountain saddle passes (higher ridges on opposite sides, lower valleys perpendicular).
fn pass_score(grid: &WorldGrid, x: usize, y: usize) -> Option<f32> {
    let e0 = grid.elevation_m[y * grid.width + x];
    let axes = [
        (1.0_f32, 0.0_f32),
        (0.0, 1.0),
        (0.707, 0.707),
        (0.707, -0.707),
    ];
    let mut best: Option<f32> = None;

    for &(ax, ay) in &axes {
        let h_p = sample_offset_elev(grid, x, y, ax * 7.0, ay * 7.0)?;
        let h_n = sample_offset_elev(grid, x, y, -ax * 7.0, -ay * 7.0)?;
        let (px, py) = (-ay, ax);
        let v_p = sample_offset_elev(grid, x, y, px * 9.0, py * 9.0)?;
        let v_n = sample_offset_elev(grid, x, y, -px * 9.0, -py * 9.0)?;

        let ridge_rise = (h_p.min(h_n)) - e0;
        let valley_drop = e0 - (v_p.max(v_n));
        if ridge_rise > 260.0 && valley_drop > 140.0 {
            let s = ((ridge_rise + valley_drop) / 18.0).clamp(25.0, 98.0);
            if best.is_none_or(|b| s > b) {
                best = Some(s);
            }
        }
    }
    best
}

fn hits_land(grid: &WorldGrid, x: usize, y: usize, dx: f32, dy: f32) -> bool {
    let sx = (x as f32 + dx).round() as i32;
    let sy = (y as f32 + dy).round() as i32;
    let sy = if grid.wrap_y {
        sy.rem_euclid(grid.height as i32)
    } else if sy < 0 || sy >= grid.height as i32 {
        return false;
    } else {
        sy
    };
    let wx = if grid.wrap_x {
        sx.rem_euclid(grid.width as i32)
    } else if sx < 0 || sx >= grid.width as i32 {
        return false;
    } else {
        sx
    };
    grid.is_land(sy as usize * grid.width + wx as usize)
}

fn sample_offset_elev(grid: &WorldGrid, x: usize, y: usize, dx: f32, dy: f32) -> Option<f32> {
    let sx = (x as f32 + dx).round() as i32;
    let sy = (y as f32 + dy).round() as i32;
    let sy = if grid.wrap_y {
        sy.rem_euclid(grid.height as i32)
    } else if sy < 0 || sy >= grid.height as i32 {
        return None;
    } else {
        sy
    };
    let wx = if grid.wrap_x {
        sx.rem_euclid(grid.width as i32)
    } else if sx < 0 || sx >= grid.width as i32 {
        return None;
    } else {
        sx
    };
    Some(grid.elevation_m[sy as usize * grid.width + wx as usize])
}

fn gather_resources(grid: &WorldGrid, cx: usize, cy: usize, radius: i32) -> ResourceSummary {
    let mut res = ResourceSummary::default();
    let r2 = radius * radius;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > r2 {
                continue;
            }
            if let Some((nx, ny)) = grid.step(cx, cy, dx, dy) {
                let m = grid.resource_mask[ny * grid.width + nx];
                if (m & resource_bits::FOOD) != 0 {
                    res.food = res.food.saturating_add(1);
                }
                if (m & resource_bits::TIMBER) != 0 {
                    res.timber = res.timber.saturating_add(1);
                }
                if (m & resource_bits::STONE) != 0 {
                    res.stone = res.stone.saturating_add(1);
                }
                if (m & resource_bits::IRON) != 0 {
                    res.iron = res.iron.saturating_add(1);
                }
                if (m & resource_bits::COAL) != 0 {
                    res.coal = res.coal.saturating_add(1);
                }
                if (m & resource_bits::OIL) != 0 {
                    res.oil = res.oil.saturating_add(1);
                }
            }
        }
    }
    res
}

fn build_routes(grid: &WorldGrid, places: &[Place]) -> Vec<Route> {
    let mut routes: Vec<Route> = Vec::new();
    let mut seen_pairs: HashSet<(u32, u32)> = HashSet::new();
    let mut next_route_id = 0u32;

    let land_indices: Vec<usize> = places
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind != PlaceKind::SeaZone && p.kind != PlaceKind::Strait)
        .map(|(i, _)| i)
        .collect();

    let sea_indices: Vec<usize> = places
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            matches!(
                p.kind,
                PlaceKind::Harbour | PlaceKind::RiverMouth | PlaceKind::Strait | PlaceKind::SeaZone
            )
        })
        .map(|(i, _)| i)
        .collect();

    // Land roads & mountain passes: link each land place to up to 2 nearest reachable neighbors
    // so the network stays clean and strategic rather than turning into a hairball.
    for &ia in &land_indices {
        let pa = &places[ia];
        let mut neighbors: Vec<(f32, usize)> = land_indices
            .iter()
            .copied()
            .filter(|&ib| ib != ia)
            .map(|ib| {
                let pb = &places[ib];
                (
                    grid.dist_sq(pa.x as f32, pa.y as f32, pb.x as f32, pb.y as f32)
                        .sqrt(),
                    ib,
                )
            })
            .filter(|&(d, _)| d < 105.0)
            .collect();
        neighbors.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        let mut linked = 0usize;
        for (_, ib) in neighbors {
            if linked >= 2 {
                break;
            }
            let pb = &places[ib];
            let pair = (pa.id.min(pb.id), pa.id.max(pb.id));
            if seen_pairs.contains(&pair) {
                continue;
            }
            if let Some((path, cost, max_e, river_frac)) = astar_route(
                grid,
                pa.x as usize,
                pa.y as usize,
                pb.x as usize,
                pb.y as usize,
                true,
            ) {
                let euclid = grid
                    .dist_sq(pa.x as f32, pa.y as f32, pb.x as f32, pb.y as f32)
                    .sqrt()
                    .max(1.0);
                if (path.len() as f32) / euclid > 2.4 {
                    continue; // Avoid wildly winding detours around huge bays.
                }
                let kind = if river_frac > 0.45 {
                    RouteKind::River
                } else if max_e > 1350.0 || pa.kind == PlaceKind::Pass || pb.kind == PlaceKind::Pass
                {
                    RouteKind::MountainPass
                } else {
                    RouteKind::LandRoad
                };
                let seasonal = path.iter().any(|&[px, py]| {
                    (grid.flags[py as usize * grid.width + px as usize] & cell_flags::SEASONAL_ICE)
                        != 0
                });
                let length = ((cost / 18.0).max(1.0)).min(u16::MAX as f32).round() as u16;
                let (capacity, risk) = match kind {
                    RouteKind::River => (5, 10),
                    RouteKind::MountainPass => (2, 42),
                    _ => (4, 18),
                };
                seen_pairs.insert(pair);
                routes.push(Route {
                    id: next_route_id,
                    kind,
                    a: pa.id,
                    b: pb.id,
                    length,
                    capacity,
                    risk,
                    seasonal_closure: seasonal,
                    build_cost: (cost * 2.0).round() as u32,
                    max_elevation_m: max_e,
                    path,
                });
                next_route_id += 1;
                linked += 1;
            }
        }
    }

    // Sea lanes & coastal routes: link water-capable nodes within the same basin.
    for &ia in &sea_indices {
        let pa = &places[ia];
        let mut neighbors: Vec<(f32, usize)> = sea_indices
            .iter()
            .copied()
            .filter(|&ib| ib != ia && (places[ib].basin_id == pa.basin_id || pa.basin_id == 0))
            .map(|ib| {
                let pb = &places[ib];
                (
                    grid.dist_sq(pa.x as f32, pa.y as f32, pb.x as f32, pb.y as f32)
                        .sqrt(),
                    ib,
                )
            })
            .filter(|&(d, _)| d < 145.0)
            .collect();
        neighbors.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        let mut linked = 0usize;
        for (_, ib) in neighbors {
            if linked >= 3 {
                break;
            }
            let pb = &places[ib];
            let pair = (pa.id.min(pb.id), pa.id.max(pb.id));
            if seen_pairs.contains(&pair) {
                continue;
            }
            let (Some((sx, sy)), Some((ex, ey))) = (
                nearest_water(grid, pa.x as usize, pa.y as usize),
                nearest_water(grid, pb.x as usize, pb.y as usize),
            ) else {
                continue;
            };
            if let Some((path, cost, _, coastal_frac)) = astar_route(grid, sx, sy, ex, ey, false) {
                let euclid = grid
                    .dist_sq(sx as f32, sy as f32, ex as f32, ey as f32)
                    .sqrt()
                    .max(1.0);
                if (path.len() as f32) / euclid > 2.2 {
                    continue;
                }
                let kind = if coastal_frac > 0.55 {
                    RouteKind::CoastalLane
                } else {
                    RouteKind::SeaLane
                };
                let seasonal = path.iter().any(|&[px, py]| {
                    (grid.flags[py as usize * grid.width + px as usize] & cell_flags::SEASONAL_ICE)
                        != 0
                });
                let length = ((cost / 16.0).max(1.0)).min(u16::MAX as f32).round() as u16;
                let (capacity, risk) = match kind {
                    RouteKind::CoastalLane => (6, 20),
                    _ => (8, 45),
                };
                seen_pairs.insert(pair);
                routes.push(Route {
                    id: next_route_id,
                    kind,
                    a: pa.id,
                    b: pb.id,
                    length,
                    capacity,
                    risk,
                    seasonal_closure: seasonal,
                    build_cost: 0,
                    max_elevation_m: 0.0,
                    path,
                });
                next_route_id += 1;
                linked += 1;
            }
        }
    }

    routes
}

fn nearest_water(grid: &WorldGrid, x: usize, y: usize) -> Option<(usize, usize)> {
    if !grid.is_land(y * grid.width + x) {
        return Some((x, y));
    }
    for d in 0..8 {
        if let Some((nx, ny)) = grid.step(x, y, D8_DX[d], D8_DY[d]) {
            if !grid.is_land(ny * grid.width + nx) {
                return Some((nx, ny));
            }
        }
    }
    None
}

/// Bounded A* returning `(path, total_cost, max_elevation_m, special_fraction)`.
/// When `is_land` is true, `special_fraction` is fraction of path along rivers.
/// When `is_land` is false, `special_fraction` is fraction of path along coastal shelf.
fn astar_route(
    grid: &WorldGrid,
    sx: usize,
    sy: usize,
    ex: usize,
    ey: usize,
    is_land: bool,
) -> Option<(Vec<[u16; 2]>, f32, f32, f32)> {
    let w = grid.width;
    let n = grid.len();
    let start = sy * w + sx;
    let goal = ey * w + ex;
    if start == goal {
        return Some((
            vec![[sx as u16, sy as u16]],
            0.0,
            grid.elevation_m[start],
            0.0,
        ));
    }

    let mut g_score = vec![f32::INFINITY; n];
    let mut came_from = vec![u32::MAX; n];
    let mut heap = BinaryHeap::new();
    g_score[start] = 0.0;
    heap.push(CostNode {
        cost: grid
            .dist_sq(sx as f32, sy as f32, ex as f32, ey as f32)
            .sqrt(),
        idx: start,
    });

    let mut expanded = 0usize;
    let max_expand = 14_000usize;
    while let Some(node) = heap.pop() {
        let cur = node.idx;
        if cur == goal {
            let mut path = Vec::new();
            let mut max_e = f32::NEG_INFINITY;
            let mut special = 0u32;
            let mut trace = cur;
            while trace != u32::MAX as usize {
                let (px, py) = grid.coords(trace);
                path.push([px as u16, py as u16]);
                max_e = max_e.max(grid.elevation_m[trace]);
                if is_land {
                    if (grid.flags[trace] & cell_flags::IS_RIVER) != 0 {
                        special += 1;
                    }
                } else if grid.bathymetry_m[trace] < 260.0 {
                    special += 1;
                }
                if came_from[trace] == u32::MAX {
                    break;
                }
                trace = came_from[trace] as usize;
            }
            path.reverse();
            let frac = special as f32 / path.len().max(1) as f32;
            return Some((path, g_score[goal], max_e, frac));
        }
        expanded += 1;
        if expanded > max_expand {
            return None;
        }
        let (cx, cy) = grid.coords(cur);
        for d in 0..8 {
            let Some((nx, ny)) = grid.step(cx, cy, D8_DX[d], D8_DY[d]) else {
                continue;
            };
            let ni = ny * w + nx;
            let step_cost = if is_land {
                if !grid.is_land(ni) {
                    continue;
                }
                let e = grid.elevation_m[ni];
                if e > 2650.0 {
                    continue;
                }
                let slope_pen = (grid.slope[ni] / 120.0).powi(2) * 1.4;
                let river_disc = if (grid.flags[ni] & cell_flags::IS_RIVER) != 0 {
                    0.55
                } else {
                    1.0
                };
                D8_DIST[d] * (1.0 + slope_pen + (e / 2200.0)) * river_disc
            } else {
                if grid.is_land(ni) {
                    continue;
                }
                let ice_pen = if (grid.flags[ni] & cell_flags::SEASONAL_ICE) != 0 {
                    1.6
                } else {
                    1.0
                };
                let shelf_disc = if grid.bathymetry_m[ni] < 260.0 {
                    0.92
                } else {
                    1.0
                };
                D8_DIST[d] * ice_pen * shelf_disc
            };
            let ng = g_score[cur] + step_cost;
            if ng < g_score[ni] {
                g_score[ni] = ng;
                came_from[ni] = cur as u32;
                let h = grid
                    .dist_sq(nx as f32, ny as f32, ex as f32, ey as f32)
                    .sqrt();
                heap.push(CostNode {
                    cost: ng + h,
                    idx: ni,
                });
            }
        }
    }
    None
}

/// Detect narrow low-lying isthmuses that make compelling candidate canal shortcuts.
fn detect_candidate_canals(grid: &WorldGrid) -> Vec<CandidateCanal> {
    let w = grid.width;
    let significant_basins: HashSet<u32> = grid
        .basins
        .iter()
        .filter(|b| b.is_ocean && b.cell_count >= 40)
        .map(|b| b.id)
        .collect();
    let mut coast_cells: Vec<(usize, usize, u32)> = Vec::new();
    for y in margin_rows(grid, 6).step_by(3) {
        for x in (0..w).step_by(3) {
            let i = y * w + x;
            if (grid.flags[i] & cell_flags::IS_COAST) != 0 && grid.elevation_m[i] < 480.0 {
                let b = adjacent_sea_basin(grid, x, y);
                if b != 0 && significant_basins.contains(&b) {
                    coast_cells.push((x, y, b));
                }
            }
        }
    }

    let mut raw_canals: Vec<CandidateCanal> = Vec::new();
    for a_idx in 0..coast_cells.len() {
        let (ax, ay, ba) = coast_cells[a_idx];
        for &(bx, by, bb) in coast_cells.iter().skip(a_idx + 1) {
            let straight = grid
                .dist_sq(ax as f32, ay as f32, bx as f32, by as f32)
                .sqrt();
            if !(5.0..=26.0).contains(&straight) {
                continue;
            }
            // Check shortest land excavation path across low terrain.
            let Some((path, cost, max_e, _)) = astar_canal(grid, ax, ay, bx, by) else {
                continue;
            };
            if path.len() < 4 || path.len() > 30 || max_e > 720.0 {
                continue;
            }
            let diff_basin = ba != bb;
            let detour = if diff_basin {
                999.0_f32
            } else {
                match bounded_water_distance(grid, ax, ay, bx, by, (path.len() as f32 * 4.2) as u32)
                {
                    Some(d) => d as f32,
                    None => 999.0,
                }
            };
            let ratio = detour / path.len() as f32;
            if !diff_basin && ratio < 3.6 {
                continue;
            }
            let elev_profile: Vec<f32> = path
                .iter()
                .map(|&[px, py]| grid.elevation_m[py as usize * w + px as usize])
                .collect();
            let locks = ((max_e / 120.0).ceil() as u32).clamp(0, 8) as u8;
            raw_canals.push(CandidateCanal {
                id: 0,
                start: [ax as u16, ay as u16],
                end: [bx as u16, by as u16],
                basin_a: ba,
                basin_b: bb,
                length_px: path.len() as u32,
                max_elevation_m: max_e,
                estimated_cost: (cost * 12.0).round() as u32,
                shortcut_ratio: ratio.min(99.0),
                estimated_locks: locks,
                path,
                elevation_profile_m: elev_profile,
            });
        }
    }

    // Best shortcut-to-cost candidates first, with spacing suppression.
    raw_canals.sort_by(|a, b| {
        let sa = a.shortcut_ratio / (a.estimated_cost as f32 + 1.0);
        let sb = b.shortcut_ratio / (b.estimated_cost as f32 + 1.0);
        sb.total_cmp(&sa)
            .then_with(|| a.length_px.cmp(&b.length_px))
    });

    let mut chosen: Vec<CandidateCanal> = Vec::new();
    let mut centers: Vec<(usize, usize)> = Vec::new();
    for mut c in raw_canals {
        if chosen.len() >= 10 {
            break;
        }
        let mx = ((c.start[0] as usize) + (c.end[0] as usize)) / 2;
        let my = ((c.start[1] as usize) + (c.end[1] as usize)) / 2;
        if too_close(grid, mx, my, &centers, 22.0) {
            continue;
        }
        centers.push((mx, my));
        c.id = chosen.len() as u32;
        chosen.push(c);
    }
    chosen
}

fn astar_canal(
    grid: &WorldGrid,
    sx: usize,
    sy: usize,
    ex: usize,
    ey: usize,
) -> Option<(Vec<[u16; 2]>, f32, f32, f32)> {
    let w = grid.width;
    let n = grid.len();
    let start = sy * w + sx;
    let goal = ey * w + ex;
    let mut g_score = vec![f32::INFINITY; n];
    let mut came_from = vec![u32::MAX; n];
    let mut heap = BinaryHeap::new();
    g_score[start] = 0.0;
    heap.push(CostNode {
        cost: grid
            .dist_sq(sx as f32, sy as f32, ex as f32, ey as f32)
            .sqrt(),
        idx: start,
    });

    let mut expanded = 0usize;
    while let Some(node) = heap.pop() {
        let cur = node.idx;
        if cur == goal {
            let mut path = Vec::new();
            let mut max_e = 0.0_f32;
            let mut trace = cur;
            while trace != u32::MAX as usize {
                let (px, py) = grid.coords(trace);
                path.push([px as u16, py as u16]);
                max_e = max_e.max(grid.elevation_m[trace].max(0.0));
                if came_from[trace] == u32::MAX {
                    break;
                }
                trace = came_from[trace] as usize;
            }
            path.reverse();
            return Some((path, g_score[goal], max_e, 0.0));
        }
        expanded += 1;
        if expanded > 2200 {
            return None;
        }
        let (cx, cy) = grid.coords(cur);
        for d in 0..8 {
            let Some((nx, ny)) = grid.step(cx, cy, D8_DX[d], D8_DY[d]) else {
                continue;
            };
            let ni = ny * w + nx;
            if ni != goal && !grid.is_land(ni) {
                continue; // Must actually cross land rather than follow open water.
            }
            let e = grid.elevation_m[ni].max(0.0);
            if e > 740.0 {
                continue;
            }
            let cost = D8_DIST[d] * (1.0 + (e / 180.0).powi(2));
            let ng = g_score[cur] + cost;
            if ng < g_score[ni] {
                g_score[ni] = ng;
                came_from[ni] = cur as u32;
                let h = grid
                    .dist_sq(nx as f32, ny as f32, ex as f32, ey as f32)
                    .sqrt();
                heap.push(CostNode {
                    cost: ng + h,
                    idx: ni,
                });
            }
        }
    }
    None
}

fn bounded_water_distance(
    grid: &WorldGrid,
    ax: usize,
    ay: usize,
    bx: usize,
    by: usize,
    max_dist: u32,
) -> Option<u32> {
    let (sx, sy) = nearest_water(grid, ax, ay)?;
    let (ex, ey) = nearest_water(grid, bx, by)?;
    let w = grid.width;
    let start = sy * w + sx;
    let goal = ey * w + ex;
    let mut visited = HashSet::new();
    let mut q = VecDeque::new();
    visited.insert(start);
    q.push_back((start, 0u32));
    while let Some((cur, d)) = q.pop_front() {
        if cur == goal {
            return Some(d);
        }
        if d >= max_dist {
            continue;
        }
        let (cx, cy) = grid.coords(cur);
        for k in 0..4 {
            if let Some((nx, ny)) = grid.step(cx, cy, D4_DX[k], D4_DY[k]) {
                let ni = ny * w + nx;
                if !grid.is_land(ni) && visited.insert(ni) {
                    q.push_back((ni, d + 1));
                }
            }
        }
    }
    None
}

fn select_and_validate_starts(
    grid: &WorldGrid,
    params: &WorldParams,
    places: &[Place],
    routes: &[Route],
    attempt: u32,
) -> (Vec<StartSite>, ValidationReport) {
    let mut land_cells = 0u32;
    for i in 0..grid.len() {
        if grid.is_land(i) {
            land_cells += 1;
        }
    }
    let land_fraction_actual = land_cells as f32 / grid.len().max(1) as f32;

    // Score harbour & river-mouth places across early, industrial, and modern eras.
    let mut scored: Vec<(f32, &Place, f32, f32, f32, ResourceSummary)> = places
        .iter()
        .filter(|p| matches!(p.kind, PlaceKind::Harbour | PlaceKind::RiverMouth))
        .map(|p| {
            let near = gather_resources(grid, p.x as usize, p.y as usize, 18);
            let wide = gather_resources(grid, p.x as usize, p.y as usize, 36);
            let early = (near.food.min(120) as f32) * 0.40
                + (near.timber.min(100) as f32) * 0.30
                + (near.iron.min(40) as f32) * 0.45
                + p.score as f32 * 0.35;
            let industrial = (wide.coal.min(80) as f32) * 0.90
                + (wide.iron.min(80) as f32) * 0.65
                + (p.capacity as f32) * 6.0;
            let modern = (wide.oil.min(80) as f32) * 1.15 + industrial * 0.35;
            let overall = early * 0.45 + industrial * 0.30 + modern * 0.25;
            (overall, p, early, industrial, modern, near)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));

    // Farthest-point greedy selection from top viable candidates.
    let desired = params.players.max(2) as usize;
    let mut picked: Vec<StartSite> = Vec::new();
    let mut picked_pts: Vec<(usize, usize)> = Vec::new();
    let min_sep = (grid.width as f32 / (desired as f32 * 0.95).max(2.0)).max(60.0);

    for &(overall, p, early, industrial, modern, near) in &scored {
        if picked.len() >= desired {
            break;
        }
        if near.food < 6 || (near.timber < 4 && near.stone < 4 && near.iron < 2) {
            continue;
        }
        if too_close(grid, p.x as usize, p.y as usize, &picked_pts, min_sep) {
            continue;
        }
        picked_pts.push((p.x as usize, p.y as usize));
        picked.push(StartSite {
            player_slot: picked.len() as u32,
            place_id: p.id,
            x: p.x,
            y: p.y,
            early_score: early,
            industrial_score: industrial,
            modern_score: modern,
            overall_score: overall,
            nearby_resources: near,
        });
    }

    // Backfill with slightly tighter spacing if needed.
    if picked.len() < desired {
        for &(overall, p, early, industrial, modern, near) in &scored {
            if picked.len() >= desired {
                break;
            }
            if picked.iter().any(|s| s.place_id == p.id) {
                continue;
            }
            if too_close(grid, p.x as usize, p.y as usize, &picked_pts, 28.0) {
                continue;
            }
            picked_pts.push((p.x as usize, p.y as usize));
            picked.push(StartSite {
                player_slot: picked.len() as u32,
                place_id: p.id,
                x: p.x,
                y: p.y,
                early_score: early,
                industrial_score: industrial,
                modern_score: modern,
                overall_score: overall,
                nearby_resources: near,
            });
        }
    }

    let viable_starts = picked.len() >= desired;

    // Connectivity check across extracted graph routes.
    let all_starts_connected = if picked.len() <= 1 {
        true
    } else {
        let mut adj: Vec<Vec<u32>> = vec![Vec::new(); places.len()];
        for r in routes {
            if let Some(a) = adj.get_mut(r.a as usize) {
                a.push(r.b);
            }
            if let Some(b) = adj.get_mut(r.b as usize) {
                b.push(r.a);
            }
        }
        let mut seen = HashSet::new();
        let mut q = VecDeque::new();
        seen.insert(picked[0].place_id);
        q.push_back(picked[0].place_id);
        while let Some(u) = q.pop_front() {
            if let Some(list) = adj.get(u as usize) {
                for &v in list {
                    if seen.insert(v) {
                        q.push_back(v);
                    }
                }
            }
        }
        picked.iter().all(|s| seen.contains(&s.place_id))
    };

    let has_choke_points = places
        .iter()
        .any(|p| matches!(p.kind, PlaceKind::Strait | PlaceKind::Pass));

    let fairness_tolerance = 0.42_f32;
    let fairness_spread = if picked.len() >= 2 {
        let max_s = picked
            .iter()
            .map(|s| s.overall_score)
            .fold(f32::NEG_INFINITY, f32::max);
        let min_s = picked
            .iter()
            .map(|s| s.overall_score)
            .fold(f32::INFINITY, f32::min);
        if max_s > 0.0 {
            (max_s - min_s) / max_s
        } else {
            0.0
        }
    } else {
        0.0
    };

    let mut warnings = Vec::new();
    if !viable_starts {
        warnings.push(format!(
            "found only {} of {} viable starts",
            picked.len(),
            desired
        ));
    }
    if !all_starts_connected {
        warnings.push("not all starting sites are connected by extracted routes".to_string());
    }
    if !has_choke_points {
        warnings.push("no straits or mountain passes recognized".to_string());
    }
    if fairness_spread > fairness_tolerance {
        warnings.push(format!(
            "fairness spread {:.2} exceeds tolerance {:.2}",
            fairness_spread, fairness_tolerance
        ));
    }

    let passed = viable_starts
        && all_starts_connected
        && has_choke_points
        && fairness_spread <= fairness_tolerance;

    (
        picked,
        ValidationReport {
            passed,
            attempt,
            land_fraction_actual,
            viable_starts,
            all_starts_connected,
            has_choke_points,
            fairness_spread,
            fairness_tolerance,
            warnings,
        },
    )
}

/// Rows to scan for features: all of them on a world that wraps in y, otherwise all but
/// `margin` at each edge.
fn margin_rows(grid: &WorldGrid, margin: usize) -> std::ops::Range<usize> {
    if grid.wrap_y {
        0..grid.height
    } else {
        margin..grid.height.saturating_sub(margin)
    }
}
