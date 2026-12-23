// What is built near a point, whatever layer it is of: the railways' line, the canals' channel
// and the roads' ramps from one index (works.rs, laid out as in works_layout.wgsl), looked up once.
//
// Everything that asks about the same point after that (the ground's shape, its paint, whether
// a tree may stand there) reads what was found. Where nothing is built the lookup is one read.

@group(0) @binding(14) var<storage, read> works_words: array<u32>;

fn works_f(i: u32) -> f32 {
    return bitcast<f32>(works_words[i]);
}

struct RailNear {
    d: f32,     // from the centreline (m); 1e4 where none is in reach
    level: f32, // rail level there (m)
    hw: f32,    // half the levelled strip on this side (m)
    way: f32,
}

struct CanalNear {
    d: f32,     // from the centreline (m); 1e4 where none is in reach
    water: f32, // the pound's level (m)
    bank: f32,  // height of the bank there (m)
    hw: f32,    // half the channel's width (m)
    path: f32,  // width of the bank beside it (m)
    way: f32,
    class_: f32,
    stone: f32,
    own: f32, // m in from where it opens into other water (- out in that; large where it does not)
    side: f32,  // + right of the canal's heading, - left
    s: f32,     // metres along its stretch
}

var<private> g_rail: RailNear;
var<private> g_canal: CanalNear;
// The lowest and the highest the ground may lie for the roads' ramps (m).
var<private> g_ramp: vec2<f32>;
// How far outside a road's opening through a bank (m).
var<private> g_under: f32;
// How far outside the open ground round a crossing (m; below 0 within it).
var<private> g_open: f32;
var<private> g_works_at: vec2<f32> = vec2<f32>(1e30, 1e30);

// Asked for the land as it was before anything was built.
var<private> g_bare: bool;

fn works_find(xz: vec2<f32>) {
    if all(xz == g_works_at) {
        return;
    }
    g_works_at = xz;
    g_rail = RailNear(1e4, 0.0, 0.0, 0.0);
    g_canal = CanalNear(1e4, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    g_ramp = vec2<f32>(-1e5, 1e5);
    g_under = 1e4;
    g_open = 1e4;
    if works_words[3] == 0u || g_bare {
        return;
    }
    let dims = vec2<i32>(vec2<u32>(works_words[0], works_words[1]));
    let b = clamp(vec2<i32>(floor(xz / WORKS_BIN_M)), vec2<i32>(0), dims - 1);
    let at = WORKS_HEAD + u32(b.y * dims.x + b.x);
    let first = works_words[2];
    for (var k = works_words[at]; k < works_words[at + 1u]; k++) {
        let entry = works_words[k];
        // Most of a road has no crossing near.
        if entry >> 28u == WORKS_ROAD && (entry & WORKS_LIVE) == 0u {
            continue;
        }
        let s = first + (entry & WORKS_AT);
        let p0 = vec2<f32>(works_f(s), works_f(s + 1u));
        let ba = vec2<f32>(works_f(s + 2u), works_f(s + 3u)) - p0;
        let len2 = max(dot(ba, ba), 1e-4);
        let t = clamp(dot(xz - p0, ba) / len2, 0.0, 1.0);
        let rel = xz - p0 - ba * t;
        let d = length(rel);
        switch entry >> 28u {
            case WORKS_RAIL: { rail_take(s, t, d, ba.x * rel.y - ba.y * rel.x > 0.0); }
            case WORKS_RIVER: {}
            case WORKS_CANAL: { canal_take(s, t, d, sign(ba.x * rel.y - ba.y * rel.x), sqrt(len2)); }
            default: { road_take(s, t, d); }
        }
    }
    if g_canal.d > CANAL_REACH_M + g_canal.hw + g_canal.path {
        g_canal.d = 1e4;
    }
}

// --- Roads -----------------------------------------------------------------------------------

const RAMP_CUT_SLOPE: f32 = 0.8;
const RAMP_BANK_SLOPE: f32 = 0.6;

fn road_take(s: u32, t: f32, d: f32) {
    let out = max(d - way_half(works_f(s + 12u)) - 0.2, 0.0);
    if out > RAMP_REACH_M {
        return;
    }
    let lo = mix(works_f(s + 4u), works_f(s + 6u), t);
    let hi = mix(works_f(s + 5u), works_f(s + 7u), t);
    let half = works_f(s + 11u);
    // The ramp's slack tells how far off the crossing is.
    let off = select((hi - lo) * 0.5 / RAMP_GRADE, 0.0, half > 0.0);
    g_open = min(g_open, d - mix(24.0, 7.0, smoothstep(0.0, 60.0, off)));
    if half > 0.0 {
        g_under = min(g_under, max(d - half, 0.0));
    }
    // Before and after, but not where, a road is carried over something else.
    g_ramp.x = max(g_ramp.x, lo - out * RAMP_BANK_SLOPE);
    g_ramp.y = min(g_ramp.y, hi + out * RAMP_CUT_SLOPE);
}

// The ground with the roads' ramps in it. Water is left alone: a bridge crosses that.
fn road_ramps(xz: vec2<f32>, g: vec4<f32>) -> vec4<f32> {
    works_find(xz);
    if g.y > g.x {
        return g;
    }
    var o = g;
    o.x = min(max(g.x, g_ramp.x), max(g_ramp.y, g_ramp.x));
    return o;
}

// The height somebody at `xz` stands at: the ground's, or that of the roadway they are on.
fn crossing_floor(xz: vec2<f32>, ground: f32) -> f32 {
    if works_words[7] == 0u {
        return ground;
    }
    for (var n = 0u; n < min(works_words[7], CROSS_MOST); n++) {
        let c = works_words[6] + n * CROSS_WORDS;
        let d = xz - vec2<f32>(works_f(c), works_f(c + 2u));
        let half = works_f(c + 4u);
        if dot(d, d) > half * half + 16.0 || works_f(c + 11u) > 0.0 {
            continue;
        }
        let yaw = works_f(c + 3u);
        let x = dot(d, vec2<f32>(cos(yaw), sin(yaw))) / half;
        if abs(x) <= 1.0 {
            // (Only a swing bridge's approaches climb: `swing_top` in art/canal.wgsl.)
            let climb = works_f(c + 13u) * clamp(1.0 - (1.0 - abs(x)) * half / 4.0, 0.0, 1.0);
            return works_f(c + 1u) + works_f(c + 7u) * (1.0 - x * x) - climb;
        }
    }
    return ground;
}
