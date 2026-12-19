// Art-pixel post pass for CDLOD (ADR 0029):
// selective cool-tinted silhouette outlines + 1-px sunlit ridge/cliff crease highlights.

struct PostParams {
    // x: outline strength, y: depth threshold, z: crease highlight strength, w: reserved
    params: vec4<f32>,
}

@group(0) @binding(0) var<uniform> p: PostParams;
@group(0) @binding(1) var scene_col: texture_2d<f32>;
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
    let size = vec2<i32>(textureDimensions(scene_col));
    let d = depth_at(px, size);
    var col = textureLoad(scene_col, px, 0).rgb;

    if d >= 1.0 {
        let t = clamp(frag.y / max(f32(size.y), 1.0), 0.0, 1.0);
        // Calm warm golden-hour horizon matching terrain edge haze (`0.75, 0.83, 0.90`).
        let sky = mix(vec3<f32>(0.36, 0.54, 0.80), vec3<f32>(0.76, 0.84, 0.90), pow(t, 0.85));
        return vec4<f32>(sky, 1.0);
    }

    let nk = textureLoad(scene_norm, px, 0);
    let n = nk.xyz * 2.0 - 1.0;
    let kind = nk.w; // 1.0 terrain, 0.66 tree, 0.33 water

    // Fast 8-tap screen-space depth AO (grounds tree bases, riverbanks, and cliff crevices).
    var ao = 1.0;
    if kind > 0.45 {
        var dark = 0.0;
        let ao_offs = array<vec2<i32>, 8>(
            vec2<i32>(2, 0), vec2<i32>(-2, 0), vec2<i32>(0, 2), vec2<i32>(0, -2),
            vec2<i32>(2, 2), vec2<i32>(-2, 2), vec2<i32>(2, -2), vec2<i32>(-2, -2),
        );
        for (var k = 0; k < 8; k++) {
            let qd = depth_at(px + ao_offs[k], size);
            let gap = d - qd;
            if gap > 0.00018 && gap < 0.025 {
                dark += clamp(gap * 110.0, 0.0, 1.0);
            }
        }
        ao = clamp(1.0 - dark * 0.055, 0.62, 1.0);
        // Cool slate-violet ambient occlusion tint (matches hue-shifted shadow language).
        col = mix(col * vec3<f32>(0.52, 0.56, 0.72), col, ao);
    }

    // Selective outline: darken background pixel just outside a nearer foreground edge.
    var nearer = 0.0;
    var front = col;
    let offs = array<vec2<i32>, 4>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
    );
    for (var k = 0; k < 4; k++) {
        let q = clamp(px + offs[k], vec2<i32>(0), size - 1);
        let gap = d - depth_at(q, size);
        if gap > nearer {
            nearer = gap;
            front = textureLoad(scene_col, q, 0).rgb;
        }
    }
    if nearer > p.params.y {
        let outline_col = front * vec3<f32>(0.62, 0.65, 0.82);
        col = mix(col, outline_col, p.params.x);
    } else if kind > 0.85 {
        // Subtle 1-px sunlit highlight along convex terrain ridges & cliff lips.
        let q = clamp(px + vec2<i32>(0, -1), vec2<i32>(0), size - 1);
        let nq = textureLoad(scene_norm, q, 0);
        let nn = nq.xyz * 2.0 - 1.0;
        if nq.w > 0.85 && dot(n, nn) < 0.88 && n.y > nn.y {
            col = col * (1.0 + 0.14 * p.params.z) + vec3<f32>(0.03, 0.025, 0.005) * p.params.z;
        }
    }

    // Gentle vignette pulls the eye toward the centre.
    let ndc = vec2<f32>(
        frag.x / max(f32(size.x), 1.0) * 2.0 - 1.0,
        1.0 - frag.y / max(f32(size.y), 1.0) * 2.0,
    );
    let v = smoothstep(0.62, 1.32, length(ndc * vec2<f32>(0.85, 1.0)));
    col = col * (1.0 - 0.16 * v) + vec3<f32>(-0.01, -0.005, 0.015) * v;
    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
