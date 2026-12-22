//! Macro preset shaping, static fake tectonics, domain-warped fBm/ridged noise,
//! sea-level calibration, and light particle-based hydraulic erosion.

use std::f32::consts::TAU;

use crate::geology::Geology;
use crate::grid::WorldGrid;
use crate::landforms;
use crate::noise::{GradientNoise, Rng};
use crate::types::{PlateInfo, WorldParams, WorldPreset};
use crate::fmath::DetMath;

/// Builds the base heightfield, tectonic plates, calibrated sea level, and light erosion.
pub fn generate_terrain(grid: &mut WorldGrid, params: &WorldParams, seed: u64) {
    let mut rng = Rng::from_seed(seed ^ 0x51A7_E001);
    let warp_noise = GradientNoise::new(rng.derive_seed(1));
    let base_noise = GradientNoise::new(rng.derive_seed(2));
    let ridge_noise = GradientNoise::new(rng.derive_seed(3));
    let detail_noise = GradientNoise::new(rng.derive_seed(4));
    let macro_noise = GradientNoise::new(rng.derive_seed(5));

    let w = grid.width;
    let h = grid.height;
    let aspect = w as f32 / h as f32;
    let landform = params.landform_scale.clamp(0.25, 16.0);

    // 1. Seed tectonic plates (Voronoi with domain warp at lookup time).
    let plate_count = params.plate_count.max(6) as usize;
    let mut plates: Vec<PlateInfo> = Vec::with_capacity(plate_count);
    for i in 0..plate_count {
        // Jittered stratified seeding so plates stay nicely proportioned.
        let cx = rng.range_f32(0.0, w as f32);
        let cy = if grid.wrap_y {
            rng.range_f32(0.0, h as f32)
        } else {
            rng.range_f32(h as f32 * 0.08, h as f32 * 0.92)
        };
        let angle = rng.range_f32(0.0, TAU);
        let speed = rng.range_f32(0.35, 1.0);
        let oceanic_prob = match params.preset {
            WorldPreset::Archipelago => 0.72,
            WorldPreset::Continents => 0.50,
            WorldPreset::InlandSea => 0.35,
            WorldPreset::Frontier => 0.48,
        };
        let oceanic = rng.next_f32() < oceanic_prob;
        let base_elevation = if oceanic {
            rng.range_f32(-0.55, -0.22)
        } else {
            rng.range_f32(0.18, 0.52)
        };
        plates.push(PlateInfo {
            id: i as u16,
            oceanic,
            center_x: cx,
            center_y: cy,
            vel_x: angle.dcos() * speed,
            vel_y: angle.dsin() * speed,
            base_elevation,
            cell_count: 0,
        });
    }

    // For Inland Sea, force the central ring to behave as a sea framed by land.
    // For Continents, place 2-4 broad continental gravity centers.
    let mut continent_centers: Vec<(f32, f32, f32)> = Vec::new();
    let num_conts = match params.preset {
        WorldPreset::Continents => rng.range_usize(2, 4),
        WorldPreset::Frontier => rng.range_usize(2, 5),
        WorldPreset::Archipelago => rng.range_usize(4, 8),
        WorldPreset::InlandSea => 0,
    };
    for _ in 0..num_conts {
        let cx = rng.range_f32(w as f32 * 0.12, w as f32 * 0.88);
        let cy = if grid.wrap_y {
            rng.range_f32(0.0, h as f32)
        } else {
            rng.range_f32(h as f32 * 0.22, h as f32 * 0.78)
        };
        let rad = match params.preset {
            WorldPreset::Archipelago => rng.range_f32(0.10, 0.22),
            WorldPreset::Continents => rng.range_f32(0.24, 0.38),
            WorldPreset::Frontier => rng.range_f32(0.18, 0.34),
            WorldPreset::InlandSea => 0.2,
        };
        continent_centers.push((cx, cy, rad));
    }

    // For Inland Sea, pick 2-4 strait angles around the central sea.
    let mut strait_angles: Vec<f32> = Vec::new();
    let strait_n = rng.range_usize(2, 5);
    for i in 0..strait_n {
        strait_angles.push((i as f32 / strait_n as f32) * TAU + rng.range_f32(-0.35, 0.35));
    }

    // Mountain spines (worlds that wrap in y): a few long meandering ranges laid down on
    // purpose, each with gaps that become passes. Regional maps keep plate-only mountains.
    let spines: Vec<Spine> = if grid.wrap_y {
        let count = 2 + (params.ruggedness * 4.0).round() as usize;
        (0..count)
            .map(|k| Spine::new(&mut rng, w as f32, h as f32, k as u64))
            .collect()
    } else {
        Vec::new()
    };
    // Faults: a few long, straight breaks across the map. One side stands higher, with a
    // scarp along the line and a weak, eroded strip that guides a straight valley. They are
    // what gives land its straight lines: escarpments, fault coasts, aligned valleys.
    let faults: Vec<Fault> = {
        let count = 2 + (params.ruggedness * 3.0).round() as usize;
        (0..count).map(|_| Fault::new(&mut rng, w as f32, h as f32)).collect()
    };
    let pass_noise = GradientNoise::new(if grid.wrap_y { rng.derive_seed(6) } else { 0 });

    // Calm: broad shapes carry the land; fine wiggle is kept small so straight and flat
    // structure (faults, plateaus, valley floors) can read.
    let detail_amp = (0.22 + params.coastline_detail * 0.32) * 0.6;
    let ridge_amp = 0.28 + params.ruggedness * 0.58;
    let warp_strength = (0.06 + params.coastline_detail * 0.09) * 0.5;
    let plate_blend_width = (h as f32 * 0.14).max(1.0);
    let boundary_width = (h as f32 * 0.14).max(1.0);
    let subduct_ramp = (h as f32 * 0.04).max(1.0);

    let mut raw = vec![0.0_f32; grid.len()];
    let mut dists = vec![0.0_f32; plate_count];

    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let lat_edge = (v - 0.5).abs() * 2.0; // 0 equator, 1 poles

        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let idx = y * w + x;

            // Domain warp coordinates for organic plate borders and coastlines.
            let wu =
                warp_noise.fbm_map(u, v, 2.2, aspect, 3, 2.0, 0.5, grid.wrap()) * warp_strength;
            let wv = warp_noise.fbm_map(u + 0.31, v + 0.17, 2.2, aspect, 3, 2.0, 0.5, grid.wrap())
                * warp_strength;
            let px = (u + wu) * w as f32;
            let py = if grid.wrap_y {
                (v + wv).rem_euclid(1.0)
            } else {
                (v + wv).clamp(0.0, 1.0)
            } * h as f32;

            // Find the closest plates (Voronoi) and retain distances for blended boundaries.
            let mut d1 = f32::MAX;
            let mut d2 = f32::MAX;
            let mut p1 = 0usize;
            for (pi, plate) in plates.iter().enumerate() {
                let d = grid.dist_sq(px, py, plate.center_x, plate.center_y).sqrt();
                dists[pi] = d;
                if d < d1 {
                    d2 = d1;
                    d1 = d;
                    p1 = pi;
                } else if d < d2 {
                    d2 = d;
                }
            }
            grid.plate_id[idx] = p1 as u16;
            plates[p1].cell_count += 1;

            // Edge proximity in [0, 1] (1 = directly on plate boundary).
            let boundary = (1.0 - (d2 - d1) / boundary_width).clamp(0.0, 1.0);

            let mut elev_sum = 0.0_f32;
            let mut weight_sum = 0.0_f32;
            for (pi, plate) in plates.iter().enumerate() {
                let gap = dists[pi] - d1;
                if gap < plate_blend_width {
                    let s = 1.0 - gap / plate_blend_width;
                    let w_p = s * s * (3.0 - 2.0 * s);
                    elev_sum += plate.base_elevation * w_p;
                    weight_sum += w_p;
                }
            }
            let plate_blend = (elev_sum / weight_sum.max(1e-4)) * 0.45;

            // Sum nearby plate-pair effects symmetrically, including at triple junctions.
            let mut tect_sum = 0.0_f32;
            let mut tect_weight = 0.0_f32;
            for a in 0..plate_count {
                let gap_a = dists[a] - d1;
                if gap_a >= boundary_width {
                    continue;
                }
                for b in (a + 1)..plate_count {
                    let gap_b = dists[b] - d1;
                    let pair_gap = gap_a + gap_b;
                    if pair_gap >= boundary_width {
                        continue;
                    }

                    let bw = 1.0 - pair_gap / boundary_width;
                    let b_sharp = bw * bw;
                    tect_weight += b_sharp;

                    let nx = grid.delta_x(plates[a].center_x, plates[b].center_x);
                    let ny = grid.delta_y(plates[a].center_y, plates[b].center_y);
                    let nlen = (nx * nx + ny * ny).sqrt().max(1e-4);
                    let dvx = plates[a].vel_x - plates[b].vel_x;
                    let dvy = plates[a].vel_y - plates[b].vel_y;
                    // Positive = convergent (collision), negative = divergent (rifting).
                    let convergence =
                        (dvx * (nx / nlen) + dvy * (ny / nlen)).clamp(-2.0, 2.0) * 0.5;

                    let a_ocean = plates[a].oceanic;
                    let b_ocean = plates[b].oceanic;
                    let contribution = if convergence > 0.05 {
                        if !a_ocean && !b_ocean {
                            // Continental-continental: tall Himalayas-style fold belt.
                            b_sharp * convergence * (0.95 + params.ruggedness * 0.65)
                        } else if a_ocean != b_ocean {
                            // Ramp from an offshore trench through the suture to a land arc.
                            let (d_ocean, d_cont) = if a_ocean {
                                (dists[a], dists[b])
                            } else {
                                (dists[b], dists[a])
                            };
                            let r = ((d_ocean - d_cont) / subduct_ramp).clamp(-1.0, 1.0);
                            let side = r * (1.5 - 0.5 * r * r);
                            let amp = if side < 0.0 {
                                0.65
                            } else {
                                0.72 + params.ruggedness * 0.45
                            };
                            b_sharp * convergence * side * amp
                        } else {
                            // Ocean-ocean subduction: volcanic island arcs!
                            b_sharp * convergence * 0.52
                        }
                    } else if convergence < -0.05 {
                        // Divergent: rift valley on land, mid-ocean ridge in ocean.
                        if a_ocean && b_ocean {
                            b_sharp * (-convergence) * 0.22
                        } else {
                            -b_sharp * (-convergence) * 0.28
                        }
                    } else {
                        0.0
                    };
                    tect_sum += contribution;
                }
            }
            let tectonic_effect = tect_sum / tect_weight.max(1.0);

            // Macro preset shaping.
            let macro_bias = match params.preset {
                WorldPreset::InlandSea => {
                    let du = (u - 0.5) * 2.0;
                    let dv = (v - 0.5) * 2.0;
                    let wobble = macro_noise.fbm_map(u, v, 1.8, aspect, 3, 2.0, 0.5, false) * 0.24;
                    let r = (du * du * 0.85 + dv * dv * 1.15).sqrt() + wobble;
                    let basin = -0.65 + r * 0.35;
                    let ring = 0.45 + (r - 0.50) * 0.35;
                    let outer = 0.28 - (r - 0.92) * 1.45;
                    let basin_ring = smoothstep(0.42, 0.58, r);
                    let ring_outer = smoothstep(0.84, 1.00, r);
                    let mut mask = (basin * (1.0 - basin_ring) + ring * basin_ring)
                        * (1.0 - ring_outer)
                        + outer * ring_outer;
                    // Carve a few natural strait corridors out of the ring.
                    let ang = dv.datan2(du);
                    for &sa in &strait_angles {
                        let mut da = (ang - sa).rem_euclid(TAU);
                        if da > std::f32::consts::PI {
                            da = TAU - da;
                        }
                        if da < 0.16 {
                            let angular_groove = (1.0 - da / 0.16).powi(2);
                            let inner_fade = smoothstep(0.40, 0.48, r);
                            let outer_fade = 1.0 - smoothstep(0.97, 1.05, r);
                            let groove = angular_groove * inner_fade * outer_fade;
                            mask -= groove * 0.62;
                        }
                    }
                    mask
                }
                WorldPreset::Archipelago => {
                    let mut blob = 0.0_f32;
                    for &(cx, cy, rad) in &continent_centers {
                        let d = grid.dist_sq(x as f32, y as f32, cx, cy).sqrt() / h as f32;
                        blob = blob.max((1.0 - d / rad).clamp(0.0, 1.0));
                    }
                    let island_noise =
                        macro_noise.fbm_map(u, v, 4.6, aspect, 4, 2.1, 0.52, grid.wrap());
                    -0.25 + blob * 0.48 + island_noise * 0.62
                }
                WorldPreset::Continents => {
                    let mut blob = 0.0_f32;
                    for &(cx, cy, rad) in &continent_centers {
                        let d = grid.dist_sq(x as f32, y as f32, cx, cy).sqrt() / h as f32;
                        let falloff = (1.0 - d / rad).clamp(0.0, 1.0);
                        blob = blob.max(falloff * falloff * (3.0 - 2.0 * falloff));
                    }
                    let frag = (1.0 - params.fragmentation) * 0.55;
                    let low_freq = macro_noise.fbm_map(u, v, 1.6, aspect, 3, 2.0, 0.5, grid.wrap());
                    -0.38 + blob * (0.58 + frag * 0.35) + low_freq * 0.38
                }
                WorldPreset::Frontier => {
                    let mut blob = 0.0_f32;
                    for &(cx, cy, rad) in &continent_centers {
                        let d = grid.dist_sq(x as f32, y as f32, cx, cy).sqrt() / h as f32;
                        blob = blob.max((1.0 - d / rad).clamp(0.0, 1.0));
                    }
                    let broad = macro_noise.fbm_map(u, v, 2.2, aspect, 4, 2.0, 0.5, grid.wrap());
                    -0.30 + blob * 0.62 + broad * 0.48
                }
            };

            let base_fbm =
                base_noise.fbm_map(u, v, 3.2 * landform, aspect, 3, 2.05, 0.5, grid.wrap());
            let ridged = ridge_noise.ridged_map(u, v, 4.4 * landform, aspect, 4, grid.wrap());
            let fine =
                detail_noise.fbm_map(u, v, 11.0 * landform, aspect, 3, 2.0, 0.45, grid.wrap());

            // Soft polar taper so extreme top/bottom edges form sea/ice unless inland sea.
            // A bounded map fades to sea at its frame, so no coast is cut by the map edge.
            let frame = |t: f32| ((0.06 - t) / 0.06).clamp(0.0, 1.0);
            let edge_taper = if grid.wrap_x {
                0.0
            } else {
                let e = frame(u.min(1.0 - u)).max(if grid.wrap_y { 0.0 } else { frame(v.min(1.0 - v)) });
                e * e * 0.6
            };
            let polar_taper = if params.preset == WorldPreset::InlandSea || grid.wrap_y {
                0.0
            } else {
                ((lat_edge - 0.84) / 0.16).clamp(0.0, 1.0).powi(2) * 0.32
            };

            let fault_effect: f32 = faults.iter().map(|f| f.offset(grid, x as f32, y as f32)).sum();
            let spine_uplift = spines
                .iter()
                .map(|sp| sp.uplift(grid, x as f32, y as f32, &pass_noise))
                .fold(0.0_f32, f32::max);
            let mut elev = plate_blend
                + spine_uplift * 0.5
                + macro_bias * 0.72
                + base_fbm * detail_amp
                + tectonic_effect * 0.65
                + fine * 0.035
                + fault_effect
                - polar_taper
                - edge_taper;

            // Add ridged mountains primarily on elevated land and convergent belts.
            let mountain_mask = ((elev + 0.05) * 2.1).clamp(0.0, 1.0);
            elev += ridged * ridge_amp * mountain_mask * (0.35 + boundary * 0.65);

            raw[idx] = elev;
        }
    }

    // Calibrate sea level so actual land fraction matches target `params.land_fraction`.
    let mut sorted = raw.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let ocean_idx = ((1.0 - params.land_fraction.clamp(0.12, 0.82)) * (sorted.len() - 1) as f32)
        .round() as usize;
    let sea_raw = sorted[ocean_idx.min(sorted.len() - 1)];

    // Convert normalized elevation into metres: about [-4400, +5400] at relief 1.0.
    let max_above = (sorted[sorted.len() - 1] - sea_raw).max(0.25);
    let max_below = (sea_raw - sorted[0]).max(0.25);
    for (i, &val) in raw.iter().enumerate() {
        let rel = val - sea_raw;
        grid.elevation_m[i] = if rel >= 0.0 {
            // Concave curve gives broad fertile plains with dramatic alpine peaks.
            (rel / max_above).dpowf(1.28) * (3600.0 + params.ruggedness * 1800.0) * params.relief
        } else {
            // Shallow coastal shelves dropping down to abyssal plains.
            -(((-rel) / max_below).dpowf(0.95) * 4400.0 * params.relief)
        };
    }
    grid.sea_level_m = 0.0;
    grid.plates = plates;

    // 2. Geology and landform evolution: rivers carve the land into drainage networks,
    //    and rock hardness shapes scarps, plateaus and vales (see `landforms.rs`).
    let peak_m = (3600.0 + params.ruggedness * 1800.0) * params.relief * 0.8;
    let geology = Geology::new(grid, rng.derive_seed(98), peak_m, params.metres_per_cell);
    landforms::evolve(
        grid,
        &geology,
        peak_m,
        params.metres_per_cell,
        params.glacial_legacy(h),
        rng.derive_seed(97),
    );
    for i in 0..grid.len() {
        grid.rock[i] = geology.rock_at(i, grid.elevation_m[i]) as u8;
    }
    // A light droplet pass adds gullies and small fans on top.
    hydraulic_erosion(grid, params.erosion_droplets / 4, rng.derive_seed(99));

    // Re-nudge sea level by tiny median shift so erosion doesn't drift land fraction much.
    let mut e_sorted = grid.elevation_m.clone();
    e_sorted.sort_by(|a, b| a.total_cmp(b));
    let target_i = ((1.0 - params.land_fraction.clamp(0.12, 0.82)) * (e_sorted.len() - 1) as f32)
        .round() as usize;
    let shift = e_sorted[target_i.min(e_sorted.len() - 1)];
    for e in &mut grid.elevation_m {
        *e -= shift;
    }

    // 3. The sea finishes the coast: rock-cut bays and headlands, a shelf, and places made
    //    where the land nearly offers them (see `coast.rs`).
    grid.places = crate::coast::shape_coasts(grid, params, rng.derive_seed(96));
    // 4. Landmarks: the few local features that make a place itself (see `landmarks.rs`).
    crate::landmarks::shape_landmarks(grid, params, rng.derive_seed(97));

    grid.compute_slope();
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0).max(1e-4)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Fast particle-based hydraulic erosion (inspired by Beyer/Lague & `terrain-generator`).
fn hydraulic_erosion(grid: &mut WorldGrid, droplets: u32, seed: u64) {
    if droplets == 0 {
        return;
    }
    let mut rng = Rng::from_seed(seed);
    let w = grid.width;
    let h = grid.height;
    let wf = w as f32;
    let hf = h as f32;

    let inertia = 0.25_f32;
    let sediment_capacity_factor = 3.2_f32;
    let min_sediment_capacity = 2.5_f32;
    let erode_speed = 0.28_f32;
    let deposit_speed = 0.24_f32;
    let evaporate_speed = 0.025_f32;
    let gravity = 4.0_f32;
    let max_steps = 48usize;

    for _ in 0..droplets {
        let mut x = rng.range_f32(1.0, wf - 2.0);
        let mut y = if grid.wrap_y {
            rng.range_f32(0.0, hf)
        } else {
            rng.range_f32(1.0, hf - 2.0)
        };
        // Only spawn droplets on land so we spend budget carving continents.
        if grid.sample_elevation_bilinear(x, y) < 20.0 {
            continue;
        }
        let mut dir_x = 0.0_f32;
        let mut dir_y = 0.0_f32;
        let mut speed = 1.0_f32;
        let mut water = 1.0_f32;
        let mut sediment = 0.0_f32;

        for _ in 0..max_steps {
            let nx = x.floor() as i32;
            let ny = y.floor() as i32;
            if (!grid.wrap_y && (ny < 1 || ny >= (h as i32 - 1)))
                || (!grid.wrap_x && (nx < 1 || nx >= w as i32 - 1))
            {
                break;
            }
            let cx = if grid.wrap_x {
                nx.rem_euclid(w as i32) as usize
            } else {
                nx as usize
            };
            let rx = if grid.wrap_x {
                (nx + 1).rem_euclid(w as i32) as usize
            } else {
                (nx + 1) as usize
            };
            let cy = ny.rem_euclid(h as i32) as usize;
            let ry = (cy + 1) % h;
            let tx = x - x.floor();
            let ty = y - y.floor();

            let e00 = grid.elevation_m[cy * w + cx];
            let e10 = grid.elevation_m[cy * w + rx];
            let e01 = grid.elevation_m[ry * w + cx];
            let e11 = grid.elevation_m[ry * w + rx];

            let grad_x = (e10 - e00) * (1.0 - ty) + (e11 - e01) * ty;
            let grad_y = (e01 - e00) * (1.0 - tx) + (e11 - e10) * tx;
            let height_old =
                (e00 * (1.0 - tx) + e10 * tx) * (1.0 - ty) + (e01 * (1.0 - tx) + e11 * tx) * ty;

            dir_x = dir_x * inertia - grad_x * (1.0 - inertia);
            dir_y = dir_y * inertia - grad_y * (1.0 - inertia);
            let len = (dir_x * dir_x + dir_y * dir_y).sqrt();
            if len < 1e-4 {
                let a = rng.range_f32(0.0, TAU);
                dir_x = a.dcos();
                dir_y = a.dsin();
            } else {
                dir_x /= len;
                dir_y /= len;
            }

            let new_x = x + dir_x;
            let new_y = y + dir_y;
            if (!grid.wrap_y && (new_y < 1.0 || new_y >= hf - 2.0))
                || (!grid.wrap_x && (new_x < 1.0 || new_x >= wf - 2.0))
            {
                break;
            }
            let height_new = grid.sample_elevation_bilinear(new_x, new_y);
            let delta_h = height_new - height_old;

            let capacity =
                (-delta_h * speed * water * sediment_capacity_factor).max(min_sediment_capacity);

            if sediment > capacity || delta_h > 0.0 {
                let amount = if delta_h > 0.0 {
                    delta_h.min(sediment)
                } else {
                    (sediment - capacity) * deposit_speed
                };
                sediment -= amount;
                grid.elevation_m[cy * w + cx] += amount * (1.0 - tx) * (1.0 - ty);
                grid.elevation_m[cy * w + rx] += amount * tx * (1.0 - ty);
                grid.elevation_m[ry * w + cx] += amount * (1.0 - tx) * ty;
                grid.elevation_m[ry * w + rx] += amount * tx * ty;
            } else {
                let amount = ((capacity - sediment) * erode_speed)
                    .min(-delta_h)
                    .min(38.0);
                sediment += amount;
                // Running water cuts no lower than the sea it runs to.
                for (i, share) in [
                    (cy * w + cx, (1.0 - tx) * (1.0 - ty)),
                    (cy * w + rx, tx * (1.0 - ty)),
                    (ry * w + cx, (1.0 - tx) * ty),
                    (ry * w + rx, tx * ty),
                ] {
                    let e = &mut grid.elevation_m[i];
                    *e = (*e - amount * share).max(e.min(0.0));
                }
            }

            // Stop once droplet enters the ocean (deposit delta sediment softly).
            if height_new <= 0.0 {
                break;
            }

            speed = (speed * speed + (-delta_h) * gravity * 0.01)
                .max(0.25)
                .sqrt()
                .min(6.0);
            water *= 1.0 - evaporate_speed;
            x = if grid.wrap_x {
                new_x.rem_euclid(wf)
            } else {
                new_x
            };
            y = if grid.wrap_y { new_y.rem_euclid(hf) } else { new_y };
            if water < 0.08 {
                break;
            }
        }
    }
}

/// A long, meandering mountain range: a polyline that wanders across the wrapped map.
struct Spine {
    points: Vec<(f32, f32)>,
    /// Half-width of the range (cells).
    sigma: f32,
    /// Which range this is, to decorrelate pass noise.
    id: u64,
}

impl Spine {
    fn new(rng: &mut Rng, w: f32, h: f32, id: u64) -> Self {
        let n = 28;
        let step = w.min(h) * 0.045;
        let mut x = rng.range_f32(0.0, w);
        let mut y = rng.range_f32(0.0, h);
        let mut heading = rng.range_f32(0.0, TAU);
        let mut points = Vec::with_capacity(n);
        for _ in 0..n {
            points.push((x, y));
            heading += rng.range_f32(-0.35, 0.35);
            x += heading.dcos() * step;
            y += heading.dsin() * step;
        }
        Spine {
            points,
            sigma: w.min(h) * rng.range_f32(0.04, 0.07),
            id,
        }
    }

    /// Uplift in 0..1 at a cell: a ridge profile across the range, thinned along it by noise
    /// so low saddles (passes) cut the crest.
    fn uplift(&self, grid: &WorldGrid, x: f32, y: f32, noise: &GradientNoise) -> f32 {
        let mut best_d2 = f32::MAX;
        let mut best_t = 0.0;
        for k in 0..self.points.len() - 1 {
            let (ax, ay) = self.points[k];
            let (bx, by) = self.points[k + 1];
            let bax = grid.delta_x(ax, bx);
            let bay = grid.delta_y(ay, by);
            let pax = grid.delta_x(ax, x);
            let pay = grid.delta_y(ay, y);
            let len2 = (bax * bax + bay * bay).max(1e-4);
            let t = ((pax * bax + pay * bay) / len2).clamp(0.0, 1.0);
            let dx = pax - bax * t;
            let dy = pay - bay * t;
            let d2 = dx * dx + dy * dy;
            if d2 < best_d2 {
                best_d2 = d2;
                best_t = k as f32 + t;
            }
        }
        let across = (-best_d2 / (2.0 * self.sigma * self.sigma)).dexp();
        if across < 0.01 {
            return 0.0;
        }
        // Along the range: tall stretches with saddles, and tapered ends.
        let along = noise.sample3(best_t * 0.35, self.id as f32 * 7.3, 0.5) * 0.5 + 0.5;
        let saddle = 0.35 + 0.65 * smoothstep(0.25, 0.6, along);
        let n = self.points.len() as f32 - 1.0;
        let taper = smoothstep(0.0, 2.0, best_t) * smoothstep(0.0, 2.0, n - best_t);
        across * saddle * taper
    }
}

/// A straight fault: a long segment with one side thrown up.
struct Fault {
    centre: (f32, f32),
    dir: (f32, f32),
    half_len: f32,
    throw: f32,
    width: f32,
}

impl Fault {
    fn new(rng: &mut Rng, w: f32, h: f32) -> Self {
        let a = rng.range_f32(0.0, TAU);
        let side = if rng.next_f32() < 0.5 { -1.0 } else { 1.0 };
        Fault {
            centre: (rng.range_f32(0.0, w), rng.range_f32(0.0, h)),
            dir: (a.dcos(), a.dsin()),
            half_len: w.min(h) * rng.range_f32(0.2, 0.45),
            throw: side * rng.range_f32(0.05, 0.13),
            width: rng.range_f32(0.8, 1.8),
        }
    }

    /// Height offset (normalised units) at a cell: half the throw up on one side, half
    /// down on the other, a scarp between, and a shallow trough along the line.
    fn offset(&self, grid: &WorldGrid, x: f32, y: f32) -> f32 {
        let dx = grid.delta_x(self.centre.0, x);
        let dy = grid.delta_y(self.centre.1, y);
        let along = dx * self.dir.0 + dy * self.dir.1;
        let across = -dx * self.dir.1 + dy * self.dir.0;
        let ends = 1.0 - smoothstep(self.half_len * 0.75, self.half_len, along.abs());
        if ends <= 0.0 {
            return 0.0;
        }
        let step = smoothstep(-self.width, self.width, across) - 0.5;
        let trough = (-(across / (self.width * 2.5)).powi(2)).dexp() * 0.008;
        (self.throw * step - trough) * ends
    }
}
