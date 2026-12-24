// What stands on the ground, from its atlas onto the screen (things.rs).
//
// Every pixel of a dab shows the same ray, so the solids are traced once per dab. Each object
// lays its dab grid from its own anchor, at pixel precision, which leaves `n` x `n` grids for
// dabs of `n` pixels: the atlas has a tile for each, one texel per dab (forest.wgsl
// `to_atlas`). Here each pixel takes the nearest of the dabs that cover it.
@group(0) @binding(0) var<uniform> atlas: vec4<u32>; // a tile's sides, pixels per dab
@group(0) @binding(1) var a_albedo: texture_2d<f32>;
@group(0) @binding(2) var a_normal: texture_2d<f32>;
@group(0) @binding(3) var a_dab: texture_2d<f32>;
@group(0) @binding(4) var a_depth: texture_depth_2d;
@group(0) @binding(5) var blocks: texture_2d<u32>;
@group(0) @binding(6) var nearest: sampler;

// Most of the tiles have nothing at a given place, so a small map tells for each block of the
// screen, this many dabs a side, which do: a bit for each.
const BLOCK: u32 = 5u;

@vertex
fn vs_things(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((k << 1u) & 2u) * 2.0 - 1.0, f32(k & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_blocks(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<u32> {
    let n = atlas.z;
    let first = vec2<u32>(frag.xy) * n * BLOCK;
    let size = vec2<f32>(textureDimensions(a_depth));
    var there = 0u;
    for (var k = 0u; k < n * n; k++) {
        let grid = vec2<u32>(k % n, k / n);
        // The block's pixels lie in BLOCK + 1 texels each way: three gathers of two.
        let q = grid * atlas.xy + (first + n - grid) / n;
        var near = 1.0;
        for (var g = 0u; g < 9u; g++) {
            let d = textureGather(a_depth, nearest, vec2<f32>(q + vec2<u32>(g % 3u, g / 3u) * 2u + 1u) / size);
            near = min(near, min(min(d.x, d.y), min(d.z, d.w)));
        }
        there |= select(0u, 1u << k, near < 1.0);
    }
    return vec4<u32>(there, 0u, 0u, 0u);
}

struct ThingOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) dab: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_things(@builtin(position) frag: vec4<f32>) -> ThingOut {
    let px = vec2<u32>(frag.xy);
    let n = atlas.z;
    var at = vec2<u32>(0u);
    var depth = 1.0;
    var tile = 0u;
    for (var left = textureLoad(blocks, px / (n * BLOCK), 0).r; left != 0u; left &= left - 1u) {
        let k = firstTrailingBit(left);
        let grid = vec2<u32>(k % n, k / n);
        let q = grid * atlas.xy + (px + n - grid) / n;
        let d = textureLoad(a_depth, q, 0);
        if d < depth {
            depth = d;
            at = q;
            tile = k;
        }
    }
    if depth >= 1.0 {
        discard;
    }
    // Its centre as this pixel has it, and which tile it came from, for the compose pass (cdlod_light.wgsl `lit_at`).
    let grid = vec2<u32>(tile % n, tile / n);
    let centre = vec2<f32>(grid) + (vec2<f32>(at - grid * atlas.xy) - 0.5) * f32(n);
    let d = textureLoad(a_dab, at, 0);
    let dab = vec4<f32>(d.xy + centre - frag.xy, d.z, select(1.0, 1.0 + f32(tile + 1u) / 64.0, n > 1u));
    return ThingOut(textureLoad(a_albedo, at, 0), textureLoad(a_normal, at, 0), dab, depth);
}
