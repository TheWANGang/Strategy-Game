//! Regional climate and topoclimate.
//!
//! A map is about 50 km across, so it sits inside one regional climate
//! (`ClimateRegime`). Variety within it comes from the land, as it does in real
//! country of that size:
//!
//! - **Height**: about 6 °C cooler per 1,000 m, and wetter with height.
//! - **Orographic rain and rain shadow**: air forced up windward slopes drops rain;
//!   the lee of a ridge is drier (traced upwind over ~15 km).
//! - **Continentality**: winters colder and summers warmer away from the sea.
//! - **Aspect (heat load)**: sun-facing slopes are warmer and drier than shaded ones
//!   (McCune & Keon 2002).
//! - **Cold-air pooling**: still nights drain cold air into hollows and valley floors,
//!   making frost pockets.
//! - **Exposure**: ridges and summits catch the wind.
//!
//! Surface habitats, soils and materials are decided afterwards in `landscape.rs`;
//! resources in [`assign_resources`].

use crate::grid::{D4_DX, D4_DY, WorldGrid};
use crate::noise::{GradientNoise, Rng};
use crate::types::{MaterialId, WorldParams, resource_bits};
use crate::fmath::DetMath;

/// Lapse rate, °C per metre.
pub const LAPSE_C_PER_M: f32 = 0.0062;

pub fn run_climate(grid: &mut WorldGrid, params: &WorldParams, seed: u64) {
    let mut rng = Rng::from_seed(seed ^ 0xC11A_7E01);
    let temp_noise = GradientNoise::new(rng.derive_seed(1));
    let moisture_noise = GradientNoise::new(rng.derive_seed(2));
    let w = grid.width;
    let h = grid.height;
    let n = grid.len();
    let aspect = w as f32 / h as f32;
    let cell_m = params.metres_per_cell.max(1.0);
    let wind_of = |spec: &crate::types::RegimeSpec| {
        let l = (spec.wind.0 * spec.wind.0 + spec.wind.1 * spec.wind.1)
            .sqrt()
            .max(1e-4);
        (spec.wind.0 / l, spec.wind.1 / l)
    };

    // Distance to the sea (cells), for continentality.
    let sea_dist = distance_to_sea(grid);
    // Broad relief, for orographic effects (air flows over hills, not every hummock).
    let land_e: Vec<f32> = grid.elevation_m.iter().map(|e| e.max(0.0)).collect();
    let smooth_e = blur(grid, &blur(grid, &land_e, 3), 3);
    // Local relief, for exposure and cold-air pooling.
    let local_mean = blur(grid, &land_e, 4);

    let mut precip = vec![0.0_f32; n];
    let trace_cells = (15_000.0 / cell_m).clamp(10.0, 400.0) as usize;
    let step = 2.0_f32;
    // Latitude per cell: the belts' edges wander by a few degrees with broad noise, so a
    // climate boundary is a meandering front, never a straight row.
    if grid.wrap_y {
        let front = GradientNoise::new(rng.derive_seed(3));
        grid.zonal_lat = (0..n)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let u = (x as f32 + 0.5) / w as f32;
                let v = (y as f32 + 0.5) / h as f32;
                let wobble = front.fbm_map(u, v, 3.0, aspect, 3, 2.0, 0.5, grid.wrap()) * 0.05;
                ((v + wobble) * std::f32::consts::TAU).dsin().abs()
            })
            .collect();
    }
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        // Small latitude gradient across a regional map (zero for its centre). A world that
        // wraps in y takes everything from its zonal climate instead.
        let lat = (params.latitude_centre + (v - 0.5) * 2.0 * params.climate_span.clamp(0.0, 1.0))
            .clamp(-1.0, 1.0)
            .abs();
        let lat0 = params.latitude_centre.abs().clamp(0.0, 1.0);
        let lat_offset = if params.wrap_y {
            0.0
        } else {
            -(lat.dpowf(1.48) - lat0.dpowf(1.48)) * 45.0
        };
        // Which way the midday sun lies: toward the equator. On a torus that flips with the
        // hemisphere (the sign of the periodic latitude's slope).
        let sun_toward_y = if params.wrap_y {
            let vv = v * std::f32::consts::TAU;
            // d|lat|/dv has the sign of sin * cos; the equator lies the other way.
            -(vv.dsin() * vv.dcos()).signum()
        } else if params.latitude_centre >= 0.0 {
            -1.0
        } else {
            1.0
        };
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let i = y * w + x;
            let spec = params.spec_cell(&grid.zonal_lat, i);
            let (wx, wy) = wind_of(&spec);
            grid.wind_x[i] = wx;
            grid.wind_y[i] = wy;
            let z = land_e[i];

            // --- Temperature -------------------------------------------------------
            let noise_c = temp_noise.fbm_map(u, v, 2.0, aspect, 2, 2.0, 0.5, grid.wrap()) * 0.6;
            let mean = spec.mean_c + lat_offset - z * LAPSE_C_PER_M + noise_c;
            // Continentality widens the seasonal range inland.
            let inland_km = sea_dist[i] * cell_m / 1000.0;
            let range = spec.range_c * (0.85 + 0.25 * (1.0 - (-inland_km / 20.0).dexp()));

            // Aspect: heat load from slope facing the sun. Latitude grows with y, so in
            // the northern hemisphere the equator, and the midday sun, lie toward -y.
            let gx = (sample(grid, &land_e, x, y, 1, 0) - sample(grid, &land_e, x, y, -1, 0))
                / (2.0 * cell_m);
            let gy = (sample(grid, &land_e, x, y, 0, 1) - sample(grid, &land_e, x, y, 0, -1))
                / (2.0 * cell_m);
            let sun_y = sun_toward_y;
            // Downhill direction is -grad; a slope facing the sun descends toward it.
            let facing = (-gy * sun_y).clamp(-1.0, 1.0);
            let heat =
                (facing * 3.0).clamp(-1.0, 1.0) * ((gx * gx + gy * gy).sqrt() * 4.0).min(1.0);
            grid.heat_load[i] = (128.0 + heat * 127.0) as u8;

            // Exposure (ridges, summits) and cold-air pooling (hollows, valley floors).
            let tpi = z - local_mean[i];
            let expo =
                ((tpi / 40.0).clamp(-1.0, 1.0) * 0.5 + 0.5) * (0.6 + 0.4 * (z / 800.0).min(1.0));
            grid.exposure[i] = (expo.clamp(0.0, 1.0) * 255.0) as u8;
            let slope_frac = (gx * gx + gy * gy).sqrt();
            let pool = ((-tpi / 30.0).clamp(0.0, 1.0) * (1.0 - (slope_frac * 8.0).min(1.0)))
                .clamp(0.0, 1.0);
            grid.cold_pool[i] = (pool * 255.0) as u8;

            // Mean annual air temperature at this height; local sun and frost effects are kept
            // in the monthly fields and `heat_load` / `cold_pool`.
            grid.temperature_c[i] = mean;
            grid.warm_month_c[i] = mean + range * 0.5 + heat * 1.5;
            grid.cold_month_c[i] = mean - range * 0.5 - pool * 3.0 - expo * 1.0;

            // --- Precipitation -----------------------------------------------------
            // Rain shadow: highest broad relief upwind within the trace distance.
            let mut barrier = 0.0_f32;
            let mut sea_upwind = 0.0_f32;
            let (mut cx, mut cy) = (x as f32 + 0.5, y as f32 + 0.5);
            for k in 1..=(trace_cells as f32 / step) as usize {
                cx -= wx * step;
                cy -= wy * step;
                if grid.wrap_y {
                    cy = cy.rem_euclid(h as f32);
                } else if cy < 0.0 || cy >= h as f32 {
                    break;
                }
                let sx = if grid.wrap_x {
                    (cx.floor() as i32).rem_euclid(w as i32) as usize
                } else if cx < 0.0 || cx >= w as f32 {
                    break;
                } else {
                    cx.floor() as usize
                };
                let si = cy.floor() as usize * w + sx;
                let fade = 1.0 - k as f32 * step / trace_cells as f32;
                barrier = barrier.max((smooth_e[si] - smooth_e[i]) * fade);
                if !grid.is_land(si) {
                    sea_upwind += fade;
                }
            }
            let shadow = 1.0 - 0.5 * (1.0 - (-barrier.max(0.0) / 450.0).dexp());
            // Orographic uplift on windward slopes of the broad relief.
            let sgx = (sample(grid, &smooth_e, x, y, 1, 0) - sample(grid, &smooth_e, x, y, -1, 0))
                / (2.0 * cell_m);
            let sgy = (sample(grid, &smooth_e, x, y, 0, 1) - sample(grid, &smooth_e, x, y, 0, -1))
                / (2.0 * cell_m);
            let upslope = (sgx * wx + sgy * wy).max(0.0);
            let oro = (upslope * 12.0).min(0.6);
            let height_gain = 1.0 + z * 0.0009;
            let sea_air = 1.0 + (sea_upwind / (trace_cells as f32 / step)).min(1.0) * 0.12;
            let nz = moisture_noise.fbm_map(u, v, 2.5, aspect, 3, 2.0, 0.5, grid.wrap()) * 0.08;
            precip[i] = spec.precip_mm * shadow * (1.0 + oro) * height_gain * sea_air * (1.0 + nz);
        }
    }
    grid.precip_mm = blur(grid, &precip, 1);

    // Water balance: precipitation against evaporative demand (a Thornthwaite-like
    // estimate from warmth), with summer drought biting harder. 0 = arid, 1 = sodden.
    for i in 0..n {
        let t = grid.temperature_c[i];
        let warm = grid.warm_month_c[i];
        let pet = (350.0 + 32.0 * t.max(-5.0) + 12.0 * warm.max(0.0)).max(150.0)
            * (1.0 + params.spec_cell(&grid.zonal_lat, i).summer_drought * 0.6);
        let ratio = grid.precip_mm[i] / pet;
        grid.moisture[i] = ((ratio - 0.15) / 1.9).clamp(0.0, 1.0);
    }
}

fn distance_to_sea(grid: &WorldGrid) -> Vec<f32> {
    let w = grid.width;
    let n = grid.len();
    let mut d = vec![f32::MAX; n];
    let mut q = std::collections::VecDeque::new();
    for (i, di) in d.iter_mut().enumerate() {
        if !grid.is_land(i) && grid.bathymetry_m[i] > 0.0 {
            *di = 0.0;
            q.push_back(i);
        }
    }
    while let Some(i) = q.pop_front() {
        let (x, y) = (i % w, i / w);
        for k in 0..4 {
            if let Some((nx, ny)) = grid.step(x, y, D4_DX[k], D4_DY[k]) {
                let ni = ny * w + nx;
                if d[ni] > d[i] + 1.0 {
                    d[ni] = d[i] + 1.0;
                    q.push_back(ni);
                }
            }
        }
    }
    for v in &mut d {
        if *v == f32::MAX {
            *v = 1e4;
        }
    }
    d
}

#[inline]
fn sample(grid: &WorldGrid, f: &[f32], x: usize, y: usize, dx: i32, dy: i32) -> f32 {
    match grid.step(x, y, dx, dy) {
        Some((nx, ny)) => f[ny * grid.width + nx],
        None => f[y * grid.width + x],
    }
}

/// Separable box blur of radius `r` cells.
pub fn blur(grid: &WorldGrid, src: &[f32], r: i32) -> Vec<f32> {
    let w = grid.width;
    let h = grid.height;
    let mut tmp = vec![0.0; src.len()];
    for y in 0..h {
        for x in 0..w {
            let (mut s, mut c) = (0.0, 0.0);
            for dx in -r..=r {
                if let Some((nx, _)) = grid.step(x, y, dx, 0) {
                    s += src[y * w + nx];
                    c += 1.0;
                }
            }
            tmp[y * w + x] = s / c;
        }
    }
    let mut out = vec![0.0; src.len()];
    for y in 0..h {
        for x in 0..w {
            let (mut s, mut c) = (0.0, 0.0);
            for dy in -r..=r {
                if let Some((_, ny)) = grid.step(x, y, 0, dy) {
                    s += tmp[ny * w + x];
                    c += 1.0;
                }
            }
            out[y * w + x] = s / c;
        }
    }
    out
}

/// Causal resource deposits, from geology, surface material and climate.
pub fn assign_resources(grid: &mut WorldGrid, params: &WorldParams, seed: u64) {
    let mut rng = Rng::from_seed(seed ^ 0xC11A_7E01);
    let _ = rng.derive_seed(1);
    let _ = rng.derive_seed(2);
    let deposit_noise = GradientNoise::new(rng.derive_seed(3));
    let w = grid.width;
    let h = grid.height;
    let aspect = w as f32 / h as f32;

    // 4. Causal geological resource deposits (including dormant Industrial Coal & Modern Oil).
    grid.resource_mask.fill(0);
    let coal_thresh = 0.42 + (1.0 - params.resource_spread) * 0.14;
    let oil_thresh = 0.36 + (1.0 - params.resource_spread) * 0.16;
    let iron_thresh = 0.30 + (1.0 - params.resource_spread) * 0.14;

    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let i = y * w + x;
            let mat = grid.material_id[i];
            let e = grid.elevation_m[i];
            let slope = grid.slope[i];
            let mut mask = 0u8;

            let n_coal = deposit_noise.fbm_map(u, v, 7.5, aspect, 3, 2.0, 0.5, grid.wrap());
            let n_oil =
                deposit_noise.fbm_map(u + 0.41, v + 0.29, 6.8, aspect, 3, 2.0, 0.5, grid.wrap());
            let n_iron =
                deposit_noise.fbm_map(u + 0.73, v + 0.11, 8.2, aspect, 3, 2.0, 0.5, grid.wrap());

            if grid.is_land(i) && grid.bathymetry_m[i] <= 0.0 {
                // Food: river alluvium, fertile farmland plains, wet savannas.
                if matches!(mat, MaterialId::Alluvium | MaterialId::FarmlandPlain)
                    || (mat == MaterialId::Grassland && grid.moisture[i] > 0.46 && e < 450.0)
                {
                    mask |= resource_bits::FOOD;
                }
                // Timber is set from the land cover (`cover::apply_timber`).
                // Stone: uplands / moderate rock slopes.
                if matches!(mat, MaterialId::HighlandRock | MaterialId::MountainPeak)
                    || (e > 900.0 && slope > 160.0)
                {
                    mask |= resource_bits::STONE;
                }
                // Iron: highland/mountain ridges & tectonic belts.
                if e > 650.0 && e < 2600.0 && slope > 105.0 && n_iron > iron_thresh - 0.15 {
                    mask |= resource_bits::IRON;
                }
                // Coal: sedimentary foothills / old highland basins.
                if e > 160.0 && e < 1350.0 && slope < 220.0 && n_coal > coal_thresh - 0.22 {
                    mask |= resource_bits::COAL;
                }
                // Oil: arid/desert/steppe lowlands & marshy deltas.
                if matches!(
                    mat,
                    MaterialId::Desert | MaterialId::Steppe | MaterialId::Marsh
                ) && e < 620.0
                    && n_oil > oil_thresh - 0.22
                {
                    mask |= resource_bits::OIL;
                }
            } else if mat == MaterialId::CoastalShelf && n_oil > oil_thresh - 0.14 {
                // Offshore coastal shelf oil reserves (modern era!).
                mask |= resource_bits::OIL;
            }

            grid.resource_mask[i] = mask;
        }
    }
}
