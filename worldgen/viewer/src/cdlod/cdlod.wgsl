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

// The world, for `synth_at` (synth.wgsl).
@group(0) @binding(8) var<uniform> p: SynthParams;
@group(0) @binding(9) var macro_tex: texture_2d<f32>;
@group(0) @binding(10) var rock_tex: texture_2d<f32>;
@group(0) @binding(11) var<storage, read> rivers: array<RiverSeg>;
@group(0) @binding(12) var<storage, read> river_bins: array<u32>;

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
    // The ground's smooth fields, read from the world once per vertex (`fields_at`). The
    // fragment carries them to its dab's centre along their screen gradient, so every pixel
    // of a dab sees the same values without any pass between.
    @location(2) f0: vec4<f32>, // bed, bank_dist, moist, wet_depth
    @location(3) f1: vec4<f32>, // normal x, normal z, concavity, bed gradient
    @location(4) f2: vec4<f32>, // bank gradient xz
    @location(5) f3: vec4<f32>, // river: flow xz, bank feature, whitewater/plume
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
    let f = fields_at(world_xz);
    o.f0 = f[0];
    o.f1 = f[1];
    o.f2 = f[2];
    o.f3 = f[3];
    return o;
}

// The same fields straight from the world (synth.wgsl), with no tile between: the ground's
// synthesis runs at the point itself and at four neighbours one tile texel away (the scale the
// look's normal and concavity were tuned at).
fn fields_synth(xz: vec2<f32>) -> array<vec4<f32>, 4> {
    let texel = u.tile_rect.z / max(u.world.x, 1.0);
    let step_m = max(texel, 1.0);
    let c = synth_at(xz, texel);
    let e = synth_at(xz + vec2<f32>(step_m, 0.0), texel)[0];
    let w = synth_at(xz - vec2<f32>(step_m, 0.0), texel)[0];
    let nn = synth_at(xz + vec2<f32>(0.0, step_m), texel)[0];
    let s = synth_at(xz - vec2<f32>(0.0, step_m), texel)[0];
    let s0 = c[0];
    let n = normalize(vec3<f32>(w.x - e.x, 2.0 * step_m, s.x - nn.x));
    let lap = (e.x + w.x + nn.x + s.x - 4.0 * s0.x) / max(step_m * 0.35, 1.0);
    let grad = length(vec2<f32>(e.x - w.x, nn.x - s.x)) / (2.0 * step_m);
    let wet = select(-0.6, s0.y - s0.x, s0.y > NO_WATER * 0.5);
    return array<vec4<f32>, 4>(
        vec4<f32>(s0.x, s0.z, s0.w, wet),
        vec4<f32>(n.x, n.z, lap, grad),
        vec4<f32>(e.z - w.z, nn.z - s.z, 0.0, 0.0),
        c[1],
    );
}

// The ground's smooth fields at a world point (m): everything the look reads from the world.
fn fields_at(xz: vec2<f32>) -> array<vec4<f32>, 4> {
    let s = sample_tile(xz);
    let step_m = max(u.tile_rect.z / max(u.world.x, 1.0), 1.0);
    let s_e = sample_tile(xz + vec2<f32>(step_m, 0.0));
    let s_w = sample_tile(xz - vec2<f32>(step_m, 0.0));
    let s_n = sample_tile(xz + vec2<f32>(0.0, step_m));
    let s_s = sample_tile(xz - vec2<f32>(0.0, step_m));
    let n = normalize(vec3<f32>(s_w.r - s_e.r, 2.0 * step_m, s_s.r - s_n.r));
    let lap = (s_e.r + s_w.r + s_n.r + s_s.r - 4.0 * s.r) / max(step_m * 0.35, 1.0);
    let grad = length(vec2<f32>(s_e.r - s_w.r, s_n.r - s_s.r)) / (2.0 * step_m);
    return array<vec4<f32>, 4>(
        vec4<f32>(s.r, s.b, s.a, wet_depth(xz)),
        vec4<f32>(n.x, n.z, lap, grad),
        vec4<f32>(s_e.b - s_w.b, s_n.b - s_s.b, 0.0, 0.0),
        sample_river(xz),
    );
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
    for (var j = 0; j < 9; j++) {
        let c = base + vec2<i32>(j % 3 - 1, j / 3 - 1);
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

// The ground in one pass: each pixel finds its dab (the lattice point nearest on screen,
// from the 3x3 round its own ground point), carries the smooth fields to the dab's centre
// along their screen gradient, and shades the ground there. Every pixel of a dab makes the
// same decision; nothing is stored between passes.
@fragment
fn fs_cdlod(i: VOut) -> GOut {
    // Screen-space rates of change, taken here in uniform control flow.
    let jx = dpdx(i.world_xz);
    let jy = dpdy(i.world_xz);
    let d0 = mat2x4<f32>(dpdx(i.f0), dpdy(i.f0));
    let d1 = mat2x4<f32>(dpdx(i.f1), dpdy(i.f1));
    let d2 = mat2x4<f32>(dpdx(i.f2), dpdy(i.f2));
    let d3 = mat2x4<f32>(dpdx(i.f3), dpdy(i.f3));
    let det = jx.x * jy.y - jy.x * jx.y;
    let to_px = mat2x2<f32>(vec2<f32>(jy.y, -jx.y), vec2<f32>(-jy.x, jx.x)) * (1.0 / select(det, 1e-6, abs(det) < 1e-9));
    let xz = dab_at(i.world_xz, to_px, max(u.eye.w, 0.25));
    // The dab centre's offset from this pixel, in pixels (clamped: a dab is a few pixels).
    let sp = clamp(to_px * (xz - i.world_xz), vec2<f32>(-8.0), vec2<f32>(8.0));
    let f0 = i.f0 + d0 * sp;
    let f1 = i.f1 + d1 * sp;
    let f2 = i.f2 + d2 * sp;
    let f3 = i.f3 + d3 * sp;
    var o = ground_from(xz, f0, f1, f2, f3);
    o.dab = vec4<f32>(xz.x - u.origin.x, f0.x + max(f0.w, 0.0), xz.y - u.origin.z, 1.0);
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
        if dab.w > 1.5 && dab.w < 2.5 {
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
    let xz = vec2<f32>(dab.x + u.origin.x, dab.z + u.origin.z);
    let f = fields_at(xz);
    let o = ground_from(xz, f[0], f[1], f[2], f[3]);
    textureStore(shade_albedo, px, o.albedo);
    textureStore(shade_normal, px, o.normal);
}

// The ground at a dab centre (`xz`, world m) from its smooth fields, so a dab is one decision.
fn ground_from(xz: vec2<f32>, f0: vec4<f32>, f1: vec4<f32>, f2: vec4<f32>, f3: vec4<f32>) -> GOut {
    let bank_dist = f0.y;
    var n = normalize(vec3<f32>(f1.x, sqrt(max(1.0 - f1.x * f1.x - f1.y * f1.y, 0.01)), f1.y));

    // What the ground is at this dab, in physical terms; art/ground.wgsl decides its look.
    var g: GroundSite;
    g.xz = xz;
    g.bed = f0.x;
    g.bank_dist = bank_dist;
    g.moist = f0.z;
    g.slope = 1.0 - n.y;
    g.concav = clamp(f1.z, -1.0, 1.0);
    // Annual solar insolation aspect (south-west sunny slopes warmer/drier; north-east cooler/mossy).
    g.insolation = dot(n.xz, normalize(vec2<f32>(-0.55, 0.83)));
    g.wet_depth = f0.w;
    g.bed_grad_m = f1.w;
    g.bank_grad = f2.xy;
    g.flow = f3.xy;
    g.bank_feat = f3.z;
    g.white_plume = f3.w;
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

// ---------------------------------------------------------------------------------------
// The ground in three layers.
//   Expand (`cs_expand`): the world's synthesis at every point of a world-fixed square lattice
//     (spacing `fine`, nested by zoom as in `dab_at`), kept in a world-anchored ring: point c
//     lives in slot c mod n, keyed by c and the spacing, so a frame synthesises only the points
//     that newly came into the window (a strip when panning; everything after a zoom step).
//   Look (`cs_look`): each lattice point that can show this frame decides its look once.
//   Surface (`vs_lattice`/`fs_lattice`): a coarse grid on the same lattice (a vertex every
//     `m` points) gives each pixel its ground point; the pixel takes the dab nearest on screen
//     (`dab_at`) and reads that dab's look. No pixel shades the ground.
struct Lattice {
    a: vec4<i32>, // store window's first lattice index x, z; mesh tiles per row; store side n
    b: vec4<f32>, // fine spacing (m), k, grow (0..1), mesh step m (lattice points)
    s: vec4<f32>, // target size (px)
}
@group(1) @binding(0) var<uniform> lat: Lattice;

struct LatPoint {
    f0: vec4<f32>,  // bed, water surface, signed bank distance, moisture
    f1: vec4<f32>,  // river flow xz, bank feature, whitewater/plume
    key: vec4<i32>, // lattice index xz, spacing (f32 bits), 1 when written
    // rgba8 each: x the dab's material (G-buffer albedo), y its normal + surface class,
    // z its lit colour (a: light level / 8), w unused.
    pk: vec4<u32>,
}
@group(1) @binding(1) var<storage, read> lat_pts: array<LatPoint>;
@group(1) @binding(2) var<storage, read_write> lat_out: array<LatPoint>;

fn lat_slot(c: vec2<i32>) -> u32 {
    let n = lat.a.w;
    let s = ((c % n) + n) % n;
    return u32(s.y * n + s.x);
}

// The lattice point held by store slot `s`.
fn lat_point_of(s: vec2<i32>) -> vec2<i32> {
    let n = lat.a.w;
    let lo = lat.a.xy;
    return lo + (((s - lo) % n) + n) % n;
}

// A point's weight in `dab_at` (coarse points 1; finer ones grow in over the zoom).
fn lat_weight(c: vec2<i32>) -> f32 {
    let coarse = (c.x & 1) == 0 && (c.y & 1) == 0;
    let r = hash2(c, 131u + u32(lat.b.y + 64.0)) * 0.8 + 0.1;
    return select(max(smoothstep(r - 0.1, r + 0.1, lat.b.z), 1e-3), 1.0, coarse);
}

fn surface_y(f0: vec4<f32>) -> f32 {
    return select(f0.x, max(f0.x, f0.y), f0.y > NO_WATER * 0.5);
}

@compute @workgroup_size(8, 8)
fn cs_expand(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = lat.a.w;
    if i32(gid.x) >= n || i32(gid.y) >= n {
        return;
    }
    let s = vec2<i32>(gid.xy);
    let c = lat_point_of(s);
    let idx = u32(s.y * n + s.x);
    let key = vec4<i32>(c, bitcast<i32>(lat.b.x), 1);
    if all(lat_out[idx].key == key) {
        return;
    }
    let xz = clamp(vec2<f32>(c) * lat.b.x, vec2<f32>(0.0), u.world.yz);
    let texel = u.tile_rect.z / max(u.world.x, 1.0);
    let f = synth_at(xz, texel);
    lat_out[idx] = LatPoint(f[0], f[1], key, vec4<u32>(0u));
}

// Bed and bank distance at a world point, bilinear over the stored lattice points.
fn lat_bed_bank(xz: vec2<f32>) -> vec2<f32> {
    let q = xz / lat.b.x;
    let i = vec2<i32>(floor(q));
    let t = q - vec2<f32>(i);
    let a = lat_out[lat_slot(i)].f0;
    let b = lat_out[lat_slot(i + vec2<i32>(1, 0))].f0;
    let c = lat_out[lat_slot(i + vec2<i32>(0, 1))].f0;
    let d = lat_out[lat_slot(i + vec2<i32>(1, 1))].f0;
    return mix(mix(a.xz, b.xz, t.x), mix(c.xz, d.xz, t.x), t.y);
}

// The look's fields at lattice point c (world xz), from the store: the point itself and its
// bed/bank one tile texel away (the scale the look's normal and concavity were tuned at).
fn fields_lat(c: vec2<i32>, xz: vec2<f32>) -> array<vec4<f32>, 4> {
    let texel = u.tile_rect.z / max(u.world.x, 1.0);
    let step_m = max(texel, 1.0);
    let s0 = lat_out[lat_slot(c)].f0;
    let r = lat_out[lat_slot(c)].f1;
    let e = lat_bed_bank(xz + vec2<f32>(step_m, 0.0));
    let w = lat_bed_bank(xz - vec2<f32>(step_m, 0.0));
    let nn = lat_bed_bank(xz + vec2<f32>(0.0, step_m));
    let s = lat_bed_bank(xz - vec2<f32>(0.0, step_m));
    let n = normalize(vec3<f32>(w.x - e.x, 2.0 * step_m, s.x - nn.x));
    let lap = (e.x + w.x + nn.x + s.x - 4.0 * s0.x) / max(step_m * 0.35, 1.0);
    let grad = length(vec2<f32>(e.x - w.x, nn.x - s.x)) / (2.0 * step_m);
    let wet = select(-0.6, s0.y - s0.x, s0.y > NO_WATER * 0.5);
    return array<vec4<f32>, 4>(
        vec4<f32>(s0.x, s0.z, s0.w, wet),
        vec4<f32>(n.x, n.z, lap, grad),
        vec4<f32>(e.y - w.y, nn.y - s.y, 0.0, 0.0),
        r,
    );
}

// Each lattice point that can show this frame (on screen, grown in) decides its look once.
@compute @workgroup_size(8, 8)
fn cs_look(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = lat.a.w;
    if i32(gid.x) >= n || i32(gid.y) >= n {
        return;
    }
    let s = vec2<i32>(gid.xy);
    let c = lat_point_of(s);
    let idx = u32(s.y * n + s.x);
    if lat_weight(c) <= 0.01 {
        return;
    }
    let xz = clamp(vec2<f32>(c) * lat.b.x, vec2<f32>(0.0), u.world.yz);
    let f0 = lat_out[idx].f0;
    let clip = u.view_proj * vec4<f32>(xz.x - u.origin.x, surface_y(f0), xz.y - u.origin.z, 1.0);
    if any(abs(clip.xy) > vec2<f32>(1.05)) {
        return;
    }
    let f = fields_lat(c, xz);
    let g = ground_from(xz, f[0], f[1], f[2], f[3]);
    lat_out[idx].pk.x = pack4x8unorm(g.albedo);
    lat_out[idx].pk.y = pack4x8unorm(g.normal);
}

// Light, once per dab, against the world itself (the lattice store) instead of the screen's
// depth buffer: sky visibility is the horizon over the stored ground round the dab, the
// contrast budget's broad light averages the neighbouring dabs' normals, and crag lips and
// canopy outlines look at the neighbouring dab on screen. The cast shadow is the shadow map
// (ground and the things on it). The result is a palette colour (art/light.wgsl decides).
@group(1) @binding(3) var lt_shadow_map: texture_depth_2d;
@group(1) @binding(4) var lt_shadow_samp: sampler_comparison;
@group(1) @binding(5) var lt_palette: texture_2d<f32>;

fn lt_sunlit(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let bias_m = clamp(u.eye.w * 0.8, 0.5, 10.0);
    let s = u.sun_view_proj * vec4<f32>(p + n * bias_m, 1.0);
    let uv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || s.z > 1.0 {
        return 1.0;
    }
    return textureSampleCompareLevel(lt_shadow_map, lt_shadow_samp, uv, s.z - 0.00004);
}

fn lt_shade(id: u32, idx: i32) -> vec3<f32> {
    return textureLoad(lt_palette, vec2<i32>(clamp(idx, 0, 5), i32(id) - 1), 0).rgb;
}

// The stored dab nearest a world point: its surface height and normal + class.
fn lt_at(xz: vec2<f32>) -> LatPoint {
    return lat_out[lat_slot(vec2<i32>(round(xz / lat.b.x)))];
}

const CANOPY_TOP_M: f32 = 12.0;

@compute @workgroup_size(8, 8)
fn cs_light_dab(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n_side = lat.a.w;
    if i32(gid.x) >= n_side || i32(gid.y) >= n_side {
        return;
    }
    let s = vec2<i32>(gid.xy);
    let c = lat_point_of(s);
    let idx = u32(s.y * n_side + s.x);
    if lat_weight(c) <= 0.01 {
        return;
    }
    let pt = lat_out[idx];
    let xz = clamp(vec2<f32>(c) * lat.b.x, vec2<f32>(0.0), u.world.yz);
    let y0 = surface_y(pt.f0);
    let pos = vec3<f32>(xz.x - u.origin.x, y0, xz.y - u.origin.z);
    let clip = u.view_proj * vec4<f32>(pos, 1.0);
    if any(abs(clip.xy) > vec2<f32>(1.05)) {
        return;
    }
    let g = unpack4x8unorm(pt.pk.x);
    let nk = unpack4x8unorm(pt.pk.y);
    let id = u32(round(g.r * 255.0));
    let tone = (g.g - 0.5) * 8.0;
    let sclass = nk.w;
    var col = vec3<f32>(1.0, 0.0, 1.0);
    var level = 3.0;
    if id == 0u {
        lat_out[idx].pk.z = pack4x8unorm(vec4<f32>(col, level / 8.0));
        return;
    }
    let art = max(u.eye.w, 0.25);
    if g.b > 0.5 {
        col = lt_shade(id, emissive_shade(tone));
    } else if id == MAT_WATER {
        col = lt_shade(id, water_shade(i32(round(g.g * 5.0))));
    } else {
        let n = normalize(nk.xyz * 2.0 - 1.0);
        let top0 = y0 + select(0.0, CANOPY_TOP_M, sclass > 0.85);
        // Sky: the horizon over the stored ground in eight directions, near (2 art px) and
        // far (9 art px), as the depth taps measured it.
        let reach_near = max(art * 5.0, 7.0);
        let reach_far = max(art * 20.0, 34.0);
        var occ_near = 0.0;
        var occ_far = 0.0;
        for (var k = 0; k < 8; k++) {
            let a = f32(k) * 0.7853982;
            let d = vec2<f32>(cos(a), sin(a));
            let q0 = lt_at(xz + d * art * 2.0);
            let h0 = surface_y(q0.f0) + select(0.0, CANOPY_TOP_M, unpack4x8unorm(q0.pk.y).w > 0.85);
            let v0 = vec3<f32>(d.x * art * 2.0, h0 - top0, d.y * art * 2.0);
            let l0 = length(v0);
            if l0 > 0.15 && l0 < reach_near {
                occ_near += max(dot(n, v0 / l0) - 0.12, 0.0) * (1.0 - l0 / reach_near);
            }
            let q1 = lt_at(xz + d * art * 9.0);
            let q1c = unpack4x8unorm(q1.pk.y).w;
            let h1 = surface_y(q1.f0) + select(0.0, CANOPY_TOP_M, q1c > 0.85);
            let v1 = vec3<f32>(d.x * art * 9.0, h1 - top0, d.y * art * 9.0);
            let l1 = length(v1);
            if l1 > 0.5 && l1 < reach_far {
                let boost = select(1.0, 1.45, q1c > 0.85 && sclass < 0.85);
                occ_far += max(v1.y / l1, 0.0) * (1.0 - l1 / reach_far) * boost;
            }
        }
        let sky_vis = clamp(1.0 - (occ_near * 0.16 + occ_far * 0.14), 0.28, 1.0);

        // Screen directions on the ground, one art pixel long: right, and up (away, foreshortened).
        let right = normalize(u.cam_right.xz) * art;
        let up = -normalize(u.eye.xz) * art / max(u.eye.y, 0.2);

        var li: LightIn;
        li.id = id;
        li.tone = tone;
        li.sun = sun_level(n, u.sun.xyz);
        li.sun_vis = lt_sunlit(pos, n);
        li.sky_vis = sky_vis;
        li.contact = clamp(g.a, 0.0, 0.48);
        li.ground = sclass < 0.85;
        li.pos = pos;
        li.hearth = u.hearth;
        li.half_width_m = u.sun.w;
        // Broad light: the normals of the dabs two art pixels round, on the same surface.
        var nsum = n;
        let offs = array<vec2<f32>, 4>(right * 2.0, -right * 2.0, up * 2.0, -up * 2.0);
        for (var k = 0; k < 4; k++) {
            let q = unpack4x8unorm(lt_at(xz + offs[k]).pk.y);
            if abs(q.w - sclass) < 0.01 {
                nsum += normalize(q.xyz * 2.0 - 1.0);
            }
        }
        li.broad = sun_level(normalize(nsum), u.sun.xyz);
        // Far canopy lies on the ground (no depth step), so it takes no outline: the depth
        // test that drew outlines never fired on it.
        li.outline = false;
        // Crag lip: rock breaking over an edge, lit side up (the dab one art pixel up-screen).
        li.crag_lip = false;
        if sclass > 0.70 && sclass < 0.84 {
            let nq = unpack4x8unorm(lt_at(xz + up).pk.y);
            let nn = normalize(nq.xyz * 2.0 - 1.0);
            li.crag_lip = nq.w > 0.45 && dot(n, nn) < CRAG_LIP_COS && n.y > nn.y;
        }
        level = light_level(li);
        col = lt_shade(id, i32(floor(level + 0.5)));
    }
    lat_out[idx].pk.z = pack4x8unorm(vec4<f32>(col, clamp(level / 8.0, 0.0, 1.0)));
}

struct GridOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_xz: vec2<f32>,
}

@vertex
fn vs_lattice(@builtin(vertex_index) vi: u32, @builtin(instance_index) ti: u32) -> GridOut {
    let tpr = u32(lat.a.z);
    let m = i32(lat.b.w);
    let fine = lat.b.x;
    let lo = lat.a.xy;
    let hi = lo + lat.a.w - 1;
    let t0 = lo + vec2<i32>(i32((ti % tpr) * 8u), i32((ti / tpr) * 8u)) * m;
    var o: GridOut;
    // A tile wholly off screen draws nothing.
    let tc = clamp(t0 + 4 * m, lo, hi);
    let tcx = vec2<f32>(tc) * fine;
    let tclip = u.view_proj * vec4<f32>(tcx.x - u.origin.x, surface_y(lat_pts[lat_slot(tc)].f0), tcx.y - u.origin.z, 1.0);
    let reach = (6.0 * f32(m) * fine) / max(u.sun.w, 1.0) * 2.0;
    if any(abs(tclip.xy) > vec2<f32>(1.0 + reach)) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    let c = clamp(t0 + vec2<i32>(i32(vi % 9u), i32(vi / 9u)) * m, lo, hi);
    let xz = clamp(vec2<f32>(c) * fine, vec2<f32>(0.0), u.world.yz);
    let y = surface_y(lat_pts[lat_slot(c)].f0);
    o.clip = u.view_proj * vec4<f32>(xz.x - u.origin.x, y, xz.y - u.origin.z, 1.0);
    o.world_xz = xz;
    return o;
}

@fragment
fn fs_lattice(i: GridOut) -> GOut {
    let jx = dpdx(i.world_xz);
    let jy = dpdy(i.world_xz);
    let det = jx.x * jy.y - jy.x * jx.y;
    let to_px = mat2x2<f32>(vec2<f32>(jy.y, -jx.y), vec2<f32>(-jy.x, jx.x)) * (1.0 / select(det, 1e-6, abs(det) < 1e-9));
    let xz = dab_at(i.world_xz, to_px, max(u.eye.w, 0.25));
    let c = vec2<i32>(round(xz / lat.b.x));
    let pt = lat_pts[lat_slot(c)];
    // Ground dabs arrive lit (w = 3): albedo holds the colour, a the light level / 8.
    var o: GOut;
    o.albedo = unpack4x8unorm(pt.pk.z);
    o.normal = unpack4x8unorm(pt.pk.y);
    o.dab = vec4<f32>(xz.x - u.origin.x, surface_y(pt.f0), xz.y - u.origin.z, 3.0);
    return o;
}
