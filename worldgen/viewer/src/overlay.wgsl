// Strategic overlay: routes (lines) and places (screen-sized markers). Drawn twice:
// once faintly through terrain (x-ray, so relief never fully hides them) and once
// normally with depth testing.

struct Globals {
    view_proj: mat4x4<f32>,
    sun: vec4<f32>,
    dims: vec4<f32>,
    look: vec4<f32>,
    target_px: vec4<f32>,
    mode: vec4<u32>,
    hover: vec4<i32>,
};

@group(0) @binding(0) var<uniform> g: Globals;

struct VIn {
    @location(0) pos: vec3<f32>,
    @location(1) offset_px: vec2<f32>,
    @location(2) colour: vec4<f32>,
};

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec4<f32>,
};

fn transform(v: VIn, inst: u32) -> vec4<f32> {
    let wrap = g.mode.y == 1u;
    let x_off = (f32(inst) - select(0.0, 1.0, wrap)) * g.dims.x;
    var clip = g.view_proj * vec4<f32>(v.pos + vec3<f32>(x_off, 0.0, 0.0), 1.0);
    clip = vec4<f32>(clip.xy + v.offset_px * 2.0 / g.target_px.xy * clip.w, clip.z, clip.w);
    return clip;
}

@vertex
fn vs_solid(v: VIn, @builtin(instance_index) inst: u32) -> VOut {
    var out: VOut;
    out.clip = transform(v, inst);
    out.colour = v.colour;
    return out;
}

@vertex
fn vs_xray(v: VIn, @builtin(instance_index) inst: u32) -> VOut {
    var out: VOut;
    out.clip = transform(v, inst);
    out.colour = vec4<f32>(v.colour.rgb, v.colour.a * 0.38);
    return out;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    return in.colour;
}
