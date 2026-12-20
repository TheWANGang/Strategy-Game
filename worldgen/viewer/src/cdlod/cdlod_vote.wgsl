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
    return best;
}
