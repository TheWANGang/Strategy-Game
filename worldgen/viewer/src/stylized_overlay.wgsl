// Strategic overlay: routes (lines) and places (screen-sized markers), drawn over the
// finished frame. Drawn twice: once faintly through terrain (x-ray, so relief never fully
// hides them) and once normally, tested against the scene's depth.

struct Frame {
    view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    sun: vec4<f32>,
    eye: vec4<f32>,
    focus: vec4<f32>,
    params: vec4<f32>,
    size: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Frame;

struct VIn {
    @location(0) pos: vec3<f32>,
    @location(1) offset_px: vec2<f32>,
    @location(2) colour: vec4<f32>,
}

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec4<f32>,
}

fn transform(v: VIn) -> vec4<f32> {
    let clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    return vec4<f32>(clip.xy + v.offset_px * 2.0 / u.size.xy * clip.w, clip.z, clip.w);
}

@vertex
fn vs_solid(v: VIn) -> VOut {
    var o: VOut;
    o.clip = transform(v);
    o.colour = v.colour;
    return o;
}

@vertex
fn vs_xray(v: VIn) -> VOut {
    var o: VOut;
    o.clip = transform(v);
    o.colour = vec4<f32>(v.colour.rgb, v.colour.a * 0.38);
    return o;
}

@fragment
fn fs_overlay(i: VOut) -> @location(0) vec4<f32> {
    return i.colour;
}
