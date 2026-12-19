// Real-world grounded 2/2.5D micro-props (Step 2: produce the soul).
// Samples the exact same cached `tile_tex` (bed_height, water_surface, signed_bank_dist, moisture):
//   - Shallow riverbanks -> sedge / reed tufts
//   - Shores & steep slopes -> river cobbles & weathered slate/ochre boulders
//   - Forest edges & meadows -> low scrub bushes & grass tufts
// Zero CPU instance buffers: purely GPU-driven via `@builtin(instance_index)`.

const NO_WATER: f32 = -1.0e5;

struct Frame {
    view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: floating origin, w: col_step_m
    tile_rect: vec4<f32>, // xy: tile min corner (m), zw: tile span (m)
    focus: vec4<f32>,     // xyz: focus local, w: vert_step_m
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir, w: grid_side
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>, // xyz: camera right, w: tree_scale
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;
@group(0) @binding(2) var tile_samp: sampler;
@group(0) @binding(3) var shadow_map: texture_depth_2d;
@group(0) @binding(4) var shadow_samp: sampler_comparison;

struct POut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) albedo: vec3<f32>,
    @location(2) @interpolate(flat) kind: f32, // 0 = boulder, 1 = reed, 2 = shrub
    @location(3) @interpolate(flat) seed: f32,
    @location(4) local_pos: vec3<f32>,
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

fn card_corner(k: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    return c[k];
}

@vertex
fn vs_prop(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> POut {
    var o: POut;
    let side = 128u;
    let ix = i32(ii % side) - i32(side / 2u);
    let iz = i32(ii / side) - i32(side / 2u);
    let spacing = max(u.sun.w * 2.2 / f32(side), 6.0);
    let base_cell = floor((u.origin.xz + u.focus.xz) / spacing);
    let gx = i32(base_cell.x) + ix;
    let gz = i32(base_cell.y) + iz;

    let r0 = rnd(bitcast<u32>(gx), bitcast<u32>(gz), 11u);
    let r1 = rnd(bitcast<u32>(gx), bitcast<u32>(gz), 23u);
    let r2 = rnd(bitcast<u32>(gx), bitcast<u32>(gz), 37u);
    let r3 = rnd(bitcast<u32>(gx), bitcast<u32>(gz), 53u);

    let world_xz = vec2<f32>(
        (f32(gx) + 0.5 + (r0 - 0.5) * 0.85) * spacing,
        (f32(gz) + 0.5 + (r1 - 0.5) * 0.85) * spacing,
    );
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
    let is_water = water > NO_WATER * 0.5 && water >= bed - 0.1;

    // Physical placement rules:
    //   Reeds: hugging riverbanks (dry rim or very shallow bank edge)
    //   Boulders/cobbles: beaches, dry banks, rocky bare ground
    //   Scrub bushes: moist meadow/forest edges
    var kind = -1.0;
    var w = 0.0;
    var h = 0.0;
    var albedo = vec3<f32>(0.5);

    if bank_dist > -4.0 && bank_dist < 16.0 && r2 > 0.62 {
        kind = 1.0; // river reed / sedge tuft
        w = spacing * (0.42 + r3 * 0.25);
        h = spacing * (0.72 + r3 * 0.40);
        albedo = mix(vec3<f32>(0.36, 0.46, 0.24), vec3<f32>(0.52, 0.54, 0.29), r3);
    } else if !is_water && ((bed < 18.0 && r2 > 0.86) || (bank_dist < 28.0 && r2 > 0.84) || (moist < 0.40 && r2 > 0.91)) {
        kind = 0.0; // coastal boulder / river cobble / field stone
        w = spacing * (0.40 + r3 * 0.42);
        h = w * (0.62 + r3 * 0.35);
        albedo = mix(vec3<f32>(0.42, 0.40, 0.39), vec3<f32>(0.60, 0.55, 0.46), r3);
    } else if !is_water && bed >= 16.0 && bed < 1400.0 && moist > 0.38 && r2 > 0.83 {
        kind = 2.0; // low scrub bush / meadow tuft
        w = spacing * (0.58 + r3 * 0.38);
        h = w * (0.65 + r3 * 0.25);
        albedo = mix(vec3<f32>(0.29, 0.45, 0.22), vec3<f32>(0.43, 0.55, 0.28), r3);
    }

    if kind < 0.0 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let c = card_corner(vi % 6u);
    let local_xz = world_xz - u.origin.xz;
    let base_y = select(bed, max(bed, water) - 0.5, is_water);
    let pos = vec3<f32>(local_xz.x, base_y, local_xz.y)
        + u.cam_right.xyz * (c.x * w)
        + vec3<f32>(0.0, c.y * h, 0.0);

    o.uv = c;
    o.albedo = albedo;
    o.kind = kind;
    o.seed = r0 + r1;
    o.local_pos = pos;
    o.clip = u.view_proj * vec4<f32>(pos, 1.0);
    return o;
}

@fragment
fn fs_prop(i: POut) -> GOut {
    let x = abs(i.uv.x);
    let y = i.uv.y;

    if i.kind < 0.5 {
        // Rounded boulder silhouette with crisp lit top & cool slate bottom.
        let r = length(vec2<f32>(x, (y - 0.42) * 1.15));
        if r > 0.82 - 0.10 * sin(i.uv.x * 5.0 + i.seed * 6.0) {
            discard;
        }
    } else if i.kind < 1.5 {
        // Multi-blade river reed cluster fanning up from wet mud.
        let blade = sin((i.uv.x + (i.seed - 1.0) * 0.15) * 10.5) * 0.5 + 0.5;
        let tip = 1.0 - x * 0.55;
        if y > tip || blade < 0.48 * y + 0.18 {
            discard;
        }
    } else {
        // Low irregular shrub cluster.
        let r = length(vec2<f32>(x, (y - 0.36) * 1.25));
        let lump = 0.72 + 0.24 * sin(i.uv.x * 4.5 + i.seed * 7.0) * cos(y * 5.0 + i.seed * 5.0);
        if r > lump {
            discard;
        }
    }

    let n = normalize(vec3<f32>(i.uv.x * 0.45, 0.45 + y * 0.55, 0.35));
    let sun_dot = max(dot(n, u.sun.xyz), 0.0);
    let s = u.sun_view_proj * vec4<f32>(i.local_pos + n * 2.0, 1.0);
    let suv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    var sh = 1.0;
    if all(suv >= vec2<f32>(0.0)) && all(suv <= vec2<f32>(1.0)) && s.z <= 1.0 {
        sh = textureSampleCompareLevel(shadow_map, shadow_samp, suv, s.z - 0.0022);
    }

    let shadow_tint = i.albedo * vec3<f32>(0.36, 0.43, 0.52) + vec3<f32>(0.01, 0.02, 0.045);
    let lit_tint = i.albedo * vec3<f32>(1.10, 1.06, 0.92) + vec3<f32>(0.025, 0.02, 0.005);
    let k = smoothstep(0.10, 0.72, sun_dot * sh * 0.90 + y * 0.25);
    let col = mix(shadow_tint, lit_tint, k);

    var out: GOut;
    out.colour = vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    out.normal = vec4<f32>(n * 0.5 + 0.5, 0.66);
    return out;
}
