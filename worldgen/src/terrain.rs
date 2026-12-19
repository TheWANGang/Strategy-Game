//! Macro preset shaping, static fake tectonics, domain-warped fBm/ridged noise,
//! sea-level calibration, and light particle-based hydraulic erosion.

use std::f32::consts::TAU;

use crate::grid::WorldGrid;
use crate::noise::{GradientNoise, Rng};
use crate::types::{PlateInfo, WorldParams, WorldPreset};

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

    // 1. Seed tectonic plates (Voronoi with domain warp at lookup time).
    let plate_count = params.plate_count.max(6) as usize;
    let mut plates: Vec<PlateInfo> = Vec::with_capacity(plate_count);
    for i in 0..plate_count {
        // Jittered stratified seeding so plates stay nicely proportioned.
        let cx = rng.range_f32(0.0, w as f32);
        let cy = rng.range_f32(h as f32 * 0.08, h as f32 * 0.92);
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
            vel_x: angle.cos() * speed,
            vel_y: angle.sin() * speed,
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
        let cy = rng.range_f32(h as f32 * 0.22, h as f32 * 0.78);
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

    let detail_amp = 0.22 + params.coastline_detail * 0.32;
    let ridge_amp = 0.28 + params.ruggedness * 0.58;
    let warp_strength = 0.06 + params.coastline_detail * 0.09;

    let mut raw = vec![0.0_f32; grid.len()];

    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let lat_edge = (v - 0.5).abs() * 2.0; // 0 equator, 1 poles

        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let idx = y * w + x;

            // Domain warp coordinates for organic plate borders and coastlines.
            let wu = warp_noise.fbm_map(u, v, 2.2, aspect, 3, 2.0, 0.5, grid.wrap_x) * warp_strength;
            let wv = warp_noise.fbm_map(
                u + 0.31,
                v + 0.17,
                2.2,
                aspect,
                3,
                2.0,
                0.5,
                grid.wrap_x,
            ) * warp_strength;
            let px = (u + wu) * w as f32;
            let py = ((v + wv).clamp(0.0, 1.0)) * h as f32;

            // Find closest two tectonic plates (Voronoi).
            let mut d1 = f32::MAX;
            let mut d2 = f32::MAX;
            let mut p1 = 0usize;
            let mut p2 = 0usize;
            for (pi, plate) in plates.iter().enumerate() {
                let d = grid.dist_sq(px, py, plate.center_x, plate.center_y);
                if d < d1 {
                    d2 = d1;
                    p2 = p1;
                    d1 = d;
                    p1 = pi;
                } else if d < d2 {
                    d2 = d;
                    p2 = pi;
                }
            }
            grid.plate_id[idx] = p1 as u16;
            plates[p1].cell_count += 1;

            let dist1 = d1.sqrt();
            let dist2 = d2.sqrt();
            // Edge proximity in [0, 1] (1 = directly on plate boundary).
            let boundary_dist = (dist2 - dist1) / (h as f32 * 0.14).max(1.0);
            let boundary = (1.0 - boundary_dist).clamp(0.0, 1.0);
            let boundary_sharp = boundary * boundary;

            // Relative plate motion along the normal from p1 to p2.
            let nx = grid.delta_x(plates[p1].center_x, plates[p2].center_x);
            let ny = plates[p2].center_y - plates[p1].center_y;
            let nlen = (nx * nx + ny * ny).sqrt().max(1e-4);
            let dvx = plates[p1].vel_x - plates[p2].vel_x;
            let dvy = plates[p1].vel_y - plates[p2].vel_y;
            // Positive = convergent (collision), negative = divergent (rifting).
            let convergence = (dvx * (nx / nlen) + dvy * (ny / nlen)).clamp(-2.0, 2.0) * 0.5;

            let a_ocean = plates[p1].oceanic;
            let b_ocean = plates[p2].oceanic;
            let tectonic_effect = if convergence > 0.05 {
                if !a_ocean && !b_ocean {
                    // Continental-continental: tall Himalayas-style fold belt.
                    boundary_sharp * convergence * (0.95 + params.ruggedness * 0.65)
                } else if a_ocean != b_ocean {
                    // Subduction zone: trench on oceanic side, volcanic range on continental side.
                    if a_ocean {
                        -boundary_sharp * convergence * 0.65
                    } else {
                        boundary_sharp * convergence * (0.72 + params.ruggedness * 0.45)
                    }
                } else {
                    // Ocean-ocean subduction: volcanic island arcs!
                    boundary_sharp * convergence * 0.52
                }
            } else if convergence < -0.05 {
                // Divergent: rift valley on land, mid-ocean ridge in ocean.
                if a_ocean && b_ocean {
                    boundary_sharp * (-convergence) * 0.22
                } else {
                    -boundary_sharp * (-convergence) * 0.28
                }
            } else {
                0.0
            };

            // Macro preset shaping.
            let macro_bias = match params.preset {
                WorldPreset::InlandSea => {
                    let du = (u - 0.5) * 2.0;
                    let dv = (v - 0.5) * 2.0;
                    let wobble = macro_noise.fbm_map(u, v, 1.8, aspect, 3, 2.0, 0.5, false) * 0.24;
                    let r = (du * du * 0.85 + dv * dv * 1.15).sqrt() + wobble;
                    let mut mask = if r < 0.50 {
                        // Central inland sea basin.
                        -0.65 + r * 0.35
                    } else if r < 0.92 {
                        // Surrounding land ring.
                        0.45 + (r - 0.50) * 0.35
                    } else {
                        // Outer ocean beyond edges so straits connect to the outer sea.
                        0.28 - (r - 0.92) * 1.45
                    };
                    // Carve a few natural strait corridors out of the ring.
                    let ang = dv.atan2(du);
                    for &sa in &strait_angles {
                        let mut da = (ang - sa).abs();
                        if da > std::f32::consts::PI {
                            da = TAU - da;
                        }
                        if da < 0.16 && r > 0.40 && r < 1.05 {
                            let groove = (1.0 - da / 0.16).powi(2);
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
                        macro_noise.fbm_map(u, v, 4.6, aspect, 4, 2.1, 0.52, grid.wrap_x);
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
                    let low_freq =
                        macro_noise.fbm_map(u, v, 1.6, aspect, 3, 2.0, 0.5, grid.wrap_x);
                    -0.38 + blob * (0.58 + frag * 0.35) + low_freq * 0.38
                }
                WorldPreset::Frontier => {
                    let mut blob = 0.0_f32;
                    for &(cx, cy, rad) in &continent_centers {
                        let d = grid.dist_sq(x as f32, y as f32, cx, cy).sqrt() / h as f32;
                        blob = blob.max((1.0 - d / rad).clamp(0.0, 1.0));
                    }
                    let broad = macro_noise.fbm_map(u, v, 2.2, aspect, 4, 2.0, 0.5, grid.wrap_x);
                    -0.30 + blob * 0.62 + broad * 0.48
                }
            };

            let base_fbm = base_noise.fbm_map(u, v, 3.2, aspect, 5, 2.05, 0.5, grid.wrap_x);
            let ridged = ridge_noise.ridged_map(u, v, 4.4, aspect, 4, grid.wrap_x);
            let fine = detail_noise.fbm_map(u, v, 11.0, aspect, 3, 2.0, 0.45, grid.wrap_x);

            // Soft polar taper so extreme top/bottom edges form sea/ice unless inland sea.
            let polar_taper = if params.preset == WorldPreset::InlandSea {
                0.0
            } else {
                ((lat_edge - 0.84) / 0.16).clamp(0.0, 1.0).powi(2) * 0.32
            };

            let plate_blend = plates[p1].base_elevation * 0.45;
            let mut elev = plate_blend
                + macro_bias * 0.72
                + base_fbm * detail_amp
                + tectonic_effect * 0.65
                + fine * 0.07
                - polar_taper;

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

    // Convert normalized elevation into plausible metres: [-4800, +5200].
    let max_above = (sorted[sorted.len() - 1] - sea_raw).max(0.25);
    let max_below = (sea_raw - sorted[0]).max(0.25);
    for (i, &val) in raw.iter().enumerate() {
        let rel = val - sea_raw;
        grid.elevation_m[i] = if rel >= 0.0 {
            // Concave curve gives broad fertile plains with dramatic alpine peaks.
            (rel / max_above).powf(1.28) * (3600.0 + params.ruggedness * 1800.0)
        } else {
            // Shallow coastal shelves dropping down to abyssal plains.
            -(((-rel) / max_below).powf(0.95) * 4400.0)
        };
    }
    grid.sea_level_m = 0.0;
    grid.plates = plates;

    // 2. Light particle hydraulic erosion pass for realistic carved valleys and fans.
    hydraulic_erosion(grid, params.erosion_droplets, rng.derive_seed(99));

    // Re-nudge sea level by tiny median shift so erosion doesn't drift land fraction much.
    let mut e_sorted = grid.elevation_m.clone();
    e_sorted.sort_by(|a, b| a.total_cmp(b));
    let target_i = ((1.0 - params.land_fraction.clamp(0.12, 0.82)) * (e_sorted.len() - 1) as f32)
        .round() as usize;
    let shift = e_sorted[target_i.min(e_sorted.len() - 1)];
    for e in &mut grid.elevation_m {
        *e -= shift;
    }

    grid.compute_slope();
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
        let mut y = rng.range_f32(1.0, hf - 2.0);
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
            if ny < 1 || ny >= (h as i32 - 1) || (!grid.wrap_x && (nx < 1 || nx >= w as i32 - 1)) {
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
            let cy = ny as usize;
            let tx = x - x.floor();
            let ty = y - y.floor();

            let e00 = grid.elevation_m[cy * w + cx];
            let e10 = grid.elevation_m[cy * w + rx];
            let e01 = grid.elevation_m[(cy + 1) * w + cx];
            let e11 = grid.elevation_m[(cy + 1) * w + rx];

            let grad_x = (e10 - e00) * (1.0 - ty) + (e11 - e01) * ty;
            let grad_y = (e01 - e00) * (1.0 - tx) + (e11 - e10) * tx;
            let height_old = (e00 * (1.0 - tx) + e10 * tx) * (1.0 - ty)
                + (e01 * (1.0 - tx) + e11 * tx) * ty;

            dir_x = dir_x * inertia - grad_x * (1.0 - inertia);
            dir_y = dir_y * inertia - grad_y * (1.0 - inertia);
            let len = (dir_x * dir_x + dir_y * dir_y).sqrt();
            if len < 1e-4 {
                let a = rng.range_f32(0.0, TAU);
                dir_x = a.cos();
                dir_y = a.sin();
            } else {
                dir_x /= len;
                dir_y /= len;
            }

            let new_x = x + dir_x;
            let new_y = y + dir_y;
            if new_y < 1.0 || new_y >= hf - 2.0 || (!grid.wrap_x && (new_x < 1.0 || new_x >= wf - 2.0)) {
                break;
            }
            let height_new = grid.sample_elevation_bilinear(new_x, new_y);
            let delta_h = height_new - height_old;

            let capacity = (-delta_h * speed * water * sediment_capacity_factor)
                .max(min_sediment_capacity);

            if sediment > capacity || delta_h > 0.0 {
                let amount = if delta_h > 0.0 {
                    delta_h.min(sediment)
                } else {
                    (sediment - capacity) * deposit_speed
                };
                sediment -= amount;
                grid.elevation_m[cy * w + cx] += amount * (1.0 - tx) * (1.0 - ty);
                grid.elevation_m[cy * w + rx] += amount * tx * (1.0 - ty);
                grid.elevation_m[(cy + 1) * w + cx] += amount * (1.0 - tx) * ty;
                grid.elevation_m[(cy + 1) * w + rx] += amount * tx * ty;
            } else {
                let amount = ((capacity - sediment) * erode_speed).min(-delta_h).min(38.0);
                sediment += amount;
                grid.elevation_m[cy * w + cx] -= amount * (1.0 - tx) * (1.0 - ty);
                grid.elevation_m[cy * w + rx] -= amount * tx * (1.0 - ty);
                grid.elevation_m[(cy + 1) * w + cx] -= amount * (1.0 - tx) * ty;
                grid.elevation_m[(cy + 1) * w + rx] -= amount * tx * ty;
            }

            // Stop once droplet enters the ocean (deposit delta sediment softly).
            if height_new <= 0.0 {
                break;
            }

            speed = (speed * speed + (-delta_h) * gravity * 0.01).max(0.25).sqrt().min(6.0);
            water *= 1.0 - evaporate_speed;
            x = if grid.wrap_x {
                new_x.rem_euclid(wf)
            } else {
                new_x
            };
            y = new_y;
            if water < 0.08 {
                break;
            }
        }
    }
}
