// Canals on the ground: channels, banks and lock yards as a layer over the drawn world
// (canal.rs), like the railways' earthworks (rail_ground.wgsl).
//
// One rule shapes the ground. Within the channel it lies a canal's depth under the pound's
// level; beside it runs a level bank a little above the water; and beyond that it may lie no
// higher than a cutting's slope and no lower than a bank's.

// Keep in step with `Way` and `SEG_WORDS` in canal.rs.
const CUT_EARTH: f32 = 0.0;
const CUT_TROUGH: f32 = 1.0;
const CUT_CHAMBER: f32 = 2.0;
const CUT_MOUTH: f32 = 3.0;
const CANAL_SEG_WORDS: u32 = 14u;
const CANAL_BIN_M: f32 = 128.0;
const CANAL_REACH_M: f32 = 60.0;
const CANAL_CUT_SLOPE: f32 = 0.62;
const CANAL_BANK_SLOPE: f32 = 0.5;

// How far a slope that starts level at a bank's edge has risen, for a steady slope of 1.
fn canal_ease(out: f32) -> f32 {
    return out * out / (out + 5.0);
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
    side: f32,  // + right of the canal's heading, - left
    s: f32,     // metres along its stretch
}

// The canals' words (`Canals::ground_words`) follow the railways' in the same buffer; its last
// word says where they begin.
fn canal_base() -> u32 {
    return rail_words[arrayLength(&rail_words) - 1u];
}

fn canal_near(xz: vec2<f32>) -> CanalNear {
    var o = CanalNear(1e4, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let base = canal_base();
    if rail_words[base + 3u] == 0u {
        return o;
    }
    let dims = vec2<i32>(vec2<u32>(rail_words[base], rail_words[base + 1u]));
    let b = clamp(vec2<i32>(floor(xz / CANAL_BIN_M)), vec2<i32>(0), dims - 1);
    let at = base + 4u + u32(b.y * dims.x + b.x);
    for (var k = rail_words[at]; k < rail_words[at + 1u]; k++) {
        let s = base + rail_words[base + 2u] + rail_words[base + k] * CANAL_SEG_WORDS;
        let p0 = vec2<f32>(rail_f(s), rail_f(s + 1u));
        let ba = vec2<f32>(rail_f(s + 2u), rail_f(s + 3u)) - p0;
        let len2 = max(dot(ba, ba), 1e-4);
        let t = clamp(dot(xz - p0, ba) / len2, 0.0, 1.0);
        let rel = xz - p0 - ba * t;
        let d = length(rel);
        if d < o.d {
            o.d = d;
            o.water = rail_f(s + 4u);
            o.bank = mix(rail_f(s + 5u), rail_f(s + 6u), t);
            o.hw = mix(rail_f(s + 7u), rail_f(s + 8u), t);
            o.path = mix(rail_f(s + 9u), rail_f(s + 10u), t);
            o.way = rail_f(s + 11u);
            o.class_ = rail_f(s + 12u);
            o.stone = rail_f(s + 13u);
            o.side = sign(ba.x * rel.y - ba.y * rel.x);
            o.s = t * sqrt(len2);
        }
    }
    if o.d > CANAL_REACH_M + o.hw + o.path {
        o.d = 1e4;
    }
    return o;
}

// The ground with the canals in it: bed, water, bank distance and moisture in and out.
// `shown_hw`: half the width a channel of the given half width is drawn at (synth.wgsl
// `river_drawn_hw`), 0 where the view is too coarse to show it.
fn canal_cut(xz: vec2<f32>, g: vec4<f32>) -> vec4<f32> {
    let c = canal_near(xz);
    if c.d > 1e3 || c.way == CUT_TROUGH {
        return g;
    }
    let wet = g.y > g.x && g.y > NO_WATER * 0.5;
    if c.way == CUT_MOUTH {
        return g;
    }
    let shown = river_drawn_hw(c.hw);
    if shown <= 0.0 {
        return g;
    }
    let hw = select(shown, c.hw, c.way == CUT_CHAMBER);
    var o = g;
    let edge = c.d - hw; // + on land
    let out = max(edge - c.path, 0.0);
    let worn = max(2.4 * smoothstep(0.0, 4.0, out), 0.01);
    // Near its mouth the land may already lie under the river it opens into.
    if !(wet && g.y > c.water - 0.3 && g.y < c.water + 0.3) {
        o.x = smin(o.x, c.bank + canal_ease(out) * CANAL_CUT_SLOPE, worn);
        let bank = c.bank - canal_ease(out) * CANAL_BANK_SLOPE;
        if o.x < bank {
            o.z = max(o.z, 26.0); // made ground is no river bank
        }
        o.x = smax(o.x, bank, worn);
        if o.y < o.x || edge < c.path {
            o.y = NO_WATER;
        }
    }
    if edge < 0.0 {
        if c.way == CUT_CHAMBER {
            // The lock's solid holds the water; the ground only keeps out of its way.
            o.x = min(o.x, c.water - 1.5);
            o.y = NO_WATER;
            o.z = 5.0;
        } else {
            // Piled or walled sides stand steep; an earth one shelves.
            let depth = mix(1.7, 7.0, c.class_ * 0.5);
            let shelf = select(0.45, 0.2, c.class_ > 0.5) * c.hw;
            let bed = c.water - 0.25 - (depth - 0.25) * smoothstep(0.0, shelf, -edge);
            o.x = min(o.x, bed);
            o.y = c.water;
            o.z = min(edge, -0.01);
        }
    } else if c.way == CUT_EARTH {
        o.z = min(o.z, edge);
    }
    return o;
}

// Whether a point lies in a canal's channel, on its bank, or within `margin_m` of that.
fn on_canal(xz: vec2<f32>, margin_m: f32) -> bool {
    let c = canal_near(xz);
    return c.way != CUT_TROUGH && c.way != CUT_MOUTH && c.d < c.hw + c.path + margin_m;
}
