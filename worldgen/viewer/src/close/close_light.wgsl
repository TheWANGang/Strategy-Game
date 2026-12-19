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
        return vec4<f32>(to_srgb(a.rgb) * (1.4 + u.fire.w * 0.3), 1.0);
    }
    // The land is drawn taller than true when zoomed out: light it as drawn.
    let ex = EXAGGERATION;
    let ns = normalize(vec3<f32>(n.x, n.y / ex, n.z));
    // As the map lights: the sun (shadowed, under drifting cloud), a little sky from
    // above, and nooks darkened by what is around them; then into the bands.
    let ao = occlusion(px, size, p, n);
    // Below 0.5, albedo alpha is extra shade.
    let sun = sun_amount(ns, p) * (1.0 - a.a);
    // Keep AO subtle so sunlit roofs and plaster walls stay in warm mid/highlight bands
    // while creases, eaves, and wall bases still read cleanly grounded.
    let light = sun * 0.88 + 0.16 + ns.y * 0.14 - (1.0 - ao) * 0.24;
    var c = band_light(to_srgb(a.rgb), light);
    // Warm hearth firelight spilling onto nearby dirt, benches, and cottage fronts.
    let to_fire = u.fire.xyz + vec3<f32>(0.0, 0.7, 0.0) - p;
    let d2 = dot(to_fire, to_fire);
    let falloff = 1.0 / (1.0 + d2 * 0.18);
    c += to_srgb(a.rgb) * vec3<f32>(1.05, 0.52, 0.20) * u.fire.w * 0.42 * max(dot(n, normalize(to_fire)), 0.0) * falloff;
    // Wet ground and leaves shine a little.
    let wet = nn.w;
    if wet > 0.01 {
        c += vec3<f32>(1.0, 0.95, 0.85) * specular(n, p, mix(20.0, 90.0, wet)) * wet * 0.15;
    }
    return vec4<f32>(c, 1.0);
}
