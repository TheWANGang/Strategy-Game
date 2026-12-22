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
    cam_right: vec4<f32>, // xyz: camera right
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
    hearth: vec4<f32>,    // xyz: nearest settlement hearth (local), w: active (0/1)
    weather: vec4<f32>,   // x: cloud cover, y: rain, z: snowfall, w: lightning (0..1; weather.rs)
    weather_ground: vec4<f32>, // x: wetness, y: settled snow (0..1), z: wind (m/s)
}

@group(0) @binding(0) var<uniform> u: Frame;

// The finest ground detail (m) this view resolves: `synth_at` band-limits to it.
fn ground_band() -> f32 {
    return u.tile_rect.z / max(u.world.x, 1.0);
}
