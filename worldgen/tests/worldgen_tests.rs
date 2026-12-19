use std::fs;
use std::path::PathBuf;

use worldgen::export::write_world;
use worldgen::generate_world;
use worldgen::types::{
    GENERATOR_VERSION, PlaceKind, SUMMARY_BIN_MAGIC, TERRAIN_BIN_MAGIC, WorldParams, WorldPreset,
};

#[test]
fn deterministic_output_same_seed() {
    let mut params = WorldParams::from_preset(WorldPreset::Continents, 1337, 4);
    params.width = 160;
    params.height = 96;
    params.erosion_droplets = 4_000;

    let a = generate_world(&params);
    let b = generate_world(&params);

    assert_eq!(a.manifest.chosen_seed, b.manifest.chosen_seed);
    assert_eq!(a.grid.elevation_m.len(), b.grid.elevation_m.len());
    for i in 0..a.grid.len() {
        assert_eq!(
            a.grid.elevation_m[i].to_bits(),
            b.grid.elevation_m[i].to_bits()
        );
        assert_eq!(a.grid.material_id[i], b.grid.material_id[i]);
        assert_eq!(a.grid.biome_id[i], b.grid.biome_id[i]);
        assert_eq!(a.grid.resource_mask[i], b.grid.resource_mask[i]);
        assert_eq!(a.grid.flags[i], b.grid.flags[i]);
        assert_eq!(a.grid.shade_seed[i], b.grid.shade_seed[i]);
    }
    assert_eq!(a.manifest.places.len(), b.manifest.places.len());
    assert_eq!(a.manifest.routes.len(), b.manifest.routes.len());
}

#[test]
fn all_presets_produce_valid_graphs_and_draining_rivers() {
    for preset in WorldPreset::all() {
        let mut params = WorldParams::from_preset(preset, 7, 4);
        params.width = 256;
        params.height = 128;
        params.erosion_droplets = 8_000;
        let world = generate_world(&params);
        let m = &world.manifest;

        assert!(
            m.stats.river_drains_to_ocean_pct >= 99.0,
            "{:?} river drainage too low: {}",
            preset,
            m.stats.river_drains_to_ocean_pct
        );
        assert!(m.stats.river_cells > 0, "{:?} had no river cells", preset);
        assert!(
            m.stats.harbour_count + m.stats.river_mouth_count >= 4,
            "{:?} too few coastal ports",
            preset
        );
        assert!(m.stats.route_count > 0, "{:?} had no routes", preset);

        // Every route references valid place IDs and in-bounds pixel coordinates.
        let max_id = m.places.iter().map(|p| p.id).max().unwrap_or(0);
        for r in &m.routes {
            assert!(r.a <= max_id && r.b <= max_id);
            for &[px, py] in &r.path {
                assert!((px as u32) < params.width);
                assert!((py as u32) < params.height);
            }
        }

        // Starts point to real coastal places.
        for s in &m.starts {
            let p = m.places.iter().find(|p| p.id == s.place_id);
            assert!(p.is_some());
            let kind = p.map(|p| p.kind);
            assert!(matches!(kind, Some(PlaceKind::Harbour | PlaceKind::RiverMouth)));
        }
    }
}

#[test]
fn binary_export_headers_and_exact_sizes() {
    let mut params = WorldParams::from_preset(WorldPreset::Archipelago, 99, 3);
    params.width = 128;
    params.height = 64;
    params.summary_divisor = 2;
    params.erosion_droplets = 2_000;

    let world = generate_world(&params);
    let tmp: PathBuf = std::env::temp_dir().join("sg_worldgen_test_export");
    let _ = fs::remove_dir_all(&tmp);
    write_world(&tmp, &world.grid, &world.manifest).expect("write_world failed");

    let terr = fs::read(tmp.join("terrain.bin")).expect("read terrain.bin");
    assert_eq!(&terr[0..8], TERRAIN_BIN_MAGIC);
    assert_eq!(
        u32::from_le_bytes(terr[8..12].try_into().expect("ver")),
        GENERATOR_VERSION
    );
    assert_eq!(
        u32::from_le_bytes(terr[12..16].try_into().expect("w")),
        128
    );
    assert_eq!(
        u32::from_le_bytes(terr[16..20].try_into().expect("h")),
        64
    );
    // Header (32) + 8*f32(32) + 2*u32(8) + 1*u16(2) + 6*u8(6) = 48 bytes per cell.
    assert_eq!(terr.len(), 32 + 128 * 64 * 48);

    let summ = fs::read(tmp.join("terrain_summary.bin")).expect("read terrain_summary.bin");
    assert_eq!(&summ[0..8], SUMMARY_BIN_MAGIC);
    assert_eq!(
        u32::from_le_bytes(summ[12..16].try_into().expect("sw")),
        64
    );
    assert_eq!(
        u32::from_le_bytes(summ[16..20].try_into().expect("sh")),
        32
    );
    // Header (24) + (u8 + u8 + u16 = 4 bytes per summary cell).
    assert_eq!(summ.len(), 24 + 64 * 32 * 4);

    let manifest_txt = fs::read_to_string(tmp.join("world.json")).expect("read world.json");
    let parsed: serde_json::Value = serde_json::from_str(&manifest_txt).expect("valid json");
    assert_eq!(parsed["generator_version"], GENERATOR_VERSION);

    let _ = fs::remove_dir_all(&tmp);
}
