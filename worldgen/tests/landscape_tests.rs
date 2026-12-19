//! Landscape: geology, landform evolution, topoclimate, soils and habitats.

use std::collections::HashSet;

use worldgen::generate_world;
use worldgen::landscape::Habitat;
use worldgen::types::{ClimateRegime, WorldParams, WorldPreset};

fn world(regime: ClimateRegime, seed: u64) -> worldgen::GeneratedWorld {
    let mut p = WorldParams::from_preset(WorldPreset::Continents, seed, 2);
    p.width = 192;
    p.height = 192;
    p.wrap_x = false;
    p.max_attempts = 1;
    p.climate = regime;
    generate_world(&p)
}

fn land_habitats(w: &worldgen::GeneratedWorld) -> HashSet<u8> {
    let g = &w.grid;
    (0..g.len())
        .filter(|&i| g.is_land(i) && g.bathymetry_m[i] <= 0.0)
        .map(|i| g.habitat[i])
        .collect()
}

#[test]
fn landscape_is_deterministic() {
    let a = world(ClimateRegime::Oceanic, 7);
    let b = world(ClimateRegime::Oceanic, 7);
    assert_eq!(a.grid.elevation_m, b.grid.elevation_m);
    assert_eq!(a.grid.rock, b.grid.rock);
    assert_eq!(a.grid.habitat, b.grid.habitat);
    assert_eq!(a.grid.soil_base, b.grid.soil_base);
}

#[test]
fn a_temperate_region_is_a_mosaic_not_dry_and_wet() {
    let w = world(ClimateRegime::Oceanic, 42);
    let kinds = land_habitats(&w);
    assert!(
        kinds.len() >= 14,
        "only {} land habitats: {:?}",
        kinds.len(),
        kinds
            .iter()
            .map(|&h| Habitat::from_u8(h).name())
            .collect::<Vec<_>>()
    );
    // Several kinds of woodland, and open ground too.
    let wooded = kinds
        .iter()
        .filter(|&&h| Habitat::from_u8(h).is_wooded())
        .count();
    assert!(wooded >= 4, "only {wooded} woodland types");
    assert!(kinds.len() - wooded >= 6);
    // Several rock types at the surface.
    let g = &w.grid;
    let rocks: HashSet<u8> = (0..g.len())
        .filter(|&i| g.is_land(i))
        .map(|i| g.rock[i])
        .collect();
    assert!(rocks.len() >= 3, "rocks {rocks:?}");
}

#[test]
fn regimes_give_different_landscapes() {
    let oceanic = land_habitats(&world(ClimateRegime::Oceanic, 42));
    let med = land_habitats(&world(ClimateRegime::Mediterranean, 42));
    let boreal = land_habitats(&world(ClimateRegime::Boreal, 42));
    assert!(med.contains(&(Habitat::Maquis as u8)) || med.contains(&(Habitat::Sclerophyll as u8)));
    assert!(boreal.contains(&(Habitat::Taiga as u8)));
    assert!(!oceanic.contains(&(Habitat::Taiga as u8)));
    assert!(!boreal.contains(&(Habitat::Maquis as u8)));
}

#[test]
fn land_drains_and_rivers_run_downhill() {
    let w = world(ClimateRegime::Oceanic, 3);
    let g = &w.grid;
    // Every land cell's flow leads to a cell no higher (on the depression-filled surface
    // water levels stand in for lake beds).
    let mut uphill = 0;
    let mut land = 0;
    for i in 0..g.len() {
        if !g.is_land(i) || g.bathymetry_m[i] > 0.0 || g.flow_dir[i] > 7 {
            continue;
        }
        land += 1;
        let (x, y) = (i % g.width, i / g.width);
        let d = g.flow_dir[i] as usize;
        if let Some((nx, ny)) = g.step(x, y, worldgen::grid::D8_DX[d], worldgen::grid::D8_DY[d]) {
            let j = ny * g.width + nx;
            let surf = |k: usize| g.elevation_m[k].max(g.water_level_m[k]);
            if surf(j) > surf(i) + 0.5 {
                uphill += 1;
            }
        }
    }
    assert!(land > 0);
    assert!(uphill * 200 < land, "{uphill} of {land} cells drain uphill");
}

#[test]
fn glaciated_regions_have_lakes() {
    let w = world(ClimateRegime::Fjordland, 5);
    let g = &w.grid;
    let lakes = (0..g.len())
        .filter(|&i| g.is_land(i) && g.bathymetry_m[i] > 0.0)
        .count();
    assert!(lakes > 0, "no lakes in a glaciated region");
}
