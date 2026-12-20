// Unified CDLOD carrier + Orthographic View-Ray Micro-Relief Surfacer (ADR 0029).
// Outputs a DEMODULATED G-buffer of ground dabs (see `dab_at`):
//   g_albedo: r = material id, g = tone offset, b = emissive, a = micro-pocket self-shade (see `gbuf`)
//   g_normal: xyz = encoded world + micro-relief normal, w = surface class (0.20 water, 0.50 land, 0.76 cliff/crag)
//   g_dab: xyz = the dab's centre (local m), w = 1
//
// Close views march a 6-step orthographic view ray through an analytical world-anchored 2.5D
// micro-volume field (overlapping rounded grass clumps, sedge tussocks, crag bedrock ribs, and
// river/ford cobbles), resolving every dab to ONE discrete MaterialId. As `art_px_m` widens,
// micro-relief attenuates smoothly by Imhof/Töpfer generalization into a calm painted relief map.

const NO_WATER: f32 = -1.0e5;

// Material ids: row + 1 in assets/palettes/materials.gpl (see palette.rs).
const MAT_GRASS: u32 = 1u;
const MAT_STEPPE: u32 = 2u;
const MAT_SOIL: u32 = 3u;
const MAT_SAND: u32 = 4u;
const MAT_ROCK: u32 = 5u;
const MAT_SNOW: u32 = 6u;
const MAT_LUSH: u32 = 7u;
const MAT_MARSH: u32 = 8u;
const MAT_HEATHER: u32 = 9u;
const MAT_MUD: u32 = 10u;
const MAT_FLOOR: u32 = 20u; // forest floor under canopy

const MAT_WATER: u32 = 15u;
const PLOT_YARD: f32 = 1.0;
const PLOT_GARDEN: f32 = 2.0;
const PLOT_GREEN: f32 = 3.0;
const PLOT_FOOTPRINT: f32 = 4.0;
const PLOT_FIELD: f32 = 5.0;

// G-buffer albedo encodes a material, not a colour:
//   r = id / 255, g = tone (shade steps, 0.5 = none, 0.125 per step), b = emissive, a = contact shade.
fn gbuf(id: u32, tone: f32, ao: f32) -> vec4<f32> {
    return vec4<f32>(f32(id) / 255.0, clamp(0.5 + tone * 0.125, 0.0, 1.0), 0.0, clamp(ao, 0.0, 0.45));
}

struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: canonical origin_m, w: grid_res
    tile_rect: vec4<f32>, // xy: tile canonical min corner (m), zw: tile span (m)
    focus: vec4<f32>,     // xyz: focus local, w: time (s)
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir (target -> camera), w: art_px_m
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>, // xyz: camera right
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
    hearth: vec4<f32>,    // xyz: nearest settlement hearth (local), w: active (0/1)
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;
@group(0) @binding(2) var tile_samp: sampler;

@group(0) @binding(3) var swatches: texture_2d<f32>; // 32-texel band per material row (palette.rs)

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

// Ground marks (brief 5.2): the fine pattern of light tufts and dark gaps, as points pinned
// in the world, not a texture laid on the screen's pixel grid. Marks are scattered on
// world-fixed jittered lattices one octave apart (1 m to 128 m); an art pixel shows a mark
// when the mark's centre falls inside the pixel, so each mark is one pixel (or a small
// cluster once it spans several) and keeps its identity: turning the camera moves marks
// from pixel to pixel like any object, and zooming never rescales them. An octave's marks
// appear one by one as its spacing grows past a pixel and thin out as it grows past eight,
// so the speckle's density stays the same at every zoom. Each mark takes its shade step from
// the material's authored swatch, so the swatches still set the look.

// The art pixel's footprint axes on the ground: right (one pixel = px m) and forward
// (one pixel = px / eye.y m, foreshortened).
fn pixel_axes() -> mat2x2<f32> {
    let right = normalize(u.cam_right.xz);
    return mat2x2<f32>(right, vec2<f32>(-right.y, right.x));
}

fn ground_marks(id: u32, xz: vec2<f32>, px: f32) -> f32 {
    let ax = pixel_axes();
    let fore = max(u.eye.y, 0.3);
    var tone = 0.0;
    // Coarse octaves first, so finer marks sit on top.
    for (var k = 7; k >= 0; k--) {
        let sp = exp2(f32(k));
        let ratio = sp / px;
        let vis = smoothstep(1.0, 2.0, ratio) * (1.0 - smoothstep(8.0, 16.0, ratio));
        if vis <= 0.0 {
            continue;
        }
        // A mark spans about 0.4 of its spacing, as whole pixels (1 to 3).
        let size_px = clamp(round(0.4 * ratio), 1.0, 3.0);
        let base = vec2<i32>(floor(xz / sp));
        for (var dz = -1; dz <= 1; dz++) {
            for (var dx = -1; dx <= 1; dx++) {
                let c = base + vec2<i32>(dx, dz);
                let salt = u32(k) * 7u + 101u;
                if hash2(c, salt) >= vis {
                    continue;
                }
                let m = (vec2<f32>(c) + vec2<f32>(hash2(c, salt + 1u), hash2(c, salt + 2u))) * sp;
                // The mark's offset from this pixel's centre, in pixels on screen.
                let d = xz - m;
                let o = vec2<f32>(dot(d, ax[0]), dot(d, ax[1]) * fore) / px;
                let half = 0.5 * size_px;
                if o.x >= -half && o.x < half && o.y >= -half && o.y < half {
                    // Shade step from the authored swatch, at a texel chosen by the mark.
                    let q = vec2<i32>(i32(hash2(c, salt + 3u) * 32.0), i32(hash2(c, salt + 4u) * 32.0));
                    let v = textureLoad(swatches, vec2<i32>(q.x, q.y + (i32(id) - 1) * 32), 0).r;
                    tone = round((v - 0.5) * 4.0);
                }
            }
        }
    }
    return tone;
}

// Value noise band-limited to the art pixel: octaves (2 m to 256 m) count only once they
// span two pixels or more, so thresholds on it make world-fixed ragged borders that neither
// alias nor reshuffle as the camera turns or zooms. 0..1.
fn band_noise(xz: vec2<f32>, px: f32, salt: u32) -> f32 {
    var sum = 0.0;
    var wsum = 0.0;
    for (var k = 1; k <= 8; k++) {
        let sp = exp2(f32(k));
        let w = smoothstep(2.0, 4.0, sp / px) * (1.0 - smoothstep(16.0, 32.0, sp / px));
        if w > 0.0 {
            sum += w * vnoise(xz / sp, salt + u32(k));
            wsum += w;
        }
    }
    // Averaging octaves narrows the spread; widen it back so thresholds keep their meaning.
    let v = select(vnoise(xz / 256.0, salt), sum / wsum, wsum > 0.0);
    return clamp(0.5 + (v - 0.5) * 2.2, 0.0, 1.0);
}

struct VertIn {
    @location(0) grid_uv: vec2<f32>,
}

struct NodeIn {
    @location(1) origin_local_xz: vec2<f32>,
    @location(2) size_m: f32,
    @location(3) lod: f32,
    @location(4) morph_start_m: f32,
    @location(5) morph_end_m: f32,
}

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local_pos: vec3<f32>,
    @location(1) world_xz: vec2<f32>,
}

struct GOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) dab: vec4<f32>, // the dab's centre (local m), w = 1
}

fn hash2(c: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x9E3779B1u) ^ (bitcast<u32>(c.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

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

// Water depth interpolated bilinearly over the four nearest tile texels, with dry texels
// counted as a little below the surface. Its zero crossing is a smooth shoreline at any
// tile resolution, where the nearest-texel water channel made staircase rivers at middle zooms.
fn wet_depth(world_xz: vec2<f32>) -> f32 {
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fcoord = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fcoord));
    let t = fcoord - vec2<f32>(i0);
    var d: array<f32, 4>;
    for (var k = 0; k < 4; k++) {
        let c = textureLoad(tile_tex, clamp(i0 + vec2<i32>(k & 1, k >> 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
        d[k] = select(-0.6, c.g - c.r, c.g > NO_WATER * 0.5);
    }
    return mix(mix(d[0], d[1], t.x), mix(d[2], d[3], t.x), t.y);
}

fn sample_tile(world_xz: vec2<f32>) -> vec4<f32> {
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fcoord = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fcoord));
    let t = fcoord - vec2<f32>(i0);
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

@vertex
fn vs_cdlod_shadow(v: VertIn, n: NodeIn) -> @builtin(position) vec4<f32> {
    let res = u.origin.w;
    var local_xz = n.origin_local_xz + v.grid_uv * n.size_m;
    let d = length(local_xz - u.focus.xz);
    let morph_k = clamp((d - n.morph_start_m) / max(n.morph_end_m - n.morph_start_m, 1.0), 0.0, 1.0);
    let frac_part = fract(v.grid_uv * res * 0.5) * 2.0 / res;
    local_xz -= frac_part * n.size_m * morph_k;
    let world_xz = clamp(local_xz + u.origin.xz, vec2<f32>(0.0), u.world.yz);
    let clamped_local = world_xz - u.origin.xz;
    let s = sample_tile(world_xz);
    let y = select(s.r, max(s.r, s.g), s.g > NO_WATER * 0.5);
    return u.sun_view_proj * vec4<f32>(clamped_local.x, y, clamped_local.y, 1.0);
}

@vertex
fn vs_cdlod(v: VertIn, n: NodeIn) -> VOut {
    let res = u.origin.w;
    var local_xz = n.origin_local_xz + v.grid_uv * n.size_m;
    let d = length(local_xz - u.focus.xz);
    let morph_k = clamp((d - n.morph_start_m) / max(n.morph_end_m - n.morph_start_m, 1.0), 0.0, 1.0);
    let frac_part = fract(v.grid_uv * res * 0.5) * 2.0 / res;
    local_xz -= frac_part * n.size_m * morph_k;

    let world_xz = clamp(local_xz + u.origin.xz, vec2<f32>(0.0), u.world.yz);
    let clamped_local = world_xz - u.origin.xz;
    let s = sample_tile(world_xz);
    let y = select(s.r, max(s.r, s.g), s.g > NO_WATER * 0.5);

    var o: VOut;
    o.local_pos = vec3<f32>(clamped_local.x, y, clamped_local.y);
    o.world_xz = world_xz;
    o.clip = u.view_proj * vec4<f32>(o.local_pos, 1.0);
    return o;
}

struct MicroSample {
    h: f32,
    grad: vec2<f32>,
    cell_seed: f32,
    cell_tone: f32,
    is_stone: bool,
}

// Analytical 2.5D overlapping volumetric clump & cobble field anchored in canonical world metres.
// Evaluates a 2x2 cellular dome neighborhood so rounded grass cushions, sedge tussocks, and
// river/crag stones physically overlap each other along the oblique view ray (ADR 0028 §7).
fn eval_micro_clumps(xz: vec2<f32>, cell_m: f32, stone_prob: f32) -> MicroSample {
    let q = xz / cell_m;
    let base = vec2<i32>(floor(q));
    var best_h = 0.0;
    var best_g = vec2<f32>(0.0);
    var best_seed = 0.5;
    var best_tone = 0.5;
    var best_stone = false;

    for (var dz = 0; dz <= 1; dz++) {
        for (var dx = 0; dx <= 1; dx++) {
            let c = base + vec2<i32>(dx, dz);
            let jx = hash2(c, 13u);
            let jz = hash2(c, 29u);
            let seed = hash2(c, 47u);
            let tone = hash2(c, 67u);
            let centre = (vec2<f32>(c) + vec2<f32>(0.18 + jx * 0.64, 0.18 + jz * 0.64)) * cell_m;
            let diff = xz - centre;
            let is_st = seed < stone_prob;
            let rad = cell_m * select(0.58 + tone * 0.24, 0.44 + tone * 0.22, is_st);
            let r2 = dot(diff, diff) / max(rad * rad, 1e-3);
            if r2 < 1.0 {
                // Rounded cushion dome for vegetation tufts; firmer faceted dome for stones/cobbles.
                let profile = select(sqrt(1.0 - r2), (1.0 - r2) * 1.12, is_st);
                let peak = select(0.55 + tone * 0.45, 0.62 + tone * 0.50, is_st);
                let h = profile * peak;
                if h > best_h {
                    best_h = h;
                    best_g = -diff / max(rad * rad * max(profile, 0.22), 1e-3) * peak;
                    best_seed = seed;
                    best_tone = tone;
                    best_stone = is_st;
                }
            }
        }
    }
    return MicroSample(best_h, best_g, best_seed, best_tone, best_stone);
}

// Dabs: the ground is drawn as art pixels that belong to the world. It is a lattice of
// world-fixed points, about one art pixel apart, and each point is a dab: a crisp square that
// faces the camera, placed at screen-pixel precision. A pixel shows the ground as it is at
// the centre of its dab (the lattice point whose screen position is nearest, square
// metric), so turning and zooming move dabs with the world instead of deciding every pixel
// again.
//
// Zoom: the lattice spacing is a power of two (so lattices nest: every point stays when the
// spacing halves). Between two powers, the points of the finer lattice that are new grow in
// one by one, each over a short stretch of the zoom with its cell widening from nothing, so
// density changes without a pop.
//
// `to_px` maps a ground offset (m) to a screen offset (pixels) on the fragment's tangent
// plane: the inverse of the screen-space derivative of the ground position.
fn dab_at(xz: vec2<f32>, to_px: mat2x2<f32>, art_px_m: f32) -> vec2<f32> {
    let f = log2(max(art_px_m, 0.05));
    let k = ceil(f);
    let fine = exp2(k - 1.0);
    let grow = k - f; // 0: only the coarse lattice; 1: the whole fine lattice
    let base = vec2<i32>(round(xz / fine));
    var best = xz;
    var best_d = 1e9;
    for (var j = 0; j < 49; j++) {
        let c = base + vec2<i32>(j % 7 - 3, j / 7 - 3);
        let cxz = vec2<f32>(c) * fine;
        let off = abs(to_px * (cxz - xz));
        // Points on the coarse lattice (both indices even) are full. New ones each grow in
        // over a short stretch of the zoom at their own (world-fixed, random) moment, so at
        // any zoom almost every dab is whole and only a few are growing.
        let coarse = (c.x & 1) == 0 && (c.y & 1) == 0;
        let r = hash2(c, 131u + u32(k + 64.0)) * 0.8 + 0.1;
        let w = select(max(smoothstep(r - 0.1, r + 0.1, grow), 1e-3), 1.0, coarse);
        let dd = max(off.x, off.y) / w;
        if dd < best_d {
            best_d = dd;
            best = cxz;
        }
    }
    return best;
}

@fragment
fn fs_cdlod(i: VOut) -> GOut {
    // Everything below is the ground at this pixel's dab centre (`xz`), so a dab is one
    // decision. The screen-space rate of change of the ground position maps ground offsets
    // to pixels (taken here, in uniform control flow).
    let jx = dpdx(i.world_xz);
    let jy = dpdy(i.world_xz);
    let det = jx.x * jy.y - jy.x * jx.y;
    let to_px = mat2x2<f32>(vec2<f32>(jy.y, -jx.y), vec2<f32>(-jy.x, jx.x)) * (1.0 / select(det, 1e-6, abs(det) < 1e-9));
    let xz = dab_at(i.world_xz, to_px, max(u.eye.w, 0.25));
    let dab_tile = sample_tile(xz);
    let dab_y = select(dab_tile.r, max(dab_tile.r, dab_tile.g), dab_tile.g > NO_WATER * 0.5);
    let dab = vec4<f32>(xz.x - u.origin.x, dab_y, xz.y - u.origin.z, 1.0);
    let s = sample_tile(xz);
    let bed = s.r;
    let bank_dist = s.b;
    let eco_moist = s.a;

    // 5-tap stencil on cached `tile_tex`: gives both surface normal AND Laplacian concavity
    // (`concav > 0` = soil-collecting swale/hollow; `concav < 0` = thin-soil rocky knoll/crag).
    let step_m = max(u.tile_rect.z / max(u.world.x, 1.0), 1.0);
    let s_e = sample_tile(xz + vec2<f32>(step_m, 0.0));
    let s_w = sample_tile(xz - vec2<f32>(step_m, 0.0));
    let s_n = sample_tile(xz + vec2<f32>(0.0, step_m));
    let s_s = sample_tile(xz - vec2<f32>(0.0, step_m));

    var n = normalize(vec3<f32>(s_w.r - s_e.r, 2.0 * step_m, s_s.r - s_n.r));
    let slope = 1.0 - n.y;
    let laplacian = (s_e.r + s_w.r + s_n.r + s_s.r - 4.0 * bed) / max(step_m * 0.35, 1.0);
    let concav = clamp(laplacian, -1.0, 1.0);

    // Annual solar insolation aspect (south-west sunny slopes warmer/drier; north-east cooler/mossy).
    let insolation = dot(n.xz, normalize(vec2<f32>(-0.55, 0.83)));

    // Rivers take their outline from the bank SDF (smooth at any tile size); lakes and sea
    // from the interpolated wet depth.
    let wd = wet_depth(xz);
    let near_river = bank_dist < 40.0;
    let is_water = select(wd > 0.0, bank_dist < 0.0, near_river && wd < 1.5);
    let art_px_m = max(u.eye.w, 0.25);
    // Smooth Imhof generalization: volumetric micro-relief is vivid up close and fades out cleanly
    // before clumps shrink below an art pixel (zero sub-pixel aliasing!).
    let micro_vis = 1.0 - smoothstep(1.6, 5.2, art_px_m);

    // Calm macro landform variation.
    let macro_patch = vnoise(xz / 340.0, 3u) * 0.65 + vnoise(xz / 115.0, 5u) * 0.35 - 0.5;
    let broad_patch = vnoise(xz / 1200.0, 9u) - 0.5;

    var out: GOut;


    if is_water {
        // Flat, stepped depth bands (lake reference): shade 5 = surf, 4 = teal shelf edge,
        // 3 = light shelf, 2 = mid, 1 = deep. The band is stored in the tone channel and the
        // light pass only ever steps it one band darker in cast shadow.
        let depth = wd;
        let grad_m = length(vec2<f32>(s_e.r - s_w.r, s_n.r - s_s.r)) / (2.0 * step_m);
        // Horizontal distance to the shore in art pixels, so the surf line stays one pixel wide at any zoom.
        let shore_px = depth / max(grad_m, 1e-3) / art_px_m;
        let is_river = bank_dist < 8.0;
        var band = 1.0;
        if is_river {
            if depth < 0.95 && micro_vis > 0.05 {
                let cob = eval_micro_clumps(xz, 3.2, 0.75);
                if cob.is_stone && cob.h > 0.38 && micro_vis > 0.5 {
                    out.albedo = gbuf(MAT_ROCK, (cob.cell_tone - 0.5), 0.0);
                    out.normal = vec4<f32>(normalize(vec3<f32>(-cob.grad.x * 0.35, 1.0, -cob.grad.y * 0.35)) * 0.5 + 0.5, 0.76);
                    out.dab = dab;
                    return out;
                }
                band = select(4.0, 5.0, cob.cell_tone > 0.86 && micro_vis > 0.5);
            } else {
                // A bright readable stream with a darker channel where it runs deep.
                band = select(3.0, 2.0, bank_dist < -14.0);
                // Sparse light ripple dashes running with the current (river-valley
                // reference): cells four art pixels long along the flow, one across, drifting
                // downstream-ish with time. Flow is along the bank SDF's level lines.
                let gb = vec2<f32>(s_e.b - s_w.b, s_n.b - s_s.b);
                if dot(gb, gb) > 1e-6 && art_px_m < 6.0 {
                    let across = normalize(gb);
                    let along = vec2<f32>(-across.y, across.x);
                    let a = dot(xz, along) / (art_px_m * 4.0) + u.focus.w * 0.25;
                    let c = dot(xz, across) / art_px_m;
                    if hash2(vec2<i32>(i32(floor(a)), i32(floor(c))), 71u) < 0.035 {
                        band += 1.0;
                    }
                }
            }
        } else if shore_px < 1.0 {
            band = 5.0;
        } else if shore_px < 2.5 || depth < 4.0 {
            band = 4.0;
        } else if depth < 30.0 {
            band = 3.0;
        } else if depth < 110.0 {
            band = 2.0;
        }
        out.albedo = vec4<f32>(f32(MAT_WATER) / 255.0, band / 5.0, 0.0, 0.0);
        out.normal = vec4<f32>(0.5, 1.0, 0.5, 0.20);
        out.dab = dab;
        return out;
    }

    // Effective site ecology from TWI moisture, regolith concavity, and solar aspect.
    let eff_moist = clamp(eco_moist + concav * 0.14 - insolation * 0.05, 0.0, 1.0);
    let crag_exposure = clamp(-concav * 1.35 + slope * 1.6 - eff_moist * 0.35, 0.0, 1.0);
    let rock_edge = 0.20 + 0.07 * vnoise(xz / 310.0, 85u);
    let is_cliff = slope > rock_edge;

    // --- 6-step orthographic view-ray micro-relief march (close views) ---
    let clump_cell_m = 3.6;
    let sea = u.world.w;
    let is_beach_zone = bed < sea + 4.0 && eff_moist < 0.72;
    let stone_prob = clamp(
        crag_exposure * 0.42
        + select(0.0, 0.22, bank_dist < 16.0 && !is_beach_zone)
        + select(0.0, 0.025, is_beach_zone),
        0.005,
        0.65,
    );

    var micro = MicroSample(0.0, vec2<f32>(0.0), hash2(vec2<i32>(floor(xz / clump_cell_m)), 47u), 0.5, false);
    var micro_amp = 0.0;
    var micro_pocket_ao = 0.0;

    if micro_vis > 0.01 && !is_cliff {
        // Clumps show only while they span a few pixels: smaller, they would alias as the
        // camera turns.
        let clump_px = smoothstep(2.0, 3.5, clump_cell_m / art_px_m);
        micro_amp = micro_vis * clump_px * mix(0.45, 1.35, smoothstep(0.22, 0.72, eff_moist));
        if is_beach_zone {
            micro_amp = micro_vis * clump_px * 0.35;
        }
        let ray_span_xz = (u.eye.xz / max(u.eye.y, 0.35)) * micro_amp;
        var hit_t = 0.0;
        for (var st = 0; st < 6; st++) {
            let h_test = 1.0 - f32(st) / 5.0;
            let p_xz = xz + ray_span_xz * h_test;
            let ms = eval_micro_clumps(p_xz, clump_cell_m, stone_prob);
            if ms.h >= h_test {
                micro = ms;
                hit_t = h_test;
                break;
            }
        }
        if hit_t == 0.0 {
            micro = eval_micro_clumps(xz, clump_cell_m, stone_prob);
        }
        n = normalize(vec3<f32>(
            n.x - micro.grad.x * micro_amp * 0.08,
            n.y,
            n.z - micro.grad.y * micro_amp * 0.08,
        ));
        micro_pocket_ao = 0.0;
    }

    // --- One material per pixel (ADR 0028 §3) ---
    // `pick` jitters thresholds by world-anchored clump, so borders interleave as tufts
    // instead of blending colours.
    // The jitter is world-fixed noise band-limited to the art pixel (`band_noise`), so a
    // border is ragged at two pixels and up, and stays put as the camera turns or zooms.
    let cell_seed = band_noise(xz, art_px_m, 47u);
    let pick = (cell_seed - 0.5) * 0.16 + macro_patch * 0.05;
    var mat = MAT_STEPPE;
    var surf_class = 0.50;
    var crown_tone = 0.0;
    var on_canopy = false;

    if is_cliff {
        mat = MAT_ROCK;
        // Bedding ledges read as a crisp darker line, not as striped colours.
        let strata_y = bed + vnoise(xz / 340.0, 86u) * 38.0;
        if micro_vis > 0.05 && fract(strata_y / 14.0) < 0.16 {
            micro_pocket_ao = 0.3;
        }
        surf_class = 0.76;
    } else if micro.is_stone && micro_vis > 0.15 && micro.h > 0.18 {
        mat = MAT_ROCK;
        surf_class = 0.76;
    } else if bed + pick * 6.0 < sea + 3.0 && eff_moist < 0.72 {
        mat = MAT_SAND; // a narrow strand only; the references go straight from land to surf
    } else if bank_dist + pick * 10.0 < 4.0 && micro_vis > 0.2 {
        mat = MAT_MUD; // a thin wet margin along streams, only where it can be seen
    } else {
        // Ground follows worldgen's land cover (cover.wgsl); moisture only varies the shade of
        // grass within a meadow. Under a forest canopy the ground is dark forest floor, so
        // gaps between crowns read as shade, not as lawn.
        let cv = cover_at(xz);
        let m_pick = eff_moist + pick * 0.75;
        var open_mat = MAT_GRASS;
        if m_pick < 0.36 {
            open_mat = MAT_STEPPE;
        } else if m_pick > 0.62 {
            open_mat = MAT_LUSH;
        }
        switch cv.kind {
            case 5u: { // heath
                mat = select(MAT_HEATHER, MAT_GRASS, cell_seed > 0.8);
            }
            case 6u: { // wetland
                mat = select(MAT_MARSH, MAT_LUSH, cell_seed > 0.7);
            }
            case 7u: { // bare: rock on crags, dry steppe elsewhere
                mat = select(MAT_STEPPE, MAT_ROCK, crag_exposure + pick > 0.45);
            }
            case 8u: {
                mat = MAT_SNOW;
            }
            case 9u: { // open fertile floodplain
                mat = MAT_LUSH;
            }
            case 3u: { // scrub: grass with patches of heather
                mat = select(open_mat, MAT_HEATHER, macro_patch + pick > 0.12 && eff_moist < 0.7);
            }
            default: {
                mat = open_mat;
                let canopy = cv.canopy * settlement_keep(xz - u.origin.xz);
                let dense = canopy + pick * 1.4 > 0.5;
                // Under a closed canopy the ground is forest floor; close up the trees stand
                // over it as fields (forest.wgsl). Where the lattice spans under 2 px, each
                // cell hands its tree over to a patch of canopy drawn here (canopy.wgsl), so
                // the far forest costs nothing beyond the ground it covers.
                if dense {
                    mat = MAT_FLOOR;
                }
                let share = tree_share_at(art_px_m);
                let cell_seed_t = tree_seed(vec2<i32>(floor(xz / TREE_SPACING_M)));
                if canopy > 0.02 && !cell_shows_tree(cell_seed_t, share) {
                    let local = xz - u.origin.xz;
                    let ok = bank_dist > 14.0;
                    let cg = canopy_at_px(xz, local, art_px_m, ok);
                    if cg.occ > 0.0 {
                        let e = max(art_px_m, 3.0);
                        let hx = canopy_at_px(xz + vec2<f32>(e, 0.0), local + vec2<f32>(e, 0.0), art_px_m, ok).top;
                        let hz = canopy_at_px(xz + vec2<f32>(0.0, e), local + vec2<f32>(0.0, e), art_px_m, ok).top;
                        let ny = max(n.y, 0.2);
                        // Crown relief reads twice as steep, as the canopy's own shading would show it.
                        n = normalize(vec3<f32>(n.x / ny - 2.0 * (hx - cg.top) / e, 1.0, n.z / ny - 2.0 * (hz - cg.top) / e));
                        mat = cg.mat;
                        crown_tone = cg.tone;
                        surf_class = 0.92;
                        on_canopy = true;
                    }
                }
            }
        }
        if !on_canopy && bank_dist + (cell_seed - 0.5) * 12.0 < 22.0 && micro_vis > 0.2 {
            mat = select(MAT_MARSH, MAT_LUSH, band_noise(xz, art_px_m, 67u) > 0.55);
        }
    }

    // Snow pools first in hollows, before bare ridges.
    let snow_line = 2080.0 - concav * 190.0 + macro_patch * 320.0 + broad_patch * 220.0;
    if bed + pick * 180.0 > snow_line && n.y > 0.45 {
        mat = MAT_SNOW;
        surf_class = 0.50;
    }

    // Settlement ground: worn paths, yards, gardens and the green (ADR 0028 §8). Every
    // edge is jittered by the same 3x2-pixel block seed, so worn ground frays into grass
    // as clusters.
    let lp = xz - u.origin.xz;
    let fray = (cell_seed - 0.5) * 2.2 * art_px_m;
    var deco_tone = 0.0;
    for (var k = 0u; k < deco.counts.y; k++) {
        let q = plot_local(lp, k);
        let half = deco.plots[k * 2u + 1u].xy;
        let kind = deco.plots[k * 2u].w;
        let out_d = max(abs(q.x) - half.x, abs(q.y) - half.y);
        if kind == PLOT_FOOTPRINT {
            // Contact shade: a crisp one-to-two pixel dark band hugging the walls.
            if out_d > 0.0 && out_d < max(art_px_m * 1.5, 1.2) {
                micro_pocket_ao = 0.3;
            }
            continue;
        }
        if kind == PLOT_FIELD && out_d + fray < 0.0 {
            // Field strips: long furrows, alternating crop and soil, one crop per field.
            let row = i32(floor((q.y + half.y) / max(2.4, art_px_m * 1.5)));
            let crop = select(MAT_GRASS, MAT_STEPPE, hash2(vec2<i32>(i32(deco.plots[k * 2u].x), i32(deco.plots[k * 2u].y)), 91u) > 0.5);
            mat = select(MAT_SOIL, crop, row % 3 != 0);
            deco_tone = select(-0.4, 0.4, row % 3 == 1);
            continue;
        }
        if out_d + fray < 0.0 {
            if kind == PLOT_GARDEN {
                // Tilled rows across the plot, crops on every other row, a worn rim.
                let row = i32(floor((q.y + half.y) / max(1.6, art_px_m * 1.5)));
                mat = select(MAT_SOIL, MAT_LUSH, row % 2 == 0 && out_d < -1.0);
                deco_tone = select(-0.5, 0.0, row % 2 == 0);
            } else if kind == PLOT_YARD {
                mat = select(MAT_GRASS, MAT_SOIL, cell_seed < 0.55 || out_d < -half.y * 0.4);
            } else if kind == PLOT_GREEN {
                if length(q) < 4.0 * deco.plots[k * 2u + 1u].z + fray {
                    mat = MAT_SOIL; // trodden ground round the hearth
                }
            }
        }
    }
    for (var k = 0u; k < deco.counts.x; k++) {
        let sg = deco.segs[k];
        let d = seg_dist(lp, sg.xy, sg.zw);
        let hw = max(1.4 * 3.0 * max(deco.plots[1].z, 1.0), art_px_m * 0.75);
        if d + fray < hw {
            mat = MAT_SOIL;
            deco_tone = select(0.0, 0.6, d < hw * 0.45);
        }
    }

    // Tone: the authored swatch gives the pixel clusters; broad world patches add a fraction
    // of a step, which only tips clusters near a band edge, so edges come out ragged.
    let tone = ground_marks(mat, xz, art_px_m) + macro_patch * 1.1 + broad_patch * 0.6 + deco_tone + crown_tone;

    out.albedo = gbuf(mat, tone, micro_pocket_ao);
    out.normal = vec4<f32>(n * 0.5 + 0.5, surf_class);
    out.dab = dab;
    return out;
}
