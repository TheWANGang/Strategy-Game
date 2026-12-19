// Unified CDLOD vertex morphing + single-pass hue-shifted art-pixel terrain/water shader (ADR 0029).
// Samples ONE cached compute terrain tile texture: bed_height, water_surface, signed_bank_dist, moisture.

const NO_WATER: f32 = -1.0e5;

struct Frame {
    view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    // xyz: canonical origin_m (f32 approx for pattern cell IDs), w: grid_res
    origin: vec4<f32>,
    // xy: tile canonical min corner (m), zw: tile span (m)
    tile_rect: vec4<f32>,
    // xyz: camera target (local f32), w: time (s)
    focus: vec4<f32>,
    // xyz: normalised sun direction, w: half_width_m
    sun: vec4<f32>,
    // xyz: eye direction (target -> camera), w: relief_scale
    eye: vec4<f32>,
    // x: tile_res (texels), y: world_w_m, z: world_h_m, w: sea_level_m
    world: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;
@group(0) @binding(2) var tile_samp: sampler;
@group(0) @binding(3) var shadow_map: texture_depth_2d;
@group(0) @binding(4) var shadow_samp: sampler_comparison;

struct VertIn {
    @location(0) grid_uv: vec2<f32>, // 0..1 inside static grid mesh
}

struct NodeIn {
    @location(1) origin_local_xz: vec2<f32>,
    @location(2) size_m: f32,
    @location(3) lod: f32,
    @location(4) morph_start_m: f32,
    @location(5) morph_end_m: f32,
}

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local_pos: vec3<f32>,
    @location(1) world_xz: vec2<f32>,
    @location(2) tile_uv: vec2<f32>,
}

fn hash2(c: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x9E3779B1u) ^ (bitcast<u32>(c.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

fn vnoise(q: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash2(i, salt);
    let b = hash2(i + vec2<i32>(1, 0), salt);
    let c = hash2(i + vec2<i32>(0, 1), salt);
    let d = hash2(i + vec2<i32>(1, 1), salt);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn bayer4(c: vec2<i32>) -> f32 {
    let x = ((c.x % 4) + 4) % 4;
    let y = ((c.y % 4) + 4) % 4;
    let m = array<f32, 16>(
         0.0,  8.0,  2.0, 10.0,
        12.0,  4.0, 14.0,  6.0,
         3.0, 11.0,  1.0,  9.0,
        15.0,  7.0, 13.0,  5.0,
    );
    return (m[y * 4 + x] + 0.5) / 16.0;
}

// Clean warm-sun / cool-slate-shadow pixel-art lighting (matches sunlit lookdev target:
// crisp shadow silhouette, warm cream highlights, quiet cool desaturated slate shadows — no comic bands).
fn shade_light(albedo: vec3<f32>, sun_dot: f32, sh: f32, ambient_up: f32) -> vec3<f32> {
    let direct = clamp(sun_dot * sh, 0.0, 1.0);
    let shadow_tint = albedo * vec3<f32>(0.36, 0.44, 0.50) + vec3<f32>(0.015, 0.025, 0.045);
    let lit_tint = albedo * vec3<f32>(1.12, 1.07, 0.90) + vec3<f32>(0.03, 0.025, 0.005);
    let k = smoothstep(0.08, 0.72, direct * 0.92 + ambient_up * 0.14);
    return mix(shadow_tint, lit_tint, k);
}

fn sample_tile(world_xz: vec2<f32>) -> vec4<f32> {
    // Portable manual bilinear fetch for Rgba32Float (no float-filter extension needed in WebGPU).
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fcoord = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fcoord));
    let t = fcoord - vec2<f32>(i0);
    let p00 = clamp(i0, vec2<i32>(0), vec2<i32>(max_i));
    let p10 = clamp(i0 + vec2<i32>(1, 0), vec2<i32>(0), vec2<i32>(max_i));
    let p01 = clamp(i0 + vec2<i32>(0, 1), vec2<i32>(0), vec2<i32>(max_i));
    let p11 = clamp(i0 + vec2<i32>(1, 1), vec2<i32>(0), vec2<i32>(max_i));
    let a = textureLoad(tile_tex, p00, 0);
    let b = textureLoad(tile_tex, p10, 0);
    let c = textureLoad(tile_tex, p01, 0);
    let d = textureLoad(tile_tex, p11, 0);
    let elev = mix(mix(a.r, b.r, t.x), mix(c.r, d.r, t.x), t.y);
    let bdist = mix(mix(a.b, b.b, t.x), mix(c.b, d.b, t.x), t.y);
    let moist = mix(mix(a.a, b.a, t.x), mix(c.a, d.a, t.x), t.y);
    // Keep water level sharp across dry banks (never blend NO_WATER into wet level).
    let nearest = select(select(a.g, b.g, t.x > 0.5), select(c.g, d.g, t.x > 0.5), t.y > 0.5);
    return vec4<f32>(elev, nearest, bdist, moist);
}

@vertex
fn vs_cdlod_shadow(v: VertIn, n: NodeIn) -> @builtin(position) vec4<f32> {
    let res = u.origin.w;
    var local_xz = n.origin_local_xz + v.grid_uv * n.size_m;
    let d = length(local_xz - u.focus.xz);
    let morph_k = clamp((d - n.morph_start_m) / max(n.morph_end_m - n.morph_start_m, 1.0), 0.0, 1.0);
    let frac_part = fract(v.grid_uv * res * 0.5) * 2.0 / res;
    local_xz -= frac_part * n.size_m * morph_k;
    let world_xz = clamp(local_xz + u.origin.xz, vec2<f32>(0.0), u.world.yz);
    let clamped_local = world_xz - u.origin.xz;
    let s = sample_tile(world_xz);
    let y = select(s.r, max(s.r, s.g), s.g > NO_WATER * 0.5);
    return u.sun_view_proj * vec4<f32>(clamped_local.x, y, clamped_local.y, 1.0);
}

fn sunlit(local_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    let s = u.sun_view_proj * vec4<f32>(local_pos + n * 4.0, 1.0);
    let uv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || s.z > 1.0 {
        return 1.0;
    }
    // Crisp 1-tap shadow silhouette matching clean pixel-art cast shadows.
    return textureSampleCompareLevel(shadow_map, shadow_samp, uv, s.z - 0.0022);
}

@vertex
fn vs_cdlod(v: VertIn, n: NodeIn) -> VOut {
    let res = u.origin.w;
    var local_xz = n.origin_local_xz + v.grid_uv * n.size_m;

    // CDLOD morphing: collapse odd vertices smoothly onto even neighbours over [morph_start, morph_end].
    let d = length(local_xz - u.focus.xz);
    let morph_k = clamp((d - n.morph_start_m) / max(n.morph_end_m - n.morph_start_m, 1.0), 0.0, 1.0);
    let frac_part = fract(v.grid_uv * res * 0.5) * 2.0 / res;
    local_xz -= frac_part * n.size_m * morph_k;

    let world_xz = clamp(local_xz + u.origin.xz, vec2<f32>(0.0), u.world.yz);
    let clamped_local = world_xz - u.origin.xz;
    let s = sample_tile(world_xz);

    // Draw the higher of terrain bed or water surface as one seamless surface.
    let y = select(s.r, max(s.r, s.g), s.g > NO_WATER * 0.5);
    var o: VOut;
    o.local_pos = vec3<f32>(clamped_local.x, y, clamped_local.y);
    o.world_xz = world_xz;
    o.tile_uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    o.clip = u.view_proj * vec4<f32>(o.local_pos, 1.0);
    return o;
}

struct GOut {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec4<f32>, // xyz: encoded world normal, w: kind (1.0 land, 0.66 tree, 0.33 water)
}

@fragment
fn fs_cdlod(i: VOut) -> GOut {
    // Let the zoom-adaptive ART_SCALE framebuffer provide crisp pixelation cleanly —
    // zero competing Bayer grids or ocean static.
    let s = sample_tile(i.world_xz);
    let bed = s.r;
    let water = s.g;
    let bank_dist = s.b;
    let moist = s.a;

    // Finite-difference normal from the exact same cached tile texture.
    let step_m = u.tile_rect.z / max(u.world.x, 1.0);
    let sx = sample_tile(i.world_xz + vec2<f32>(step_m, 0.0));
    let sz = sample_tile(i.world_xz + vec2<f32>(0.0, step_m));
    let nx_h = bed - sx.r;
    let nz_h = bed - sz.r;
    let n = normalize(vec3<f32>(nx_h, max(step_m, 0.5), nz_h));
    let slope = 1.0 - n.y;

    let sun_dot = max(dot(n, u.sun.xyz), 0.0);
    let is_water = water > NO_WATER * 0.5 && water >= bed - 0.05;

    // Calm macro value patches anchored in world space (quiet canvas so silhouettes sing).
    let clump = vnoise(i.world_xz / 320.0, 3u) * 0.65 + vnoise(i.world_xz / 120.0, 5u) * 0.35 - 0.5;
    let broad = vnoise(i.world_xz / 1100.0, 9u) - 0.5;

    var col: vec3<f32>;
    if is_water {
        let depth = max(water - bed, 0.0);
        let t = u.focus.w;
        let swell = vnoise(i.world_xz / 240.0 + vec2<f32>(t * 0.03, t * 0.02), 7u);
        let d_band = depth + (swell - 0.5) * 6.0;

        // Calm, muted slate-cerulean depth bands (no bright cyan glare, no white static).
        let foam = vec3<f32>(0.78, 0.87, 0.90);
        let shallow = vec3<f32>(0.27, 0.53, 0.66);
        let mid = vec3<f32>(0.16, 0.38, 0.58);
        let deep = vec3<f32>(0.10, 0.23, 0.44);

        let is_river = bank_dist < 8.0;
        if is_river {
            col = mix(mid, vec3<f32>(0.24, 0.50, 0.69), 0.55);
            if bank_dist > -2.5 {
                col = mix(col, vec3<f32>(0.22, 0.28, 0.23), 0.42);
            }
        } else if depth < 1.8 {
            col = foam;
        } else if d_band < 24.0 {
            col = shallow;
        } else if d_band < 120.0 {
            col = mid;
        } else {
            col = deep;
        }
        let cloud_w = smoothstep(0.60, 0.86, vnoise(i.world_xz / 3000.0 + vec2<f32>(0.3, -0.2), 61u));
        let w_lit = (0.72 + 0.28 * max(dot(vec3<f32>(0.0, 1.0, 0.0), u.sun.xyz), 0.0)) * (1.0 - cloud_w * 0.24);
        col *= mix(vec3<f32>(0.70, 0.75, 0.88), vec3<f32>(1.0), w_lit);
    } else {
        // Restrained, earthy painterly palette (taupe, ochre, sage, spruce, slate).
        let desert = vec3<f32>(0.68, 0.59, 0.44);
        let steppe = vec3<f32>(0.60, 0.55, 0.41);
        let meadow = vec3<f32>(0.47, 0.56, 0.33);
        let forest = vec3<f32>(0.30, 0.41, 0.24);
        let rock_dark = vec3<f32>(0.39, 0.36, 0.34);
        let rock_warm = vec3<f32>(0.58, 0.51, 0.43);
        let snow = vec3<f32>(0.90, 0.92, 0.95);
        let sand = vec3<f32>(0.74, 0.67, 0.52);

        var albedo = mix(desert, steppe, smoothstep(0.18, 0.36, moist));
        albedo = mix(albedo, meadow, smoothstep(0.36, 0.58, moist));
        albedo = mix(albedo, forest, smoothstep(0.58, 0.84, moist));

        // Subtle sandy shoreline (calm, no striped moire).
        if bed < 22.0 && moist < 0.72 {
            let shore_k = smoothstep(2.0, 22.0, bed);
            albedo = mix(sand, albedo, shore_k);
        }

        // Gentle organic value variation only — let silhouettes & shadows carry detail.
        albedo *= (1.0 + broad * 0.11) * (1.0 + clump * 0.12);

        // Riparian green strip + dark damp bank rim hugging SDF river banks.
        if bank_dist < 110.0 {
            let rip = 1.0 - smoothstep(2.0, 110.0, bank_dist);
            albedo = mix(albedo, vec3<f32>(0.33, 0.45, 0.24), rip * 0.58);
            if bank_dist < 14.0 {
                let wet_rim = 1.0 - smoothstep(0.0, 14.0, bank_dist);
                albedo = mix(albedo, vec3<f32>(0.24, 0.22, 0.18), wet_rim * 0.58);
            }
        }

        // Quiet stratified rock cliffs (ochre & cool slate).
        let rock_edge = 0.21 + 0.08 * vnoise(i.world_xz / 320.0, 85u);
        if slope > rock_edge {
            let strata_n = sin(bed * 0.042 + vnoise(i.world_xz / 380.0, 86u) * 3.0) * 0.5 + 0.5;
            let strata = mix(rock_dark, rock_warm, smoothstep(0.35, 0.65, strata_n));
            albedo = mix(albedo, strata, smoothstep(rock_edge, rock_edge + 0.14, slope));
        }

        // Alpine snow with organic transition.
        let snow_line = 2120.0 + clump * 380.0 + broad * 260.0;
        if bed > snow_line - 200.0 && n.y > 0.44 {
            albedo = mix(albedo, snow, smoothstep(snow_line - 200.0, snow_line + 140.0, bed));
        }

        // Subtle cloud shadow unifies plains and mountains under one sky.
        let cloud_n = vnoise(i.world_xz / 3000.0 + vec2<f32>(0.3, -0.2), 61u) * 0.7
            + vnoise(i.world_xz / 1200.0 - vec2<f32>(0.5, 0.4), 63u) * 0.3;
        let cloud_shadow = 1.0 - smoothstep(0.60, 0.84, cloud_n) * 0.38;

        // Crisp 1-tap cast shadow + warm sunlit / cool slate-shadow separation.
        let sh = sunlit(i.local_pos, n) * cloud_shadow;
        col = shade_light(albedo, sun_dot, sh, n.y * 0.85 + clump * 0.15);

        let valley_mist = (1.0 - smoothstep(0.0, 260.0, max(bed, 0.0)))
            * smoothstep(0.35, 0.85, vnoise(i.world_xz / 1500.0, 71u)) * 0.12;
        col = mix(col, vec3<f32>(0.72, 0.79, 0.86), valley_mist);
    }

    // Aerial perspective haze + soft edge fade into matching blue-grey sky.
    let haze_col = vec3<f32>(0.56, 0.69, 0.82);
    let along = dot(i.local_pos - u.focus.xyz, u.eye.xyz);
    let far = clamp(-along / (u.sun.w * 2.5 + 1.0), 0.0, 1.0);
    let edge_d = min(
        min(i.world_xz.x, u.world.y - i.world_xz.x),
        min(i.world_xz.y, u.world.z - i.world_xz.y),
    );
    let border_fade = (1.0 - smoothstep(0.0, u.world.y * 0.045, edge_d)) * 0.42;
    col = mix(col, haze_col, clamp(far * 0.38 + border_fade, 0.0, 0.72));

    var out: GOut;
    out.colour = vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    let gn = select(n, vec3<f32>(0.0, 1.0, 0.0), is_water);
    let kind = select(1.0, 0.33, is_water);
    out.normal = vec4<f32>(gn * 0.5 + 0.5, kind);
    return out;
}
