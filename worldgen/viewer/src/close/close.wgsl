// Close view (ADR 0028), scene shaders. Opaque surfaces write what they are made of
// (linear albedo, normal, wetness) to the geometry buffers; the lighting pass lights them.
// Water and smoke are drawn afterwards with real transparency, lit here.
// Prefixed with common.wgsl.

@group(0) @binding(3) var mats: texture_2d<u32>;

struct GOut {
    @location(0) albedo: vec4<f32>, // rgb: linear albedo, a: glow
    @location(1) normal: vec4<f32>, // xyz: normal, w: wetness (shine)
}

// This pixel's ordered-dither value, set at the start of each fragment shader.
var<private> g_dither: f32;

fn set_dither(frag: vec2<f32>) {
    g_dither = bayer(vec2<u32>(frag)) - 0.5;
}

// Small-scale variation in coherent patches anchored to the world: a few art pixels
// across at the closest zoom, never single-pixel speckle.
fn grain(q: vec2<f32>, salt: u32) -> f32 {
    return lnoise(q, 0.45, salt) * 0.55 + lnoise(q, 1.6, salt + 7u) * 0.45;
}

// Value noise with features `scale` metres across, fading to its average once those
// features are smaller than an art pixel, so wide views don't fill with speckle.
fn lnoise(p: vec2<f32>, scale: f32, salt: u32) -> f32 {
    let fade = smoothstep(0.35, 1.5, u.light.z / scale);
    if fade >= 1.0 {
        return 0.5;
    }
    return mix(vnoise(p / scale, salt), 0.5, fade);
}

// The art pixel a world position falls in.
fn art_cell(p: vec3<f32>) -> vec3<i32> {
    return vec3<i32>(floor(p / u.wind.w));
}

// ---- materials ------------------------------------------------------------------------------

const GRASS: u32 = 0u;
const MEADOW: u32 = 1u;
const GRAVEL: u32 = 5u;
const ROCK: u32 = 6u;
const FOREST: u32 = 7u;
const SNOW: u32 = 8u;
const DRY: u32 = 12u;
const MOSS: u32 = 13u;

// Each material's range of colour (sRGB): dark, mid, light.
fn ramp(m: u32) -> array<u32, 3> {
    switch m {
        case 1u: { return array<u32, 3>(0x4f7a3au, 0x668e46u, 0x84a656u); }
        case 2u: { return array<u32, 3>(0x6a5038u, 0x84674au, 0x9c8060u); }
        case 3u: { return array<u32, 3>(0x4a3c2eu, 0x5e4c3au, 0x726048u); }
        case 4u: { return array<u32, 3>(0xb8a47au, 0xcdb98cu, 0xdfcfa6u); }
        case 5u: { return array<u32, 3>(0x857c70u, 0x9c9284u, 0xb4aa9au); }
        case 6u: { return array<u32, 3>(0x73685eu, 0x8c7f70u, 0xa89886u); }
        case 7u: { return array<u32, 3>(0x4a4a2eu, 0x5d5a36u, 0x6e6a40u); }
        case 8u: { return array<u32, 3>(0xd6e0ecu, 0xe8eef5u, 0xf7f9fcu); }
        case 9u: { return array<u32, 3>(0x86725au, 0x9c876au, 0xb09c7eu); }
        case 10u: { return array<u32, 3>(0x5a4430u, 0x6e543au, 0x826448u); }
        case 11u: { return array<u32, 3>(0x5c5a48u, 0x706c56u, 0x86806au); }
        case 12u: { return array<u32, 3>(0x5a6e38u, 0x738446u, 0x8c9a56u); }
        case 13u: { return array<u32, 3>(0x4c6a3cu, 0x62804au, 0x7c9858u); }
        default: { return array<u32, 3>(0x3e6a36u, 0x527e40u, 0x6a944cu); }
    }
}

fn shade_of(m: u32, v: f32) -> vec3<f32> {
    let r = ramp(m);
    // A few tones per material, not a gradient.
    let t = steps(v, 4.0, g_dither) * 2.0;
    if t < 1.0 {
        return mix(lin(r[0]), lin(r[1]), t);
    }
    return mix(lin(r[1]), lin(r[2]), t - 1.0);
}

fn is_green(m: u32) -> bool {
    return m == GRASS || m == MEADOW || m == DRY || m == MOSS || m == FOREST;
}

// How one material gives way to another at this art pixel: a threshold in [0, 1].
fn pair_pattern(a: u32, b: u32, q: vec2<f32>, cell: vec2<i32>) -> f32 {
    let white = lnoise(q, 0.6, 3u);
    if a == GRAVEL || b == GRAVEL || a == ROCK || b == ROCK {
        return white;
    }
    if a == SNOW || b == SNOW {
        return lnoise(q, 3.0, 4u) * 0.7 + white * 0.3;
    }
    if is_green(a) != is_green(b) {
        return lnoise(q, 1.3, 5u) * 0.6 + white * 0.4;
    }
    return lnoise(q, 2.2, 6u) * 0.5 + white * 0.5;
}

struct Surface {
    albedo: vec3<f32>,
    // Tilt of the surface at this pixel (x, z).
    tilt: vec2<f32>,
}

fn surface(m: u32, q: vec2<f32>, cell: vec2<i32>, p: vec3<f32>) -> Surface {
    let h = grain(q, 9u);
    let h2 = vec2<f32>(grain(q, 18u), grain(q, 19u)) - 0.5;
    var s: Surface;
    switch m {
        case 0u, 12u, 13u, 7u: {
            // Grass: clumps, with blades leaning with the wind.
            let clump = lnoise(q, 1.1, 10u);
            let big = lnoise(q, 7.0, 20u);
            s.albedo = shade_of(m, 0.2 + clump * 0.45 + big * 0.25 + h * 0.15);
            let lean = u.wind.xy * 0.03 * (0.6 + 0.4 * sin(u.wind.z * 2.1 + q.x * 0.4 + q.y * 0.3));
            s.tilt = h2 * 0.35 + (vec2<f32>(clump, big) - 0.5) * 0.5 + lean;
        }
        case 1u: {
            s.albedo = shade_of(m, 0.2 + lnoise(q, 0.8, 12u) * 0.5 + h * 0.2);
            // Flowers thin out smoothly as they become too small to see.
            let bloom = hash2(vec2<i32>(floor(q / 0.12)), 11u) / max(1.0 - smoothstep(0.08, 0.35, u.light.z), 1e-3);
            if bloom < 0.012 {
                s.albedo = select(lin(0xd88ea0u), lin(0xf0dc90u), bloom < 0.006);
            } else if bloom < 0.016 {
                s.albedo = lin(0xe8e4dau);
            }
            s.tilt = h2 * 0.4;
        }
        case 5u: {
            let stone = hash2(vec2<i32>(floor(q / 0.5)), 13u);
            s.albedo = shade_of(m, stone * 0.8 + h * 0.2);
            s.tilt = h2 * 1.2;
        }
        case 6u: {
            let band = sin(p.y * 2.4 + lnoise(q, 4.0, 14u) * 4.0) * 0.5 + 0.5;
            s.albedo = shade_of(m, band * 0.5 + lnoise(q, 1.2, 15u) * 0.3 + h * 0.2);
            s.tilt = (vec2<f32>(lnoise(q, 1.5, 16u), lnoise(q, 1.5, 17u)) - 0.5) * 1.4;
        }
        case 4u: {
            let ripple = sin(q.x * 3.1 + q.y * 1.3 + lnoise(q, 6.0, 15u) * 5.0);
            s.albedo = shade_of(m, 0.45 + ripple * 0.12 + (h - 0.5) * 0.2);
            s.tilt = vec2<f32>(ripple * 0.12, 0.0) + h2 * 0.1;
        }
        case 10u: {
            let row = fract((q.x + q.y * 0.15) / 0.8);
            s.albedo = shade_of(m, select(0.6, 0.2, row < 0.35) + (h - 0.5) * 0.2);
            s.tilt = vec2<f32>(select(-0.35, 0.35, row < 0.5), 0.0) + h2 * 0.3;
        }
        case 8u: {
            s.albedo = shade_of(m, 0.5 + (lnoise(q, 2.0, 16u) - 0.5) * 0.4);
            s.tilt = h2 * 0.15;
        }
        default: {
            s.albedo = shade_of(m, 0.25 + lnoise(q, 1.5, 17u) * 0.4 + h * 0.3);
            s.tilt = h2 * 0.45;
        }
    }
    return s;
}

fn tilted(n: vec3<f32>, t: vec2<f32>) -> vec3<f32> {
    return normalize(n + vec3<f32>(t.x, 0.0, t.y));
}

// ---- terrain ---------------------------------------------------------------------------------

struct TIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

struct TOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

@vertex
fn vs_terrain(v: TIn) -> TOut {
    var o: TOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.world = v.pos;
    o.normal = v.normal;
    return o;
}

// ---- the world's ground, on a grid laid over the view each frame --------------------------

const TILE: u32 = 64u;

struct Tile {
    @location(0) at: vec4<f32>, // xy: corner (view metres), z: spacing (m), w: shortest relief (m)
}

fn tile_point(k: u32, t: Tile) -> vec2<f32> {
    let i = k % (TILE + 1u);
    let j = k / (TILE + 1u);
    // Tiles can hang over the world's edge: fold those vertices back onto it.
    let size = vec2<f32>(textureDimensions(coarse)) * u.field.z;
    return clamp(t.at.xy + vec2<f32>(f32(i), f32(j)) * t.at.z, -u.field.xy, size - u.field.xy);
}

@vertex
fn vs_world(@builtin(vertex_index) k: u32, t: Tile) -> TOut {
    let q = tile_point(k, t);
    let e = t.at.z;
    let h = world_ground_lod(q, t.at.w);
    let hx = world_ground_lod(q + vec2<f32>(e, 0.0), t.at.w);
    let hz = world_ground_lod(q + vec2<f32>(0.0, e), t.at.w);
    var o: TOut;
    o.world = vec3<f32>(q.x, h, q.y);
    o.normal = normalize(vec3<f32>(h - hx, e, h - hz));
    o.clip = u.view_proj * vec4<f32>(o.world, 1.0);
    return o;
}

@vertex
fn vs_world_shadow(@builtin(vertex_index) k: u32, t: Tile) -> @builtin(position) vec4<f32> {
    let q = tile_point(k, t);
    return u.view_proj * vec4<f32>(q.x, world_ground_lod(q, t.at.w), q.y, 1.0);
}

@vertex
fn vs_world_water(@builtin(vertex_index) k: u32, t: Tile) -> WOut {
    let q = tile_point(k, t);
    let level = world_water(q);
    let ground = world_ground_lod(q, t.at.w);
    var o: WOut;
    if level <= NO_WATER * 0.5 {
        o.world = vec3<f32>(q.x, ground - 1.0, q.y);
        o.info = vec2<f32>(-1.0, 0.0);
    } else {
        o.world = vec3<f32>(q.x, level, q.y);
        o.info = vec2<f32>(level - ground, 0.0);
    }
    o.clip = u.view_proj * vec4<f32>(o.world, 1.0);
    return o;
}

@vertex
fn vs_terrain_shadow(v: TIn) -> @builtin(position) vec4<f32> {
    return u.view_proj * vec4<f32>(v.pos, 1.0);
}

fn in_chunk(q: vec2<f32>) -> bool {
    let size = u.chunk.z * u.chunk.w;
    return all(q >= u.chunk.xy) && all(q < u.chunk.xy + size);
}

// The chunk's own ground cover, within an organic border inside its square edge.
fn in_chunk_cover(q: vec2<f32>) -> bool {
    let size = u.chunk.z * u.chunk.w;
    let d = min(min(q.x - u.chunk.x, q.y - u.chunk.y), min(u.chunk.x + size - q.x, u.chunk.y + size - q.y));
    let wobble = 8.0 + 30.0 * lnoise(q, 40.0, 91u) + 10.0 * lnoise(q, 9.0, 92u);
    return d > wobble;
}

// Ground cover at view metres: the hamlet chunk's own, or the world's cell.
fn texel(q: vec2<f32>) -> vec4<u32> {
    if in_chunk_cover(q) {
        let size = i32(u.chunk.z);
        let t = clamp(vec2<i32>(floor((q - u.chunk.xy) / u.chunk.w)), vec2<i32>(0), vec2<i32>(size - 1));
        return textureLoad(mats, t, 0);
    }
    return world_mats(q);
}

// ---- the ground ------------------------------------------------------------------------------

fn mat_at(q: vec2<f32>) -> vec4<u32> {
    // Each place reads the field a little off itself, so edges between materials are
    // organic shapes; the second material shows through in coherent blobs.
    var warp = (vec2<f32>(lnoise(q, 0.8, 1u), lnoise(q, 0.8, 2u)) - 0.5) * 1.1;
    if !in_chunk_cover(q) {
        // World cells are big: break their edges into organic shapes at several scales.
        let w = q + u.field.xy;
        let c = u.field.z;
        warp += (vec2<f32>(lnoise(w, (c * 0.9), 3u), lnoise(w, (c * 0.9), 4u)) - 0.5) * c * 0.9;
        warp += (vec2<f32>(lnoise(w, (c * 0.25), 5u), lnoise(w, (c * 0.25), 6u)) - 0.5) * c * 0.3;
    }
    let t = texel(q + warp);
    var m = t.x;
    if f32(t.z) / 255.0 < pair_pattern(t.x, t.y, q, vec2<i32>(0)) {
        m = t.y;
    }
    return vec4<u32>(m, t.y, t.z, t.w);
}

// How much grass grows here: 0 for bare ground, more for lush materials.
fn lushness(m: u32) -> f32 {
    switch m {
        case 0u: { return 1.0; }
        case 1u: { return 1.0; }
        case 7u: { return 0.8; }
        case 12u: { return 0.65; }
        case 13u: { return 0.9; }
        default: { return 0.0; }
    }
}

// Whether the map has farmland here (the cell a little off this place, as for materials).
fn farmland(q: vec2<f32>) -> bool {
    let w = q + u.field.xy;
    let c = u.field.z;
    let warp = (vec2<f32>(lnoise(w, c * 0.9, 3u), lnoise(w, c * 0.9, 4u)) - 0.5) * c * 0.9;
    let size = vec2<i32>(textureDimensions(coarse_albedo));
    let k = clamp(vec2<i32>(floor((w + warp) / c)), vec2<i32>(0), size - 1);
    return (u32(textureLoad(coarse_albedo, k, 0).a * 255.0 + 0.5) & 16u) != 0u;
}

// Farmland as the map draws it: soft patchwork fields with subtle hedgerows. `c` is sRGB.
fn patchwork(c: vec3<f32>, w: vec2<f32>, cell: f32) -> vec3<f32> {
    let q = w / cell * 2.2 + vec2<f32>(vnoise(w / cell * 0.6, 21u), vnoise(w / cell * 0.6 + 7.0, 21u)) * 1.4;
    let f = floor(q);
    let k = hash2(vec2<i32>(f), 23u);
    var crop = c * vec3<f32>(0.92, 1.02, 0.85);
    if k > 0.66 {
        crop = c * vec3<f32>(1.10, 1.05, 0.84);
    } else if k > 0.33 {
        crop = c * vec3<f32>(1.00, 0.94, 0.80);
    }
    let e = q - f;
    let hedge_m = 3.0;
    if min(min(e.x, e.y), min(1.0 - e.x, 1.0 - e.y)) * cell / 2.2 < max(hedge_m, u.light.z * 0.5) {
        crop = mix(c * vec3<f32>(0.72, 0.78, 0.62), crop, smoothstep(2.0, 8.0, u.light.z) * 0.65);
    }
    return mix(c, crop, 0.72);
}

// The ground. Its colour starts from the map's (world_albedo): the colour the far view
// shows. Detail closer up only varies it around that average, and fades to the average
// once it is smaller than an art pixel, so zooming never changes the colours.

@fragment
fn fs_terrain(i: TOut) -> GOut {
    set_dither(i.clip.xy);
    let q = i.world.xz;
    let p = i.world;
    var n = normalize(i.normal);
    let t = mat_at(q);
    var m = t.x;
    let wq = q + u.field.xy;
    let cell = u.field.z;
    // Steep ground sheds its soil into stratified rock ledges (warm ochre to cool slate).
    var cliff = false;
    let slope_k = 1.0 - n.y;
    let rock_edge = 0.28 + 0.14 * lnoise(wq, cell * 0.4, 85u);
    if m != SNOW && slope_k > rock_edge {
        m = ROCK;
        cliff = true;
    }
    // Wetness is the hamlet's (rain and floods); outside it, the cell's w is forest.
    let wet = select(0.0, f32(t.w) / 255.0, in_chunk_cover(q));
    let srf = surface(m, q, vec2<i32>(0), p);
    var albedo = srf.albedo;
    if cliff {
        // Cheap geological strata driven by height contours + subtle slope darkening.
        let band = sin(p.y * 0.09 + lnoise(wq, cell * 0.6, 86u) * 3.2) * 0.5 + 0.5;
        let strata = mix(lin(0x6d6257u), lin(0x9b8974u), select(0.25, 0.78, band > 0.52));
        albedo = mix(albedo, strata, 0.72);
    }
    n = tilted(n, srf.tilt * 0.4);
    if !cliff && (lushness(m) > 0.0 || !in_chunk_cover(q)) {
        // Ground cover, and anything outside the hamlet: the map's colour, patterned by
        // the material around its average. (The hamlet's paths and yards keep their own.)
        albedo = to_lin(world_albedo(q)) * albedo / lin(ramp(m)[1]);
        // A forest's floor is shaded by its trees.
        albedo *= 1.0 - 0.2 * smoothstep(0.3, 0.7, world_forest(q));
    }
    // The map's painted variation: broad patches and clumps of light, anchored to the world.
    // Avoid extra per-pixel quantization here; `shade_of` + `band_light` own value stepping.
    let clump = lnoise(wq, cell * 0.22, 3u) * 0.65 + lnoise(wq, cell * 0.09, 5u) * 0.35 - 0.5;
    let broad = lnoise(wq, cell * 0.9, 9u) - 0.5;
    albedo *= (1.0 + broad * 0.14) * (1.0 + clump * 0.18);
    if !in_chunk_cover(q) && farmland(q) {
        let srgb = pow(max(albedo, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
        albedo = to_lin(patchwork(srgb, wq, cell));
    }
    var o: GOut;
    o.albedo = vec4<f32>(albedo * (1.0 - wet * 0.3), 0.0);
    o.normal = vec4<f32>(n, wet);
    return o;
}

// ---- shapes: buildings, trees, people -------------------------------------------------------

struct OIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) colour: vec4<f32>, // rgb (sRGB), a: kind / 255
    @location(3) sway: vec2<f32>,
}

struct OOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) colour: vec4<f32>,
}

fn swayed(v: OIn) -> vec3<f32> {
    let gust = 0.6 + 0.4 * sin(u.wind.z * 0.7 + v.sway.y * 0.37);
    let s = sin(u.wind.z * 1.7 + v.sway.y) * 0.5 + 0.5;
    let push = u.wind.xy * (0.04 + 0.03 * s) * gust * v.sway.x;
    return v.pos + vec3<f32>(push.x, 0.0, push.y);
}

@vertex
fn vs_object(v: OIn) -> OOut {
    var o: OOut;
    let p = swayed(v);
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    o.world = p;
    o.normal = v.normal;
    o.colour = v.colour;
    return o;
}

// The world's trees: one template, many copies.
// ---- trees: one population at every zoom ------------------------------------------------
//
// Each tree is a trunk and a cloud of small camera-facing leaf cards, lit as one rounded
// crown and as clumps of its own (as the map draws them). Trees come in lattices
// (render.rs, `forest`): as the view widens, the finest lattice still shown shrinks away
// while the rest grow, so a forest covers the same ground and keeps its colour at every
// zoom, and close up every tree is there.

const CARDS: u32 = 30u;
const TREE_G0: f32 = 6.0;
const TREE_PX: f32 = 4.0;

struct CardIn {
    @location(0) pos_size: vec4<f32>,
    @location(1) info: vec4<u32>, // x: kind | level << 8 | snowy << 16, y: seed, z: colour
}

struct CardOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo: vec3<f32>,
    @location(3) @interpolate(flat) misc: vec4<f32>, // x: trunk, y: snowy, z: outerness, w: random
}

fn card_rnd(seed: u32, card: u32, k: u32) -> f32 {
    return hash3(vec3<i32>(bitcast<i32>(seed), i32(card), i32(k)), 91u);
}

fn card_corner(k: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    return c[k];
}

// A card's corner in the world, or None (w = 0) for a tree not shown at this zoom.
fn card_point(vi: u32, t: CardIn, o: ptr<function, CardOut>) -> vec4<f32> {
    let card = vi / 6u;
    let c = card_corner(vi % 6u);
    let kind = t.info.x & 255u;
    let level = f32((t.info.x >> 8u) & 255u);
    let seed = t.info.y;
    // How far this zoom has thinned the trees, and so how this tree's lattice fades and
    // how much each tree grows to cover for those gone.
    let lambda = log2(TREE_PX * u.light.z / TREE_G0);
    let show = smoothstep(0.0, 1.0, clamp(level + 1.0 - lambda, 0.0, 1.0));
    let grow = exp2(max(lambda, 0.0));
    let size = t.pos_size.w * grow * show;
    // Grown trees spread more than they rise.
    let flat = 1.0 / sqrt(grow);
    // Trees stand on the ground as the ground grid draws it.
    let base = vec3<f32>(t.pos_size.x, world_ground_lod(t.pos_size.xz, u.cam_up.w) - 0.1, t.pos_size.z);
    // Fewer cards far out (render.rs `tree_cards`), each bigger, so crowns stay as full.
    let spread = sqrt(f32(CARDS) / max(u.cam_right.w, 1.0));
    let right = u.cam_right.xyz;
    let up = u.cam_up.xyz;
    (*o).uv = c;
    (*o).albedo = to_lin(unpack4x8unorm(t.info.z).rgb);
    let r0 = card_rnd(seed, card, 1u);
    let r1 = card_rnd(seed, card, 2u);
    let r2 = card_rnd(seed, card, 3u);
    var off = vec3<f32>(0.0);
    if card == 0u {
        // Trunk: upright, facing the camera around the vertical axis only.
        // Drop sub-pixel trunks far out so they don't speckle forests with 1-px dark dots.
        let rh = normalize(vec3<f32>(right.x, 0.0, right.z) + vec3<f32>(1e-5, 0.0, 0.0));
        var height = size * 0.45;
        var width = size * 0.045;
        if kind == 0u { height = size * 0.3; width = size * 0.04; }
        if kind == 3u { height = size * 0.75; width = size * 0.035; }
        if kind == 4u || u.light.z > 2.2 { height = 0.0; width = 0.0; }
        off = rh * c.x * width + vec3<f32>(0.0, (c.y * 0.5 + 0.5) * height * flat - 0.03, 0.0);
        (*o).normal = rh * c.x;
        (*o).albedo = to_lin(vec3<f32>(0.36, 0.25, 0.18));
        (*o).misc = vec4<f32>(1.0, 0.0, 0.0, r0);
    } else {
        var centre = vec3<f32>(0.0);
        var n = vec3<f32>(0.0, 1.0, 0.0);
        var half = size * 0.12;
        var outer = 1.0;
        if kind == 0u {
            // Conifer: cards on a cone, in loose tiers, smaller towards the tip.
            let h = r0;
            let ang = r1 * 6.2831853;
            let rr = mix(0.45, 1.0, r2);
            let radius = (1.0 - h) * 0.27 * size + 0.02;
            let d = vec3<f32>(cos(ang), 0.0, sin(ang));
            centre = vec3<f32>(0.0, (0.22 + 0.74 * h) * size * flat, 0.0) + d * radius * rr;
            n = normalize(d * rr + vec3<f32>(0.0, 0.6, 0.0));
            half = size * (0.07 + 0.07 * (1.0 - h));
            outer = rr;
        } else {
            var mid = vec3<f32>(0.0, 0.62, 0.0) * size;
            var radii = vec3<f32>(0.30, 0.27, 0.30) * size;
            if kind == 2u { radii = vec3<f32>(0.34, 0.28, 0.34) * size; mid = vec3<f32>(0.0, 0.66, 0.0) * size; }
            if kind == 3u { radii = vec3<f32>(0.42, 0.09, 0.42) * size; mid = vec3<f32>(0.0, 0.8, 0.0) * size; }
            if kind == 4u { radii = vec3<f32>(0.5, 0.38, 0.5) * size; mid = vec3<f32>(0.0, 0.38, 0.0) * size; }
            mid.y *= flat;
            radii.y *= flat;
            let z = r0 * 2.0 - 1.0;
            let ang = r1 * 6.2831853;
            let ring = sqrt(max(1.0 - z * z, 0.0));
            let d = vec3<f32>(ring * cos(ang), z, ring * sin(ang));
            let rr = mix(0.4, 1.0, sqrt(r2));
            centre = mid + d * rr * radii;
            n = normalize(d * rr + vec3<f32>(0.0, 0.25, 0.0));
            if kind == 3u { n = normalize(d * rr + vec3<f32>(0.0, 0.8, 0.0)); }
            half = size * select(0.13, 0.2, kind == 4u) * (1.25 - 0.4 * rr);
            outer = rr;
        }
        off = centre + (right * c.x + up * c.y) * half * spread;
        (*o).normal = n;
        (*o).misc = vec4<f32>(0.0, f32((t.info.x >> 16u) & 1u), outer, r0 + r1);
    }
    return vec4<f32>(base + off, select(0.0, 1.0, show > 0.0));
}

fn card(vi: u32, t: CardIn) -> CardOut {
    var o: CardOut;
    let w = card_point(vi, t, &o);
    o.clip = select(vec4<f32>(2.0, 2.0, 2.0, 1.0), u.view_proj * vec4<f32>(w.xyz, 1.0), w.w > 0.0);
    return o;
}

@vertex
fn vs_card_shadow(@builtin(vertex_index) vi: u32, t: CardIn) -> CardOut {
    return card(vi, t);
}

@vertex
fn vs_card(@builtin(vertex_index) vi: u32, t: CardIn) -> CardOut {
    return card(vi, t);
}

fn leaf_mask(uv: vec2<f32>, r: f32) -> bool {
    let edge = 0.6 + 0.4 * vnoise(uv * 2.2 + vec2<f32>(r * 17.0, r * 29.0), 13u);
    return length(uv) <= edge;
}

@fragment
fn fs_card(i: CardOut) -> GOut {
    var o: GOut;
    if i.misc.x > 0.5 {
        let n = normalize(i.normal + u.eye.xyz * 0.8);
        o.albedo = vec4<f32>(i.albedo, 0.0);
        o.normal = vec4<f32>(n, 0.0);
        return o;
    }
    if !leaf_mask(i.uv, i.misc.w) {
        discard;
    }
    let r = min(length(i.uv), 1.0);
    let local = u.cam_right.xyz * i.uv.x + u.cam_up.xyz * i.uv.y + u.eye.xyz * sqrt(1.0 - r * r);
    let n = normalize(i.normal * 0.75 + local * 0.55);
    var albedo = i.albedo;
    if i.misc.y > 0.5 && n.y + (vnoise(i.uv * 3.0 + i.misc.w * 11.0, 17u) - 0.5) * 0.4 > 0.5 {
        albedo = to_lin(vec3<f32>(0.90, 0.93, 0.97));
    }
    // Inner clumps are darker; each clump (not each pixel) a little lighter or darker.
    albedo *= (1.0 + (i.misc.z - 0.5) * 0.5) * (1.0 + (fract(i.misc.w * 7.31) - 0.5) * 0.16);
    o.albedo = vec4<f32>(albedo, 0.0);
    o.normal = vec4<f32>(n, 0.0);
    return o;
}

@fragment
fn fs_card_shadow(i: CardOut) {
    if i.misc.x < 0.5 && !leaf_mask(i.uv, i.misc.w) {
        discard;
    }
}

@vertex
fn vs_object_shadow(v: OIn) -> @builtin(position) vec4<f32> {
    return u.view_proj * vec4<f32>(swayed(v), 1.0);
}

@fragment
fn fs_object(i: OOut, @builtin(front_facing) front: bool) -> GOut {
    set_dither(i.clip.xy);
    let kind = u32(round(i.colour.a * 255.0));
    let base = to_lin(i.colour.rgb);
    let cell = art_cell(i.world);
    let h = hash3(cell, 21u);
    let h2 = vec2<f32>(hash3(cell, 27u), hash3(cell, 28u)) - 0.5;
    var n = normalize(i.normal);
    if !front {
        n = -n;
    }
    let p = i.world;
    var shade = 1.0 + (h - 0.5) * 0.12;
    var tilt = vec2<f32>(0.0);
    var shine = 0.0;
    switch kind {
        case 1u: { // thatch: straw in courses down the roof
            let course = fract(p.y / 0.3 + hash3(vec3<i32>(cell.x, 0, cell.z), 22u) * 0.35);
            // Straws: thin streaks down the slope, finer as you look closer.
            let l = u.wind.w;
            let straw = hash2(vec2<i32>(i32(floor((p.x + p.z) / l)), i32(floor(p.y / (l * 6.0)))), 30u);
            shade = 0.72 + course * 0.35 + (straw - 0.5) * 0.3;
            tilt = vec2<f32>(0.0, (course - 0.5) * 0.5) + h2 * 0.25;
        }
        case 2u: {
            shade = 1.0 + (h - 0.5) * 0.16 + (vnoise(p.xz * 1.3 + p.y, 29u) - 0.5) * 0.15;
            tilt = h2 * 0.15;
        }
        case 3u: { // stone: blocks with mortar
            let b = vec2<f32>((p.x + p.z) / 0.55, p.y / 0.32);
            let row = floor(b.y);
            let f = fract(vec2<f32>(b.x + row * 0.5, b.y));
            let block = hash2(vec2<i32>(floor(vec2<f32>(b.x + row * 0.5, b.y))), 23u);
            shade = select(0.8 + block * 0.4, 0.55, f.x < 0.1 || f.y < 0.14);
            tilt = h2 * 0.35;
        }
        case 4u: { // wood
            let grain = fract(p.y / 0.3);
            shade = select(1.0 + (h - 0.5) * 0.15, 0.6, grain < 0.18);
            tilt = vec2<f32>(0.0, (grain - 0.5) * 0.3);
        }
        case 5u: { // leaves: clumps of sprigs, with a ragged edge against the sky
            let q = p.xz + p.y * vec2<f32>(0.7, -0.4);
            let sprig = lnoise(q, 0.32, 24u);
            let edge = dot(n, u.eye.xyz);
            if edge < 0.08 + 0.5 * (sprig * 0.65 + h * 0.35) - 0.2 {
                discard;
            }
            shade = 0.8 + sprig * 0.35 + (h - 0.5) * 0.12;
            tilt = (vec2<f32>(lnoise(q, 0.5, 31u), lnoise(q, 0.5, 32u)) - 0.5) * 0.7 + h2 * 0.2;
            shine = 0.05;
        }
        case 7u: { // turf
            let cluster = vnoise(p.xz / 0.45 + p.y * 1.7, 24u);
            shade = 0.75 + cluster * 0.5 + (h - 0.5) * 0.2;
            tilt = h2 * 1.0;
            shine = 0.05;
        }
        case 6u: {
            shade = 0.85 + hash3(vec3<i32>(cell.x, 0, cell.z), 25u) * 0.3;
            tilt = h2 * 0.4;
        }
        case 11u: {
            let f = hash3(cell + vec3<i32>(i32(u.wind.z * 8.0)), 26u);
            var o: GOut;
            o.albedo = vec4<f32>(mix(lin(0xe0702au), lin(0xffc060u), f), 1.0);
            o.normal = vec4<f32>(n, 0.0);
            return o;
        }
        default: {}
    }
    var o: GOut;
    // Tones in steps, as a pixel artist would pick them.
    let stepped = 0.6 + steps((shade - 0.6) / 0.8, 5.0, g_dither) * 0.8;
    o.albedo = vec4<f32>(base * stepped, 0.0);
    o.normal = vec4<f32>(tilted(n, tilt), shine);
    return o;
}

// ---- water (transparent) ---------------------------------------------------------------------

struct WIn {
    @location(0) pos: vec3<f32>,
    @location(1) info: vec2<f32>, // x: depth, y: how much is flood water
}

struct WOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) info: vec2<f32>,
}

@vertex
fn vs_water(v: WIn) -> WOut {
    var o: WOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.world = v.pos;
    o.info = v.info;
    return o;
}

// Premultiplied colour and coverage over the lit scene behind.
@fragment
fn fs_water(i: WOut) -> @location(0) vec4<f32> {
    let depth = i.info.x;
    if depth < 0.015 {
        discard;
    }
    return water_colour(i);
}

@fragment
fn fs_world_water(i: WOut) -> @location(0) vec4<f32> {
    if i.info.x < 0.015 || in_chunk(i.world.xz) {
        discard;
    }
    return water_colour(i);
}

// ---- rivers -------------------------------------------------------------------------------
//
// A river is a ribbon along its course, laid on the ground: its true width close up, never
// thinner than a couple of art pixels far out, so it reads as a line on the map.

const RIVER_SEGMENTS: u32 = 8u;

struct RiverIn {
    @location(0) p01: vec4<f32>,  // course before (p0) and this piece's start (p1), world m
    @location(1) p23: vec4<f32>,  // this piece's end (p2) and the course after (p3)
    @location(2) info: vec4<f32>, // x: width (m)
}

// Catmull-Rom: the course through p1 to p2, curving with its neighbours.
fn course(p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>, p3: vec2<f32>, t: f32) -> vec2<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return 0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3);
}

@vertex
fn vs_river(@builtin(vertex_index) k: u32, r: RiverIn) -> WOut {
    let piece = k / 6u;
    let c = card_corner(k % 6u);
    let o0 = u.field.xy;
    let p0 = r.p01.xy - o0;
    let p1 = r.p01.zw - o0;
    let p2 = r.p23.xy - o0;
    let p3 = r.p23.zw - o0;
    let width = max(r.info.x, u.light.z * 2.2);
    // Each piece runs a little past its ends, so pieces overlap round bends.
    let t = clamp((f32(piece) + c.y * 0.5 + 0.5) / f32(RIVER_SEGMENTS), 0.0, 1.0);
    let along = course(p0, p1, p2, p3, t);
    let ahead = course(p0, p1, p2, p3, min(t + 0.02, 1.0)) - course(p0, p1, p2, p3, max(t - 0.02, 0.0));
    let dir = normalize(ahead + vec2<f32>(1e-4, 0.0));
    let side = vec2<f32>(-dir.y, dir.x);
    let reach = width * 0.5 * select(0.0, 1.0, (piece == 0u && c.y < 0.0) || (piece == RIVER_SEGMENTS - 1u && c.y > 0.0));
    let p = along + side * c.x * width * 0.5 + dir * c.y * reach;
    let y = world_ground_lod(along, u.light.z * 4.0) + 0.4 + u.light.z * 0.5;
    var o: WOut;
    o.world = vec3<f32>(p.x, y, p.y);
    // Pass ribbon cross-section `c.x` (-1..+1) in info.y so the fragment shader draws wet banks & glint.
    o.info = vec2<f32>(2.0, c.x);
    o.clip = u.view_proj * vec4<f32>(o.world, 1.0);
    return o;
}

@fragment
fn fs_river(i: WOut) -> @location(0) vec4<f32> {
    // The hamlet's own streams are in its detail.
    if in_chunk(i.world.xz) {
        discard;
    }
    let edge = abs(i.info.y);
    let shallow = vec3<f32>(0.34, 0.68, 0.70);
    let mid = vec3<f32>(0.16, 0.42, 0.64);
    let bank = vec3<f32>(0.28, 0.31, 0.24);
    var col = mix(mid, shallow, smoothstep(0.15, 0.75, edge));
    // Soft wet bank rim grounds rivers into dry slopes with zero extra geometry.
    if edge > 0.76 {
        col = mix(col, bank, 0.72);
    } else {
        // Subtle animated flow glint down the sunlit centre of the stream.
        let wq = i.world.xz + u.field.xy;
        let flow = lnoise(wq * 0.14 - vec2<f32>(u.wind.z * 0.08, u.wind.z * 0.06), 1.0, 47u);
        if edge < 0.32 && flow > 0.62 {
            col = mix(col, vec3<f32>(0.62, 0.84, 0.86), 0.42);
        }
    }
    if sunlit(i.world) < 0.5 {
        col *= vec3<f32>(0.58, 0.64, 0.82);
    }
    return vec4<f32>(col, 1.0);
}

fn water_colour(i: WOut) -> vec4<f32> {
    // As the map draws water, in display colour: bands by depth, from foam at the edge
    // through turquoise shallows to deep blue, shaded where shadow falls.
    let depth = i.info.x;
    let cell = art_cell(i.world).xz;
    let tm = u.wind.z;
    let mud = clamp(i.info.y, 0.0, 1.0);
    let wq = i.world.xz + u.field.xy;
    // Depth wobbles a little with the waves, so band edges move like water.
    let wave = lnoise(wq + u.wind.xy * tm * 0.3, 3.0, 7u) * 0.6 + lnoise(wq - u.wind.xy * tm * 0.2, 1.2, 8u) * 0.4;
    let d = depth * (1.0 + (wave - 0.5) * 0.3);
    let foam = vec3<f32>(0.88, 0.94, 0.95);
    let shallow = vec3<f32>(0.36, 0.72, 0.72);
    let mid = vec3<f32>(0.17, 0.45, 0.66);
    let deep = vec3<f32>(0.10, 0.21, 0.45);
    var col = deep;
    var alpha = 1.0;
    // A line of foam along the shore, at least about a pixel wide.
    if d < 0.12 + u.light.z * 0.04 {
        col = foam;
        alpha = 0.9;
    } else if d < 2.0 {
        col = shallow;
        alpha = 0.6 + 0.3 * smoothstep(0.0, 2.0, d);
    } else if d < 55.0 {
        col = shallow;
    } else if d < 220.0 {
        col = mid;
    }
    col = mix(col, vec3<f32>(0.48, 0.40, 0.28), mud * 0.7);
    if sunlit(i.world) < 0.5 {
        col *= vec3<f32>(0.58, 0.64, 0.82);
    } else if wave > 0.72 && d > 1.2 {
        // Coherent painted wave crests instead of isolated single-pixel static.
        col = mix(col, vec3<f32>(0.56, 0.80, 0.84), 0.38);
    }
    // Premultiplied.
    return vec4<f32>(col * alpha, alpha);
}

// ---- smoke and sparks (transparent) ----------------------------------------------------------

struct PIn {
    @location(0) pos_size: vec4<f32>,
    @location(1) colour: vec4<f32>, // rgb, a: density (negative: a glowing spark)
}

struct POut {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec4<f32>,
    @location(1) corner: vec2<f32>,
    @location(2) world: vec3<f32>,
}

@vertex
fn vs_particle(@builtin(vertex_index) k: u32, v: PIn) -> POut {
    var corners = array<vec2<f32>, 6>(vec2(-0.5, -0.5), vec2(0.5, -0.5), vec2(0.5, 0.5), vec2(-0.5, -0.5), vec2(0.5, 0.5), vec2(-0.5, 0.5));
    let c2 = corners[k];
    let p = v.pos_size.xyz + (u.cam_right.xyz * c2.x + u.cam_up.xyz * c2.y) * v.pos_size.w;
    var o: POut;
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    o.colour = v.colour;
    o.corner = c2 * 2.0;
    o.world = v.pos_size.xyz;
    return o;
}

@fragment
fn fs_particle(i: POut) -> @location(0) vec4<f32> {
    let r = length(i.corner);
    if r > 1.0 {
        discard;
    }
    if i.colour.a < 0.0 {
        // A spark: pure light, added.
        return vec4<f32>(i.colour.rgb * -i.colour.a * 1.5, 0.0);
    }
    // Crisp, palette-stepped smoke puffs: warm sunlit crest, cool shaded belly, no blurry haze.
    let lump = vnoise(i.corner * 1.8 + i.world.xz * 2.5, 42u);
    let edge = 0.72 + lump * 0.38;
    if r > edge {
        discard;
    }
    let density = clamp(i.colour.a * 1.35, 0.0, 0.92);
    if density < 0.22 {
        discard;
    }
    let alpha = select(0.55, 0.90, density > 0.52);
    let n = normalize(u.cam_right.xyz * i.corner.x + u.cam_up.xyz * i.corner.y + u.eye.xyz * 0.75);
    let ndl = max(dot(n, u.sun.xyz), 0.0) * sunlit(i.world);
    let base = i.colour.rgb;
    var colour = base * vec3<f32>(0.76, 0.80, 0.92); // cool underside
    if ndl > 0.48 {
        colour = mix(base, vec3<f32>(0.97, 0.95, 0.89), 0.55); // crisp warm sunlit top
    } else if ndl > 0.18 {
        colour = base * vec3<f32>(1.02, 1.01, 0.98);
    }
    return vec4<f32>(colour * alpha, alpha);
}

// ---- zone borders (transparent) ----------------------------------------------------------------

// Pieces each border edge is drawn in, so it follows the ground. Must match render.rs.
const BORDER_PIECES: u32 = 4u;

struct BorderIn {
    @location(0) ab: vec4<f32>,     // the edge, world metres: a (xy) to b (zw)
    @location(1) inward: vec4<f32>, // unit vectors into the zone at a (xy) and at b (zw)
    @location(2) style: vec4<f32>,  // x: solid width (m), y: whole width (m)
    @location(3) colour: vec4<f32>, // straight alpha
}

struct BOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec4<f32>,
}

// A strip along the inside of a zone's edge: solid next to the edge, then fading.
@vertex
fn vs_border(@builtin(vertex_index) k: u32, e: BorderIn) -> BOut {
    let band = k / (BORDER_PIECES * 6u);
    let piece = (k / 6u) % BORDER_PIECES;
    let corner = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    )[k % 6u];
    let art = u.light.z;
    // At least a pixel and a half solid, and a few pixels of fade, at any zoom.
    let solid = max(e.style.x, art * 1.5);
    let whole = max(e.style.y, solid + art * 3.0);
    let t = (f32(piece) + corner.x) / f32(BORDER_PIECES);
    let a = e.ab.xy - u.field.xy;
    let b = e.ab.zw - u.field.xy;
    let along = mix(a, b, t);
    let n = normalize(mix(e.inward.xy, e.inward.zw, t) + vec2<f32>(1e-5, 0.0));
    let w = select(mix(0.0, solid, corner.y), mix(solid, whole, corner.y), band == 1u);
    let p = along + n * w;
    let y = world_ground_lod(p, art * 4.0) + 0.6 + art * 1.5;
    var fade = 1.0;
    if band == 1u {
        fade = 0.35 * (1.0 - corner.y);
    }
    if e.style.y <= e.style.x && band == 1u {
        fade = 0.0;
    }
    var o: BOut;
    o.clip = u.view_proj * vec4<f32>(p.x, y, p.y, 1.0);
    let alpha = e.colour.a * fade;
    o.colour = vec4<f32>(e.colour.rgb * alpha, alpha);
    return o;
}

@fragment
fn fs_border(i: BOut) -> @location(0) vec4<f32> {
    return i.colour;
}
