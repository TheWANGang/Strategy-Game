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

@group(0) @binding(3) var swatches: texture_2d<f32>; // 32-texel band per material row (palette.rs)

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

struct GOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) dab: vec4<f32>, // the dab's centre (local m), w = 1
}


