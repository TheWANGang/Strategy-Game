// Art-pixel selective silhouette & sky composite pass (ADR 0029):
//   - Cluster cleanup on standing 2.5D objects (`class > 0.84`); their selective outlines
//     are drawn in the light pass in palette shades, never terrain contour ink.
//   - Crisp 1-px sunlit lip highlight on sharp rock crags/cliffs (`0.70 < class < 0.84`).
//   - Sky gradient. No vignette or colour grading: lit pixels are palette colours (palette.rs).

struct PostParams {
    // x: 1 = dabs (input at sample resolution), y: unused, z: cliff lip highlight strength,
    // w: soft edges (read by the vote)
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

// The G-buffer holds VOTE x VOTE samples per art pixel (cdlod_vote.wgsl); depth and normal
// of an art pixel are read at its centre sample.
const VOTE: i32 = 3;

// params.x = 1: dabs, the input is already at sample resolution (no vote).
fn fine() -> bool {
    return p.params.x > 0.5;
}

fn centre(px: vec2<i32>, size: vec2<i32>) -> vec2<i32> {
    if fine() {
        return clamp(px, vec2<i32>(0), size - 1);
    }
    return clamp(px, vec2<i32>(0), size - 1) * VOTE + VOTE / 2;
}

fn depth_at(px: vec2<i32>, size: vec2<i32>) -> f32 {
    return textureLoad(scene_depth, centre(px, size), 0);
}

fn norm_at(px: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    return textureLoad(scene_norm, centre(px, size), 0);
}

@fragment
fn fs_post(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(lit_col));
    let d = depth_at(px, size);

    // Sky where the vote chose sky (the light pass leaves sky transparent).
    if textureLoad(lit_col, px, 0).a < 0.5 / 255.0 {
        let t = clamp(frag.y / max(f32(size.y), 1.0), 0.0, 1.0);
        let sky = mix(vec3<f32>(0.36, 0.54, 0.80), vec3<f32>(0.75, 0.83, 0.89), pow(t, 0.85));
        return vec4<f32>(sky, 1.0);
    }

    var col = textureLoad(lit_col, px, 0).rgb;
    let nk = norm_at(px, size);
    let n = nk.xyz * 2.0 - 1.0;
    let kind = nk.w;

    // Cluster cleanup (pixel-art rule): on standing things, a lone pixel whose four
    // neighbours are another colour, three or more of them the same one, takes that colour.
    // Outlines are drawn in the light pass, in palette shades.
    let offs = array<vec2<i32>, 4>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
    );
    if kind > 0.84 && !fine() {
        var nc: array<vec3<f32>, 4>;
        var lone = true;
        for (var k = 0; k < 4; k++) {
            let q = clamp(px + offs[k], vec2<i32>(0), size - 1);
            nc[k] = textureLoad(lit_col, q, 0).rgb;
            let same_surface = abs(depth_at(q, size) - d) < 0.0012 && norm_at(q, size).w > 0.84;
            if !same_surface || all(abs(nc[k] - col) < vec3<f32>(0.004)) {
                lone = false;
            }
        }
        if lone {
            for (var k = 0; k < 4; k++) {
                var votes = 0;
                for (var j = 0; j < 4; j++) {
                    if all(abs(nc[j] - nc[k]) < vec3<f32>(0.004)) {
                        votes += 1;
                    }
                }
                if votes >= 3 {
                    col = nc[k];
                    break;
                }
            }
        }
    }

    if kind > 0.70 && kind < 0.84 {
        // Subtle 1-px sunlit crest highlight on exposed rock crags and cliff lips.
        let q = clamp(px + vec2<i32>(0, -select(1, VOTE, fine())), vec2<i32>(0), size - 1);
        let nq = norm_at(q, size);
        let nn = nq.xyz * 2.0 - 1.0;
        if nq.w > 0.45 && dot(n, nn) < 0.86 && n.y > nn.y {
            col = col * (1.0 + 0.11 * p.params.z) + vec3<f32>(0.022, 0.018, 0.005) * p.params.z;
        }
    }

    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
