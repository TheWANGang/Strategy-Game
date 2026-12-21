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

// Material ids (MAT_*): art/materials.wgsl.
// Settlement plot kinds (PLOT_*): art/ground.wgsl.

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
// r: flow_x (m/s), g: flow_z (m/s), b: bank_feat (-1 bar .. +1 cut bank), a: whitewater (>0) / plume (<0)
@group(0) @binding(4) var river_tex: texture_2d<f32>;

// Settlement decoration (settlement.rs): path segments and plots in local metres.
struct Deco {
    counts: vec4<u32>,                 // x: segments, y: plots
    segs: array<vec4<f32>, 256>,       // p0.xz, p1.xz
    plots: array<vec4<f32>, 128>,      // [cx, cz, yaw, kind], [half x, half z, 0, 0]
    groups: array<vec4<f32>, 64>,      // per settlement: [box min xz, box max xz], [seg0, seg1, plot0, plot1]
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

// Tone marks on the ground: art/ground.wgsl `ground_marks`.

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

fn sample_river(world_xz: vec2<f32>) -> vec4<f32> {
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fcoord = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fcoord));
    let t = fcoord - vec2<f32>(i0);
    let a = textureLoad(river_tex, clamp(i0, vec2<i32>(0), vec2<i32>(max_i)), 0);
    let b = textureLoad(river_tex, clamp(i0 + vec2<i32>(1, 0), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let c = textureLoad(river_tex, clamp(i0 + vec2<i32>(0, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let d = textureLoad(river_tex, clamp(i0 + vec2<i32>(1, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    return mix(mix(a, b, t.x), mix(c, d, t.x), t.y);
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
    for (var j = 0; j < 25; j++) {
        let c = base + vec2<i32>(j % 5 - 2, j / 5 - 2);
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

// The ground pass only finds each pixel's dab; the ground itself is shaded once per dab by
// `cs_ground` below (every pixel of a dab would compute the same answer). Ground dabs carry
// w = 2 in g_dab so the compute and light passes can tell them from objects (w = 1).
@fragment
fn fs_cdlod(i: VOut) -> GOut {
    // The screen-space rate of change of the ground position maps ground offsets to pixels
    // (taken here, in uniform control flow).
    let jx = dpdx(i.world_xz);
    let jy = dpdy(i.world_xz);
    let det = jx.x * jy.y - jy.x * jx.y;
    let to_px = mat2x2<f32>(vec2<f32>(jy.y, -jx.y), vec2<f32>(-jy.x, jx.x)) * (1.0 / select(det, 1e-6, abs(det) < 1e-9));
    let xz = dab_at(i.world_xz, to_px, max(u.eye.w, 0.25));
    let dab_tile = sample_tile(xz);
    let dab_y = select(dab_tile.r, max(dab_tile.r, dab_tile.g), dab_tile.g > NO_WATER * 0.5);
    var o: GOut;
    o.dab = vec4<f32>(xz.x - u.origin.x, dab_y, xz.y - u.origin.z, 2.0);
    return o;
}

@group(1) @binding(0) var cs_dab: texture_2d<f32>;
@group(1) @binding(1) var shade_albedo: texture_storage_2d<rgba8unorm, write>;
@group(1) @binding(2) var shade_normal: texture_storage_2d<rgba8unorm, write>;

// The pixel a point (local m) lands on; the same rule as `pixel_of` in cdlod_light.wgsl.
fn dab_pixel(p: vec3<f32>, size: vec2<i32>) -> vec2<i32> {
    let c = u.view_proj * vec4<f32>(p, 1.0);
    let uv = vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5) * vec2<f32>(size);
    return clamp(vec2<i32>(floor(uv)), vec2<i32>(0), size - 1);
}

// The pixels to shade, packed so the shading pass runs dense (no idle lanes on skipped
// pixels). x, y, z: the indirect dispatch of `cs_ground`, 64 pixels per workgroup.
struct GroundWork {
    groups: atomic<u32>,
    gy: u32,
    gz: u32,
    count: atomic<u32>,
    px: array<u32>,
}
@group(1) @binding(3) var<storage, read_write> work: GroundWork;
// The same buffer, read by the shading pass (which it also drives as an indirect dispatch).
struct GroundList {
    groups: u32,
    gy: u32,
    gz: u32,
    count: u32,
    px: array<u32>,
}
@group(1) @binding(4) var<storage, read> list: GroundList;

// Lists each ground dab once, at the pixel its centre lands on. A pixel whose dab doesn't
// show at that pixel (hidden, or off screen) is listed itself. The light pass reads the
// shading back by the same rule. Each 8x8 tile reserves one run of the list, so the list
// stays in tile order (the shading and light passes then read nearby pixels together).
var<workgroup> tile_count: atomic<u32>;
var<workgroup> tile_base: u32;

@compute @workgroup_size(8, 8)
fn cs_ground_list(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if li == 0u {
        atomicStore(&tile_count, 0u);
    }
    workgroupBarrier();
    let size = vec2<i32>(textureDimensions(cs_dab));
    let px = vec2<i32>(gid.xy);
    var listed = false;
    if px.x < size.x && px.y < size.y {
        let dab = textureLoad(cs_dab, px, 0);
        if dab.w > 1.5 {
            let q = dab_pixel(dab.xyz, size);
            listed = all(q == px) || any(textureLoad(cs_dab, q, 0) != dab);
        }
    }
    var slot = 0u;
    if listed {
        slot = atomicAdd(&tile_count, 1u);
    }
    workgroupBarrier();
    if li == 0u {
        let n = atomicLoad(&tile_count);
        let base = atomicAdd(&work.count, n);
        tile_base = base;
        // Whole 64-wide workgroups for the indirect dispatches.
        let groups = (base + n + 63u) / 64u;
        atomicMax(&work.groups, groups);
    }
    workgroupBarrier();
    if listed {
        work.px[tile_base + slot] = (u32(px.y) << 16u) | u32(px.x);
    }
}

// Shades the listed dabs.
@compute @workgroup_size(64)
fn cs_ground(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= list.count {
        return;
    }
    let w = list.px[gid.x];
    let px = vec2<i32>(i32(w & 0xffffu), i32(w >> 16u));
    let dab = textureLoad(cs_dab, px, 0);
    let o = ground_at(vec2<f32>(dab.x + u.origin.x, dab.z + u.origin.z));
    textureStore(shade_albedo, px, o.albedo);
    textureStore(shade_normal, px, o.normal);
}

// Everything below is the ground at a dab centre (`xz`, world m), so a dab is one decision.
fn ground_at(xz: vec2<f32>) -> GOut {
    let s = sample_tile(xz);
    let bed = s.r;
    let bank_dist = s.b;

    // 5-tap stencil on cached `tile_tex`: gives both surface normal AND Laplacian concavity
    // (`concav > 0` = soil-collecting swale/hollow; `concav < 0` = thin-soil rocky knoll/crag).
    let step_m = max(u.tile_rect.z / max(u.world.x, 1.0), 1.0);
    let s_e = sample_tile(xz + vec2<f32>(step_m, 0.0));
    let s_w = sample_tile(xz - vec2<f32>(step_m, 0.0));
    let s_n = sample_tile(xz + vec2<f32>(0.0, step_m));
    let s_s = sample_tile(xz - vec2<f32>(0.0, step_m));

    var n = normalize(vec3<f32>(s_w.r - s_e.r, 2.0 * step_m, s_s.r - s_n.r));
    let laplacian = (s_e.r + s_w.r + s_n.r + s_s.r - 4.0 * bed) / max(step_m * 0.35, 1.0);

    // What the ground is at this dab, in physical terms; art/ground.wgsl decides its look.
    var g: GroundSite;
    g.xz = xz;
    g.bed = bed;
    g.bank_dist = bank_dist;
    g.moist = s.a;
    g.slope = 1.0 - n.y;
    g.concav = clamp(laplacian, -1.0, 1.0);
    // Annual solar insolation aspect (south-west sunny slopes warmer/drier; north-east cooler/mossy).
    g.insolation = dot(n.xz, normalize(vec2<f32>(-0.55, 0.83)));
    g.wet_depth = wet_depth(xz);
    g.bed_grad_m = length(vec2<f32>(s_e.r - s_w.r, s_n.r - s_s.r)) / (2.0 * step_m);
    g.bank_grad = vec2<f32>(s_e.b - s_w.b, s_n.b - s_s.b);
    let rf = sample_river(xz);
    g.flow = rf.xy;
    g.bank_feat = rf.z;
    g.white_plume = rf.w;
    g.art_px_m = max(u.eye.w, 0.25);
    g.sea = u.world.w;
    g.time_s = u.focus.w;

    // Physical depth (`wet_depth > 0`) is the single source of truth for water; `bank_dist < 0`
    // only keeps sub-texel inland rills continuous when zoomed out.
    let is_water = g.wet_depth > 0.0 || (bank_dist < 0.0 && g.bed > u.world.w + 0.5);
    if is_water {
        var w = water_look(g);
        return w;
    }

    // --- 6-step orthographic view-ray micro-relief march (close views) ---
    let land = land_site(g);
    var micro = MicroSample(0.0, vec2<f32>(0.0), hash2(vec2<i32>(floor(xz / land.clump_cell_m)), 47u), 0.5, false);
    let micro_amp = micro_amp_at(g, land);
    if micro_vis_at(g.art_px_m) > 0.01 && !land.is_cliff {
        let ray_span_xz = (u.eye.xz / max(u.eye.y, 0.35)) * micro_amp;
        var hit_t = 0.0;
        for (var st = 0; st < 6; st++) {
            let h_test = 1.0 - f32(st) / 5.0;
            let p_xz = xz + ray_span_xz * h_test;
            let ms = eval_micro_clumps(p_xz, land.clump_cell_m, land.stone_prob);
            if ms.h >= h_test {
                micro = ms;
                hit_t = h_test;
                break;
            }
        }
        if hit_t == 0.0 {
            micro = eval_micro_clumps(xz, land.clump_cell_m, land.stone_prob);
        }
        n = normalize(vec3<f32>(
            n.x - micro.grad.x * micro_amp * MICRO_NORMAL_TILT,
            n.y,
            n.z - micro.grad.y * micro_amp * MICRO_NORMAL_TILT,
        ));
    }

    var look = ground_material(g, land, micro);

    // Far trees: where the tree lattice spans under 2 px, each cell hands its tree over to a
    // patch of canopy drawn here on the ground (canopy.wgsl), so the far forest costs nothing
    // beyond the ground it covers. Close up the trees stand over the floor as solids
    // (forest.wgsl).
    var on_canopy = false;
    if look.canopy > 0.02 {
        let art_px_m = g.art_px_m;
        let share = tree_share_at(art_px_m);
        let cell_seed_t = tree_seed(vec2<i32>(floor(xz / TREE_SPACING_M)));
        if !cell_shows_tree(cell_seed_t, share) {
            let local = xz - u.origin.xz;
            let ok = bank_dist > 14.0;
            let cg = canopy_at_px(xz, local, art_px_m, ok);
            if cg.occ > 0.0 {
                let e = max(art_px_m, 3.0);
                let hx = canopy_at_px(xz + vec2<f32>(e, 0.0), local + vec2<f32>(e, 0.0), art_px_m, ok).top;
                let hz = canopy_at_px(xz + vec2<f32>(0.0, e), local + vec2<f32>(0.0, e), art_px_m, ok).top;
                let ny = max(n.y, 0.2);
                n = normalize(vec3<f32>(n.x / ny - CANOPY_RELIEF * (hx - cg.top) / e, 1.0, n.z / ny - CANOPY_RELIEF * (hz - cg.top) / e));
                look.mat = cg.mat;
                look.tone = cg.tone;
                look.surf_class = 0.92;
                on_canopy = true;
            }
        }
    }

    var out = ground_finish(g, look, n, on_canopy);
    return out;
}
