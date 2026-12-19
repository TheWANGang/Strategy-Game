// Demodulated Deferred Lighting + 2-Interval 2.5D Radiance Cascade Pass (ADR 0029).
// Operates at zoom-adaptive art-pixel resolution (9x fewer fragments in close playable views):
//   1. Reconstructs exact camera-local 3D position from `g_depth` via `u.inv_view_proj`.
//   2. Evaluates crisp sun shadow + coherent drifting cloud shadow (zero overdraw shadow fetches).
//   3. Gathers noise-free 2-interval 2.5D Radiance Cascade GI & directional sky/canopy occlusion
//      (Interval 0: sharp contact crevice AO + near hearth spill; Interval 1: forest-canopy shade + warm cliff bounce).
//   4. Quantizes ONCE through Gooch-style hue-shifted material ramps + Imhof scale-coupled mist.

struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,
    tile_rect: vec4<f32>,
    focus: vec4<f32>,
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir, w: art_px_m
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
    hearth: vec4<f32>,    // xyz: nearest settlement hearth (local), w: active
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var g_albedo: texture_2d<f32>;
@group(0) @binding(2) var g_normal: texture_2d<f32>;
@group(0) @binding(3) var g_depth: texture_depth_2d;
@group(0) @binding(4) var shadow_map: texture_depth_2d;
@group(0) @binding(5) var shadow_samp: sampler_comparison;

@vertex
fn vs_light(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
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

fn local_at(px: vec2<i32>, size: vec2<i32>, d: f32) -> vec3<f32> {
    let uv = (vec2<f32>(px) + 0.5) / vec2<f32>(size);
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    let w = u.inv_view_proj * ndc;
    return w.xyz / max(w.w, 1e-5);
}

fn sunlit(local_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    let bias_m = clamp(u.eye.w * 1.45, 2.2, 18.0);
    let s = u.sun_view_proj * vec4<f32>(local_pos + n * bias_m, 1.0);
    let uv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || s.z > 1.0 {
        return 1.0;
    }
    return textureSampleCompareLevel(shadow_map, shadow_samp, uv, s.z - 0.0020);
}

// Single Gooch-style hue-shifted material ramp (cool cobalt-indigo shadows -> earthy mid -> warm cream sun).
// Tight soft-knee transitions preserve crisp pixel-art value hierarchy on trees/clumps/cliffs without
// drawing artificial posterization contour rings across gentle sunlit meadows.
fn hue_ramp(albedo: vec3<f32>, light: f32) -> vec3<f32> {
    let deep_shade = albedo * vec3<f32>(0.32, 0.38, 0.56) + vec3<f32>(0.014, 0.022, 0.062);
    let cast_shade = albedo * vec3<f32>(0.54, 0.61, 0.75) + vec3<f32>(0.012, 0.020, 0.045);
    let mid_tone   = albedo * vec3<f32>(0.97, 0.97, 0.95);
    let sun_lit    = albedo * vec3<f32>(1.12, 1.07, 0.91) + vec3<f32>(0.030, 0.024, 0.006);

    var c = mix(deep_shade, cast_shade, smoothstep(0.11, 0.19, light));
    c = mix(c, mid_tone, smoothstep(0.32, 0.42, light));
    c = mix(c, sun_lit, smoothstep(0.66, 0.78, light));
    return c;
}

@fragment
fn fs_light(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(g_albedo));
    let d = textureLoad(g_depth, px, 0);
    if d >= 1.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let alb_raw = textureLoad(g_albedo, px, 0);
    let nk = textureLoad(g_normal, px, 0);
    let albedo = alb_raw.rgb;
    let surf_class = nk.w;

    // Glowing settlement campfire embers emit directly without shadow attenuation.
    if alb_raw.a > 0.75 {
        return vec4<f32>(clamp(albedo * 1.18 + vec3<f32>(0.08, 0.03, 0.0), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }

    let n = normalize(nk.xyz * 2.0 - 1.0);
    let local_pos = local_at(px, size, d);
    let world_xz = local_pos.xz + u.origin.xz;
    let micro_ao = clamp(alb_raw.a, 0.0, 0.48);

    // Coherent drifting cloud shadow shared across sea, forest, and plain.
    let cloud_n = vnoise(world_xz / 3000.0 + vec2<f32>(0.3, -0.2), 61u) * 0.7
        + vnoise(world_xz / 1200.0 - vec2<f32>(0.5, 0.4), 63u) * 0.3;
    let cloud_shadow = 1.0 - smoothstep(0.60, 0.84, cloud_n) * 0.36;

    // --- 2-Interval 2.5D Radiance Cascade (Noise-Free Deterministic GI & Canopy Sky Occlusion) ---
    let dirs = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(1, -1), vec2<i32>(-1, -1),
    );
    let reach_near = max(u.eye.w * 5.0, 7.0);
    let reach_far  = max(u.eye.w * 20.0, 34.0);

    var occ_near = 0.0;
    var occ_far  = 0.0;
    var bounce_rgb = vec3<f32>(0.0);

    for (var k = 0; k < 8; k++) {
        // Interval 0 (Near: 2 art px) -> sharp contact crevice AO + immediate emissive spill.
        let q0 = clamp(px + dirs[k] * 2, vec2<i32>(0), size - 1);
        let d0 = textureLoad(g_depth, q0, 0);
        if d0 < 1.0 {
            let v0 = local_at(q0, size, d0) - local_pos;
            let len0 = length(v0);
            if len0 > 0.15 && len0 < reach_near {
                occ_near += max(dot(n, v0 / len0) - 0.12, 0.0) * (1.0 - len0 / reach_near);
            }
            let a0 = textureLoad(g_albedo, q0, 0);
            if a0.a > 0.75 {
                bounce_rgb += a0.rgb * 0.18;
            }
        }

        // Interval 1 (Far: 9 art px) -> forest-canopy & valley-gorge sky occlusion + warm sun bounce.
        let q1 = clamp(px + dirs[k] * 9, vec2<i32>(0), size - 1);
        let d1 = textureLoad(g_depth, q1, 0);
        if d1 < 1.0 {
            let v1 = local_at(q1, size, d1) - local_pos;
            let len1 = length(v1);
            if len1 > 0.5 && len1 < reach_far {
                let q1_class = textureLoad(g_normal, q1, 0).w;
                let canopy_boost = select(1.0, 1.45, q1_class > 0.85 && surf_class < 0.85);
                let horizon = max(v1.y / len1, 0.0);
                occ_far += horizon * (1.0 - len1 / reach_far) * canopy_boost;

                let a1 = textureLoad(g_albedo, q1, 0);
                if a1.a > 0.75 {
                    bounce_rgb += a1.rgb * 0.12;
                } else if q1_class > 0.40 && v1.y > 0.5 {
                    // Subtle warm sandstone/earth bounce into adjacent shaded valleys & trunks.
                    bounce_rgb += a1.rgb * max(dot(n, -v1 / len1), 0.0) * 0.035;
                }
            }
        }
    }

    let sky_vis = clamp(1.0 - (occ_near * 0.16 + occ_far * 0.14), 0.28, 1.0);

    // Analytical settlement campfire / hearth radiance (warm golden-amber clearing light).
    var hearth_light = vec3<f32>(0.0);
    if u.hearth.w > 0.5 && u.sun.w < 3200.0 {
        let to_fire = vec3<f32>(u.hearth.x, local_pos.y + 3.5, u.hearth.z) - local_pos;
        let dist2 = dot(to_fire, to_fire);
        let atten = 1.0 / (1.0 + dist2 / 420.0);
        let facing = 0.35 + 0.65 * max(dot(n, normalize(to_fire)), 0.0);
        hearth_light = albedo * vec3<f32>(1.18, 0.60, 0.20) * atten * facing * 0.95;
    }

    var col: vec3<f32>;
    if surf_class < 0.35 {
        // Water: calm stepped blues darkened under overhanging riverside canopies + warm sun/hearth sheen.
        let sun_up = max(u.sun.y, 0.0);
        let w_lit = (0.72 + 0.28 * sun_up) * (1.0 - (1.0 - cloud_shadow) * 0.65) * mix(0.68, 1.0, sky_vis);
        col = albedo * mix(vec3<f32>(0.64, 0.72, 0.88), vec3<f32>(1.02, 1.01, 0.98), w_lit);
        let h_vec = normalize(u.sun.xyz + u.eye.xyz);
        let spec = pow(max(dot(n, h_vec), 0.0), 42.0) * sunlit(local_pos, vec3<f32>(0.0, 1.0, 0.0));
        col += vec3<f32>(0.85, 0.90, 0.94) * spec * 0.16 + hearth_light * 0.65;
    } else {
        let sun_vis = sunlit(local_pos, n);
        let ndl = max(dot(n, u.sun.xyz), 0.0);
        let direct = ndl * sun_vis * cloud_shadow * (1.0 - micro_ao * 0.85);
        let ambient = sky_vis * (0.15 + 0.13 * max(n.y, 0.0)) * (1.0 - micro_ao * 0.65);
        let light = direct * 0.86 + ambient;
        col = hue_ramp(albedo, light) + albedo * bounce_rgb + hearth_light;
    }

    // --- Imhof Scale-Coupled Elevation Mist & World-Border Atmosphere ---
    let mist_scale = smoothstep(550.0, 6500.0, u.sun.w);
    let valley_mist = (1.0 - smoothstep(0.0, 260.0, max(local_pos.y, 0.0)))
        * smoothstep(0.35, 0.85, vnoise(world_xz / 1500.0, 71u)) * (0.05 + 0.09 * mist_scale);
    col = mix(col, vec3<f32>(0.72, 0.80, 0.87), valley_mist);

    let haze_col = vec3<f32>(0.56, 0.69, 0.82);
    let along = dot(local_pos - u.focus.xyz, u.eye.xyz);
    let far = clamp(-along / (u.sun.w * 2.5 + 1.0), 0.0, 1.0);
    let edge_d = min(
        min(world_xz.x, u.world.y - world_xz.x),
        min(world_xz.y, u.world.z - world_xz.y),
    );
    let border_fade = (1.0 - smoothstep(0.0, u.world.y * 0.045, edge_d)) * 0.42;
    col = mix(col, haze_col, clamp(far * (0.24 + 0.16 * mist_scale) + border_fade, 0.0, 0.72));

    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
