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
    // World-anchored art-pixel cell grid (zoom-tiered by powers of 2 -> crisp pixels, zero shimmer).
    let base_m = clamp(u.sun.w / 320.0, 2.0, 64.0);
    let cell_m = exp2(floor(log2(base_m)));
    let cell_i = vec2<i32>(floor(i.world_xz / cell_m));
    let px_xz = (vec2<f32>(cell_i) + 0.5) * cell_m;
    let bayer = bayer4(cell_i) - 0.5;
    let speck = hash2(cell_i, 101u) - 0.5;
    let speck2 = hash2(cell_i, 211u);

    // Sample terrain truth cleanly at fragment pos for smooth silhouette geometry;
    // drive material/texel character from `px_xz` + `cell_i` so surface pixels stay locked to world space.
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

    // Calm macro value patches anchored to world texels (zero shimmer, tactile grain).
    let clump = vnoise(px_xz / 260.0, 3u) * 0.65 + vnoise(px_xz / 95.0, 5u) * 0.35 - 0.5;
    let broad = vnoise(px_xz / 900.0, 9u) - 0.5;

    var col: vec3<f32>;
    if is_water {
        let depth = max(water - bed, 0.0);
        let t = u.focus.w;
        // Crisp world-texel ripples + ordered Bayer depth bands (no huge dark blotches).
        let swell = vnoise(px_xz / 210.0 + vec2<f32>(t * 0.04, t * 0.025), 7u);
        let d_band = depth + (swell - 0.5) * 8.0 + bayer * 14.0;

        let foam = vec3<f32>(0.90, 0.96, 0.98);
        let shallow = vec3<f32>(0.30, 0.70, 0.74);
        let mid = vec3<f32>(0.15, 0.43, 0.67);
        let deep = vec3<f32>(0.09, 0.24, 0.48);
        let abyss = vec3<f32>(0.06, 0.16, 0.36);

        let is_river = bank_dist < 10.0;
        if is_river {
            // Smooth river -> sea blend near mouths using bank_dist + Bayer dither.
            let mouth_k = smoothstep(-28.0, 4.0, bank_dist + bayer * 6.0);
            col = mix(mid, shallow, mouth_k);
            if bank_dist > -4.0 + bayer * 2.5 {
                col = mix(col, vec3<f32>(0.22, 0.30, 0.21), 0.55);
            } else if speck2 > 0.955 {
                col = mix(col, vec3<f32>(0.76, 0.92, 0.95), 0.55);
            }
        } else if depth < 2.2 + (swell - 0.5) * 1.4 {
            col = foam;
        } else if depth < 5.5 && speck2 > 0.78 {
            // Crisp pixelated surf lace hugging the shoreline.
            col = mix(shallow, foam, 0.7);
        } else if d_band < 28.0 {
            col = shallow;
        } else if d_band < 115.0 {
            col = mid;
        } else if d_band < 240.0 {
            col = deep;
        } else {
            col = abyss;
        }
        // Subtle 1-texel glint sparkles (matching lookdev ocean feel).
        if !is_river && depth > 8.0 && speck2 > 0.986 {
            col = mix(col, vec3<f32>(0.68, 0.87, 0.94), 0.55);
        }
        // Cloud shadow unifies sea and land under one sky.
        let cloud_w = smoothstep(0.58, 0.84, vnoise(px_xz / 2800.0 + vec2<f32>(0.3, -0.2), 61u));
        let w_lit = (0.66 + 0.34 * max(dot(vec3<f32>(0.0, 1.0, 0.0), u.sun.xyz), 0.0)) * (1.0 - cloud_w * 0.32);
        col *= mix(vec3<f32>(0.66, 0.71, 0.87), vec3<f32>(1.0), w_lit);
    } else {
        // Structured biome + elevation + moisture materiality matching warm sunlit lookdev palette.
        let desert = vec3<f32>(0.80, 0.71, 0.48);
        let steppe = vec3<f32>(0.73, 0.69, 0.44);
        let meadow = vec3<f32>(0.61, 0.70, 0.38);
        let forest = vec3<f32>(0.36, 0.54, 0.28);
        let rock_dark = vec3<f32>(0.42, 0.39, 0.36);
        let rock_warm = vec3<f32>(0.65, 0.57, 0.47);
        let snow = vec3<f32>(0.93, 0.95, 0.98);
        let sand = vec3<f32>(0.84, 0.77, 0.56);

        // Dithered biome bands instead of mushy smooth gradients.
        let md = moist + bayer * 0.07 + clump * 0.06;
        var albedo = desert;
        if md > 0.27 { albedo = steppe; }
        if md > 0.44 { albedo = meadow; }
        if md > 0.66 { albedo = forest; }

        // Coastal sandy beach with damp waterline & discrete pebble flecks.
        if bed < 28.0 && moist < 0.76 {
            let shore_k = bed + bayer * 8.0;
            if shore_k < 20.0 {
                albedo = sand;
                if bed < 10.0 && speck2 > 0.82 {
                    albedo *= vec3<f32>(0.84, 0.80, 0.74);
                }
            }
        }

        // Tactile, quiet world-anchored pixel grain (grass blades / soil stipple at art-pixel scale).
        let grain = speck * 0.09 + (vnoise(px_xz / 28.0, 37u) - 0.5) * 0.05;
        albedo *= 1.0 + grain;

        // Clustered meadow tufts & tiny warm dry-gold accents.
        let patch_m = vnoise(px_xz / 150.0, 41u);
        if md > 0.44 && bed < 900.0 && slope < 0.22 {
            if speck2 > 0.86 && patch_m > 0.42 {
                albedo *= vec3<f32>(0.84, 0.93, 0.78);
            } else if speck2 < 0.06 && patch_m > 0.62 {
                albedo = mix(albedo, vec3<f32>(0.86, 0.80, 0.48), 0.32);
            }
        }

        // Riparian green strip + darkened wet mud AO rim hugging SDF river banks.
        if bank_dist < 145.0 {
            let rip = 1.0 - smoothstep(4.0, 145.0, bank_dist + bayer * 22.0);
            albedo = mix(albedo, vec3<f32>(0.31, 0.51, 0.22), rip * 0.72);
            if bank_dist < 22.0 {
                let wet_rim = 1.0 - smoothstep(0.0, 22.0, bank_dist + bayer * 5.0);
                albedo = mix(albedo, vec3<f32>(0.21, 0.19, 0.15), wet_rim * 0.74);
            }
        }

        // Stratified rock cliffs with horizontal fracture ledges & scree stipple.
        let rock_edge = 0.20 + 0.08 * vnoise(px_xz / 320.0, 85u);
        if slope + bayer * 0.04 > rock_edge {
            let strata_n = sin(bed * 0.046 + vnoise(px_xz / 360.0, 86u) * 3.2) * 0.5 + 0.5;
            let fracture = vnoise(vec2<f32>(px_xz.x / 100.0, bed / 42.0), 89u);
            var strata = mix(rock_dark, rock_warm, select(0.14, 0.88, strata_n + bayer * 0.25 > 0.5));
            if fracture > 0.70 {
                strata *= vec3<f32>(0.70, 0.73, 0.84);
            }
            strata *= 1.0 + speck * 0.10;
            albedo = strata;
        }

        // Alpine snow with dithered scree transition (never a smooth airbrushed line).
        let snow_line = 2120.0 + clump * 380.0 + broad * 260.0;
        if bed + bayer * 140.0 > snow_line - 120.0 && n.y > 0.44 {
            albedo = snow * (1.0 + speck * 0.03);
        }

        // Subtle calm macro value variation.
        albedo *= (1.0 + broad * 0.12) * (1.0 + clump * 0.12);

        // Drifting cloud shadows break up large plains for real atmospheric drama.
        let cloud_n = vnoise(px_xz / 2800.0 + vec2<f32>(0.3, -0.2), 61u) * 0.7
            + vnoise(px_xz / 1100.0 - vec2<f32>(0.5, 0.4), 63u) * 0.3;
        let cloud_shadow = 1.0 - smoothstep(0.56, 0.78, cloud_n) * 0.50;

        // Clean warm-sun / cool-slate-shadow lighting with crisp cast shadows.
        let sh = sunlit(i.local_pos, n) * cloud_shadow;
        col = shade_light(albedo, sun_dot, sh, n.y * 0.85 + clump * 0.18);

        // Subtle valley mist pooling softly in low river basins.
        let valley_mist = (1.0 - smoothstep(0.0, 260.0, max(bed, 0.0)))
            * smoothstep(0.35, 0.85, vnoise(px_xz / 1400.0, 71u)) * 0.14;
        col = mix(col, vec3<f32>(0.76, 0.84, 0.91), valley_mist);
    }

    // Aerial perspective haze (gentle distance fade without a bright white halo at the map edge).
    let haze_col = vec3<f32>(0.58, 0.72, 0.86);
    let along = dot(i.local_pos - u.focus.xyz, u.eye.xyz);
    let far = clamp(-along / (u.sun.w * 2.5 + 1.0), 0.0, 1.0);
    let edge_d = min(
        min(i.world_xz.x, u.world.y - i.world_xz.x),
        min(i.world_xz.y, u.world.z - i.world_xz.y),
    );
    let border_fade = (1.0 - smoothstep(0.0, u.world.y * 0.045, edge_d)) * 0.42;
    col = mix(col, haze_col, clamp(far * 0.38 + border_fade, 0.0, 0.72));

    // Subtle saturation balance; vignette & selective outlines run in cdlod_post.wgsl.
    let lum = dot(col, vec3<f32>(0.3, 0.59, 0.11));
    col = mix(vec3<f32>(lum), col, 1.08);
    var out: GOut;
    out.colour = vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    let gn = select(n, vec3<f32>(0.0, 1.0, 0.0), is_water);
    let kind = select(1.0, 0.33, is_water);
    out.normal = vec4<f32>(gn * 0.5 + 0.5, kind);
    return out;
}
