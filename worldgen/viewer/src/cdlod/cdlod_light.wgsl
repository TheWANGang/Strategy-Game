// Demodulated Deferred Lighting + 2-Interval 2.5D Radiance Cascade Pass (ADR 0029).
// Operates at zoom-adaptive art-pixel resolution (9x fewer fragments in close playable views):
//   1. Reconstructs exact camera-local 3D position from `g_depth` via `u.inv_view_proj`.
//   2. Turns sun, cast shadow, contact shade and sky occlusion into ONE scalar light level.
//   3. Uses that level as an index into the material's authored ramp (palette.rs). Colours are
//      never multiplied, lerped or hazed, so every pixel is a palette colour.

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
@group(0) @binding(6) var palette: texture_2d<f32>;

// Material ids: row + 1 in assets/palettes/materials.gpl (see palette.rs).
const MAT_WATER: u32 = 15u;
// Samples per art pixel along each axis (cdlod_vote.wgsl): screen-space taps and outlines
// are measured in art pixels, so they step VOTE samples.
const VOTE: i32 = 3;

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
    let bias_m = clamp(u.eye.w * 0.8, 0.5, 10.0);
    let s = u.sun_view_proj * vec4<f32>(local_pos + n * bias_m, 1.0);
    let uv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || s.z > 1.0 {
        return 1.0;
    }
    return textureSampleCompareLevel(shadow_map, shadow_samp, uv, s.z - 0.00004);
}

fn shade(id: u32, idx: i32) -> vec3<f32> {
    return textureLoad(palette, vec2<i32>(clamp(idx, 0, 5), i32(id) - 1), 0).rgb;
}

@fragment
fn fs_light(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(g_albedo));
    let d = textureLoad(g_depth, px, 0);
    if d >= 1.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let g = textureLoad(g_albedo, px, 0);
    let nk = textureLoad(g_normal, px, 0);
    let id = u32(round(g.r * 255.0));
    let tone = (g.g - 0.5) * 8.0;
    let surf_class = nk.w;
    if id == 0u {
        return vec4<f32>(1.0, 0.0, 1.0, 1.0); // a writer forgot its material: show it loudly
    }
    if g.b > 0.5 {
        return vec4<f32>(shade(id, i32(round(3.0 + tone))), 1.0); // emissive (embers): unlit
    }

    let local_pos = local_at(px, size, d);

    if id == MAT_WATER {
        // Flat bands, untouched by cast shadow: shade on the bands broke rivers into dark
        // blotches, and the references keep water a calm flat colour under trees.
        let band = i32(round(g.g * 5.0));
        return vec4<f32>(shade(id, max(band, 0)), 1.0);
    }

    let n = normalize(nk.xyz * 2.0 - 1.0);
    let contact = clamp(g.a, 0.0, 0.48);

    // Directional sky occlusion from the depth buffer (8 taps at 2 and 9 art pixels): used only
    // to step shade down in gorges, under canopies and at contacts.
    let dirs = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(1, -1), vec2<i32>(-1, -1),
    );
    let reach_near = max(u.eye.w * 5.0, 7.0);
    let reach_far = max(u.eye.w * 20.0, 34.0);
    var occ_near = 0.0;
    var occ_far = 0.0;
    for (var k = 0; k < 8; k++) {
        let q0 = clamp(px + dirs[k] * 2 * VOTE, vec2<i32>(0), size - 1);
        let d0 = textureLoad(g_depth, q0, 0);
        if d0 < 1.0 {
            let v0 = local_at(q0, size, d0) - local_pos;
            let len0 = length(v0);
            if len0 > 0.15 && len0 < reach_near {
                occ_near += max(dot(n, v0 / len0) - 0.12, 0.0) * (1.0 - len0 / reach_near);
            }
        }
        let q1 = clamp(px + dirs[k] * 9 * VOTE, vec2<i32>(0), size - 1);
        let d1 = textureLoad(g_depth, q1, 0);
        if d1 < 1.0 {
            let v1 = local_at(q1, size, d1) - local_pos;
            let len1 = length(v1);
            if len1 > 0.5 && len1 < reach_far {
                let q1_class = textureLoad(g_normal, q1, 0).w;
                let canopy_boost = select(1.0, 1.45, q1_class > 0.85 && surf_class < 0.85);
                occ_far += max(v1.y / len1, 0.0) * (1.0 - len1 / reach_far) * canopy_boost;
            }
        }
    }
    let sky_vis = clamp(1.0 - (occ_near * 0.16 + occ_far * 0.14), 0.28, 1.0);

    // Light as a scalar, measured in palette steps. Flat open ground sits on shade 3; each
    // ~12 degrees of tilt toward or away from the sun moves one step. A cast shadow drops two
    // steps, crisply. Nothing here is a colour: the ramp supplies the colour.
    let sun_vis = sunlit(local_pos, n);
    // Slopes turned away from the sun darken at half rate, so big shaded hillsides at middle
    // zooms stay a readable mid-dark instead of pooling into the ramp's darkest shade.
    let turn = (dot(n, u.sun.xyz) - u.sun.y) * 5.0;
    var level = 3.3 + select(turn, turn * 0.5, turn < 0.0) + tone;
    // Foliage (tree crowns, and canopy drawn as ground) lets light through and is the top of
    // the forest: a cast shadow on it drops one step, and sky occlusion counts for less, so a
    // closed canopy stays as bright as the reference forests instead of pooling into black.
    let foliage = id == 11u || id == 12u || id == 13u || (id >= 21u && id <= 27u);
    if sun_vis < 0.5 {
        level = min(level, 3.3) - select(2.0, 1.0, foliage);
    }
    level -= contact * 4.0 + (1.0 - sky_vis) * select(2.2, 1.0, foliage);
    // Open ground never drops to the ramp's bottom shade: that is kept for crevices under
    // objects, so terrain shadow reads as shadow and not as a hole.
    if surf_class < 0.85 {
        level = max(level, 0.75);
    }

    // Selective outline, in the palette (pixel-art rule): a standing thing's silhouette
    // pixels on the side turned from the sun step down to a dark shade of its own ramp; the
    // sunlit side keeps no line. Only where the thing is at least two pixels thick there, so
    // small crowns are not swallowed by their own outline.
    if surf_class > 0.84 {
        let sun2 = vec2<f32>(dot(u.sun.xyz, u.cam_right.xyz), dot(u.sun.xyz, u.cam_up.xyz));
        let offs = array<vec2<i32>, 4>(
            vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
        );
        var dark_edge = false;
        for (var k = 0; k < 4; k++) {
            let q = clamp(px + offs[k] * VOTE, vec2<i32>(0), size - 1);
            let back = clamp(px - offs[k] * VOTE, vec2<i32>(0), size - 1);
            let dq = textureLoad(g_depth, q, 0);
            let db = textureLoad(g_depth, back, 0);
            let behind = dq - d > 0.0024;
            let thick = abs(db - d) < 0.0012 && textureLoad(g_normal, back, 0).w > 0.84;
            // Screen offset with y up.
            let o = vec2<f32>(f32(offs[k].x), -f32(offs[k].y));
            if behind && thick && dot(o, sun2) < 0.1 {
                dark_edge = true;
            }
        }
        if dark_edge {
            level = min(level - 1.6, 1.0);
        }
    }

    if u.hearth.w > 0.5 && u.sun.w < 3200.0 {
        let to_fire = vec3<f32>(u.hearth.x, local_pos.y + 3.5, u.hearth.z) - local_pos;
        level += 0.9 / (1.0 + dot(to_fire, to_fire) / 420.0);
    }

    return vec4<f32>(shade(id, i32(floor(level + 0.5))), 1.0);
}
