// The frame uniform every pass reads (mod.rs `FrameUniform`). Shared by the terrain, forest
// and light modules (shaders.rs).
struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: floating origin (canonical m), w: season (cover.wgsl)
    tile_rect: vec4<f32>, // xy: min corner (m) of the area round the view, zw: its span (m)
    focus: vec4<f32>,     // xyz: focus local, w: time (s)
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir (target -> camera), w: art_px_m
    world: vec4<f32>,     // x: 1024 (band divisions), y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>, // xyz: camera right, w: screen pixels per art pixel (`dab_px`)
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
    hearth: vec4<f32>,    // xyz: nearest settlement hearth (local), w: active (0/1)
    weather: vec4<f32>,   // x: cloud cover, y: rain, z: snowfall, w: lightning (0..1; weather.rs)
    weather_ground: vec4<f32>, // x: wetness, y: settled snow (0..1), z: wind (m/s), w: how well the hearth burns (1: as it mostly does)
    screen: vec4<f32>,    // xy: the picture's size (pixels), z: third of the season (0 early .. 2 late), w: °C above the coldest month's (season.rs)
}

@group(0) @binding(0) var<uniform> u: Frame;

// The finest ground detail (m) this view resolves: `synth_at` band-limits to it.
// In quarter-octave steps of the zoom, like the rivers (`river_zoom_step`), so points already
// synthesised hold until the next step.
fn ground_band_step() -> i32 {
    return i32(round(log2(max(u.tile_rect.z / max(u.world.x, 1.0), 0.01)) * 4.0));
}

fn ground_band() -> f32 {
    return exp2(f32(ground_band_step()) * 0.25);
}

// The ground's dabs are never finer than this (m), the smallest dab of everything (DAB_MIN_M
// in mod.rs).
const GROUND_PX_MIN_M: f32 = 0.0365; // GROUND_PX_MIN_M in ground.rs

// The side of a dab in screen pixels: ART_SCALE, and more once the view is so close that a dab
// that size would be smaller than DAB_MIN_M (mod.rs). Everything drawn in dabs uses this one
// size, so ground, walls, people and fire stop getting finer together.
fn dab_px() -> f32 {
    return max(u.cam_right.w, 3.0);
}

// A dab's centre in the G-buffer, as seen from the pixel that shows it: how far off it lies in
// pixels, and in depth. Four half floats hold that as well as full ones would the place itself.
// Whole 64ths of a pixel, so that all pixels of a dab find the same centre.
// `p`: the centre (local m); `kind`: 1 a thing, 3 ground, 4 a plant on it; `at` and `depth`: the pixel's own.
const DAB_DEPTH: f32 = 16384.0;

fn dab_pack(p: vec3<f32>, kind: f32, at: vec2<f32>, depth: f32) -> vec4<f32> {
    let c = u.view_proj * vec4<f32>(p, 1.0);
    let px = vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5) * u.screen.xy;
    return vec4<f32>(round((px - at) * 64.0) / 64.0, clamp((c.z - depth) * DAB_DEPTH, -60000.0, 60000.0), kind);
}

fn dab_unpack(d: vec4<f32>, at: vec2<f32>, depth: f32) -> vec3<f32> {
    let uv = (at + d.xy) / u.screen.xy;
    let p = u.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth + d.z / DAB_DEPTH, 1.0);
    return p.xyz / p.w;
}
