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

// Single hue-shifted 4-band pixel-art ramp (shadows lean blue-violet, sunlit leans warm cream).
fn band_light(albedo: vec3<f32>, light: f32) -> vec3<f32> {
    if light < 0.22 {
        return albedo * vec3<f32>(0.34, 0.37, 0.56) + vec3<f32>(0.02, 0.025, 0.07);
    }
    if light < 0.48 {
        return albedo * vec3<f32>(0.62, 0.66, 0.84) + vec3<f32>(0.015, 0.02, 0.05);
    }
    if light < 0.80 {
        return albedo;
    }
    return albedo * vec3<f32>(1.08, 1.04, 0.94) + vec3<f32>(0.05, 0.04, 0.015);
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
    let t = u.cam_up.w * 0.6;
    let z = s.z - 0.0022;
    // Crisp 4-tap PCF matching banded cel-art shading.
    return (textureSampleCompareLevel(shadow_map, shadow_samp, uv + vec2<f32>(-t, -t), z)
        + textureSampleCompareLevel(shadow_map, shadow_samp, uv + vec2<f32>(t, -t), z)
        + textureSampleCompareLevel(shadow_map, shadow_samp, uv + vec2<f32>(-t, t), z)
        + textureSampleCompareLevel(shadow_map, shadow_samp, uv + vec2<f32>(t, t), z)) * 0.25;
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

    // Calm macro value patches anchored in canonical world space (zero shimmer).
    let clump = vnoise(i.world_xz / 260.0, 3u) * 0.65 + vnoise(i.world_xz / 95.0, 5u) * 0.35 - 0.5;
    let broad = vnoise(i.world_xz / 900.0, 9u) - 0.5;

    var col: vec3<f32>;
    if is_water {
        let depth = max(water - bed, 0.0);
        let t = u.focus.w;
        // Coherent animated swells + world-anchored wavelet shimmer (no single-pixel static).
        let swell = vnoise(i.world_xz / 180.0 + vec2<f32>(t * 0.04, t * 0.025), 7u) * 0.6
            + vnoise(i.world_xz / 70.0 - vec2<f32>(t * 0.03, t * 0.05), 8u) * 0.4;
        let wavelet = vnoise(i.world_xz / 26.0 + vec2<f32>(t * 0.06, -t * 0.03), 19u);
        let d_band = depth + (swell - 0.5) * 14.0;

        let foam = vec3<f32>(0.91, 0.96, 0.97);
        let shallow = vec3<f32>(0.34, 0.72, 0.73);
        let mid = vec3<f32>(0.16, 0.43, 0.66);
        let deep = vec3<f32>(0.08, 0.19, 0.42);

        let is_river = bank_dist < 10.0;
        if is_river {
            // Rivers: darker bank rim -> shallow teal -> deep flow centre + soft crest glint.
            col = mix(mid, shallow, smoothstep(-22.0, 2.0, bank_dist));
            if bank_dist > -4.0 {
                col = mix(col, vec3<f32>(0.24, 0.30, 0.22), 0.62);
            } else if wavelet > 0.66 && swell > 0.48 {
                col = mix(col, vec3<f32>(0.68, 0.89, 0.90), 0.45);
            }
        } else if d_band < 2.4 {
            col = foam;
        } else if d_band < 5.6 && wavelet > 0.62 {
            // Secondary lacy surf ripple just off the beach.
            col = mix(shallow, foam, 0.65);
        } else if d_band < 30.0 {
            col = shallow;
        } else if d_band < 145.0 {
            col = mid;
        } else {
            col = deep;
        }
        if !is_river && swell > 0.68 && wavelet > 0.55 && d_band > 12.0 {
            col = mix(col, vec3<f32>(0.54, 0.80, 0.85), 0.34);
        }
        // Soft cloud shadows also darken water so sea & land live in one sky.
        let cloud_w = smoothstep(0.56, 0.82, vnoise(i.world_xz / 2800.0 + vec2<f32>(0.3, -0.2), 61u));
        let w_lit = (0.62 + 0.38 * max(dot(vec3<f32>(0.0, 1.0, 0.0), u.sun.xyz), 0.0)) * (1.0 - cloud_w * 0.38);
        col *= mix(vec3<f32>(0.64, 0.69, 0.86), vec3<f32>(1.0), w_lit);
    } else {
        // Structured biome + elevation + moisture materiality.
        let desert = vec3<f32>(0.78, 0.68, 0.45);
        let steppe = vec3<f32>(0.62, 0.60, 0.38);
        let meadow = vec3<f32>(0.45, 0.61, 0.30);
        let forest = vec3<f32>(0.26, 0.44, 0.23);
        let rock_dark = vec3<f32>(0.41, 0.36, 0.33);
        let rock_warm = vec3<f32>(0.60, 0.52, 0.44);
        let snow = vec3<f32>(0.91, 0.94, 0.97);
        let sand = vec3<f32>(0.80, 0.73, 0.55);

        var albedo = mix(desert, steppe, smoothstep(0.18, 0.36, moist));
        albedo = mix(albedo, meadow, smoothstep(0.34, 0.58, moist));
        albedo = mix(albedo, forest, smoothstep(0.56, 0.82, moist));

        // Coastal beach / dry sandy shore with damp waterline + pebble flecks.
        if bed < 26.0 && moist < 0.74 {
            let shore_k = smoothstep(3.0, 26.0, bed);
            let peb = vnoise(i.world_xz / 22.0, 31u);
            let beach = mix(sand, vec3<f32>(0.68, 0.60, 0.46), select(0.0, 0.35, peb > 0.74 && bed < 12.0));
            albedo = mix(beach, albedo, shore_k);
        }

        // Structured grass tuft clusters & subtle wildflower patches in lush meadows (no confetti).
        let tuft = vnoise(i.world_xz / 34.0, 37u);
        let patch_m = vnoise(i.world_xz / 150.0, 41u);
        if moist > 0.38 && bed < 900.0 && slope < 0.22 {
            if tuft > 0.68 && patch_m > 0.45 {
                albedo *= vec3<f32>(0.88, 0.96, 0.84); // deeper grassy tuft clump
            } else if tuft < 0.24 && patch_m > 0.62 {
                albedo = mix(albedo, vec3<f32>(0.84, 0.78, 0.52), 0.22); // warm dry-gold meadow fleck
            }
        }

        // Riparian green strip + darkened wet mud rim + sedge tufts hugging SDF river banks.
        if bank_dist < 145.0 {
            let rip = 1.0 - smoothstep(4.0, 145.0, bank_dist);
            albedo = mix(albedo, vec3<f32>(0.32, 0.52, 0.23), rip * 0.68);
            if bank_dist < 18.0 {
                let wet_rim = 1.0 - smoothstep(0.0, 18.0, bank_dist);
                albedo = mix(albedo, vec3<f32>(0.26, 0.24, 0.19), wet_rim * 0.64);
            }
        }

        // Stratified rock cliffs with horizontal fracture ledges (warm ochre & cool slate).
        let rock_edge = 0.21 + 0.09 * vnoise(i.world_xz / 320.0, 85u);
        if slope > rock_edge {
            let strata_n = sin(bed * 0.042 + vnoise(i.world_xz / 380.0, 86u) * 3.4) * 0.5 + 0.5;
            let fracture = vnoise(vec2<f32>(i.world_xz.x / 110.0, bed / 45.0), 89u);
            var strata = mix(rock_dark, rock_warm, select(0.18, 0.86, strata_n > 0.5));
            if fracture > 0.72 {
                strata *= vec3<f32>(0.76, 0.78, 0.86); // cool crevice shadow line
            }
            let k = smoothstep(rock_edge, rock_edge + 0.13, slope);
            albedo = mix(albedo, strata, k);
        }

        // Alpine snow with organic scree skirt (never a harsh flat line).
        let snow_line = 2120.0 + clump * 380.0 + broad * 260.0;
        if bed > snow_line - 240.0 && n.y > 0.44 {
            let s_k = smoothstep(snow_line - 240.0, snow_line + 140.0, bed);
            albedo = mix(albedo, snow, s_k);
        }

        // Subtle calm macro patch variation (no random per-pixel confetti).
        albedo *= (1.0 + broad * 0.13) * (1.0 + clump * 0.14);

        // Drifting cloud shadows break up large plains for real atmospheric drama.
        let cloud_n = vnoise(i.world_xz / 2800.0 + vec2<f32>(0.3, -0.2), 61u) * 0.7
            + vnoise(i.world_xz / 1100.0 - vec2<f32>(0.5, 0.4), 63u) * 0.3;
        let cloud_shadow = 1.0 - smoothstep(0.56, 0.78, cloud_n) * 0.55;

        // Single hue-shifted lighting quantization pass with crisp 4-tap cast sun shadows.
        let sh = sunlit(i.local_pos, n) * cloud_shadow;
        let light = sun_dot * sh * 0.90 + 0.14 + n.y * 0.10 + clump * 0.10;
        col = band_light(albedo, light);

        // Subtle valley mist pooling softly in low river basins (keeps peaks crisp).
        let valley_mist = (1.0 - smoothstep(0.0, 260.0, max(bed, 0.0)))
            * smoothstep(0.35, 0.85, vnoise(i.world_xz / 1400.0, 71u)) * 0.16;
        col = mix(col, vec3<f32>(0.76, 0.84, 0.91), valley_mist);
    }

    // Aerial perspective haze.
    let haze_col = vec3<f32>(0.73, 0.82, 0.90);
    let along = dot(i.local_pos - u.focus.xyz, u.eye.xyz);
    let far = clamp(-along / (u.sun.w * 2.6 + 1.0), 0.0, 1.0);
    col = mix(col, haze_col, far * 0.42);

    // Subtle saturation balance; vignette & selective outlines run in cdlod_post.wgsl.
    let lum = dot(col, vec3<f32>(0.3, 0.59, 0.11));
    col = mix(vec3<f32>(lum), col, 1.06);
    var out: GOut;
    out.colour = vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    let gn = select(n, vec3<f32>(0.0, 1.0, 0.0), is_water);
    let kind = select(1.0, 0.33, is_water);
    out.normal = vec4<f32>(gn * 0.5 + 0.5, kind);
    return out;
}
