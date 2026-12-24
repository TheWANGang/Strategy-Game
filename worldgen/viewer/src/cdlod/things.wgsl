// What stands on the ground, from its atlas onto the screen (things.rs).
//
// Every pixel of a dab shows the same ray, so the solids are traced once per dab. Each object
// lays its dab grid from its own anchor, at pixel precision, which leaves `n` x `n` grids for
// dabs of `n` pixels: the atlas has a tile for each, one texel per dab (forest.wgsl
// `to_atlas`). Here each pixel takes the nearest of the dabs that cover it. atlas.wgsl is prepended.
@group(0) @binding(0) var<uniform> atlas: Tiles; // atlas.wgsl
@group(0) @binding(1) var a_albedo: texture_2d<f32>;
@group(0) @binding(2) var a_normal: texture_2d<f32>;
@group(0) @binding(3) var a_dab: texture_2d<f32>;
@group(0) @binding(4) var a_depth: texture_2d<f32>; // `Tiles::lift` over the true one
@group(0) @binding(5) var blocks: texture_2d<u32>;
@group(0) @binding(6) var nearest: sampler;

// Most of the tiles have nothing at a given place, so a small map tells for each block of
// scrolled pixels, this many dabs a side, which do: a bit for each.
const BLOCK: u32 = 5u;

@vertex
fn vs_things(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((k << 1u) & 2u) * 2.0 - 1.0, f32(k & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_blocks(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<u32> {
    let n = atlas.dab;
    let block = vec2<u32>(frag.xy);
    // The last ones reach round to the ring's start, which a gather cannot: look in every tile.
    if any((block + 1u) * BLOCK >= atlas.side) {
        return vec4<u32>((1u << (n * n)) - 1u, 0u, 0u, 0u);
    }
    let size = vec2<f32>(textureDimensions(a_depth));
    var there = 0u;
    for (var k = 0u; k < n * n; k++) {
        let grid = vec2<u32>(k % n, k / n);
        // The block's pixels lie in BLOCK + 1 texels each way: three gathers of two.
        let q = grid * atlas.side + block * BLOCK;
        var near = NO_THING;
        for (var g = 0u; g < 9u; g++) {
            let d = textureGather(0, a_depth, nearest, vec2<f32>(q + vec2<u32>(g % 3u, g / 3u) * 2u + 1u) / size);
            near = min(near, min(min(d.x, d.y), min(d.z, d.w)));
        }
        there |= select(0u, 1u << k, near < NO_THING);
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
    let v = scrolled(atlas, vec2<u32>(frag.xy));
    let n = atlas.dab;
    var over = vec2<u32>(0u);
    var kept = NO_THING;
    var tile = 0u;
    for (var left = textureLoad(blocks, v / (n * BLOCK), 0).r; left != 0u; left &= left - 1u) {
        let k = firstTrailingBit(left);
        let grid = vec2<u32>(k % n, k / n);
        let q = dab_over(atlas, v, grid);
        let d = textureLoad(a_depth, dab_texel(atlas, q, grid), 0).r;
        if d < kept {
            kept = d;
            over = q;
            tile = k;
        }
    }
    if kept >= NO_THING {
        discard;
    }
    // Its centre as this pixel has it, and which tile it came from, for the compose pass (cdlod_light.wgsl `lit_at`).
    let grid = vec2<u32>(tile % n, tile / n);
    let at = dab_texel(atlas, over, grid);
    let centre = vec2<f32>(grid) + (vec2<f32>(over) - 0.5) * f32(n);
    let d = textureLoad(a_dab, at, 0);
    let dab = vec4<f32>(d.xy + centre - (vec2<f32>(v) + 0.5), d.z, select(1.0, 1.0 + f32(tile + 1u) / 64.0, n > 1u));
    return ThingOut(textureLoad(a_albedo, at, 0), textureLoad(a_normal, at, 0), dab, kept - atlas.lift);
}
