// Art-pixel selective silhouette & sky composite pass (ADR 0029):
//   - Foreground-tinted cool silhouette outlines ONLY on standing 2.5D objects (`class > 0.84`:
//     trees, trunks, boulders, reeds, campfire/structures) — NEVER terrain contour ink.
//   - Crisp 1-px sunlit lip highlight on sharp rock crags/cliffs (`0.70 < class < 0.84`).
//   - Sky gradient & subtle vignette.

struct PostParams {
    // x: outline strength, y: depth threshold, z: cliff lip highlight strength, w: reserved
    params: vec4<f32>,
}

@group(0) @binding(0) var<uniform> p: PostParams;
@group(0) @binding(1) var lit_col: texture_2d<f32>;
@group(0) @binding(2) var scene_norm: texture_2d<f32>;
@group(0) @binding(3) var scene_depth: texture_depth_2d;

@vertex
fn vs_post(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn depth_at(px: vec2<i32>, size: vec2<i32>) -> f32 {
    return textureLoad(scene_depth, clamp(px, vec2<i32>(0), size - 1), 0);
}

@fragment
fn fs_post(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(lit_col));
    let d = depth_at(px, size);

    if d >= 1.0 {
        let t = clamp(frag.y / max(f32(size.y), 1.0), 0.0, 1.0);
        let sky = mix(vec3<f32>(0.36, 0.54, 0.80), vec3<f32>(0.75, 0.83, 0.89), pow(t, 0.85));
        return vec4<f32>(sky, 1.0);
    }

    var col = textureLoad(lit_col, px, 0).rgb;
    let nk = textureLoad(scene_norm, px, 0);
    let n = nk.xyz * 2.0 - 1.0;
    let kind = nk.w;

    // Selective outline: ONLY when a standing object (`front_kind > 0.84`) silhouettes over background!
    var nearer = 0.0;
    var front = col;
    var front_kind = 0.0;
    let offs = array<vec2<i32>, 4>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
    );
    for (var k = 0; k < 4; k++) {
        let q = clamp(px + offs[k], vec2<i32>(0), size - 1);
        let gap = d - depth_at(q, size);
        if gap > nearer {
            let qk = textureLoad(scene_norm, q, 0).w;
            if qk > 0.84 {
                nearer = gap;
                front = textureLoad(lit_col, q, 0).rgb;
                front_kind = qk;
            }
        }
    }

    if front_kind > 0.84 && nearer > p.params.y {
        let outline_col = front * vec3<f32>(0.56, 0.60, 0.76);
        col = mix(col, outline_col, p.params.x);
    } else if kind > 0.70 && kind < 0.84 {
        // Subtle 1-px sunlit crest highlight on exposed rock crags and cliff lips.
        let q = clamp(px + vec2<i32>(0, -1), vec2<i32>(0), size - 1);
        let nq = textureLoad(scene_norm, q, 0);
        let nn = nq.xyz * 2.0 - 1.0;
        if nq.w > 0.45 && dot(n, nn) < 0.86 && n.y > nn.y {
            col = col * (1.0 + 0.11 * p.params.z) + vec3<f32>(0.022, 0.018, 0.005) * p.params.z;
        }
    }

    // Gentle chromatic poise & vignette.
    let lum = dot(col, vec3<f32>(0.3, 0.59, 0.11));
    col = mix(vec3<f32>(lum), col, 1.05);
    let ndc = vec2<f32>(
        frag.x / max(f32(size.x), 1.0) * 2.0 - 1.0,
        1.0 - frag.y / max(f32(size.y), 1.0) * 2.0,
    );
    let v = smoothstep(0.64, 1.34, length(ndc * vec2<f32>(0.85, 1.0)));
    col = col * (1.0 - 0.14 * v) + vec3<f32>(-0.008, -0.004, 0.014) * v;
    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
