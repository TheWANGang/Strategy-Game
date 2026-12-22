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
// The levelled strip lies this far under rail level: ballast, sleepers and rails.
const RAIL_BED_M: f32 = 1.0;

// The stretch of line at word `s` (`Railways::stretches`), if it is the nearest yet.
fn rail_take(s: u32, t: f32, d: f32, platform_side: bool) {
    if d < g_rail.d && d < RAIL_REACH_M {
        let hw = select(works_f(s + 9u), mix(works_f(s + 6u), works_f(s + 7u), t), platform_side);
        g_rail = RailNear(d, mix(works_f(s + 4u), works_f(s + 5u), t), hw, works_f(s + 8u));
    }
}

fn rail_near(xz: vec2<f32>) -> RailNear {
    works_find(xz);
    return g_rail;
}

// The ground after the earthworks: bed, water, bank distance and moisture in and out.
fn rail_earthworks(xz: vec2<f32>, g: vec4<f32>) -> vec4<f32> {
    let r = rail_near(xz);
    if r.d > RAIL_REACH_M || r.way == WAY_TUNNEL {
        return g;
    }
    var o = g;
    if g.y <= g.x {
        o.y = NO_WATER; // what was dry stays so, however deep it is dug
    }
    let out = max(r.d - r.hw, 0.0);
    let bed = r.level - RAIL_BED_M;
    // Where a side meets the ground as it was, rain rounds the edge over; the strip stays true.
    let worn = max(EARTH_WORN_M * smoothstep(0.0, 4.0, out), 0.01);
    o.x = smin(o.x, bed + out * CUT_SLOPE, worn);
    // A road goes through a high bank by an arch, which holds the earth back either side.
    let bank = min(bed - out * BANK_SLOPE, select(1e5, g.x + g_under * 1.2, g_under < 1e3));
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
    // Nor in the way of whoever looks out for a train at a crossing.
    if g_open < 6.0 * rnd {
        return true;
    }
    if r.way == WAY_TUNNEL {
        return false;
    }
    let keep = select(FELLED_M, FELLED_VIADUCT_M, r.way == WAY_VIADUCT);
    return r.d < max(keep, r.hw + 12.0) * (0.85 + 0.3 * rnd);
}
