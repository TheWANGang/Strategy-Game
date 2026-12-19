// World-fixed, Töpfer-generalized tree impostors (ADR 0028 §4, ADR 0029).
// Each tree is one camera-facing quad showing a baked sprite (examples/bake_trees.rs):
// one texel per art pixel, snapped to the art-pixel grid, picked by species, size tier and
// the camera's 45-degree yaw step. The sprite stores material, tone and a view-space normal,
// so the light pass shades it from the palette ramps and the sun like everything else.
// Outputs the G-buffer (`surf_class = 0.92` for selective outlines).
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
@group(0) @binding(4) var tree_mat: texture_2d<f32>; // r: material id, g: tone, a: coverage
@group(0) @binding(5) var tree_nrm: texture_2d<f32>; // view-space normal * 0.5 + 0.5

// Settlement decoration (settlement.rs): path segments and plots in local metres.
struct Deco {
    counts: vec4<u32>,                 // x: segments, y: plots
    segs: array<vec4<f32>, 256>,       // p0.xz, p1.xz
    plots: array<vec4<f32>, 128>,      // [cx, cz, yaw, kind], [half x, half z, 0, 0]
}
@group(0) @binding(6) var<storage, read> deco: Deco;

fn seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ba = b - a;
    let h = clamp(dot(p - a, ba) / max(dot(ba, ba), 1e-4), 0.0, 1.0);
    return length(p - a - ba * h);
}

// Plot-local coordinates (x along the plot's yaw, y across).
fn plot_local(p: vec2<f32>, k: u32) -> vec2<f32> {
    let c = deco.plots[k * 2u];
    let d = p - c.xy;
    let cs = cos(c.z);
    let sn = sin(c.z);
    return vec2<f32>(d.x * cs + d.y * sn, -d.x * sn + d.y * cs);
}

// Atlas layout; keep in step with examples/bake_trees.rs.
const CELL: f32 = 32.0;
const BASE_ROW: f32 = 30.0;
const N_TIERS: u32 = 7u;

struct TreeInst {
    @location(0) local_xz_size: vec3<f32>, // xy: local XZ from floating origin, z: generalized crown scale (m)
    @location(1) seed: u32,
}

struct TOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv_px: vec2<f32>,                    // texel position inside the cell
    @location(1) @interpolate(flat) cell: vec2<f32>,  // cell origin in the atlas (texels)
    @location(2) @interpolate(flat) look: vec2<f32>,  // x: leaf material override (0 = baked), y: tone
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

fn tier_px(t: u32) -> f32 {
    var px = array<f32, 7>(4.0, 6.0, 8.0, 11.0, 16.0, 22.0, 30.0);
    return px[t];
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
    let c = card_corner(vi % 6u);
    let local_xz = inst.local_xz_size.xy;
    let world_xz = local_xz + u.origin.xz;
    // Planted trees (settlement landmarks, marked by a reserved seed) skip the clearing and
    // growth rules.
    let planted = inst.seed == 0xFFFFFF51u;

    let tile_max = u.tile_rect.xy + u.tile_rect.zw;
    if any(world_xz < u.tile_rect.xy) || any(world_xz > tile_max) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    // Keep small sunny clearing right around an active settlement hearth campfire.
    if !planted && u.hearth.w > 0.5 && length(local_xz - u.hearth.xz) < 28.0 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    // Clearings: no trees on settlement paths and plots, or right beside them.
    for (var k = 0u; k < select(deco.counts.y, 0u, planted); k++) {
        let q = plot_local(local_xz, k);
        let half = deco.plots[k * 2u + 1u].xy + vec2<f32>(6.0);
        if abs(q.x) < half.x && abs(q.y) < half.y {
            o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return o;
        }
    }
    for (var k = 0u; k < select(deco.counts.x, 0u, planted); k++) {
        let sg = deco.segs[k];
        if seg_dist(local_xz, sg.xy, sg.zw) < 9.0 {
            o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return o;
        }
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
    if !planted && (is_water || bank_dist < 22.0 || bed < 19.0 || bed > 1680.0 || slope > 0.24 || !can_grow) {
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
    if !planted && r_dens > density_prob {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    // Ecological vigor scales tree height slightly (taller in sheltered TWI hollows, stunted on dry ridges).
    let vigor = clamp(0.84 + eff_moist * 0.28 + concav * 0.14, 0.72, 1.22);
    let size = inst.local_xz_size.z * vigor;
    let r_hue = rnd(seed, 42u, 7u);
    let r_sp = rnd(seed, 43u, 5u);

    // Species: cool shaded aspects and uplands favour conifers; warm sheltered hollows favour
    // broadleaves.
    let conifer_score = (bed - 520.0) / 500.0 - insolation * 0.35 - concav * 0.25 + (0.35 - r_hue);
    var species = select(select(2u, 3u, r_sp > 0.6), select(0u, 1u, r_sp > 0.7), conifer_score > 0.0);
    if planted {
        species = 2u; // the big round oak on the green
    }
    let autumn = !planted && conifer_score <= 0.0 && r_hue > 0.94;

    // Size tier: the baked height nearest (in ratio) to the tree's height in art pixels.
    let want_px = size * 1.1 / max(u.eye.w, 0.01);
    if want_px < 1.6 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    var tier = 0u;
    for (var t = 1u; t < N_TIERS; t++) {
        if abs(log2(tier_px(t) / want_px)) < abs(log2(tier_px(tier) / want_px)) {
            tier = t;
        }
    }

    // View angle: the camera's yaw step plus a per-tree turn, so neighbours differ.
    let yaw = atan2(u.cam_right.z, u.cam_right.x);
    let step = i32(round(yaw / 0.78539816));
    let angle = u32(((step + i32(seed % 8u)) % 8 + 8) % 8);

    // Quad in sprite pixels relative to the ground point: the ground point sits on a pixel
    // edge in x and a pixel centre in y (see the bake).
    let qx = c.x * CELL * 0.5;
    let qy = select(-(CELL - BASE_ROW - 0.5), BASE_ROW + 0.5, c.y > 0.0);
    o.uv_px = vec2<f32>(qx + CELL * 0.5, BASE_ROW + 0.5 - qy);
    o.cell = vec2<f32>(f32(angle) * CELL, f32(species * N_TIERS + tier) * CELL);
    o.look = vec2<f32>(select(0.0, f32(MAT_AUTUMN), autumn), (r_hue - 0.5) * 0.7);

    let base = vec3<f32>(local_xz.x, bed, local_xz.y);
    if for_shadow {
        // Cast from a vertical card turned to face the sun, as tall as the sprite reads on
        // screen, so trees throw long diagonal shadows (river-valley reference) instead of
        // the squashed blot a camera-facing card makes from the sun's side.
        let art = u.eye.w;
        let sun_flat = normalize(vec3<f32>(u.sun.x, 0.0, u.sun.z) + vec3<f32>(1e-4, 0.0, 0.0));
        let right_s = vec3<f32>(-sun_flat.z, 0.0, sun_flat.x);
        let up_scale = 1.0 / max(u.cam_up.y, 0.35);
        let pos = base + right_s * (qx * art) + vec3<f32>(0.0, qy * art * up_scale, 0.0);
        o.clip = u.sun_view_proj * vec4<f32>(pos, 1.0);
        return o;
    }
    // Snap the ground point to the art-pixel grid so sprite texels land on whole art pixels.
    var bc = u.view_proj * vec4<f32>(base, 1.0);
    let px = vec2<f32>(
        u.eye.w * (u.view_proj * vec4<f32>(u.cam_right.xyz, 0.0)).x,
        u.eye.w * (u.view_proj * vec4<f32>(u.cam_up.xyz, 0.0)).y,
    );
    let sx = round((bc.x + 1.0) / px.x) * px.x - 1.0;
    let sy = (floor((bc.y + 1.0) / px.y) + 0.5) * px.y - 1.0;
    o.clip = vec4<f32>(sx + qx * px.x, sy + qy * px.y, bc.z, 1.0);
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

fn texel(i: TOut) -> vec2<i32> {
    let p = clamp(floor(i.uv_px), vec2<f32>(0.0), vec2<f32>(CELL - 1.0));
    return vec2<i32>(i.cell + p);
}

@fragment
fn fs_tree(i: TOut) -> GOut {
    let t = texel(i);
    let m = textureLoad(tree_mat, t, 0);
    if m.a < 0.5 {
        discard;
    }
    var id = u32(round(m.r * 255.0));
    if i.look.x > 0.5 && id != MAT_BARK {
        id = u32(i.look.x);
    }
    let tone = (m.g - 0.5) * 8.0 + select(i.look.y, 0.0, id == MAT_BARK);
    let nv = textureLoad(tree_nrm, t, 0).xyz * 2.0 - 1.0;
    let n = normalize(u.cam_right.xyz * nv.x + u.cam_up.xyz * nv.y + u.eye.xyz * nv.z);
    var out: GOut;
    out.albedo = gbuf(id, tone, 0.0);
    out.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    return out;
}

@fragment
fn fs_tree_shadow(i: TOut) {
    if textureLoad(tree_mat, texel(i), 0).a < 0.5 {
        discard;
    }
}
