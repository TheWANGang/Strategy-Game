// Coverage vote (art pixels decided by what covers most of them).
//
// The G-buffer and lighting run at VOTE x VOTE samples per art pixel, with all detail still
// limited to the art pixel (shapes, marks and outlines are sized in art pixels). This pass
// collapses each block to one art pixel: the palette colour that covers most of it, never a
// blend. An art pixel then changes when something comes to cover more than half of it, not
// when a single ray through its centre happens to cross an edge, so edges follow the true
// shape and stop flickering as things move by less than a pixel.

const VOTE: i32 = 3; // keep in step with VOTE in mod.rs and cdlod_light.wgsl

@group(0) @binding(0) var lit_fine: texture_2d<f32>;
@group(0) @binding(1) var palette: texture_2d<f32>;
// The post pass's params (mod.rs PostParams); w: 1 = soft edges.
@group(0) @binding(2) var<uniform> vote_flags: vec4<f32>;

// Palette entry of a lit sample (cdlod_light.wgsl `lit`): material row and shade, or -1.
fn entry(c: vec4<f32>) -> vec2<i32> {
    let e = i32(round(c.a * 255.0)) - 1;
    let rows = i32(textureDimensions(palette).y);
    if e < 0 || e >= rows * 6 {
        return vec2<i32>(-1);
    }
    return vec2<i32>(e / 6, e % 6);
}

fn pal(row: i32, k: i32) -> vec4<f32> {
    return vec4<f32>(textureLoad(palette, vec2<i32>(k, row), 0).rgb, f32(row * 6 + k + 1) / 255.0);
}

@vertex
fn vs_vote(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_vote(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let base = vec2<i32>(frag.xy) * VOTE;
    var c: array<vec4<f32>, 9>;
    for (var k = 0; k < 9; k++) {
        c[k] = textureLoad(lit_fine, base + vec2<i32>(k % VOTE, k / VOTE), 0);
    }
    // The most common colour; ties go to the one nearer the centre (the centre sample, 4,
    // is counted first).
    var best = c[4];
    var best_n = 0;
    for (var a = 0; a < 9; a++) {
        let ka = (a + 4) % 9;
        var n = 0;
        for (var b = 0; b < 9; b++) {
            if all(abs(c[b] - c[ka]) < vec4<f32>(0.004)) {
                n += 1;
            }
        }
        if n > best_n {
            best_n = n;
            best = c[ka];
        }
    }
    if vote_flags.w < 0.5 || best_n > 6 {
        return best;
    }
    // Soft edges (the pixel artist's hand anti-aliasing): a block split between two colours,
    // the loser covering at least a third of it, takes the palette shade nearest their
    // coverage-weighted mix, chosen from the two colours' own ramps. Interiors stay crisp;
    // a stair corner passes through an in-between shade instead of flipping at full contrast.
    var second = best;
    var second_n = 0;
    for (var a = 0; a < 9; a++) {
        if all(abs(c[a] - best) < vec4<f32>(0.004)) {
            continue;
        }
        var n = 0;
        for (var b = 0; b < 9; b++) {
            if all(abs(c[b] - c[a]) < vec4<f32>(0.004)) {
                n += 1;
            }
        }
        if n > second_n {
            second_n = n;
            second = c[a];
        }
    }
    let e1 = entry(best);
    let e2 = entry(second);
    if second_n < 3 || e1.x < 0 || e2.x < 0 {
        return best;
    }
    let t = f32(second_n) / f32(best_n + second_n);
    let want = mix(best.rgb, second.rgb, t);
    var pick = best;
    var pick_d = 1e9;
    for (var k = 0; k < 12; k++) {
        let cand = pal(select(e2.x, e1.x, k < 6), k % 6);
        let dv = cand.rgb - want;
        let dd = dot(dv, dv);
        if dd < pick_d {
            pick_d = dd;
            pick = cand;
        }
    }
    return pick;
}
