// Close view lighting pass: lights the geometry buffers. Prefixed with common.wgsl.

@group(0) @binding(3) var g_albedo: texture_2d<f32>;
@group(0) @binding(4) var g_normal: texture_2d<f32>;
@group(0) @binding(5) var g_depth: texture_depth_2d;

@vertex
fn vs_full(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn world_at(px: vec2<i32>, size: vec2<i32>, d: f32) -> vec3<f32> {
    let uv = (vec2<f32>(px) + 0.5) / vec2<f32>(size);
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    let w = u.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// Ambient occlusion from the depth around a pixel: how much of the nearby picture is
// nearer the eye than this surface, within about a metre and a half.
fn occlusion(px: vec2<i32>, size: vec2<i32>, p: vec3<f32>, n: vec3<f32>) -> f32 {
    let reach = clamp(1.2 / u.light.z, 2.0, 8.0);
    var dark = 0.0;
    for (var k = 0; k < 8; k++) {
        let a = f32(k) * 0.785 + hash2(px, 50u) * 0.785;
        let r = reach * (0.5 + 0.5 * f32(k % 2));
        let q = clamp(px + vec2<i32>(vec2<f32>(cos(a), sin(a)) * r), vec2<i32>(0), size - 1);
        let d = textureLoad(g_depth, q, 0);
        if d >= 1.0 {
            continue;
        }
        let o = world_at(q, size, d) - p;
        let dist = length(o);
        if dist > 0.05 {
            dark += max(dot(n, o / dist) - 0.15, 0.0) * smoothstep(2.5, 0.6, dist);
        }
    }
    return clamp(1.0 - dark / 8.0 * 1.6, 0.25, 1.0);
}

@fragment
fn fs_light(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(g_depth));
    let d = textureLoad(g_depth, px, 0);
    if d >= 1.0 {
        return vec4<f32>(u.sky_colour.rgb * 1.1, 1.0);
    }
    let a = textureLoad(g_albedo, px, 0);
    let nn = textureLoad(g_normal, px, 0);
    let n = normalize(nn.xyz);
    let p = world_at(px, size, d);
    if a.a > 0.5 {
        // Glowing embers.
        return vec4<f32>(a.rgb * (2.5 + u.fire.w * 0.6), 1.0);
    }
    // Light in bands, as pixel art is shaded: the sun in three steps, the shade of
    // nooks in two, dithered only where bands meet.
    let dither = bayer(vec2<u32>(px)) - 0.5;
    let ao = 0.55 + 0.45 * steps((occlusion(px, size, p, n) - 0.25) / 0.75, 2.0, dither);
    // Below 0.5, albedo alpha is shade from nearby relief (grass clumps).
    let sun = steps(sun_amount(n, p) * (1.0 - a.a), 3.0, dither);
    var c = a.rgb * (u.sun_colour.rgb * sun + ambient_light(n, p, ao));
    // Wet ground and leaves shine a little.
    let wet = nn.w;
    if wet > 0.01 {
        c += specular(n, p, mix(20.0, 90.0, wet)) * wet * 0.5;
    }
    return vec4<f32>(c, 1.0);
}
