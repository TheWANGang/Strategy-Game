// Compute shader: bakes `synth_at` (synth.wgsl) into the cached tile round the camera.
// Output texture channels (rgba32float):
//   r: bed_height_m       (terrain height with tapered river channels, riffle fords, and crag relief)
//   g: water_surface_m    (ocean/lake/river water level, or NO_WATER)
//   b: signed_bank_dist_m (< 0 inside river channel, > 0 on dry land; 1e4 if far)
//   a: eco_twi_moisture   (0..1 physical eco-moisture combining rainfall, TWI drainage, regolith concavity & riparian water table)


const NO_WATER: f32 = -1.0e5;

@group(0) @binding(0) var<uniform> p: SynthParams;
@group(0) @binding(1) var macro_tex: texture_2d<f32>; // r: elev_m, g: water_m, b: climatic_moist, a: twi_regolith
@group(0) @binding(2) var<storage, read> rivers: array<RiverSeg>;
@group(0) @binding(3) var out_tile: texture_storage_2d<rgba32float, write>;
// r: hardness 0..1, g: soil depth (m), b: bedded 0..1, a: joint spacing (m) (mod.rs `rock_texture`).
@group(0) @binding(4) var rock_tex: texture_2d<f32>;
// r: flow_x (m/s), g: flow_z (m/s), b: bank_feat (-1 bar .. +1 cut bank), a: whitewater (>0) / plume (<0)
@group(0) @binding(5) var out_river: texture_storage_2d<rgba32float, write>;
// Segment bins (synth.wgsl `river_bin`).
@group(0) @binding(6) var<storage, read> river_bins: array<u32>;

fn hash2(c: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x9E3779B1u) ^ (bitcast<u32>(c.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

// Gradient noise, 0..1. Value noise flattens along every lattice line (its slope is zero
// there), which a ridged sum turns into long straight lit stripes and creases; gradient noise
// keeps its slope across the lattice.

fn vnoise(q: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash2(i, salt);
    let b = hash2(i + vec2<i32>(1, 0), salt);
    let c = hash2(i + vec2<i32>(0, 1), salt);
    let d = hash2(i + vec2<i32>(1, 1), salt);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}


@compute @workgroup_size(16, 16, 1)
fn cs_synth(@builtin(global_invocation_id) gid: vec3<u32>) {
    let res = u32(p.dims.x);
    if gid.x >= res || gid.y >= res {
        return;
    }
    let uv = (vec2<f32>(gid.xy) + 0.5) / p.dims.x;
    let world_xz = p.tile_rect.xy + uv * p.tile_rect.zw;
    let s = synth_at(world_xz, p.tile_rect.z / p.dims.x);
    textureStore(out_tile, vec2<i32>(gid.xy), s[0]);
    textureStore(out_river, vec2<i32>(gid.xy), s[1]);
}
