// Railways on the ground: earthworks as a layer over the drawn world (railway.rs).
//
// The stored world is untouched. `synth_at` asks here last, and one rule shapes the ground:
// near the line it may lie no higher than a cutting's slope and no lower than a bank's. Where
// the line runs level with the ground nothing changes; elsewhere that is a cutting or an
// embankment, and where a viaduct takes over the bank ends in a cone of its own accord.

const WAY_EARTH: f32 = 0.0;
const WAY_VIADUCT: f32 = 1.0;
const WAY_TUNNEL: f32 = 2.0;
// Rise over run of the sides, and how far out the earthworks are looked for (REACH_M).
const CUT_SLOPE: f32 = 0.85;
const BANK_SLOPE: f32 = 0.60;
const EARTH_WORN_M: f32 = 2.4;
const RAIL_REACH_M: f32 = 64.0;
const FELLED_M: f32 = 30.0;
const FELLED_VIADUCT_M: f32 = 46.0;
const RAIL_BIN_M: f32 = 128.0;
// The levelled strip lies this far under rail level: ballast, sleepers and rails.
const RAIL_BED_M: f32 = 1.0;

// `Railways::ground_words`.
@group(0) @binding(14) var<storage, read> rail_words: array<u32>;

struct RailNear {
    d: f32,     // from the centreline (m)
    level: f32, // rail level there (m)
    hw: f32,    // half the levelled strip on this side (m)
    way: f32,
}

fn rail_f(i: u32) -> f32 {
    return bitcast<f32>(rail_words[i]);
}

// The stretch of line nearest a world point; `d` is 1e4 where none is in reach.
fn rail_near(xz: vec2<f32>) -> RailNear {
    var o = RailNear(1e4, 0.0, 0.0, 0.0);
    if rail_words[3] == 0u {
        return o;
    }
    let dims = vec2<i32>(vec2<u32>(rail_words[0], rail_words[1]));
    let b = clamp(vec2<i32>(floor(xz / RAIL_BIN_M)), vec2<i32>(0), dims - 1);
    let at = 4u + u32(b.y * dims.x + b.x);
    for (var k = rail_words[at]; k < rail_words[at + 1u]; k++) {
        let s = rail_words[2] + rail_words[k] * 10u;
        let p0 = vec2<f32>(rail_f(s), rail_f(s + 1u));
        let ba = vec2<f32>(rail_f(s + 2u), rail_f(s + 3u)) - p0;
        let t = clamp(dot(xz - p0, ba) / max(dot(ba, ba), 1e-4), 0.0, 1.0);
        let d = length(xz - p0 - ba * t);
        if d < o.d && d < RAIL_REACH_M {
            let rel = xz - p0;
            let platform_side = ba.x * rel.y - ba.y * rel.x > 0.0;
            let hw = select(rail_f(s + 9u), mix(rail_f(s + 6u), rail_f(s + 7u), t), platform_side);
            o = RailNear(d, mix(rail_f(s + 4u), rail_f(s + 5u), t), hw, rail_f(s + 8u));
        }
    }
    return o;
}

// The ground after the earthworks: bed, water, bank distance and moisture in and out.
fn rail_earthworks(xz: vec2<f32>, g: vec4<f32>) -> vec4<f32> {
    let r = rail_near(xz);
    if r.d > RAIL_REACH_M || r.way == WAY_TUNNEL {
        return g;
    }
    var o = g;
    let out = max(r.d - r.hw, 0.0);
    let bed = r.level - RAIL_BED_M;
    // Where a side meets the ground as it was, rain rounds the edge over; the strip stays true.
    let worn = max(EARTH_WORN_M * smoothstep(0.0, 4.0, out), 0.01);
    o.x = smin(o.x, bed + out * CUT_SLOPE, worn);
    let bank = bed - out * BANK_SLOPE;
    if r.way == WAY_EARTH {
        if o.x < bank {
            o.z = max(o.z, 26.0); // made ground is no river bank
        }
        o.x = smax(o.x, bank, worn);
    }
    return o;
}

// Whether a point lies on the line's own strip, or within `margin_m` of it (nothing grows
// there). Over a tunnel the wood closes again.
fn on_railway(xz: vec2<f32>, margin_m: f32) -> bool {
    let r = rail_near(xz);
    return r.way != WAY_TUNNEL && r.d < min(r.hw, 14.0) + margin_m;
}

// Whether trees are kept off: railways felled the wood along the line against sparks and
// falling branches, wider below a viaduct. The edge wanders by `rnd` (0..1), tree by tree.
fn felled(xz: vec2<f32>, rnd: f32) -> bool {
    if on_canal(xz, 7.0 + 5.0 * rnd) {
        return true;
    }
    let r = rail_near(xz);
    if r.way == WAY_TUNNEL {
        return false;
    }
    let keep = select(FELLED_M, FELLED_VIADUCT_M, r.way == WAY_VIADUCT);
    return r.d < max(keep, r.hw + 12.0) * (0.85 + 0.3 * rnd);
}
