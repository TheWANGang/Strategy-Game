// Land cover lookup, shared by the terrain and tree shaders (prepended to both in mod.rs).
// The facts come from worldgen (`cover.rs`): one texel per 100 m cell,
//   r: canopy | cover << 8, g: species_a | species_b << 8, b: species_mix | stand_age << 8,
//   a: habitat (worldgen `landscape.rs` `Habitat`).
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

// Organic offset of the lookup point (metres): three octaves, reaching a whole cell, so a
// stand edge never follows a 100 m grid line for long (half a cell still left straight runs
// with right-angle corners).
fn cover_warp(world_xz: vec2<f32>) -> vec2<f32> {
    let a = vec2<f32>(cv_noise(world_xz / 230.0, 301u), cv_noise(world_xz / 230.0, 302u)) - 0.5;
    let b = vec2<f32>(cv_noise(world_xz / 83.0, 303u), cv_noise(world_xz / 83.0, 304u)) - 0.5;
    let c = vec2<f32>(cv_noise(world_xz / 29.0, 305u), cv_noise(world_xz / 29.0, 306u)) - 0.5;
    return a * 170.0 + b * 70.0 + c * 22.0;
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

// The habitat whose ground lies at a point. Ground gives way in clumps, not along a line: the
// four cells round the point each pull by nearness, cells of one habitat together, and each
// habitat's own patchy noise tips the balance, so borders interleave and corners round off.
fn habitat_at(world_xz: vec2<f32>) -> u32 {
    let q = (world_xz + cover_warp(world_xz)) / cover_cell_m() - 0.5;
    let i0 = vec2<i32>(floor(q));
    let f = fract(q);
    var h: array<u32, 4>;
    var w = array<f32, 4>((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y);
    for (var k = 0; k < 4; k++) {
        h[k] = cover_texel(i0 + vec2<i32>(k & 1, k >> 1u)).a & 255u;
    }
    var best = h[0];
    var best_score = -1.0;
    for (var k = 0; k < 4; k++) {
        var pull = 0.0;
        for (var j = 0; j < 4; j++) {
            pull += select(0.0, w[j], h[j] == h[k]);
        }
        let patchy = cv_noise(world_xz / 41.0, 311u + h[k]) * 0.45 + cv_noise(world_xz / 15.0, 411u + h[k]) * 0.3
            + cv_noise(world_xz / 4.5, 511u + h[k]) * 0.25;
        let score = pull + (patchy - 0.5) * 1.6 * smoothstep(0.0, 0.3, pull);
        if score > best_score {
            best_score = score;
            best = h[k];
        }
    }
    return best;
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

// The season (mod.rs `season`): 0 summer, 1 autumn, 2 winter, 3 spring.
fn season() -> i32 {
    return i32(u.origin.w + 0.5);
}

// How much leaf a deciduous tree or stand carries this season, 0 (bare) to 1 (full);
// `jit` (-0.5..0.5) lets trees turn at their own pace.
fn leaf_amount(jit: f32) -> f32 {
    switch season() {
        case 1: { return clamp(0.75 + 0.4 * jit, 0.0, 1.0); }
        case 2: { return 0.0; }
        case 3: { return clamp(0.5 + 0.5 * jit, 0.05, 1.0); }
        default: { return 1.0; }
    }
}
