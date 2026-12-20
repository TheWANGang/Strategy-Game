// GPU Sharp-Bilinear Present Pass (ADR 0028 / ADR 0029):
// Scales the art-pixel composite up to full screen resolution on the GPU. Each art pixel stays
// a solid crisp square in its interior while blending across 1 screen pixel at edges — giving
// razor-clean pixel-art silhouettes in both live interactive `app.rs` and headless snapshots.

struct PresentParams {
    // xy: out_size / art_size, zw: sub-art-pixel shift of the picture (art pixels, y down),
    // the rest left over when the camera was snapped to whole art pixels
    scale: vec4<f32>,
}

@group(0) @binding(0) var<uniform> p: PresentParams;
@group(0) @binding(1) var art_tex: texture_2d<f32>;
@group(0) @binding(2) var lin_samp: sampler;

@vertex
fn vs_present(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_present(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let art_size = vec2<f32>(textureDimensions(art_tex));
    let scale = max(p.scale.xy, vec2<f32>(1.0));
    let t = frag.xy / scale + p.scale.zw;
    let base = floor(t);
    let d = (t - base) - 0.5;
    let edge = max(abs(d) - (0.5 - 0.5 / scale), vec2<f32>(0.0)) * scale;
    let at = (base + 0.5 + sign(d) * edge) / art_size;
    return textureSampleLevel(art_tex, lin_samp, at, 0.0);
}
