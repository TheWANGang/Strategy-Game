// Camera-local 2.5D physical substrate surfacer (`--voxel` diagnostic / close substrate, ADR 0029).
// Upgraded to emit into the exact same DEMODULATED G-buffer as `cdlod.wgsl` (`g_albedo` + `g_normal`),
// suppressing Lego contour rings on gentle slopes while keeping carved riverbank walls, cliff strata,
// and discrete per-cell material interleaving.

const NO_WATER: f32 = -1.0e5;

// Material ids: row + 1 in assets/palettes/materials.gpl (see palette.rs).
const MAT_GRASS: u32 = 1u;
const MAT_STEPPE: u32 = 2u;
const MAT_SAND: u32 = 4u;
const MAT_ROCK: u32 = 5u;
const MAT_SNOW: u32 = 6u;
const MAT_LUSH: u32 = 7u;
const MAT_MARSH: u32 = 8u;
const MAT_MUD: u32 = 10u;
const MAT_WATER: u32 = 15u;

struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: floating origin, w: col_step_m
    tile_rect: vec4<f32>, // xy: tile min corner (m), zw: tile span (m)
    focus: vec4<f32>,     // xyz: focus local, w: vert_step_m
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir, w: grid_side
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>, // xyz: camera right
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
    hearth: vec4<f32>,    // xyz: nearest settlement hearth (local), w: active
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;
@group(0) @binding(2) var tile_samp: sampler;

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local_pos: vec3<f32>,
    @location(1) world_xz: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) @interpolate(flat) top_y: f32,
    @location(4) @interpolate(flat) bed_raw: f32,
    @location(5) @interpolate(flat) water_y: f32,
    @location(6) @interpolate(flat) bank_dist: f32,
    @location(7) @interpolate(flat) moist: f32,
}

struct GOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) dab: vec4<f32>, // w = 0: not dabbed, the light pass uses the pixel itself
}

fn hash2(c: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x9E3779B1u) ^ (bitcast<u32>(c.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

fn sample_tile(world_xz: vec2<f32>) -> vec4<f32> {
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fc = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fc));
    let t = fc - vec2<f32>(i0);
    let a = textureLoad(tile_tex, clamp(i0, vec2<i32>(0), vec2<i32>(max_i)), 0);
    let b = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 0), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let c = textureLoad(tile_tex, clamp(i0 + vec2<i32>(0, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let d = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let elev = mix(mix(a.r, b.r, t.x), mix(c.r, d.r, t.x), t.y);
    let bdist = mix(mix(a.b, b.b, t.x), mix(c.b, d.b, t.x), t.y);
    let moist = mix(mix(a.a, b.a, t.x), mix(c.a, d.a, t.x), t.y);
    let nearest = select(select(a.g, b.g, t.x > 0.5), select(c.g, d.g, t.x > 0.5), t.y > 0.5);
    return vec4<f32>(elev, nearest, bdist, moist);
}

fn box_vert(vi: u32) -> vec3<f32> {
    let face = vi / 6u;
    let k = vi % 6u;
    var q = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let uv = q[k];
    if face == 0u { return vec3<f32>(uv.x, 1.0, 1.0 - uv.y); }
    if face == 1u { return vec3<f32>(1.0, uv.y, 1.0 - uv.x); }
    if face == 2u { return vec3<f32>(0.0, uv.y, uv.x); }
    if face == 3u { return vec3<f32>(uv.x, uv.y, 1.0); }
    return vec3<f32>(1.0 - uv.x, uv.y, 0.0);
}

fn box_norm(vi: u32) -> vec3<f32> {
    let face = vi / 6u;
    if face == 0u { return vec3<f32>(0.0, 1.0, 0.0); }
    if face == 1u { return vec3<f32>(1.0, 0.0, 0.0); }
    if face == 2u { return vec3<f32>(-1.0, 0.0, 0.0); }
    if face == 3u { return vec3<f32>(0.0, 0.0, 1.0); }
    return vec3<f32>(0.0, 0.0, -1.0);
}

fn build_col(vi: u32, ii: u32, for_shadow: bool) -> VOut {
    var o: VOut;
    let side = u32(u.eye.w);
    let ix = i32(ii % side) - i32(side / 2u);
    let iz = i32(ii / side) - i32(side / 2u);

    let col_m = u.origin.w;
    let step_y = u.focus.w;

    let base_cell = floor((u.origin.xz + u.focus.xz) / col_m);
    let cell_w = vec2<i32>(i32(base_cell.x) + ix, i32(base_cell.y) + iz);
    let world_xz = (vec2<f32>(cell_w) + 0.5) * col_m;

    if any(world_xz < vec2<f32>(0.0)) || any(world_xz > u.world.yz) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let s = sample_tile(world_xz);
    let bed_raw = s.r;
    let water_raw = s.g;
    let bank_dist = s.b;
    let moist = s.a;

    // Smooth continuous height on gentle land (eliminating Lego rings!), stepping sharply only
    // at carved riverbanks and steep rock cliffs.
    let is_water = water_raw > NO_WATER * 0.5 && water_raw >= bed_raw - 0.1;
    let step_q = floor(bed_raw / step_y + 0.5) * step_y;
    let terrace_k = select(0.18, 0.85, bank_dist < 20.0);
    let bed_y = mix(bed_raw, step_q, terrace_k);
    let top_y = select(bed_y, max(bed_y, water_raw), is_water);

    let base_y = top_y - max(step_y * 18.0, 48.0);
    let bv = box_vert(vi);
    let local_min_xz = world_xz - u.origin.xz - vec2<f32>(col_m * 0.5);
    let pos = vec3<f32>(
        local_min_xz.x + bv.x * col_m,
        mix(base_y, top_y, bv.y),
        local_min_xz.y + bv.z * col_m,
    );

    // Compute smooth terrain normal so gentle slopes light continuously without stair stripes.
    let sx = sample_tile(world_xz + vec2<f32>(col_m, 0.0));
    let sz = sample_tile(world_xz + vec2<f32>(0.0, col_m));
    let smooth_n = normalize(vec3<f32>(bed_raw - sx.r, col_m, bed_raw - sz.r));
    let face_n = box_norm(vi);

    o.local_pos = pos;
    o.world_xz = world_xz;
    o.normal = select(face_n, smooth_n, face_n.y > 0.5 || (bank_dist >= 20.0 && (1.0 - smooth_n.y) < 0.22));
    o.top_y = top_y;
    o.bed_raw = bed_raw;
    o.water_y = water_raw;
    o.bank_dist = bank_dist;
    o.moist = moist;
    if for_shadow {
        o.clip = u.sun_view_proj * vec4<f32>(pos, 1.0);
    } else {
        o.clip = u.view_proj * vec4<f32>(pos, 1.0);
    }
    return o;
}

@vertex
fn vs_voxel(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    return build_col(vi, ii, false);
}

@vertex
fn vs_voxel_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> @builtin(position) vec4<f32> {
    return build_col(vi, ii, true).clip;
}

@fragment
fn fs_voxel(i: VOut) -> GOut {
    let col_m = u.origin.w;
    let step_y = u.focus.w;
    let cell_i = vec2<i32>(floor(i.world_xz / col_m));
    let jitter = (hash2(cell_i, 17u) - 0.5) * 0.08;
    let pick = hash2(cell_i, 31u);

    let is_water = i.water_y > NO_WATER * 0.5 && i.water_y >= i.bed_raw - 0.1;
    let depth_from_top = i.top_y - i.local_pos.y;

    let mp = i.moist + (pick - 0.5) * 0.12;
    var mat = MAT_STEPPE;
    if mp > 0.42 { mat = MAT_GRASS; }
    if mp > 0.64 { mat = MAT_LUSH; }
    if i.bed_raw + (pick - 0.5) * 6.0 < 3.0 && i.moist < 0.72 { mat = MAT_SAND; }
    if i.bank_dist < 15.0 { mat = MAT_MUD; }
    else if i.bank_dist < 75.0 { mat = select(MAT_MARSH, MAT_GRASS, pick > 0.55); }
    if i.bed_raw > 2050.0 { mat = MAT_SNOW; }

    var tone = jitter * 6.0;
    var surf_class = 0.50;
    var pocket_ao = 0.0;
    var out: GOut;

    if is_water {
        let depth = max(i.water_y - i.bed_raw, 0.0);
        var band = 1.0;
        if i.bank_dist < 8.0 {
            band = select(3.0, 4.0, depth < 0.95);
        } else if depth < 2.0 { band = 5.0; }
        else if depth < 24.0 { band = 3.0; }
        else if depth < 120.0 { band = 2.0; }
        out.albedo = vec4<f32>(f32(MAT_WATER) / 255.0, band / 5.0, 0.0, 0.0);
        out.normal = vec4<f32>(0.5, 1.0, 0.5, 0.20);
        return out;
    } else if depth_from_top > step_y * 2.4 {
        mat = MAT_ROCK;
        let band = i32(floor(i.local_pos.y / max(step_y, 1.0)));
        tone = (hash2(vec2<i32>(band, 7), 91u) - 0.5) * 1.5;
        surf_class = 0.76;
        pocket_ao = 0.12;
    } else if i.bank_dist < 16.0 && depth_from_top > step_y * 0.4 {
        mat = MAT_MUD;
        pocket_ao = 0.16;
    }

    out.albedo = vec4<f32>(f32(mat) / 255.0, clamp(0.5 + tone * 0.125, 0.0, 1.0), 0.0, clamp(pocket_ao, 0.0, 0.45));
    out.normal = vec4<f32>(normalize(i.normal) * 0.5 + 0.5, surf_class);
    return out;
}
