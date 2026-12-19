// World-fixed, Töpfer-generalized GPU-instanced forest canopies & trunks (ADR 0029).
// Outputs DEMODULATED G-buffer (`g_albedo` + `g_normal`, `surf_class = 0.92` for selective outlines).
// Driven by physical silviculture from cached `tile_tex`: TWI moisture, Laplacian concavity
// (regolith depth), slope, and solar insolation aspect.

const NO_WATER: f32 = -1.0e5;

// Material ids: row + 1 in assets/palettes/materials.gpl (see palette.rs).
const MAT_CONIFER: u32 = 11u;
const MAT_BROADLEAF: u32 = 12u;
const MAT_AUTUMN: u32 = 13u;
const MAT_BARK: u32 = 14u;

fn gbuf(id: u32, tone: f32, ao: f32) -> vec4<f32> {
    return vec4<f32>(f32(id) / 255.0, clamp(0.5 + tone * 0.125, 0.0, 1.0), 0.0, clamp(ao, 0.0, 0.45));
}

struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: floating origin, w: grid_res
    tile_rect: vec4<f32>, // xy: tile min corner (m), zw: tile span (m)
    focus: vec4<f32>,     // xyz: focus local, w: time (s)
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir, w: art_px_m
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>, // xyz: camera right, w: topfer_keep
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
    hearth: vec4<f32>,    // xyz: nearest settlement hearth (local), w: active
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;
@group(0) @binding(2) var tile_samp: sampler;

struct TreeInst {
    @location(0) local_xz_size: vec3<f32>, // xy: local XZ from floating origin, z: generalized crown scale (m)
    @location(1) seed: u32,
}

struct TOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) albedo: vec3<f32>, // x: material id, y: tone
    @location(3) @interpolate(flat) rnd_id: f32,
    @location(4) @interpolate(flat) is_trunk: f32,
    @location(5) inner_ao: f32,
}

struct GOut {
    @location(0) albedo: vec4<f32>,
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

    let tile_max = u.tile_rect.xy + u.tile_rect.zw;
    if any(world_xz < u.tile_rect.xy) || any(world_xz > tile_max) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    // Keep small sunny clearing right around an active settlement hearth campfire.
    if u.hearth.w > 0.5 && length(local_xz - u.hearth.xz) < 28.0 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let s = sample_tile(world_xz);
    let bed = s.r;
    let water = s.g;
    let bank_dist = s.b;
    let eco_moist = s.a;

    let is_water = water > NO_WATER * 0.5 && water >= bed - 0.5;
    let rip = 1.0 - smoothstep(14.0, 125.0, bank_dist);

    // 5-tap geomorphology: slope, Laplacian soil concavity, and solar insolation aspect.
    let step_m = max(u.tile_rect.z / max(u.world.x, 1.0), 1.0);
    let s_e = sample_tile(world_xz + vec2<f32>(step_m, 0.0));
    let s_w = sample_tile(world_xz - vec2<f32>(step_m, 0.0));
    let s_n = sample_tile(world_xz + vec2<f32>(0.0, step_m));
    let s_s = sample_tile(world_xz - vec2<f32>(0.0, step_m));
    let n_land = normalize(vec3<f32>(s_w.r - s_e.r, 2.0 * step_m, s_s.r - s_n.r));
    let slope = 1.0 - n_land.y;
    let concav = clamp((s_e.r + s_w.r + s_n.r + s_s.r - 4.0 * bed) / max(step_m * 0.35, 1.0), -1.0, 1.0);
    let insolation = dot(n_land.xz, normalize(vec2<f32>(-0.55, 0.83)));

    // Trees avoid open water, active river channels, steep cliffs, alpine snow, and bare convex crags.
    let eff_moist = clamp(eco_moist + concav * 0.16 - insolation * 0.06, 0.0, 1.0);
    let can_grow = eff_moist > 0.42 || (rip > 0.35 && eff_moist > 0.24);
    if is_water || bank_dist < 22.0 || bed < 19.0 || bed > 1680.0 || slope > 0.24 || !can_grow {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    // Coherent grove & glade canopy structure anchored in world coordinates.
    let g_cell = vec2<i32>(floor(world_xz / 480.0));
    let g_f = fract(world_xz / 480.0);
    let gs = g_f * g_f * (3.0 - 2.0 * g_f);
    let gn = mix(
        mix(rnd(bitcast<u32>(g_cell.x), bitcast<u32>(g_cell.y), 71u), rnd(bitcast<u32>(g_cell.x + 1), bitcast<u32>(g_cell.y), 71u), gs.x),
        mix(rnd(bitcast<u32>(g_cell.x), bitcast<u32>(g_cell.y + 1), 71u), rnd(bitcast<u32>(g_cell.x + 1), bitcast<u32>(g_cell.y + 1), 71u), gs.x),
        gs.y,
    );

    let seed = inst.seed;
    let r_dens = rnd(seed, 9u, 11u);
    let density_prob = clamp((eff_moist - 0.37) * 1.9 + rip * 0.50 + concav * 0.28 + (gn - 0.42) * 0.90, 0.0, 0.95);
    if r_dens > density_prob {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    // Ecological vigor scales tree height slightly (taller in sheltered TWI hollows, stunted on dry ridges).
    let vigor = clamp(0.84 + eff_moist * 0.28 + concav * 0.14, 0.72, 1.22);
    let size = inst.local_xz_size.z * vigor;
    let r0 = rnd(seed, card, 1u);
    let r1 = rnd(seed, card, 2u);
    let r2 = rnd(seed, card, 3u);
    let r_hue = rnd(seed, 42u, 7u);

    // Silviculture species selection: cool shaded aspects & uplands favour spruce conifers;
    // warm sheltered TWI valley hollows & river terraces favour broadleaves.
    let conifer_score = (bed - 520.0) / 500.0 - insolation * 0.35 - concav * 0.25 + (0.35 - r_hue);
    let is_conifer = conifer_score > 0.0;

    // Material id (palette row + 1) and a base tone, packed in `albedo.xy`.
    var mat = MAT_BROADLEAF;
    if is_conifer {
        mat = MAT_CONIFER;
    } else if r_hue > 0.94 {
        mat = MAT_AUTUMN; // quiet russet autumn note
    }
    let base_tone = (r_hue - 0.5) * 0.8;

    // Card 0: grounded wooden trunk (auto-culled when sub-pixel at regional zoom).
    if card == 0u {
        if u.eye.w > 7.5 {
            o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return o;
        }
        let trunk_h = size * select(0.46, 0.34, is_conifer);
        let trunk_w = size * select(0.085, 0.070, is_conifer);
        let base = vec3<f32>(local_xz.x, bed + trunk_h * 0.5 - size * 0.04, local_xz.y);
        let pos = base + u.cam_right.xyz * (c.x * trunk_w) + vec3<f32>(0.0, c.y * trunk_h * 0.5, 0.0);
        o.uv = c;
        o.normal = normalize(u.cam_right.xyz * c.x * 0.45 + u.eye.xyz);
        o.albedo = vec3<f32>(f32(MAT_BARK), 0.0, 0.0);
        o.rnd_id = r0;
        o.is_trunk = 1.0;
        o.inner_ao = 0.22;
        if for_shadow {
            o.clip = u.sun_view_proj * vec4<f32>(pos, 1.0);
        } else {
            o.clip = u.view_proj * vec4<f32>(pos, 1.0);
        }
        return o;
    }

    var centre: vec3<f32>;
    var dir: vec3<f32>;
    var half: f32;
    var rr: f32;
    if is_conifer {
        let h_tier = r0;
        let ang = r1 * 6.2831853;
        rr = mix(0.32, 1.0, r2);
        let cone_r = (1.0 - h_tier) * 0.36 * size + size * 0.04;
        dir = vec3<f32>(cos(ang), 0.25 + h_tier * 0.35, sin(ang));
        centre = vec3<f32>(local_xz.x, bed + (0.22 + 0.96 * h_tier) * size, local_xz.y)
            + vec3<f32>(cos(ang), 0.0, sin(ang)) * cone_r * rr;
        half = size * (0.17 + 0.16 * (1.0 - h_tier));
    } else {
        let z = r0 * 2.0 - 1.0;
        let ang = r1 * 6.2831853;
        let ring = sqrt(max(1.0 - z * z, 0.0));
        dir = vec3<f32>(ring * cos(ang), z, ring * sin(ang));
        rr = mix(0.35, 1.0, sqrt(r2));
        centre = vec3<f32>(local_xz.x, bed + size * 0.56, local_xz.y)
            + dir * rr * vec3<f32>(0.45, 0.37, 0.45) * size;
        half = size * 0.30 * (1.2 - 0.35 * rr);
    }
    let pos = centre + (u.cam_right.xyz * c.x + u.cam_up.xyz * c.y) * half;

    o.uv = c;
    o.normal = normalize(dir * rr + vec3<f32>(0.0, 0.42, 0.0));
    o.albedo = vec3<f32>(f32(mat), base_tone + (rr - 0.65) * 1.2, 0.0);
    o.rnd_id = r0 + r1;
    o.is_trunk = 0.0;
    o.inner_ao = clamp((1.0 - rr) * 0.28 + max(-dir.y, 0.0) * 0.14, 0.0, 0.42);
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
    if i.is_trunk > 0.5 {
        var out: GOut;
        out.albedo = gbuf(u32(i.albedo.x), i.albedo.y, i.inner_ao);
        out.normal = vec4<f32>(normalize(i.normal) * 0.5 + 0.5, 0.92);
        return out;
    }

    // Discretized pixel-cluster leaf silhouette.
    let q_cell = floor(i.uv * 4.5 + 0.5);
    let quv = q_cell / 4.5;
    let r = length(quv);
    let lump = 0.70 + 0.30 * sin(quv.x * 4.2 + i.rnd_id * 9.0) * cos(quv.y * 4.0 + i.rnd_id * 7.0);
    if r > lump {
        discard;
    }
    let local = u.cam_right.xyz * quv.x + u.cam_up.xyz * quv.y + u.eye.xyz * sqrt(max(1.0 - r * r, 0.0));
    let n = normalize(i.normal * 0.70 + local * 0.58);
    let under_ao = clamp(i.inner_ao + max(-quv.y, 0.0) * 0.16, 0.0, 0.44);

    var out: GOut;
    out.albedo = gbuf(u32(i.albedo.x), i.albedo.y, under_ao);
    out.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    return out;
}

@fragment
fn fs_tree_shadow(i: TOut) {
    if i.is_trunk > 0.5 {
        return;
    }
    let q_cell = floor(i.uv * 4.5 + 0.5);
    let quv = q_cell / 4.5;
    let r = length(quv);
    let lump = 0.70 + 0.30 * sin(quv.x * 4.2 + i.rnd_id * 9.0) * cos(quv.y * 4.0 + i.rnd_id * 7.0);
    if r > lump {
        discard;
    }
}
