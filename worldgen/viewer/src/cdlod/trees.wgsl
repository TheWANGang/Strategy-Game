// World-fixed, Töpfer-generalized tree impostors (ADR 0028 §4, ADR 0029).
// Each tree is one camera-facing quad showing a baked sprite (examples/bake_trees.rs):
// one texel per art pixel, snapped to the art-pixel grid, picked by species, size tier and
// the camera's 45-degree yaw step. The sprite stores material, tone and a view-space normal,
// so the light pass shades it from the palette ramps and the sun like everything else.
// Outputs the G-buffer (`surf_class = 0.92` for selective outlines).
// Where trees grow, which species and how old the stand is come from worldgen's land cover
// (cover.wgsl); the shader only places each tree and keeps it off water, channels and cliffs.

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
const CELL: f32 = 40.0;
const BASE_ROW: f32 = 37.0;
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

// Baked atlas rows (bake_trees.rs): 0 spruce, 1 fir, 2 pine, 3 larch, 4 oak, 5 beech,
// 6 birch, 7 willow, 8 umbrella pine, 9 poplar. Species without a grown model borrow the
// nearest form.
fn atlas_row(sp: u32) -> u32 {
    switch sp {
        case 1u: { return 0u; }               // spruce
        case 2u: { return 1u; }               // fir
        case 3u, 5u: { return 2u; }           // Scots pine, mountain pine
        case 4u: { return 3u; }               // larch
        case 7u, 9u, 16u: { return 4u; }      // oak, lime, holm oak
        case 8u, 12u, 15u: { return 5u; }     // beech, alder, tropical broadleaf
        case 6u: { return 6u; }               // birch
        case 11u: { return 7u; }              // willow
        case 13u, 14u: { return 8u; }         // umbrella pine, palm
        case 10u: { return 9u; }              // aspen
        default: { return 5u; }
    }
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

    let is_water = water > NO_WATER * 0.5 && water >= bed - 0.5;

    // Slope from 5 taps: no trees on cliffs.
    let step_m = max(u.tile_rect.z / max(u.world.x, 1.0), 1.0);
    let s_e = sample_tile(world_xz + vec2<f32>(step_m, 0.0));
    let s_w = sample_tile(world_xz - vec2<f32>(step_m, 0.0));
    let s_n = sample_tile(world_xz + vec2<f32>(0.0, step_m));
    let s_s = sample_tile(world_xz - vec2<f32>(0.0, step_m));
    let n_land = normalize(vec3<f32>(s_w.r - s_e.r, 2.0 * step_m, s_s.r - s_n.r));
    let slope = 1.0 - n_land.y;

    // What grows here is a worldgen fact (land cover, cover.wgsl). This shader only places and
    // shapes it: no tree where the land cover has none, whatever the moisture looks like.
    let cv = cover_at(world_xz);
    if !planted && (is_water || bank_dist < 14.0 || slope > 0.3 || cv.sp_a == SP_NONE) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    // Canopy decides how many lattice sites hold a tree: closed stands keep them all, open
    // woodland and scrub thin out.
    let seed = inst.seed;
    let r_dens = rnd(seed, 9u, 11u);
    let canopy = cv.canopy * settlement_keep(local_xz);
    // Beyond the tree tile's inner band the ground draws the canopy as an area instead
    // (cdlod.wgsl); this dithered band hands one over to the other.
    let inset = tree_reach_inset(world_xz);
    if !planted && (r_dens > smoothstep(0.03, 0.72, canopy) || inset < 0.06 + rnd(seed, 45u, 9u) * 0.2) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    // Forest edge: canopy falls away within about 60 m. Edges carry a mantle of lower trees,
    // so a wood ends in a soft fringe rather than a wall.
    let around = min(
        min(canopy_at(world_xz + vec2<f32>(60.0, 0.0)), canopy_at(world_xz - vec2<f32>(60.0, 0.0))),
        min(canopy_at(world_xz + vec2<f32>(0.0, 60.0)), canopy_at(world_xz - vec2<f32>(0.0, 60.0))),
    );
    let edge = clamp((canopy - around) * 2.5 + (1.0 - settlement_keep(local_xz)) * 2.0, 0.0, 1.0);

    // Species: the stand's dominant species, with its companion mixed in by share.
    let r_sp = rnd(seed, 43u, 5u);
    // The planted tree on the green is always the big oak.
    let sp = select(select(cv.sp_b, cv.sp_a, r_sp < cv.mix || cv.sp_b == SP_NONE), SP_OAK, planted);
    let species = atlas_row(sp);

    // Stature: young stands are low, edges and sparse ground carry smaller trees.
    let r_size = rnd(seed, 44u, 3u);
    let stature = select(
        (0.5 + 0.5 * smoothstep(0.0, 0.6, cv.age))
            * (1.0 - 0.4 * edge)
            * (0.75 + 0.25 * smoothstep(0.15, 0.8, canopy))
            * (0.85 + 0.3 * r_size),
        1.0,
        planted,
    );
    let size = inst.local_xz_size.z * stature;
    let r_hue = rnd(seed, 42u, 7u);
    let autumn = !planted && species_is_deciduous(sp) && r_hue > 0.97;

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
    o.look = vec2<f32>(f32(select(foliage_mat(sp), MAT_AUTUMN, autumn)), (r_hue - 0.5) * 0.7);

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
    // The atlas marks foliage as conifer (11) or broadleaf (12); the stand's species ramp
    // replaces it. Bark (bark, birch bark) keeps its own ramp.
    let foliage = id == 11u || id == 12u;
    if i.look.x > 0.5 && foliage {
        id = u32(i.look.x);
    }
    let tone = (m.g - 0.5) * 8.0 + select(0.0, i.look.y, foliage);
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
