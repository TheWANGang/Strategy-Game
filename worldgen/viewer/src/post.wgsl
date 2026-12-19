// Post pass: pixel-art outlines from depth. A pixel whose neighbour is clearly farther
// away (a cliff edge, a silhouette against lower ground or the sky) is darkened, like the
// selective outlines of hand-drawn sprites.

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var<uniform> params: vec4<f32>; // outline strength, depth threshold, 0, 0

struct VOut {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VOut {
    var out: VOut;
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    out.clip = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

fn depth_at(p: vec2<i32>, size: vec2<i32>) -> f32 {
    let q = clamp(p, vec2<i32>(0), size - 1);
    return textureLoad(depth, q, 0);
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(scene));
    let p = vec2<i32>(in.clip.xy);
    let col = textureLoad(scene, p, 0);
    let strength = params.x;
    if strength <= 0.0 { return col; }
    let d = depth_at(p, size);
    if d >= 1.0 { return col; } // sky
    let th = params.y;
    var edge = false;
    for (var k = 0; k < 4; k = k + 1) {
        var o = vec2<i32>(1, 0);
        if k == 1 { o = vec2<i32>(-1, 0); }
        if k == 2 { o = vec2<i32>(0, 1); }
        if k == 3 { o = vec2<i32>(0, -1); }
        if depth_at(p + o, size) - d > th { edge = true; }
    }
    if edge {
        return vec4<f32>(col.rgb * (1.0 - 0.55 * strength), col.a);
    }
    return col;
}
