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
