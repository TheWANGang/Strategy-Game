// Close view, last step: scale the art-pixel picture up to the screen. Each art pixel
// stays a solid square, but its edges blend over one screen pixel ("sharp bilinear"), so
// silhouettes read clean instead of stair-stepped and uneven.

@group(0) @binding(0) var art: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var<uniform> place: vec4<f32>; // xy: offset (screen px), z: scale

@vertex
fn vs_present(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_present(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(art));
    let scale = place.z;
    let t = (frag.xy - place.xy) / scale;
    let base = floor(t);
    let f = t - base;
    // Solid in the middle; within half a screen pixel of the edge, ramp to an even mix
    // with the neighbour.
    let d = f - 0.5;
    let edge = max(abs(d) - (0.5 - 0.5 / scale), vec2<f32>(0.0)) * scale;
    let at = base + 0.5 + sign(d) * edge;
    return textureSampleLevel(art, smooth_sampler, at / size, 0.0);
}
