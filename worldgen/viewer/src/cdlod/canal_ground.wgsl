// Canals on the ground: channels, banks and lock yards as a layer over the drawn world
// (canal.rs), like the railways' earthworks (rail_ground.wgsl).
//
// One rule shapes the ground. Within the channel it lies a canal's depth under the pound's
// level; beside it runs a level bank a little above the water; and beyond that it may lie no
// higher than a cutting's slope and no lower than a bank's.

// Keep in step with `Way` in canal.rs.
const CUT_EARTH: f32 = 0.0;
const CUT_TROUGH: f32 = 1.0;
const CUT_CHAMBER: f32 = 2.0;
const CUT_MOUTH: f32 = 3.0;
const CANAL_REACH_M: f32 = 60.0;
const CANAL_CUT_SLOPE: f32 = 0.62;
const CANAL_BANK_SLOPE: f32 = 0.5;

// How far a slope that starts level at a bank's edge has risen, for a steady slope of 1.
fn canal_ease(out: f32) -> f32 {
    return out * out / (out + 5.0);
}

// The stretch of channel at word `s` (`Canals::stretches`), if it is the nearest yet.
fn canal_take(s: u32, t: f32, d: f32, side: f32, long: f32) {
    if d < g_canal.d {
        g_canal.d = d;
        g_canal.water = works_f(s + 4u);
        g_canal.bank = mix(works_f(s + 5u), works_f(s + 6u), t);
        g_canal.hw = mix(works_f(s + 7u), works_f(s + 8u), t);
        g_canal.path = mix(works_f(s + 9u), works_f(s + 10u), t);
        g_canal.way = works_f(s + 11u);
        g_canal.class_ = works_f(s + 12u);
        g_canal.stone = works_f(s + 13u);
        g_canal.joins = works_f(s + 15u);
        g_canal.side = side;
        g_canal.s = t * long;
    }
}

fn canal_near(xz: vec2<f32>) -> CanalNear {
    works_find(xz);
    return g_canal;
}

// Whether the water at a point is a stream's that runs into the canal here.
fn canal_joined(c: CanalNear, g: vec4<f32>) -> bool {
    return c.way == CUT_EARTH && c.joins < 0.5 && g.y > g.x && g.y > c.water - JOIN_BELOW_M;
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
    if !wet {
        o.y = NO_WATER; // what was dry stays so, however deep it is dug
    }
    let edge = c.d - hw; // + on land
    let out = max(edge - c.path, 0.0);
    let worn = max(2.4 * smoothstep(0.0, 4.0, out), 0.01);
    // Near its mouth the land may already lie under the river it opens into.
    if edge >= 0.0 && canal_joined(c, g) {
        // The bank is open: the stream comes down through it to the canal's level, and beyond it
        // keeps just under the slope of the cutting, so that it runs in no gully.
        let open = mix(c.water, c.bank - 0.35, smoothstep(0.5, max(c.path, 1.0), edge));
        let y = smin(g.y, open + canal_ease(out) * CANAL_CUT_SLOPE, worn);
        o.y = y;
        o.x = min(g.x, y - clamp(g.y - g.x, 0.02, 1.4));
        return o;
    }
    let joined = c.joins > 0.5 && wet && g.y > c.water - 0.3 && g.y < c.water + 0.3;
    if !joined {
        o.x = smin(o.x, c.bank + canal_ease(out) * CANAL_CUT_SLOPE, worn);
        if wet {
            // One that comes from above runs down the cutting, as smooth as that is.
            o.y = smin(g.y, c.bank - 0.35 + canal_ease(out) * CANAL_CUT_SLOPE, worn);
            o.x = min(o.x, o.y - (g.y - g.x));
        }
        let bank = c.bank - canal_ease(out) * CANAL_BANK_SLOPE;
        // A stream runs free up to the mouth of the culvert that takes it under the canal.
        if !(wet && out > culvert_out(c.bank, g.y)) {
            if o.x < bank {
                o.z = max(o.z, 26.0); // made ground is no river bank
            }
            o.x = smax(o.x, bank, worn);
        }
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

// How much is left of the current of whatever water ran at `xz` before the canal (`g`: the
// ground then). A stream that joins runs on some way into the canal and dies away there.
fn canal_leaves(xz: vec2<f32>, g: vec4<f32>) -> f32 {
    let c = canal_near(xz);
    if c.way == CUT_TROUGH || c.way == CUT_MOUTH || c.joins > 0.5 || c.d >= c.hw + c.path {
        return 1.0;
    }
    if !canal_joined(c, g) {
        return 0.0;
    }
    return 1.0 - smoothstep(0.0, min(c.hw * 0.9, 9.0), c.hw - c.d);
}

// Whether a point lies in a canal's channel, on its bank, or within `margin_m` of that.
fn on_canal(xz: vec2<f32>, margin_m: f32) -> bool {
    let c = canal_near(xz);
    return c.way != CUT_TROUGH && c.way != CUT_MOUTH && c.d < c.hw + c.path + margin_m;
}
