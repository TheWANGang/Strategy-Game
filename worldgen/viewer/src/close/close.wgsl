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
        case 5u: { return array<u32, 3>(0x77736au, 0x948f84u, 0xb2ada0u); }
        case 6u: { return array<u32, 3>(0x6c6a6cu, 0x878480u, 0xa29e96u); }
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
            let bloom = hash2(vec2<i32>(floor(q / 0.12)), 11u);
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

// ---- the ground's relief: clumps of grass -------------------------------------------------
//
// Grass is a field of low rounded clumps in the world: large clumps a metre or two across,
// small tufts among and on top of them, earth showing in the gaps. It is not geometry:
// each ground pixel walks its view ray back through the field to find the clump it
// actually sees, so clumps stand up, overlap the ones behind them and cast short shadows,
// all anchored to the world.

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

struct Lump {
    h: f32,   // height (m)
    tone: f32, // the clump's own shade, 0 to 1
}

// The tallest of the rounded lumps around `q`, on a jittered lattice of `cell` metres.
// Each lump is a bulging dome with a leafy, scalloped rim; `cover` is the share of
// lattice cells that have one.
fn lumps(q: vec2<f32>, cell: f32, radius: vec2<f32>, height: vec2<f32>, cover: f32, salt: u32) -> Lump {
    let c = vec2<i32>(floor(q / cell));
    var best: Lump;
    best.h = 0.0;
    best.tone = 0.5;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let id = c + vec2<i32>(i, j);
            if hash2(id, salt) > cover {
                continue;
            }
            let centre = (vec2<f32>(id) + 0.2 + 0.6 * vec2<f32>(hash2(id, salt + 1u), hash2(id, salt + 2u))) * cell;
            let d = q - centre;
            let a = atan2(d.y, d.x);
            let k = hash2(id, salt + 3u);
            let rim = 1.0 + 0.1 * sin(a * 5.0 + k * 40.0) + 0.06 * sin(a * 9.0 + k * 17.0);
            let r = cell * mix(radius.x, radius.y, hash2(id, salt + 4u)) * rim;
            let t = length(d) / r;
            if t < 1.0 {
                // Broad, nearly flat tops with a rounded fall at the rim: terraces of turf.
                let t2 = t * t;
                let h = mix(height.x, height.y, k) * sqrt(1.0 - t2 * t2);
                if h > best.h {
                    best.h = h;
                    best.tone = hash2(id, salt + 5u);
                }
            }
        }
    }
    return best;
}

struct Relief {
    h: f32,
    tone: f32,
    tuft: f32,
}

// Relief scale: full at close zooms, fading out once an art pixel is too big to show it.
// Clumps fade later than the tufts, which are a third their size.
fn relief_scale() -> f32 {
    return 1.0 - smoothstep(0.35, 0.8, u.light.z);
}

fn tuft_scale() -> f32 {
    return 1.0 - smoothstep(0.13, 0.3, u.light.z);
}

fn relief(q: vec2<f32>) -> Relief {
    var r: Relief;
    let lush = lushness(mat_at(q).x);
    if lush <= 0.0 {
        r.h = 0.0;
        r.tone = 0.5;
        r.tuft = 0.0;
        return r;
    }
    // Patches where the grass is thin and earth shows, a few metres across.
    let thin = lnoise(q, 7.0, 80u) * 0.7 + lnoise(q, 2.5, 81u) * 0.3;
    let cover = clamp(lush * (0.55 + 0.8 * thin), 0.0, 0.98);
    let big = lumps(q, 2.8, vec2<f32>(0.55, 0.85), vec2<f32>(0.16, 0.3), cover, 70u);
    var small = lumps(q, 0.9, vec2<f32>(0.45, 0.75), vec2<f32>(0.06, 0.12), cover * 0.7, 74u);
    small.h *= tuft_scale();
    // Tufts stand among the clumps and roughen their tops.
    if big.h > 0.0 {
        r.h = big.h + small.h * 0.45;
        r.tone = big.tone;
    } else {
        r.h = small.h;
        r.tone = small.tone;
    }
    r.tuft = small.h;
    r.h *= relief_scale();
    return r;
}

struct TGOut {
    @location(0) albedo: vec4<f32>, // rgb: linear albedo, a: glow, or below 0.5 shade
    @location(1) normal: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_terrain(i: TOut) -> TGOut {
    set_dither(i.clip.xy);
    let q0 = i.world.xz;
    // Walk the view ray back from the ground towards the eye: at a horizontal distance s
    // it is s * tan(pitch) above the ground. The first lump that reaches the ray, coming
    // from the eye's side, is what this pixel shows.
    let flat = length(u.eye.xz);
    let towards = u.eye.xz / max(flat, 1e-4);
    let rise = u.eye.y / max(flat, 1e-4);
    let top = 0.5 * relief_scale();
    var s = 0.0;
    var rel = relief(q0);
    if top > 0.0 {
        let far = top / rise;
        let n = 10;
        var hit = -1.0;
        for (var k = 0; k <= n; k++) {
            let sk = far * (1.0 - f32(k) / f32(n));
            if relief(q0 + towards * sk).h >= sk * rise {
                hit = sk;
                break;
            }
        }
        if hit > 0.0 {
            // Refine between the hit and the step before it.
            var lo = hit;
            var hi = min(hit + far / f32(n), far);
            for (var b = 0; b < 4; b++) {
                let mid = (lo + hi) * 0.5;
                if relief(q0 + towards * mid).h >= mid * rise {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            s = lo;
            rel = relief(q0 + towards * s);
        }
    }
    let q = q0 + towards * s;
    let lift = rel.h;
    let p = vec3<f32>(q.x, i.world.y + lift, q.y);

    // The lump's shape lights it: a normal from its slope.
    let e = 0.05;
    let gx = relief(q + vec2<f32>(e, 0.0)).h - relief(q - vec2<f32>(e, 0.0)).h;
    let gz = relief(q + vec2<f32>(0.0, e)).h - relief(q - vec2<f32>(0.0, e)).h;
    let slope = vec2<f32>(gx, gz) / (2.0 * e);
    var n = normalize(normalize(i.normal) + vec3<f32>(-slope.x, 0.0, -slope.y));

    // Short shadows from neighbouring lumps, towards the sun.
    var shade = 0.0;
    let sflat = length(u.sun.xz);
    if lift >= 0.0 && sflat > 0.01 && top > 0.0 {
        let sdir = u.sun.xz / sflat;
        let srise = u.sun.y / sflat;
        for (var k = 1; k <= 4; k++) {
            let t = f32(k) * 0.14;
            if relief(q + sdir * t).h > lift + t * srise + 0.01 {
                shade = 0.42;
                break;
            }
        }
    }

    let t = mat_at(q);
    var m = t.x;
    // Steep ground sheds its soil: rock on slopes and cliffs.
    let steep = 1.0 - normalize(i.normal).y;
    if m != SNOW && steep > 0.45 + 0.12 * lnoise(q, 7.0, 85u) {
        m = ROCK;
    }
    let wet = f32(t.w) / 255.0;
    var albedo: vec3<f32>;
    let lush = lushness(m);
    let near = relief_scale();
    if lush > 0.0 && near < 1.0 {
        // Too far for clumps to show: broad patches of shade, a few metres across.
        // Variation at every scale the view can show, from a few metres to kilometres.
        let wq = q + u.field.xy;
        let broad = lnoise(q, 9.0, 83u) * 0.35 + lnoise(q, 3.5, 84u) * 0.15
            + lnoise(wq, 90.0, 86u) * 0.25 + lnoise(wq, 700.0, 87u) * 0.25;
        albedo = shade_of(m, 0.35 + (broad - 0.5) * 0.7);
    }
    if lush > 0.0 && near < 0.02 {
        // (the broad patches alone)
    } else if lush > 0.0 && lift > 0.005 {
        // Grass: each clump its own shade, lighter on top, darker low down.
        let up = clamp(lift / (0.42 * relief_scale() + 1e-3), 0.0, 1.0);
        albedo = mix(albedo, shade_of(m, 0.4 + up * 0.45 + (rel.tone - 0.5) * 0.25), select(1.0, near, near < 1.0));
        if m == MEADOW && rel.tuft > 0.09 && u.light.z < 0.5 {
            let bloom = hash2(vec2<i32>(floor(q / 0.2)), 11u);
            if bloom < 0.05 {
                albedo = select(lin(0xd88ea0u), lin(0xf0dc90u), bloom < 0.025);
            } else if bloom < 0.07 {
                albedo = lin(0xe8e4dau);
            }
        }
    } else if lush > 0.0 {
        // Between the clumps: low, shaded grass, and bare earth only where the grass is
        // thin.
        let thin = lnoise(q, 7.0, 80u) * 0.7 + lnoise(q, 2.5, 81u) * 0.3;
        let earth = mix(lin(0x5a4632u), lin(0x6e5a3eu), lnoise(q, 0.7, 82u)) * 0.9;
        albedo = mix(albedo, select(shade_of(m, 0.1) * 0.85, earth, thin * lush < 0.2), select(1.0, near, near < 1.0));
    } else {
        let srf = surface(m, q, vec2<i32>(0), p);
        albedo = srf.albedo;
        n = tilted(n, srf.tilt * 0.4);
    }
    var o: TGOut;
    o.albedo = vec4<f32>(albedo * (1.0 - wet * 0.45), shade);
    o.normal = vec4<f32>(n, wet);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clip.z / clip.w;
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
struct TreeIn {
    @location(4) pos_size: vec4<f32>,
    @location(5) tint_turn: vec4<f32>,
}

fn tree_point(v: OIn, t: TreeIn) -> vec3<f32> {
    let c = cos(t.tint_turn.w);
    let s = sin(t.tint_turn.w);
    let l = v.pos * t.pos_size.w;
    let gust = 0.6 + 0.4 * sin(u.wind.z * 0.7 + t.tint_turn.w * 3.0);
    let sw = sin(u.wind.z * 1.7 + t.tint_turn.w * 5.0) * 0.5 + 0.5;
    let push = u.wind.xy * (0.04 + 0.03 * sw) * gust * v.sway.x * min(t.pos_size.w / 8.0, 1.5);
    return t.pos_size.xyz + vec3<f32>(c * l.x - s * l.z + push.x, l.y, s * l.x + c * l.z + push.y);
}

@vertex
fn vs_tree(v: OIn, t: TreeIn) -> OOut {
    var o: OOut;
    let p = tree_point(v, t);
    let c = cos(t.tint_turn.w);
    let s = sin(t.tint_turn.w);
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    o.world = p;
    o.normal = vec3<f32>(c * v.normal.x - s * v.normal.z, v.normal.y, s * v.normal.x + c * v.normal.z);
    o.colour = vec4<f32>(v.colour.rgb * t.tint_turn.xyz, v.colour.a);
    return o;
}

@vertex
fn vs_tree_shadow(v: OIn, t: TreeIn) -> @builtin(position) vec4<f32> {
    return u.view_proj * vec4<f32>(tree_point(v, t), 1.0);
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

fn water_colour(i: WOut) -> vec4<f32> {
    let depth = i.info.x;
    let cell = art_cell(i.world).xz;
    let q = (vec2<f32>(cell) + 0.5) * u.wind.w;
    let tm = u.wind.z;
    let mud = clamp(i.info.y, 0.0, 1.0);
    // Ripples moving with the wind give the surface a wavy normal per pixel.
    let flow = u.wind.xy * tm * 0.12;
    let r1 = vnoise(q / 1.4 + flow, 30u);
    let r2 = vnoise(q / 0.7 - flow.yx * 0.8, 31u);
    // Ripples smaller than a pixel would only flicker: calm them as the view widens.
    let calm = 1.0 - smoothstep(0.5, 4.0, u.light.z);
    let n = normalize(vec3<f32>(((r1 - 0.5) * 0.35 + (r2 - 0.5) * 0.2) * calm, 1.0, ((r2 - 0.5) * 0.3 + (r1 - 0.5) * 0.15) * calm));
    // Light is absorbed with depth, red first. Flood water carries silt.
    let absorb = mix(vec3<f32>(1.1, 0.42, 0.3), vec3<f32>(1.6, 1.5, 1.6), mud);
    let through = exp(-absorb * depth * 1.6);
    let cover = 1.0 - (through.r + through.g + through.b) / 3.0;
    let scatter = mix(lin(0x2f5f6au), lin(0x7a6646u), mud);
    let lit = irradiance(n, i.world, 1.0);
    let body = scatter * lit * 0.6;
    // Sky reflection (Fresnel) and the sun's glints.
    let cosv = max(dot(n, u.eye.xyz), 0.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - cosv, 5.0);
    let sky = u.sky_colour.rgb * 1.3;
    // Glints are single pixels of sun: only close up, where a pixel is a ripple.
    let glint = specular(n, i.world, 180.0) * 2.0 * (1.0 - smoothstep(0.5, 3.0, u.light.z));
    var colour = body * cover + sky * fresnel + glint;
    var alpha = clamp(cover + fresnel, 0.0, 1.0);
    // Foam where it is shallow and moving.
    if depth < 0.1 && hash2(cell + vec2<i32>(i32(tm * 3.0)), 33u) < 0.45 {
        colour = lin(0xe6eeeau) * lit * 0.7;
        alpha = 1.0;
    }
    return vec4<f32>(colour, alpha);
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
        return vec4<f32>(to_lin(i.colour.rgb) * -i.colour.a * 6.0, 0.0);
    }
    // A soft puff with a lumpy edge, lit on its sunward side.
    let lump = vnoise(i.corner * 2.0 + i.world.xz * 3.0, 42u);
    let d = bayer(vec2<u32>(i.clip.xy)) - 0.5;
    let density = steps(i.colour.a * (1.0 - r * r) * (0.7 + lump * 0.6), 4.0, d) * 0.85;
    let n = normalize(u.cam_right.xyz * i.corner.x + u.cam_up.xyz * i.corner.y + u.eye.xyz * 0.7);
    let sun = u.sun_colour.rgb * (0.45 + 0.55 * max(dot(n, u.sun.xyz), 0.0)) * sunlit(i.world);
    let light = sun * 0.55 + u.sky_colour.rgb * 0.9;
    let colour = to_lin(i.colour.rgb) * light;
    return vec4<f32>(colour * density, density);
}
