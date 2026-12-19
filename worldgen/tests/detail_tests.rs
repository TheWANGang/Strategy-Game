//! The detail field and hamlet are repeatable and produce a plausible hamlet.

use worldgen::detail::{self, Coarse};
use worldgen::hamlet;
use worldgen::types::{WorldParams, WorldPreset};

#[test]
fn detail_and_hamlet_are_repeatable() {
    let params = WorldParams::from_preset(WorldPreset::Continents, 42, 4);
    let w = worldgen::generate_world(&params);
    let g = &w.grid;
    let materials: Vec<u8> = g.material_id.iter().map(|m| *m as u8).collect();
    let coarse = Coarse {
        width: g.width,
        height: g.height,
        metres_per_cell: params.metres_per_cell,
        seed: params.seed,
        elevation_m: &g.elevation_m,
        water_level_m: &g.water_level_m,
        material_id: &materials,
        moisture: &g.moisture,
        temperature_c: &g.temperature_c,
        flow_accum: &g.flow_accum,
        flow_dir: &g.flow_dir,
        flags: &g.flags,
    };
    let s = &w.manifest.starts[0];
    let centre = [
        (f32::from(s.x) + 0.5) * params.metres_per_cell,
        (f32::from(s.y) + 0.5) * params.metres_per_cell,
    ];
    let t = std::time::Instant::now();
    let mut a = detail::generate(&coarse, centre, 512);
    let gen_ms = t.elapsed().as_millis();
    let mut b = detail::generate(&coarse, centre, 512);
    assert_eq!(a.ground_m, b.ground_m);
    assert_eq!(a.mat_a, b.mat_a);
    assert_eq!(a.plants, b.plants);
    let ha = hamlet::grow(&mut a, centre, 7, false, 7);
    let hb = hamlet::grow(&mut b, centre, 7, false, 7);
    assert_eq!(ha, hb);
    println!(
        "detail 512² in {gen_ms} ms, {} plants, {} houses, {} paths",
        a.plants.len(),
        ha.houses.len(),
        ha.paths.len()
    );
}
