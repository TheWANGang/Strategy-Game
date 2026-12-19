// GPU-instanced forest canopies sampling the exact same cached CDLOD tile texture (ADR 0029).
// Zero duplicated CPU heights: each tree reads bed_height, water_surface, signed_bank_dist,
// moisture, and slope directly from `tile_tex` and auto-culls itself where trees cannot grow.

const NO_WATER: f32 = -1.0e5;
const CARDS_PER_TREE: u32 = 12u;

struct Frame {
    view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: floating origin, w: grid_res
    tile_rect: vec4<f32>, // xy: tile min corner (m), zw: tile span (m)
    focus: vec4<f32>,     // xyz: focus local, w: time (s)
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir, w: relief_scale
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>, // xyz: camera right, w: tree_scale
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;
@group(0) @binding(2) var tile_samp: sampler;
@group(0) @binding(3) var shadow_map: texture_depth_2d;
@group(0) @binding(4) var shadow_samp: sampler_comparison;

struct TreeInst {
    @location(0) local_xz_size: vec3<f32>, // xy: local XZ from floating origin, z: crown scale (m)
    @location(1) seed: u32,
}

struct TOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) world_local: vec3<f32>,
    @location(3) albedo: vec3<f32>,
    @location(4) @interpolate(flat) rnd_id: f32,
}

struct GOut {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec4<f32>,
}

fn hash_u(x: u32) -> u32 {
    var h = x * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    return (h >> 22u) ^ h;
}

fn rnd(a: u32, b: u32, c: u32) -> f32 {
    return f32(hash_u(a ^ hash_u(b ^ hash_u(c))) & 0xffffffu) / 16777216.0;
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

fn band_light(albedo: vec3<f32>, light: f32) -> vec3<f32> {
    if light < 0.22 {
        return albedo * vec3<f32>(0.34, 0.37, 0.56) + vec3<f32>(0.02, 0.025, 0.07);
    }
    if light < 0.48 {
        return albedo * vec3<f32>(0.62, 0.66, 0.84) + vec3<f32>(0.015, 0.02, 0.05);
    }
    if light < 0.80 {
        return albedo;
    }
    return albedo * vec3<f32>(1.08, 1.04, 0.94) + vec3<f32>(0.05, 0.04, 0.015);
}

fn card_corner(k: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    return c[k];
}

fn build_tree(vi: u32, inst: TreeInst, for_shadow: bool) -> TOut {
    var o: TOut;
    let card = vi / 6u;
    let c = card_corner(vi % 6u);
    let local_xz = inst.local_xz_size.xy;
    let world_xz = local_xz + u.origin.xz;

    // Outside active tile or world bounds -> cull.
    let tile_max = u.tile_rect.xy + u.tile_rect.zw;
    if any(world_xz < u.tile_rect.xy) || any(world_xz > tile_max) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let s = sample_tile(world_xz);
    let bed = s.r;
    let water = s.g;
    let bank_dist = s.b;
    let moist = s.a;

    // Auto-cull from water, river channels/wet rims, dry desert, and alpine snowline.
    let is_water = water > NO_WATER * 0.5 && water >= bed - 0.5;
    let rip = 1.0 - smoothstep(10.0, 125.0, bank_dist);
    let can_grow = moist > 0.44 || (rip > 0.35 && moist > 0.25);
    if is_water || bank_dist < 16.0 || bed < 18.0 || bed > 1680.0 || !can_grow {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    // Slope check directly from cached tile texture.
    let step_m = u.tile_rect.z / max(u.world.x, 1.0);
    let sx = sample_tile(world_xz + vec2<f32>(step_m, 0.0));
    let sz = sample_tile(world_xz + vec2<f32>(0.0, step_m));
    let n_land = normalize(vec3<f32>(bed - sx.r, max(step_m, 0.5), bed - sz.r));
    if 1.0 - n_land.y > 0.28 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let seed = inst.seed;
    let r_dens = rnd(seed, 9u, 11u);
    let density_prob = clamp((moist - 0.40) * 2.1 + rip * 0.55, 0.0, 0.92);
    if r_dens > density_prob {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let size = inst.local_xz_size.z * u.cam_right.w;
    let r0 = rnd(seed, card, 1u);
    let r1 = rnd(seed, card, 2u);
    let r2 = rnd(seed, card, 3u);
    let r_hue = rnd(seed, 42u, 7u);

    // Rich forest palette with rare warm golden/autumn accent trees.
    var col = mix(vec3<f32>(0.21, 0.42, 0.19), vec3<f32>(0.34, 0.55, 0.23), r_hue);
    if r_hue > 0.93 {
        col = vec3<f32>(0.68, 0.50, 0.22); // autumn gold accent
    } else if r_hue < 0.14 {
        col = vec3<f32>(0.18, 0.34, 0.22); // darker conifer/pine green
    }

    // Rounded clustered crown cards.
    let z = r0 * 2.0 - 1.0;
    let ang = r1 * 6.2831853;
    let ring = sqrt(max(1.0 - z * z, 0.0));
    let dir = vec3<f32>(ring * cos(ang), z, ring * sin(ang));
    let rr = mix(0.35, 1.0, sqrt(r2));
    let centre = vec3<f32>(local_xz.x, bed + size * 0.52, local_xz.y)
        + dir * rr * vec3<f32>(0.42, 0.36, 0.42) * size;
    let half = size * 0.28 * (1.2 - 0.35 * rr);
    let pos = centre + (u.cam_right.xyz * c.x + u.cam_up.xyz * c.y) * half;

    o.uv = c;
    o.normal = normalize(dir * rr + vec3<f32>(0.0, 0.42, 0.0));
    o.world_local = centre;
    o.albedo = col * (0.86 + 0.28 * rr);
    o.rnd_id = r0 + r1;
    if for_shadow {
        o.clip = u.sun_view_proj * vec4<f32>(pos, 1.0);
    } else {
        o.clip = u.view_proj * vec4<f32>(pos, 1.0);
    }
    return o;
}

@vertex
fn vs_tree(@builtin(vertex_index) vi: u32, inst: TreeInst) -> TOut {
    return build_tree(vi, inst, false);
}

@vertex
fn vs_tree_shadow(@builtin(vertex_index) vi: u32, inst: TreeInst) -> TOut {
    return build_tree(vi, inst, true);
}

@fragment
fn fs_tree(i: TOut) -> GOut {
    let r = length(i.uv);
    let lump = 0.72 + 0.28 * sin(i.uv.x * 3.8 + i.rnd_id * 9.0) * cos(i.uv.y * 3.6 + i.rnd_id * 7.0);
    if r > lump {
        discard;
    }
    let local = u.cam_right.xyz * i.uv.x + u.cam_up.xyz * i.uv.y + u.eye.xyz * sqrt(max(1.0 - r * r, 0.0));
    let n = normalize(i.normal * 0.72 + local * 0.55);

    // 1-tap crisp shadow lookup at clump centre for clean readable crown lighting.
    let s = u.sun_view_proj * vec4<f32>(i.world_local + u.sun.xyz * 8.0, 1.0);
    let suv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    var sun_lit = 1.0;
    if all(suv >= vec2<f32>(0.0)) && all(suv <= vec2<f32>(1.0)) && s.z <= 1.0 {
        sun_lit = textureSampleCompareLevel(shadow_map, shadow_samp, suv, s.z - 0.0025);
    }

    let ndl = max(dot(n, u.sun.xyz), 0.0);
    let light = ndl * sun_lit * 0.85 + 0.16 + n.y * 0.10 + (fract(i.rnd_id * 7.31) - 0.5) * 0.08;
    var out: GOut;
    out.colour = vec4<f32>(band_light(i.albedo, light), 1.0);
    out.normal = vec4<f32>(n * 0.5 + 0.5, 0.66);
    return out;
}

@fragment
fn fs_tree_shadow(i: TOut) {
    let r = length(i.uv);
    let lump = 0.72 + 0.28 * sin(i.uv.x * 3.8 + i.rnd_id * 9.0) * cos(i.uv.y * 3.6 + i.rnd_id * 7.0);
    if r > lump {
        discard;
    }
}
