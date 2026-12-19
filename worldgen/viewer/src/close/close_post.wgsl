// Close view composite: haze with distance, exposure and a filmic curve, optional
// outlines, then back to display colour.

@group(0) @binding(0) var hdr: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var<uniform> post: array<vec4<f32>, 2>;
// post[0]: x outline strength, y outline depth step, z haze per metre, w exposure
// post[1]: rgb haze colour (linear), w metres per unit of depth

@vertex
fn vs_post(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// ACES filmic curve (Narkowicz's fit).
fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_post(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(hdr));
    var c = textureLoad(hdr, px, 0).rgb;
    let d = textureLoad(depth, px, 0);
    // Aerial perspective: things farther than the middle of the view fade into the air.
    let far_m = (d - 0.5) * post[1].w;
    let haze = 1.0 - exp(-max(far_m + 150.0, 0.0) * post[0].z);
    c = mix(c, post[1].rgb, clamp(haze, 0.0, 0.6));
    if post[0].x > 0.0 {
        var nearer = 0.0;
        for (var k = 0; k < 4; k++) {
            var off = vec2<i32>(1, 0);
            if k == 1 { off = vec2<i32>(-1, 0); }
            if k == 2 { off = vec2<i32>(0, 1); }
            if k == 3 { off = vec2<i32>(0, -1); }
            let q = clamp(px + off, vec2<i32>(0), size - 1);
            nearer = max(nearer, d - textureLoad(depth, q, 0));
        }
        if nearer > post[0].y {
            // A coloured line: darker, cooler and a little purple, not black.
            c *= mix(vec3<f32>(1.0), vec3<f32>(0.42, 0.38, 0.52), post[0].x);
        }
    }
    var o = aces(c * post[0].w);
    // A touch more colour after the curve, then display gamma.
    let grey = dot(o, vec3<f32>(0.2126, 0.7152, 0.0722));
    o = clamp(mix(vec3<f32>(grey), o, 1.04), vec3<f32>(0.0), vec3<f32>(1.0));
    o = pow(o, vec3<f32>(1.0 / 2.2));
    return vec4<f32>(o, 1.0);
}
