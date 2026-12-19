//! Climate (temperature, prevailing winds, moisture/rain shadows), Whittaker biomes,
//! Noita-style painted surface materials, seasonal ice, and causal resource placement.

use crate::grid::{D4_DX, D4_DY, WorldGrid};
use crate::noise::{GradientNoise, Rng, shade_hash};
use crate::types::{BiomeId, MaterialId, WorldParams, cell_flags, resource_bits};

pub fn run_climate_and_biomes(grid: &mut WorldGrid, params: &WorldParams, seed: u64) {
    let mut rng = Rng::from_seed(seed ^ 0xC11A_7E01);
    let temp_noise = GradientNoise::new(rng.derive_seed(1));
    let moisture_noise = GradientNoise::new(rng.derive_seed(2));
    let deposit_noise = GradientNoise::new(rng.derive_seed(3));

    let w = grid.width;
    let h = grid.height;
    let aspect = w as f32 / h as f32;

    // 1. Prevailing wind bands (trade winds, westerlies, polar easterlies) + temperature.
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        // Signed latitude in [-1, 1]; narrow if climate_span < 1.
        let lat = (v - 0.5) * 2.0 * params.climate_span.clamp(0.25, 1.0);
        let abs_lat = lat.abs();

        // Zonal prevailing winds (classic 3-cell approximation).
        let base_wx = if abs_lat < 0.34 {
            -0.88 // Tropical trade winds blow west
        } else if abs_lat < 0.68 {
            0.92 // Mid-latitude westerlies blow east
        } else {
            -0.55 // Polar easterlies blow west
        };
        let base_wy = if abs_lat < 0.34 {
            if lat >= 0.0 { -0.25 } else { 0.25 } // Toward ITCZ equator
        } else if abs_lat < 0.68 {
            if lat >= 0.0 { 0.20 } else { -0.20 }
        } else if lat >= 0.0 {
            -0.20
        } else {
            0.20
        };

        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let i = y * w + x;

            let wind_jitter =
                temp_noise.fbm_map(u, v, 2.4, aspect, 2, 2.0, 0.5, grid.wrap_x) * 0.32;
            let wx = base_wx;
            let wy = (base_wy + wind_jitter).clamp(-0.65, 0.65);
            let wlen = (wx * wx + wy * wy).sqrt().max(1e-4);
            grid.wind_x[i] = wx / wlen;
            grid.wind_y[i] = wy / wlen;

            // Latitude curve + elevation lapse rate (~6.8°C per 1000m).
            // Kept temperate-friendly so polar ice caps stay scenic without freezing half the map.
            let lat_temp = 33.0 - abs_lat.powf(1.48) * 45.0;
            let elev_m = grid.elevation_m[i].max(0.0);
            let lapse = (elev_m / 1000.0) * 6.8;
            let noise_c = temp_noise.fbm_map(u, v, 3.0, aspect, 3, 2.0, 0.5, grid.wrap_x) * 3.5;
            grid.temperature_c[i] = lat_temp - lapse + noise_c;
        }
    }

    // 2. Moisture transport along prevailing wind with orographic rain & rain shadows!
    // Trace upwind from each cell along `-wind` for up to 34 steps (fast, exact, no iteration bias).
    let mut precip = vec![0.0_f32; grid.len()];
    let max_trace = 36usize;
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let lat = ((v - 0.5) * 2.0 * params.climate_span).abs();
        // ITCZ wet belt near equator, subtropical dry belt around 0.25-0.38.
        let itcz = (-(lat * lat) / 0.045).exp() * 0.32;
        let sub_dry = (-((lat - 0.30).powi(2)) / 0.015).exp() * 0.24;

        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let i = y * w + x;
            let wx = grid.wind_x[i];
            let wy = grid.wind_y[i];

            let mut humidity = 0.28_f32;
            let mut prev_elev = grid.elevation_m[i].max(0.0);

            // Walk backward upwind, then replay forward conceptually using accumulated attenuation.
            let mut water_seen = 0.0_f32;
            let mut shadow = 0.0_f32;
            let mut cur_x = x as f32 + 0.5;
            let mut cur_y = y as f32 + 0.5;
            let mut local_rise = 0.0_f32;

            for step in 1..=max_trace {
                cur_x -= wx * 1.4;
                cur_y -= wy * 1.4;
                if cur_y < 0.0 || cur_y >= h as f32 {
                    break;
                }
                let sx = if grid.wrap_x {
                    (cur_x.floor() as i32).rem_euclid(w as i32) as usize
                } else if cur_x < 0.0 || cur_x >= w as f32 {
                    water_seen += 0.08 * (1.0 - step as f32 / (max_trace + 1) as f32);
                    break;
                } else {
                    cur_x.floor() as usize
                };
                let sy = cur_y.floor() as usize;
                let si = sy * w + sx;
                let weight = 1.0 - step as f32 / (max_trace + 1) as f32;
                let e = grid.elevation_m[si].max(0.0);

                if !grid.is_land(si) || grid.bathymetry_m[si] > 0.0 {
                    water_seen += 0.095 * weight;
                } else if e > prev_elev + 120.0 {
                    // Upwind mountain barrier steals moisture (rain shadow on leeward side).
                    shadow += ((e - prev_elev) / 1400.0).min(0.42) * weight;
                }
                if step == 1 && grid.is_land(i) && grid.elevation_m[i] > e + 40.0 {
                    // Orographic uplift right at our windward slope.
                    local_rise = ((grid.elevation_m[i] - e) / 480.0).clamp(0.0, 0.28);
                }
                prev_elev = prev_elev.max(e * 0.85);
            }

            // Rivers keep adjacent valleys slightly greener.
            let river_boost = if (grid.flags[i] & cell_flags::IS_RIVER) != 0 {
                0.24
            } else {
                0.0
            };

            let n = moisture_noise.fbm_map(u, v, 3.8, aspect, 3, 2.0, 0.5, grid.wrap_x) * 0.14;
            humidity += water_seen.min(0.62) + local_rise + itcz + river_boost + n - shadow - sub_dry;
            precip[i] = humidity.clamp(0.0, 1.0);
        }
    }

    // Light box blur for smooth natural climate transitions.
    for y in 0..h {
        for x in 0..w {
            let mut sum = precip[y * w + x] * 2.0;
            let mut wt = 2.0_f32;
            for d in 0..4 {
                if let Some((nx, ny)) = grid.step(x, y, D4_DX[d], D4_DY[d]) {
                    sum += precip[ny * w + nx];
                    wt += 1.0;
                }
            }
            grid.moisture[y * w + x] = (sum / wt).clamp(0.0, 1.0);
        }
    }

    // Reweight river moisture by accumulation so major rivers visibly support fertile valleys.
    for i in 0..grid.len() {
        if (grid.flags[i] & cell_flags::IS_RIVER) != 0 {
            let boost = ((grid.flow_accum[i] as f32).ln() * 0.04).clamp(0.05, 0.28);
            grid.moisture[i] = (grid.moisture[i] + boost).min(1.0);
        }
    }

    // 3. Assign BiomeId, MaterialId (Noita-style palette layer), seasonal ice, and shade seed.
    let seed_shade = rng.derive_seed(77);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let e = grid.elevation_m[i];
            let temp = grid.temperature_c[i];
            let moist = grid.moisture[i];
            let slope = grid.slope[i];
            let flags = grid.flags[i];
            grid.shade_seed[i] = shade_hash(seed_shade, x as u32, y as u32);

            if !grid.is_land(i) {
                let depth = grid.bathymetry_m[i];
                if temp < -2.8 {
                    grid.biome_id[i] = BiomeId::PolarIce;
                    grid.material_id[i] = MaterialId::SeaIce;
                    grid.flags[i] |= cell_flags::SEASONAL_ICE;
                } else {
                    if temp < 1.8 {
                        grid.flags[i] |= cell_flags::SEASONAL_ICE;
                    }
                    grid.biome_id[i] = BiomeId::Ocean;
                    grid.material_id[i] = if depth < 240.0 {
                        MaterialId::CoastalShelf
                    } else if depth < 1650.0 {
                        MaterialId::Ocean
                    } else {
                        MaterialId::DeepOcean
                    };
                }
                continue;
            }

            if grid.bathymetry_m[i] > 0.0 {
                grid.biome_id[i] = BiomeId::Lake;
                grid.material_id[i] = if temp < -1.5 {
                    MaterialId::SeaIce
                } else {
                    MaterialId::InlandLake
                };
                continue;
            }

            if (flags & cell_flags::IS_RIVER) != 0 {
                grid.biome_id[i] = BiomeId::Wetland;
                grid.material_id[i] = MaterialId::River;
                continue;
            }

            // Alpine peaks / permanent glaciers.
            if e > 2550.0 || (e > 1950.0 && temp < -4.0) {
                grid.biome_id[i] = BiomeId::Alpine;
                grid.material_id[i] = if temp < -10.0 {
                    MaterialId::GlacierIce
                } else if temp < 1.5 || e > 2950.0 {
                    MaterialId::AlpineSnow
                } else {
                    MaterialId::MountainPeak
                };
                continue;
            }
            if e > 1650.0 || slope > 290.0 {
                grid.biome_id[i] = BiomeId::Alpine;
                grid.material_id[i] = if temp < -3.0 {
                    MaterialId::AlpineSnow
                } else {
                    MaterialId::HighlandRock
                };
                continue;
            }

            // Coastal beaches and marshy deltas.
            if (flags & cell_flags::IS_COAST) != 0 && e < 130.0 && temp > -1.0 {
                if moist > 0.68 || grid.flow_accum[i] > 28 {
                    grid.biome_id[i] = BiomeId::Wetland;
                    grid.material_id[i] = MaterialId::Marsh;
                } else {
                    grid.biome_id[i] = BiomeId::Grassland;
                    grid.material_id[i] = MaterialId::Sand;
                }
                continue;
            }

            // Alluvial fertile valleys near mid/large rivers.
            if grid.flow_accum[i] > 18 && e < 620.0 && temp > 4.0 && moist > 0.25 {
                grid.biome_id[i] = BiomeId::Grassland;
                grid.material_id[i] = MaterialId::Alluvium;
                continue;
            }

            // Whittaker-style biome & surface material classification.
            let (biome, mat) = if temp < -6.0 {
                (BiomeId::PolarIce, MaterialId::GlacierIce)
            } else if temp < 1.5 {
                (BiomeId::Tundra, MaterialId::Tundra)
            } else if temp < 9.5 {
                if moist > 0.44 {
                    (BiomeId::BorealForest, MaterialId::BorealForest)
                } else if moist > 0.26 {
                    (BiomeId::Steppe, MaterialId::Steppe)
                } else {
                    (BiomeId::Tundra, MaterialId::Tundra)
                }
            } else if temp < 20.5 {
                if moist > 0.56 {
                    (BiomeId::TemperateForest, MaterialId::TemperateForest)
                } else if moist > 0.36 {
                    if e < 520.0 && slope < 95.0 {
                        (BiomeId::Grassland, MaterialId::FarmlandPlain)
                    } else {
                        (BiomeId::Grassland, MaterialId::Grassland)
                    }
                } else if moist > 0.20 {
                    (BiomeId::Steppe, MaterialId::Steppe)
                } else {
                    (BiomeId::Desert, MaterialId::Desert)
                }
            } else if moist > 0.64 {
                (BiomeId::TropicalRainforest, MaterialId::TropicalRainforest)
            } else if moist > 0.38 {
                (BiomeId::Savanna, MaterialId::Savanna)
            } else if moist > 0.22 {
                (BiomeId::Steppe, MaterialId::Steppe)
            } else {
                (BiomeId::Desert, MaterialId::Desert)
            };

            grid.biome_id[i] = biome;
            grid.material_id[i] = mat;
        }
    }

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

            let n_coal = deposit_noise.fbm_map(u, v, 7.5, aspect, 3, 2.0, 0.5, grid.wrap_x);
            let n_oil = deposit_noise.fbm_map(
                u + 0.41,
                v + 0.29,
                6.8,
                aspect,
                3,
                2.0,
                0.5,
                grid.wrap_x,
            );
            let n_iron = deposit_noise.fbm_map(
                u + 0.73,
                v + 0.11,
                8.2,
                aspect,
                3,
                2.0,
                0.5,
                grid.wrap_x,
            );

            if grid.is_land(i) && grid.bathymetry_m[i] <= 0.0 {
                // Food: river alluvium, fertile farmland plains, wet savannas.
                if matches!(mat, MaterialId::Alluvium | MaterialId::FarmlandPlain)
                    || (mat == MaterialId::Grassland && grid.moisture[i] > 0.46 && e < 450.0)
                {
                    mask |= resource_bits::FOOD;
                }
                // Timber: forests.
                if matches!(
                    mat,
                    MaterialId::TemperateForest
                        | MaterialId::BorealForest
                        | MaterialId::TropicalRainforest
                ) {
                    mask |= resource_bits::TIMBER;
                }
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
                if matches!(mat, MaterialId::Desert | MaterialId::Steppe | MaterialId::Marsh)
                    && e < 620.0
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
