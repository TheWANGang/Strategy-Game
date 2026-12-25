// Shared by the forest map (forest_map.wgsl) and the forest trace (forest.wgsl); cover.wgsl
// is prepended before this file (mod.rs).
//
// Trees are described as fields, not drawn as sprites or meshes. Every tree stands on a
// world-fixed 24 m lattice; the forest map holds one texel per lattice cell for the cells
// around the view (where the tree stands, how tall, which form and colour). The trace then
// evaluates the trees' signed distance once per art pixel, and the detail it draws is
// limited by the art pixel's size: clumps, tiers and trunks fade out as they shrink towards
// one pixel, crowns merge into a canopy, and zoomed far out the canopy is a band-limited
// height field. One description at every zoom: no baked sizes, no handover, no popping.



// Keep in step with `ForestUniform` in mod.rs.
struct Forest {
    inv_sun_vp: mat4x4<f32>,
    // The view the trees were expanded for, a margin wider than the screen (forest.rs), so a
    // short pan needs no new expansion.
    cull_vp: mat4x4<f32>,
    map: vec4<f32>,       // xy: corner of texel (0, 0) (local m), z: lattice spacing (m), w: side
    cell0: vec4<i32>,     // xy: global lattice cell of texel (0, 0), z: landmark count, w: trees' places as of (tree_parts.wgsl)
    view: vec4<f32>,      // x: forest layer top (m), y: art pixel (m), z: tree share, w: houses
    size: vec4<f32>,      // xy: G-buffer size, zw: shadow map size
    landmarks: array<vec4<f32>, 8>, // xz: local position, w: height (m)
    // Where things are drawn into sheets of dabs (things.rs `Sheet`):
    atlas: vec4<f32>,     // xy: sides of a tile, z: 0 straight into the G-buffer, 1 a sheet, 2 one of a strip, w: what its depths are raised by
    sheet: vec4<f32>,     // xy: pixels from the screen's to the sheet's, zw: how much of a tile is drawn
    seen: vec4<f32>,      // the part of the picture (clip space) that is wanted: its low and high corner
}
@group(1) @binding(0) var<uniform> fu: Forest;

// Tallest tree (m), with the shared size exaggeration: the forest layer's thickness.
const FOREST_TOP_M: f32 = 60.0;

// Materials, tree forms and `tree_form`: art/materials.wgsl.


// r: bed height, g: water surface (or NO_WATER), b: signed bank distance, a: moisture.
// Call it from one place per shader: each call compiles all of `synth_at` again (prop_fields.wgsl).
fn sample_tile(world_xz: vec2<f32>) -> vec4<f32> {
    return synth_at(world_xz, ground_band())[0];
}

fn in_tile(world_xz: vec2<f32>) -> bool {
    return all(world_xz >= vec2<f32>(0.0)) && all(world_xz <= u.world.yz);
}

// One solid of a tree's part hierarchy (tree_parts.wgsl writes them, forest.wgsl draws them).
// a: centre (local m), radius across; b: half height, kind + 16 * material, tone, detail;
// c: crown centre (local m), foot height; d: ground slope normal, tree height.
struct Part {
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    d: vec4<f32>,
}

const PART_SPHEROID: u32 = 0u;
const PART_CONE: u32 = 1u;  // base at centre - half height, apex at centre + half height
const PART_TRUNK: u32 = 2u; // upright cylinder, open at both ends
const PART_LIMB: u32 = 3u;  // capsule along d.xyz, half length b.x
const PART_CROWN: u32 = 4u; // a tree's leaves: leaf cells in a lobed spheroid (forest.wgsl)
const PART_NEEDLES: u32 = 5u; // a conifer's needles: cells filled by its boughs (forest.wgsl)

// A part's kind, material, its tree's leaf amount (0..1, in 16 steps) and, for needles, the
// tree's seed (9 bits), in one float.
fn part_code(kind: u32, mat: u32, leaf: f32) -> u32 {
    return kind + 16u * mat + 1024u * u32(round(clamp(leaf, 0.0, 1.0) * 15.0));
}
fn part_mat(code: f32) -> u32 {
    return (u32(code + 0.5) / 16u) % 64u;
}
fn part_leaf(code: f32) -> f32 {
    return f32((u32(code + 0.5) / 1024u) % 16u) / 15.0;
}
fn part_seed(code: f32) -> u32 {
    return u32(code + 0.5) / 16384u;
}
// Keep in step with MAX_TREE_PARTS in mod.rs.
const MAX_PARTS: u32 = 524288u;
const FOREST_CELLS: u32 = 262144u;
