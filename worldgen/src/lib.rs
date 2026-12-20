//! Experimental procedural world generator (data only — no rendering, no sim).
//!
//! Pipeline (per ADR 0019 and ADR 0023):
//! 1. Macro preset shaping + static fake tectonics + domain-warped fBm/ridged noise.
//! 2. Sea-level calibration + light particle hydraulic erosion.
//! 3. Priority-Flood depression filling + basin labeling + D8 flow/river extraction.
//! 4. Temperature + prevailing-wind moisture/rain shadows + Whittaker biomes/materials + resources.
//!    Then land cover: cover class, canopy, stand species and age per cell (`cover.rs`).
//! 5. Feature recognition (harbours, river mouths, straits, passes, inland hubs, sea zones,
//!    pruned A* routes, candidate canal isthmuses) + start fairness validation.

pub mod climate;
pub mod coast;
pub mod cover;
pub mod detail;
pub mod export;
pub mod features;
pub mod geology;
pub mod grid;
pub mod hamlet;
pub mod hydrology;
pub mod landforms;
pub mod landmarks;
pub mod landscape;
pub mod noise;
pub mod parcels;
pub mod terrain;
pub mod types;

use grid::WorldGrid;
use noise::Rng;
use types::{GENERATOR_VERSION, WorldManifest, WorldParams};

/// Output of generating a single world.
#[derive(Debug, Clone)]
pub struct GeneratedWorld {
    pub grid: WorldGrid,
    pub manifest: WorldManifest,
}

/// Generate a world, retrying deterministically from `params.seed` up to `params.max_attempts`
/// until validation passes (otherwise returning the best-scoring attempt with warnings).
pub fn generate_world(params: &WorldParams) -> GeneratedWorld {
    let mut seed_rng = Rng::from_seed(params.seed);
    let attempts = params.max_attempts.max(1);
    let mut best: Option<GeneratedWorld> = None;

    for attempt in 1..=attempts {
        let attempt_seed = if attempt == 1 {
            params.seed
        } else {
            seed_rng.derive_seed(attempt as u64 * 0x9E37)
        };
        let candidate = generate_once(params, attempt_seed, attempt);
        if candidate.manifest.validation.passed {
            return candidate;
        }
        let replace = match &best {
            None => true,
            Some(prev) => {
                let c_ok = candidate.manifest.validation.all_starts_connected as u8
                    + candidate.manifest.validation.viable_starts as u8
                    + candidate.manifest.validation.has_choke_points as u8;
                let p_ok = prev.manifest.validation.all_starts_connected as u8
                    + prev.manifest.validation.viable_starts as u8
                    + prev.manifest.validation.has_choke_points as u8;
                c_ok > p_ok
                    || (c_ok == p_ok
                        && candidate.manifest.validation.fairness_spread
                            < prev.manifest.validation.fairness_spread)
            }
        };
        if replace {
            best = Some(candidate);
        }
    }

    best.expect("attempts >= 1 always produces a candidate")
}

/// Run the full generation pipeline once for a specific seed.
pub fn generate_once(params: &WorldParams, seed: u64, attempt: u32) -> GeneratedWorld {
    let width = params.width.max(64) as usize;
    let height = params.height.max(64) as usize;
    let div = params.summary_divisor.max(1) as usize;
    let summary_width = (width / div).max(32) as u32;
    let summary_height = (height / div).max(32) as u32;

    let mut grid = WorldGrid::new(width, height, params.wrap_x, params.wrap_y);
    terrain::generate_terrain(&mut grid, params, seed);
    let (river_pct, lake_count) = hydrology::run_hydrology(&mut grid, params);
    climate::run_climate(&mut grid, params, seed);
    landscape::run_landscape(&mut grid, params, seed);
    landmarks::find_landmarks(&mut grid, params);
    climate::assign_resources(&mut grid, params, seed);
    grid.land_cover = cover::run_land_cover(&grid, params, seed);
    cover::apply_timber(&mut grid);
    let extracted = features::extract_features(&mut grid, params, attempt);
    let (parcels, parcel_edges) = parcels::build_parcels(&mut grid, seed);

    let stats = export::compute_stats(
        &grid,
        params,
        river_pct,
        lake_count,
        &extracted.places,
        &extracted.routes,
        &extracted.candidate_canals,
    );

    let manifest = WorldManifest {
        generator_version: GENERATOR_VERSION,
        params: params.clone(),
        chosen_seed: seed,
        sea_level_m: grid.sea_level_m,
        terrain_bin: "terrain.bin".to_string(),
        terrain_summary_bin: "terrain_summary.bin".to_string(),
        terrain_bin_fields: export::terrain_bin_fields(),
        summary_width,
        summary_height,
        validation: extracted.validation,
        stats,
        plates: grid.plates.clone(),
        basins: grid.basins.clone(),
        places: extracted.places,
        routes: extracted.routes,
        candidate_canals: extracted.candidate_canals,
        starts: extracted.starts,
        parcels,
        parcel_edges,
        rock_forms: grid.rock_forms.clone(),
    };

    GeneratedWorld { grid, manifest }
}
