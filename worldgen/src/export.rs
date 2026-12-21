//! Deterministic binary + JSON export for generated worlds (`world.json`,
//! `terrain.bin`, and `terrain_summary.bin`).
//!
//! All multi-byte integers and floats are little-endian. No rendering happens here.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::grid::WorldGrid;
use crate::types::{
    GENERATOR_VERSION, MaterialId, PlaceKind, ResourceSummary, SUMMARY_BIN_MAGIC,
    TERRAIN_BIN_MAGIC, TerrainClass, WorldManifest, WorldParams, WorldStats, cell_flags,
    resource_bits,
};

/// Ordered list of planar arrays written after the header of `terrain.bin`.
pub fn terrain_bin_fields() -> Vec<String> {
    vec![
        "elevation_m:f32".into(),
        "water_level_m:f32".into(),
        "bathymetry_m:f32".into(),
        "slope:f32".into(),
        "temperature_c:f32".into(),
        "moisture:f32".into(),
        "wind_x:f32".into(),
        "wind_y:f32".into(),
        "flow_accum:u32".into(),
        "basin_id:u32".into(),
        "plate_id:u16".into(),
        "flow_dir:u8".into(),
        "material_id:u8".into(),
        "biome_id:u8".into(),
        "resource_mask:u8".into(),
        "flags:u8".into(),
        "shade_seed:u8".into(),
        "parcel_id:u32".into(),
        "cover:u8".into(),
        "canopy:u8".into(),
        "species_a:u8".into(),
        "species_b:u8".into(),
        "species_mix:u8".into(),
        "stand_age:u8".into(),
        "precip_mm:f32".into(),
        "warm_month_c:f32".into(),
        "cold_month_c:f32".into(),
        "rock:u8".into(),
        "deposit:u8".into(),
        "soil_texture:u8".into(),
        "soil_base:u8".into(),
        "soil_depth:u8".into(),
        "drainage:u8".into(),
        "flood:u8".into(),
        "landform:u8".into(),
        "habitat:u8".into(),
        "heat_load:u8".into(),
        "exposure:u8".into(),
        "cold_pool:u8".into(),
    ]
}

/// Write `world.json`, `terrain.bin`, and `terrain_summary.bin` into `out_dir`.
pub fn write_world(
    out_dir: &Path,
    grid: &WorldGrid,
    manifest: &WorldManifest,
) -> std::io::Result<()> {
    fs::create_dir_all(out_dir)?;

    write_terrain_bin(&out_dir.join(&manifest.terrain_bin), grid)?;
    write_summary_bin(
        &out_dir.join(&manifest.terrain_summary_bin),
        grid,
        manifest.summary_width as usize,
        manifest.summary_height as usize,
    )?;

    let json = serde_json::to_string_pretty(manifest).map_err(std::io::Error::other)?;
    fs::write(out_dir.join("world.json"), json)?;
    Ok(())
}

/// The three exported files, encoded in memory (no file system), exactly as
/// [`write_world`] would write them. Used to generate worlds in the browser.
#[derive(Debug, Clone)]
pub struct EncodedWorld {
    pub terrain_bin: Vec<u8>,
    pub terrain_summary_bin: Vec<u8>,
    pub world_json: String,
}

/// Encode `terrain.bin`, `terrain_summary.bin` and `world.json` in memory.
pub fn encode_world(grid: &WorldGrid, manifest: &WorldManifest) -> std::io::Result<EncodedWorld> {
    let mut terrain_bin = Vec::with_capacity(32 + 52 * grid.len());
    encode_terrain_bin(&mut terrain_bin, grid)?;
    let mut terrain_summary_bin = Vec::new();
    encode_summary_bin(
        &mut terrain_summary_bin,
        grid,
        manifest.summary_width as usize,
        manifest.summary_height as usize,
    )?;
    let world_json = serde_json::to_string_pretty(manifest).map_err(std::io::Error::other)?;
    Ok(EncodedWorld {
        terrain_bin,
        terrain_summary_bin,
        world_json,
    })
}

/// Binary layout for `terrain.bin`:
/// - `[0..8]`   magic `SGWTERR1`
/// - `[8..12]`  generator_version (`u32` LE)
/// - `[12..16]` width (`u32` LE)
/// - `[16..20]` height (`u32` LE)
/// - `[20..24]` flags (`u32` LE; bit 0 = `wrap_x`, bit 1 = `wrap_y`)
/// - `[24..28]` sea_level_m (`f32` LE)
/// - `[28..32]` reserved (`u32` LE = 0)
/// - `[32..]`   contiguous planar arrays in the order given by `terrain_bin_fields()`,
///   each of length `width * height`, row-major (`y * width + x`).
pub fn write_terrain_bin(path: &Path, grid: &WorldGrid) -> std::io::Result<()> {
    let mut w = BufWriter::new(File::create(path)?);
    encode_terrain_bin(&mut w, grid)?;
    w.flush()
}

/// Encode `terrain.bin` (layout as in [`write_terrain_bin`]) into any writer, for example
/// a `Vec<u8>` when generating in the browser.
pub fn encode_terrain_bin(w: &mut impl Write, grid: &WorldGrid) -> std::io::Result<()> {
    w.write_all(TERRAIN_BIN_MAGIC)?;
    w.write_all(&GENERATOR_VERSION.to_le_bytes())?;
    w.write_all(&(grid.width as u32).to_le_bytes())?;
    w.write_all(&(grid.height as u32).to_le_bytes())?;
    let header_flags: u32 = u32::from(grid.wrap_x) | u32::from(grid.wrap_y) << 1;
    w.write_all(&header_flags.to_le_bytes())?;
    w.write_all(&grid.sea_level_m.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;

    write_f32_slice(w, &grid.elevation_m)?;
    write_f32_slice(w, &grid.water_level_m)?;
    write_f32_slice(w, &grid.bathymetry_m)?;
    write_f32_slice(w, &grid.slope)?;
    write_f32_slice(w, &grid.temperature_c)?;
    write_f32_slice(w, &grid.moisture)?;
    write_f32_slice(w, &grid.wind_x)?;
    write_f32_slice(w, &grid.wind_y)?;

    for &v in &grid.flow_accum {
        w.write_all(&v.to_le_bytes())?;
    }
    for &v in &grid.basin_id {
        w.write_all(&v.to_le_bytes())?;
    }
    for &v in &grid.plate_id {
        w.write_all(&v.to_le_bytes())?;
    }
    w.write_all(&grid.flow_dir)?;
    let mats: Vec<u8> = grid.material_id.iter().map(|&m| m as u8).collect();
    w.write_all(&mats)?;
    let biomes: Vec<u8> = grid.biome_id.iter().map(|&b| b as u8).collect();
    w.write_all(&biomes)?;
    w.write_all(&grid.resource_mask)?;
    w.write_all(&grid.flags)?;
    w.write_all(&grid.shade_seed)?;
    for &v in &grid.parcel_id {
        w.write_all(&v.to_le_bytes())?;
    }
    let lc = &grid.land_cover;
    for layer in [
        &lc.cover,
        &lc.canopy,
        &lc.species_a,
        &lc.species_b,
        &lc.species_mix,
        &lc.stand_age,
    ] {
        w.write_all(layer)?;
    }
    // Version 3: landscape layers (geology, soils, topoclimate, habitats).
    write_f32_slice(w, &grid.precip_mm)?;
    write_f32_slice(w, &grid.warm_month_c)?;
    write_f32_slice(w, &grid.cold_month_c)?;
    for layer in [
        &grid.rock,
        &grid.deposit,
        &grid.soil_texture,
        &grid.soil_base,
        &grid.soil_depth,
        &grid.drainage,
        &grid.flood,
        &grid.landform,
        &grid.habitat,
        &grid.heat_load,
        &grid.exposure,
        &grid.cold_pool,
    ] {
        w.write_all(layer)?;
    }
    Ok(())
}

/// Binary layout for `terrain_summary.bin` (immutable read-only input for `sim` per ADR 0023):
/// - `[0..8]`   magic `SGWSUMM1`
/// - `[8..12]`  generator_version (`u32` LE)
/// - `[12..16]` summary_width (`u32` LE)
/// - `[16..20]` summary_height (`u32` LE)
/// - `[20..24]` flags (`u32` LE; bit 0 = `wrap_x`, bit 1 = `wrap_y`)
/// - `[24..]`   planar arrays of length `summary_width * summary_height`:
///   - `elevation_u8` (`0` = sea level or below, `1..=255` = land height scaled over 0..5500m)
///   - `terrain_class` (`TerrainClass` as `u8`)
///   - `basin_id` (`u16` LE, clamped to `u16::MAX`)
pub fn write_summary_bin(
    path: &Path,
    grid: &WorldGrid,
    sw: usize,
    sh: usize,
) -> std::io::Result<()> {
    let mut w = BufWriter::new(File::create(path)?);
    encode_summary_bin(&mut w, grid, sw, sh)?;
    w.flush()
}

/// Encode `terrain_summary.bin` (layout as in [`write_summary_bin`]) into any writer.
pub fn encode_summary_bin(
    w: &mut impl Write,
    grid: &WorldGrid,
    sw: usize,
    sh: usize,
) -> std::io::Result<()> {
    w.write_all(SUMMARY_BIN_MAGIC)?;
    w.write_all(&GENERATOR_VERSION.to_le_bytes())?;
    w.write_all(&(sw as u32).to_le_bytes())?;
    w.write_all(&(sh as u32).to_le_bytes())?;
    w.write_all(&(u32::from(grid.wrap_x) | u32::from(grid.wrap_y) << 1).to_le_bytes())?;

    let div_x = (grid.width / sw.max(1)).max(1);
    let div_y = (grid.height / sh.max(1)).max(1);
    let count = sw * sh;
    let mut elev_u8 = Vec::with_capacity(count);
    let mut class_u8 = Vec::with_capacity(count);
    let mut basin_u16 = Vec::with_capacity(count);

    for sy in 0..sh {
        for sx in 0..sw {
            let x = (sx * div_x + div_x / 2).min(grid.width - 1);
            let y = (sy * div_y + div_y / 2).min(grid.height - 1);
            let i = y * grid.width + x;
            let e = grid.elevation_m[i];
            let eu = if e <= 0.0 {
                0u8
            } else {
                ((e / 5500.0) * 254.0).clamp(1.0, 255.0).round() as u8
            };
            let tc = match grid.material_id[i] {
                MaterialId::DeepOcean | MaterialId::Ocean => TerrainClass::DeepWater,
                MaterialId::CoastalShelf => TerrainClass::CoastalWater,
                MaterialId::InlandLake | MaterialId::River => TerrainClass::InlandWater,
                MaterialId::SeaIce | MaterialId::GlacierIce => TerrainClass::Ice,
                MaterialId::Marsh => TerrainClass::Marsh,
                MaterialId::Desert => TerrainClass::Desert,
                MaterialId::HighlandRock => TerrainClass::Hills,
                MaterialId::MountainPeak | MaterialId::AlpineSnow => TerrainClass::Mountains,
                // Forest is a land-cover fact (`cover.rs`), whatever the biome material says.
                _ if crate::cover::is_forest(grid.land_cover.canopy[i]) => TerrainClass::Forest,
                _ => TerrainClass::Plains,
            };
            elev_u8.push(eu);
            class_u8.push(tc as u8);
            basin_u16.push(grid.basin_id[i].min(u16::MAX as u32) as u16);
        }
    }

    w.write_all(&elev_u8)?;
    w.write_all(&class_u8)?;
    for b in basin_u16 {
        w.write_all(&b.to_le_bytes())?;
    }
    Ok(())
}

fn write_f32_slice(w: &mut impl Write, data: &[f32]) -> std::io::Result<()> {
    for &v in data {
        w.write_all(&v.to_le_bytes())?;
    }
    Ok(())
}

/// Compute aggregate world stats from the grid and extracted features.
pub fn compute_stats(
    grid: &WorldGrid,
    _params: &WorldParams,
    river_pct: f32,
    lake_count: u32,
    places: &[crate::types::Place],
    routes: &[crate::types::Route],
    canals: &[crate::types::CandidateCanal],
) -> WorldStats {
    let mut land_cells = 0u32;
    let mut water_cells = 0u32;
    let mut river_cells = 0u32;
    let mut estuary_cells = 0u32;
    let mut elev_min = f32::INFINITY;
    let mut elev_max = f32::NEG_INFINITY;
    let mut biomes: BTreeMap<String, u32> = BTreeMap::new();
    let mut res = ResourceSummary::default();

    for i in 0..grid.len() {
        let e = grid.elevation_m[i];
        elev_min = elev_min.min(e);
        elev_max = elev_max.max(e);
        if grid.is_land(i) {
            land_cells += 1;
        } else {
            water_cells += 1;
        }
        let f = grid.flags[i];
        if (f & cell_flags::IS_RIVER) != 0 {
            river_cells += 1;
        }
        if (f & cell_flags::IS_ESTUARY) != 0 {
            estuary_cells += 1;
        }
        *biomes.entry(format!("{:?}", grid.biome_id[i])).or_insert(0) += 1;
        let m = grid.resource_mask[i];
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

    let count_kind = |k: PlaceKind| places.iter().filter(|p| p.kind == k).count() as u32;

    WorldStats {
        land_cells,
        water_cells,
        river_cells,
        estuary_cells,
        lake_count,
        harbour_count: count_kind(PlaceKind::Harbour),
        river_mouth_count: count_kind(PlaceKind::RiverMouth),
        inland_hub_count: count_kind(PlaceKind::InlandHub),
        strait_count: count_kind(PlaceKind::Strait),
        pass_count: count_kind(PlaceKind::Pass),
        sea_zone_count: count_kind(PlaceKind::SeaZone),
        route_count: routes.len() as u32,
        canal_candidate_count: canals.len() as u32,
        elevation_min_m: elev_min,
        elevation_max_m: elev_max,
        river_drains_to_ocean_pct: river_pct,
        biome_counts: biomes.into_iter().collect(),
        resource_cell_counts: res,
    }
}
