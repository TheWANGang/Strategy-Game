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

struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: floating origin, w: grid_res
    tile_rect: vec4<f32>, // xy: tile min corner (m), zw: tile span (m)
    focus: vec4<f32>,     // xyz: focus local, w: time (s)
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir, w: art_px_m
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    hearth: vec4<f32>,    // xyz: nearest settlement hearth (local), w: active
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;

// Keep in step with `ForestUniform` in mod.rs.
struct Forest {
    inv_sun_vp: mat4x4<f32>,
    map: vec4<f32>,       // xy: corner of texel (0, 0) (local m), z: lattice spacing (m), w: side
    cell0: vec4<i32>,     // xy: global lattice cell of texel (0, 0), z: landmark count
    view: vec4<f32>,      // x: forest layer top (m), y: art pixel (m), z: tree share, w: houses
    size: vec4<f32>,      // xy: G-buffer size, zw: shadow map size
    landmarks: array<vec4<f32>, 8>, // xz: local position, w: height (m)
}
@group(1) @binding(0) var<uniform> fu: Forest;

const NO_WATER: f32 = -1.0e5;
// Tallest tree (m), with the shared size exaggeration: the forest layer's thickness.
const FOREST_TOP_M: f32 = 60.0;

// Tree forms.
const FORM_BROADLEAF: u32 = 0u;
const FORM_CONIFER: u32 = 1u;
const FORM_HIGH: u32 = 2u;   // high crown on a bare bole: pines, umbrella pine, palm
const FORM_NARROW: u32 = 3u; // birch, aspen
const FORM_WILLOW: u32 = 4u;

const MAT_AUTUMN: u32 = 13u;
const MAT_BARK: u32 = 14u;
const MAT_BIRCHBARK: u32 = 28u;

fn tree_form(sp: u32) -> u32 {
    switch sp {
        case 1u, 2u, 4u, 5u: { return FORM_CONIFER; }
        case 3u, 13u, 14u: { return FORM_HIGH; }
        case 6u, 10u: { return FORM_NARROW; }
        case 11u: { return FORM_WILLOW; }
        default: { return FORM_BROADLEAF; }
    }
}

fn sample_tile(world_xz: vec2<f32>) -> vec4<f32> {
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fc = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fc));
    let t = fc - vec2<f32>(i0);
    let a = textureLoad(tile_tex, clamp(i0, vec2<i32>(0), vec2<i32>(max_i)), 0);
    let b = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 0), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let c = textureLoad(tile_tex, clamp(i0 + vec2<i32>(0, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let d = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let elev = mix(mix(a.r, b.r, t.x), mix(c.r, d.r, t.x), t.y);
    let bdist = mix(mix(a.b, b.b, t.x), mix(c.b, d.b, t.x), t.y);
    let moist = mix(mix(a.a, b.a, t.x), mix(c.a, d.a, t.x), t.y);
    let nearest = select(select(a.g, b.g, t.x > 0.5), select(c.g, d.g, t.x > 0.5), t.y > 0.5);
    return vec4<f32>(elev, nearest, bdist, moist);
}

// Ground height only (bilinear, as the terrain mesh samples it).
fn ground_at(world_xz: vec2<f32>) -> f32 {
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fc = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fc));
    let t = fc - vec2<f32>(i0);
    let a = textureLoad(tile_tex, clamp(i0, vec2<i32>(0), vec2<i32>(max_i)), 0).r;
    let b = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 0), vec2<i32>(0), vec2<i32>(max_i)), 0).r;
    let c = textureLoad(tile_tex, clamp(i0 + vec2<i32>(0, 1), vec2<i32>(0), vec2<i32>(max_i)), 0).r;
    let d = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 1), vec2<i32>(0), vec2<i32>(max_i)), 0).r;
    return mix(mix(a, b, t.x), mix(c, d, t.x), t.y);
}

fn in_tile(world_xz: vec2<f32>) -> bool {
    let lo = u.tile_rect.xy;
    let hi = lo + u.tile_rect.zw;
    return all(world_xz >= lo) && all(world_xz <= hi);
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
// Keep in step with MAX_TREE_PARTS and FOREST_MAP_SIDE in mod.rs.
const MAX_PARTS: u32 = 262144u;
const FOREST_CELLS: u32 = 262144u;
