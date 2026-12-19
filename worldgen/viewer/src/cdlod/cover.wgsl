// Land cover lookup, shared by the terrain and tree shaders (prepended to both in mod.rs).
// The facts come from worldgen (`cover.rs`): one texel per 100 m cell,
//   r: canopy | cover << 8, g: species_a | species_b << 8, b: species_mix | stand_age << 8.
// Between cells the lookup point is domain-warped, so stand edges and forest margins wander
// organically instead of following the 100 m grid. Canopy is interpolated; the class and
// species are taken from the cell under the warped point, so a stand boundary is a crisp,
// irregular line, as on a real forest map. Nothing here invents vegetation: it only draws
// what worldgen decided, below the cell size.

@group(0) @binding(7) var cover_tex: texture_2d<u32>;

const COVER_WATER: u32 = 0u;
const COVER_CLOSED: u32 = 1u;
const COVER_OPEN: u32 = 2u;
const COVER_SCRUB: u32 = 3u;
const COVER_MEADOW: u32 = 4u;
const COVER_HEATH: u32 = 5u;
const COVER_WETLAND: u32 = 6u;
const COVER_BARE: u32 = 7u;
const COVER_ICE: u32 = 8u;
const COVER_FERTILE: u32 = 9u;

const SP_NONE: u32 = 0u;
const SP_SPRUCE: u32 = 1u;
const SP_FIR: u32 = 2u;
const SP_SCOTS_PINE: u32 = 3u;
const SP_LARCH: u32 = 4u;
const SP_MOUNTAIN_PINE: u32 = 5u;
const SP_BIRCH: u32 = 6u;
const SP_OAK: u32 = 7u;
const SP_BEECH: u32 = 8u;
const SP_LIME: u32 = 9u;
const SP_ASPEN: u32 = 10u;
const SP_WILLOW: u32 = 11u;
const SP_ALDER: u32 = 12u;
const SP_UMBRELLA: u32 = 13u;
const SP_PALM: u32 = 14u;
const SP_TROPICAL: u32 = 15u;
const SP_HOLM_OAK: u32 = 16u;

struct Cover {
    canopy: f32,    // 0..1, interpolated
    kind: u32,
    sp_a: u32,
    sp_b: u32,
    mix: f32,       // share of sp_a, 0.5..1
    age: f32,       // 0 = just disturbed, 1 = old growth
}

fn cv_hash(c: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x9E3779B1u) ^ (bitcast<u32>(c.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

fn cv_noise(q: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(cv_hash(i, salt), cv_hash(i + vec2<i32>(1, 0), salt), s.x),
        mix(cv_hash(i + vec2<i32>(0, 1), salt), cv_hash(i + vec2<i32>(1, 1), salt), s.x),
        s.y,
    );
}

fn cover_texel(c: vec2<i32>) -> vec4<u32> {
    let dim = vec2<i32>(textureDimensions(cover_tex));
    let x = ((c.x % dim.x) + dim.x) % dim.x; // worlds wrap east-west
    let y = clamp(c.y, 0, dim.y - 1);
    return textureLoad(cover_tex, vec2<i32>(x, y), 0);
}

fn cover_cell_m() -> f32 {
    return u.world.y / f32(textureDimensions(cover_tex).x);
}

// Organic offset of the lookup point (metres): two octaves, up to about 60 m.
fn cover_warp(world_xz: vec2<f32>) -> vec2<f32> {
    let a = vec2<f32>(cv_noise(world_xz / 140.0, 301u), cv_noise(world_xz / 140.0, 302u)) - 0.5;
    let b = vec2<f32>(cv_noise(world_xz / 37.0, 303u), cv_noise(world_xz / 37.0, 304u)) - 0.5;
    return a * 95.0 + b * 30.0;
}

fn canopy_raw(uv: vec2<f32>) -> f32 {
    let i0 = vec2<i32>(floor(uv));
    let f = fract(uv);
    let s = f * f * (3.0 - 2.0 * f);
    let a = f32(cover_texel(i0).r & 255u);
    let b = f32(cover_texel(i0 + vec2<i32>(1, 0)).r & 255u);
    let c = f32(cover_texel(i0 + vec2<i32>(0, 1)).r & 255u);
    let d = f32(cover_texel(i0 + vec2<i32>(1, 1)).r & 255u);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y) / 255.0;
}

fn cover_at(world_xz: vec2<f32>) -> Cover {
    var o: Cover;
    let cell = cover_cell_m();
    let q = world_xz + cover_warp(world_xz);
    o.canopy = canopy_raw(q / cell - 0.5);
    let t = cover_texel(vec2<i32>(floor(q / cell)));
    o.kind = (t.r >> 8u) & 255u;
    o.sp_a = t.g & 255u;
    o.sp_b = (t.g >> 8u) & 255u;
    o.mix = f32(t.b & 255u) / 255.0;
    o.age = f32((t.b >> 8u) & 255u) / 255.0;
    return o;
}

// Canopy only (cheaper): for edge tests around a point.
fn canopy_at(world_xz: vec2<f32>) -> f32 {
    let q = world_xz + cover_warp(world_xz);
    return canopy_raw(q / cover_cell_m() - 0.5);
}

fn species_is_conifer(sp: u32) -> bool {
    return sp >= SP_SPRUCE && sp <= SP_MOUNTAIN_PINE;
}

fn species_is_deciduous(sp: u32) -> bool {
    return sp == SP_LARCH || sp == SP_BIRCH || sp == SP_OAK || sp == SP_BEECH || sp == SP_LIME
        || sp == SP_ASPEN || sp == SP_WILLOW || sp == SP_ALDER;
}

// Land a settlement works is cleared of forest: a ragged clearing round the hearth, thinning
// to woodland at its edge. (Until clearing is game state, ADR 0025, this stands in for it.)
// Returns how much of the canopy survives, 0..1. `local_xz` is in floating-origin metres.
fn settlement_keep(local_xz: vec2<f32>) -> f32 {
    if u.hearth.w < 0.5 {
        return 1.0;
    }
    let d = local_xz - u.hearth.xz;
    let ang = atan2(d.y, d.x);
    let ragged = 1.0 + 0.28 * (cv_noise(vec2<f32>(ang * 2.2, 0.5), 331u) - 0.5) * 2.0;
    let r = length(d) / ragged;
    return smoothstep(150.0, 260.0, r);
}

// Keep in step with TREE_BASE_SPACING_M and `scatter_trees_topfer` in mod.rs.
const TREE_SPACING_M: f32 = 24.0;

// Tree sprites and the ground-drawn canopy hand over by zoom, never by place: a spatial
// boundary shows as a square on screen. Sprites are scattered over a square around the focus
// (mirrors `scatter_trees_topfer`); while that square reaches well past every visible corner
// all trees are sprites. As zooming out brings its edge toward the view, sprites thin out
// (per tree, by a random threshold) and the canopy drawn by the ground takes over, gone
// before the edge could show. Returns the share of trees drawn as sprites (0..1).
const TREE_VIEW_SPAN: f32 = 4.4;   // scatter width, in view half-widths
const TREE_HALF_CELLS_MAX: f32 = 160.0;
const TREE_VIEW_REACH: f32 = 1.5;  // farthest visible ground from the focus, in half-widths
fn tree_sprite_share() -> f32 {
    let keep = u.cam_right.w;
    var step = 1.0;
    if keep < 0.0625 {
        step = 4.0;
    } else if keep < 0.25 {
        step = 2.0;
    }
    let spacing = TREE_SPACING_M * step;
    let half_w = u.sun.w;
    let view_span = min(half_w * TREE_VIEW_SPAN, u.tile_rect.z);
    let half_cells = clamp(ceil(view_span * 0.5 / spacing), 8.0, TREE_HALF_CELLS_MAX);
    let ratio = half_cells * spacing / (half_w * TREE_VIEW_REACH);
    return smoothstep(1.0, 1.35, ratio);
}

// Whether the tree with random `r` (0..1) is drawn as a sprite here: by zoom share, and
// inside the loaded tile.
fn tree_is_sprite(world_xz: vec2<f32>, r: f32) -> bool {
    let lo = u.tile_rect.xy;
    let hi = lo + u.tile_rect.zw;
    let tile = min(min(world_xz.x - lo.x, hi.x - world_xz.x), min(world_xz.y - lo.y, hi.y - world_xz.y));
    return r < tree_sprite_share() && tile > 0.0;
}

// Foliage ramp per species (palette rows, id = row + 1; see palette.rs).
fn foliage_mat(sp: u32) -> u32 {
    switch sp {
        case 1u, 2u: { return 11u; }       // spruce, fir: conifer
        case 3u, 5u, 13u: { return 21u; }  // Scots pine, mountain pine, umbrella: pine
        case 8u: { return 22u; }           // beech
        case 7u: { return 23u; }           // oak
        case 6u, 10u: { return 24u; }      // birch, aspen
        case 11u: { return 25u; }          // willow
        case 16u: { return 26u; }          // holm oak
        case 4u: { return 27u; }           // larch
        default: { return 12u; }           // lime, alder, palm, tropical: broadleaf
    }
}
