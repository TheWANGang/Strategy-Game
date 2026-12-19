// World view composite, as the map finishes its picture: soft outlines in a darker, cooler
// shade of the thing in front, haze with distance, sky, a little saturation and a gentle
// vignette. The lit picture is already display colour.

@group(0) @binding(0) var hdr: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var<uniform> post: vec4<f32>;
// x: outline strength, y: outline depth step, z: haze per metre, w: metres per unit of depth

@vertex
fn vs_post(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_post(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(hdr));
    var c = textureLoad(hdr, px, 0).rgb;
    let d = textureLoad(depth, px, 0);

    // Outlines belong to the thing in front: the pixel just outside its edge takes a dark
    // shade of that thing's own colour (a "selective outline"), not a darkened background.
    if post.x > 0.0 {
        var nearer = 0.0;
        var front = c;
        let offs = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
        for (var k = 0; k < 4; k++) {
            let q = clamp(px + offs[k], vec2<i32>(0), size - 1);
            let gap = d - textureLoad(depth, q, 0);
            if gap > nearer {
                nearer = gap;
                front = textureLoad(hdr, q, 0).rgb;
            }
        }
        if nearer > post.y {
            c = mix(c, front * vec3<f32>(0.68, 0.70, 0.84), post.x * 0.78);
        }
    }

    let haze_col = vec3<f32>(0.74, 0.82, 0.89);
    if d >= 1.0 {
        let t = clamp(frag.y / f32(size.y), 0.0, 1.0);
        c = mix(vec3<f32>(0.42, 0.62, 0.84), haze_col, t);
    } else {
        // Aerial perspective: things farther than the middle of the view fade into the air.
        let far_m = (d - 0.5) * post.w;
        c = mix(c, haze_col, clamp(1.0 - exp(-max(far_m, 0.0) * post.z), 0.0, 0.6));
    }
    let lum = dot(c, vec3<f32>(0.3, 0.59, 0.11));
    c = mix(vec3<f32>(lum), c, 1.08);
    // A gentle vignette pulls the eye to the middle of the view.
    let ndc = vec2<f32>(frag.x / f32(size.x) * 2.0 - 1.0, 1.0 - frag.y / f32(size.y) * 2.0);
    let v = smoothstep(0.6, 1.25, length(ndc * vec2<f32>(0.85, 1.0)));
    c = c * (1.0 - 0.2 * v) + vec3<f32>(-0.01, -0.005, 0.02) * v;
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
