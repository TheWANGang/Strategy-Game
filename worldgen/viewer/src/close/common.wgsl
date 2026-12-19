// Shared by the world view's scene and lighting shaders. Surfaces store linear albedo;
// the lighting pass lights them in the map's style: a few light bands that shift hue
// (blue-violet shade, warm light) rather than only darken, in display colour (ADR 0028).

struct U {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_vp: mat4x4<f32>,
    sun: vec4<f32>,        // xyz: towards the sun, w: shadows on
    sun_colour: vec4<f32>, // rgb: sunlight
    sky_colour: vec4<f32>, // rgb: light from the sky; w: unused
    wind: vec4<f32>,       // xy: wind (m/s), z: time (s), w: texture lattice (m)
    chunk: vec4<f32>,      // xy: origin (m), z: size (texels), w: texel (m)
    light: vec4<f32>,      // x: cloud cover, y: shadow texel (uv), z: art pixel (m), w: shadow bias
    fire: vec4<f32>,       // xyz: the fire, w: its brightness
    eye: vec4<f32>,        // xyz: towards the eye
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    field: vec4<f32>,      // xy: view origin in world metres, z: metres per cell, w: chunk size (m)
}

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;

fn hash3(p: vec3<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(p.x) * 0x9E3779B1u) ^ (bitcast<u32>(p.y) * 0x85EBCA77u) ^ (bitcast<u32>(p.z) * 0xC2B2AE3Du) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    h *= 0x297A2D39u;
    h ^= h >> 15u;
    return f32(h >> 8u) / 16777216.0;
}

fn hash2(p: vec2<i32>, salt: u32) -> f32 {
    return hash3(vec3<i32>(p, 0), salt);
}

fn vnoise(p: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash2(i, salt);
    let b = hash2(i + vec2<i32>(1, 0), salt);
    let c = hash2(i + vec2<i32>(0, 1), salt);
    let d = hash2(i + vec2<i32>(1, 1), salt);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

// sRGB hex to linear colour.
fn lin(hex: u32) -> vec3<f32> {
    let c = vec3<f32>(f32((hex >> 16u) & 255u), f32((hex >> 8u) & 255u), f32(hex & 255u)) / 255.0;
    return pow(c, vec3<f32>(2.2));
}

fn to_lin(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

// Soft sun shadow: a 4 × 4 box of comparisons.
fn sunlit(p: vec3<f32>) -> f32 {
    if u.sun.w < 0.5 {
        return 1.0;
    }
    let s = u.sun_vp * vec4<f32>(p, 1.0);
    let uv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return 1.0;
    }
    var lit = 0.0;
    for (var j = -1.5; j <= 1.5; j += 1.0) {
        for (var i = -1.5; i <= 1.5; i += 1.0) {
            lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2<f32>(i, j) * u.light.y, s.z - u.light.w);
        }
    }
    return lit / 16.0;
}

// Drifting cloud shadows.
fn cloud(p: vec2<f32>) -> f32 {
    let q = p / 420.0 - u.wind.xy * u.wind.z / 420.0 * 0.6;
    let n = vnoise(q, 7u) * 0.65 + vnoise(q * 2.3, 8u) * 0.35;
    return smoothstep(0.62 - u.light.x * 0.3, 0.8 - u.light.x * 0.3, n);
}

// How much direct sun reaches a surface, 0 to 1: facing, shadowed, under cloud.
fn sun_amount(n: vec3<f32>, p: vec3<f32>) -> f32 {
    return max(dot(n, u.sun.xyz), 0.0) * sunlit(p + n * 0.1) * (1.0 - cloud(p.xz) * 0.6);
}

// Light from the sky above, bounced off the ground, and from the fire nearby.
fn ambient_light(n: vec3<f32>, p: vec3<f32>, occlusion: f32) -> vec3<f32> {
    let up = n.y * 0.5 + 0.5;
    let sky = u.sky_colour.rgb * (0.55 + 0.75 * up);
    let bounce = vec3<f32>(0.16, 0.15, 0.09) * u.sun_colour.rgb * (1.0 - up) * 0.35;
    let to_fire = u.fire.xyz + vec3<f32>(0.0, 0.6, 0.0) - p;
    let d2 = dot(to_fire, to_fire);
    let fire = vec3<f32>(1.0, 0.45, 0.16) * u.fire.w * max(dot(n, normalize(to_fire)), 0.0) / (1.0 + d2 * 0.35);
    return (sky + bounce) * occlusion + fire;
}

fn irradiance(n: vec3<f32>, p: vec3<f32>, occlusion: f32) -> vec3<f32> {
    return u.sun_colour.rgb * sun_amount(n, p) + ambient_light(n, p, occlusion);
}

fn specular(n: vec3<f32>, p: vec3<f32>, power: f32) -> vec3<f32> {
    let h = normalize(u.sun.xyz + u.eye.xyz);
    let s = pow(max(dot(n, h), 0.0), power) * (power + 8.0) / 25.0;
    return u.sun_colour.rgb * s * sunlit(p + n * 0.1) * (1.0 - cloud(p.xz) * 0.8);
}

fn bayer(px: vec2<u32>) -> f32 {
    var m = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    return (m[(px.y % 4u) * 4u + (px.x % 4u)] + 0.5) / 16.0;
}

// Snap a value in [0, 1] to `n` steps, dithering only near the step edges (pixel-art
// banding rather than smooth gradients). `d` is the pixel's ordered-dither value in ±0.5.
fn steps(v: f32, n: f32, d: f32) -> f32 {
    return clamp(floor(clamp(v, 0.0, 1.0) * n + 0.5) / n, 0.0, 1.0);
}

// The map's light bands. Shadows shift towards blue-violet, light towards warm yellow:
// colour changes hue with light, not only brightness. `albedo` and the result are sRGB.
fn band_light(albedo: vec3<f32>, light: f32) -> vec3<f32> {
    if light < 0.2 {
        return albedo * vec3<f32>(0.30, 0.33, 0.52) + vec3<f32>(0.02, 0.025, 0.075);
    }
    if light < 0.45 {
        return albedo * vec3<f32>(0.58, 0.62, 0.80) + vec3<f32>(0.015, 0.02, 0.055);
    }
    if light < 0.8 {
        return albedo;
    }
    return albedo * vec3<f32>(1.08, 1.05, 0.95) + vec3<f32>(0.06, 0.05, 0.02);
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}

// How much taller than true the land is drawn for an art pixel of `art` metres: true close
// up, half as tall again far out (as the map has always drawn it), smoothly between.
// Must match `exaggeration` in render.rs.
fn exaggeration(art: f32) -> f32 {
    let t = clamp((log2(art) - 0.5) / 5.0, 0.0, 1.0);
    return 1.0 + 0.5 * t * t * (3.0 - 2.0 * t);
}
