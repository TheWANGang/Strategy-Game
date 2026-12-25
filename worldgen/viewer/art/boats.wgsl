// ART DIRECTION: village fishing boats (see art/README.md). Prepended to the forest shader after
// ships.wgsl, whose frame and engine (ship_fields.wgsl) they share. Where a boat is and what it is
// about is boats.rs; who is in it, art/citizens.wgsl.
//
// A small open boat of the middle ages, pointed at both ends and lapped of a few broad planks,
// with one mast and one square sail. What tells it at a glance, from afar to near: a leaf of dark
// tarred wood with a pale rim, swept up at both ends; the sail, a warm patch on the water; then
// one strake in its owner's colour, thwarts, baskets, the net and its line of corks.
//
// Each part is a distance field in true metres (x forward, y up from the waterline, z to
// starboard), drawn at twice that, as houses and people are.

// Keep in step with `Kind` in boats.rs. Below these are the warship's (ships.wgsl).
const BOAT_HULL: u32 = 16u;
const BOAT_SAIL: u32 = 17u; // its frame turns with the yard; variant: how far it is hoisted
const BOAT_NET: u32 = 18u;  // z out from the side; variant: metres of it in the water
const BOAT_WAKE: u32 = 19u;

const BOAT_LONG: f32 = 3.8; // half its length at the rim
const BOAT_WIDE: f32 = 1.2; // and half its width
const BOAT_MAST_X: f32 = 0.35; // MAST_X in boats.rs
const YARD_LOW: f32 = 2.15;
const YARD_HIGH: f32 = 5.1;
const SAIL_FOOT: f32 = 1.3;
const NET_STEP: f32 = 1.15; // from cork to cork

// What a hit belongs to.
const BT_PLANK: u32 = 0u;
const BT_RIM: u32 = 1u;
const BT_INSIDE: u32 = 2u;
const BT_SPAR: u32 = 3u;
const BT_BASKET: u32 = 4u;
const BT_HEAP: u32 = 5u;
const BT_ROPE: u32 = 6u;
const BT_CLOTH: u32 = 7u;
const BT_FURLED: u32 = 8u;
const BT_CORK: u32 = 9u;
const BT_BUOY: u32 = 10u;
const BT_FLAG: u32 = 11u;
const BT_SACK: u32 = 12u;
const BT_CASE: u32 = 13u;

fn boat_box(kind: u32, variant: u32, px: f32) -> ShipBox {
    let g = vec3<f32>(px * 0.6);
    switch kind {
        case BOAT_HULL: { return ShipBox(vec3<f32>(-4.5, -0.6, -1.5) - g, vec3<f32>(6.6, 5.7, 1.7) + g); }
        case BOAT_SAIL: { return ShipBox(vec3<f32>(-0.5, 1.0, -2.3) - g, vec3<f32>(1.2, 5.5, 2.3) + g); }
        default: { return ShipBox(vec3<f32>(-1.6, -0.4, 0.6) - g, vec3<f32>(1.6, 1.9, bitcast<f32>(variant) + 0.6) + g); }
    }
}

fn boat_rod(q: vec3<f32>, a: vec3<f32>, b: vec3<f32>, r: f32) -> f32 {
    let e = b - a;
    return length(q - a - e * clamp(dot(q - a, e) / dot(e, e), 0.0, 1.0)) - r;
}

// The rim's height, the keel's, and the rim's half width, `s` of the way from the middle to an end.
fn boat_lines(s: f32) -> vec3<f32> {
    let a = min(abs(s), 1.0);
    let a2 = a * a;
    return vec3<f32>(0.62 + 0.62 * a2 * a, -0.38 + 0.5 * a2 * a2 * a, BOAT_WIDE * (1.0 - pow(a, 2.5)));
}

fn boat_hull_sdf(q: vec3<f32>, variant: u32, px: f32) -> vec2<f32> {
    let s = q.x / BOAT_LONG;
    let l = boat_lines(s);
    let z = abs(q.z);
    let up = clamp((q.y - l.y) / (l.x - l.y), 0.0, 1.0);
    let full = pow(up, 0.42);
    let ends = abs(q.x) - BOAT_LONG;
    let shell = max(max((z - l.z * full) * 0.7, l.y - q.y), max((q.y - l.x) * 0.85, ends));
    // Hollowed out down to the floor boards.
    let hollow = max(max((z - l.z * full + max(0.1, px * 0.5)) * 0.7, 0.02 - q.y), abs(q.x) - BOAT_LONG + 0.45);
    var o = vec2<f32>(max(shell, -hollow), select(f32(BT_PLANK), f32(BT_INSIDE), hollow < 0.04));
    let thwarts = min(min(abs(q.x + 1.95), abs(q.x - 0.35)), abs(q.x - 1.95));
    o = nearer(o, max(max(thwarts - 0.14, abs(q.y - 0.4) - max(0.04, px * 0.35)), shell), BT_RIM);
    // The rim: what draws the boat from afar.
    let rim = max((length(vec2<f32>(z - l.z, q.y - l.x)) - max(0.075, px * 0.42)) * 0.7, ends);
    o = nearer(o, rim, BT_RIM);
    // Stem and stern posts carry the sheer on upwards and curl in a little.
    let e = vec3<f32>(abs(q.x), q.y, q.z);
    let post = max(0.085, px * 0.42);
    o = nearer(o, boat_rod(e, vec3<f32>(3.35, -0.2, 0.0), vec3<f32>(3.95, 0.75, 0.0), post), BT_RIM);
    o = nearer(o, boat_rod(e, vec3<f32>(3.95, 0.75, 0.0), vec3<f32>(4.05, select(1.75, 1.55, q.x < 0.0), 0.0), post), BT_RIM);
    // Mast, and the stays that hold it once they are worth a dab.
    o = nearer(o, boat_rod(q, vec3<f32>(BOAT_MAST_X, 0.0, 0.0), vec3<f32>(BOAT_MAST_X, 5.5, 0.0), max(0.075, px * 0.42)), BT_SPAR);
    if px < 0.16 {
        let line = max(0.018, px * 0.3);
        let top = vec3<f32>(BOAT_MAST_X, 5.3, 0.0);
        o = nearer(o, boat_rod(q, top, vec3<f32>(3.95, 1.4, 0.0), line), BT_ROPE);
        o = nearer(o, boat_rod(vec3<f32>(q.x, q.y, z), top, vec3<f32>(-0.45, 0.65, 1.15), line), BT_ROPE);
    }
    // The steering oar, over the starboard quarter.
    o = nearer(o, boat_rod(q, vec3<f32>(-2.45, 1.25, 0.72), vec3<f32>(-3.05, -0.1, 1.12), max(0.045, px * 0.36)), BT_SPAR);
    o = nearer(o, sd_box(q - vec3<f32>(-3.1, -0.15, 1.15), vec3<f32>(0.24, 0.38, max(0.03, px * 0.3))), BT_SPAR);
    // Oars laid along the thwarts to port.
    o = nearer(o, boat_rod(q, vec3<f32>(-1.9, 0.5, -0.62), vec3<f32>(2.5, 0.56, -0.42), max(0.04, px * 0.34)), BT_SPAR);
    if (variant & 2u) != 0u {
        // It carries goods (bit 2: there are some): cases aft of the mast, sacks before it.
        if (variant & 4u) != 0u {
            let c = vec3<f32>(abs(q.x + 0.9) - 0.42, q.y - 0.42, abs(q.z) - 0.36);
            o = nearer(o, sd_box(c, vec3<f32>(0.36, 0.42, 0.31)) - 0.02, BT_CASE);
            o = nearer(o, sd_box(q - vec3<f32>(-0.85, 1.12, 0.06), vec3<f32>(0.36, 0.27, 0.4)) - 0.02, BT_CASE);
            let s = vec3<f32>(abs(q.x - 1.55) - 0.38, q.y - 0.4, abs(q.z) - 0.33) / vec3<f32>(0.44, 0.46, 0.36);
            o = nearer(o, (length(s) - 1.0) * 0.34, BT_SACK);
            let t = (q - vec3<f32>(1.5, 0.98, 0.0)) / vec3<f32>(0.48, 0.32, 0.4);
            o = nearer(o, (length(t) - 1.0) * 0.3, BT_SACK);
        }
        return o;
    }
    // Two baskets of the catch, and the net in a heap forward.
    let c = vec3<f32>(abs(q.x + 0.75) - 0.31, q.y - 0.3, q.z + 0.12);
    o = nearer(o, max(length(c.xz) - 0.27 - 0.12 * c.y, abs(c.y) - 0.28), BT_BASKET);
    let h = (q - vec3<f32>(1.2, 0.18, 0.1)) / vec3<f32>(0.62, 0.42, 0.55);
    o = nearer(o, (length(h) - 1.0) * 0.4, BT_HEAP);
    if (variant & 1u) != 0u {
        // At anchor: its rope runs down from the bow.
        o = nearer(o, boat_rod(q, vec3<f32>(3.95, 1.0, 0.0), vec3<f32>(6.4, -0.3, 0.2), max(0.03, px * 0.32)), BT_ROPE);
    }
    return o;
}

// How far the cloth stands out ahead of the yard: `v` 0 at its foot .. 1 at the yard.
fn sail_belly(z: f32, v: f32, up: f32) -> f32 {
    let t = u.focus.w;
    let across = 1.0 - (z / 2.0) * (z / 2.0);
    let draw = 0.62 * sin(3.14159 * clamp(v * 0.86 + 0.1, 0.0, 1.0)) * max(across, 0.0);
    // Half hoisted it flaps; drawing, only its edges stir.
    let slack = mix(0.16, 0.025, smoothstep(0.7, 1.0, up));
    return draw * (0.92 + 0.08 * sin(t * 0.9)) + slack * sin(t * 4.1 + z * 2.3 + v * 3.0) * (1.0 - v);
}

fn boat_sail_sdf(q: vec3<f32>, hoisted: f32, px: f32) -> vec2<f32> {
    let yard = mix(YARD_LOW, YARD_HIGH, hoisted);
    let spar = boat_rod(q, vec3<f32>(0.12, yard, -2.1), vec3<f32>(0.12, yard, 2.1), max(0.06, px * 0.4));
    var o = vec2<f32>(spar, f32(BT_SPAR));
    // What is not set hangs rolled along the yard, fatter in the middle.
    let roll = 0.2 * (1.0 - hoisted) * (1.0 - 0.09 * q.z * q.z) * (1.0 + 0.1 * cos(q.z * 9.0));
    if hoisted < 0.97 {
        o = nearer(o, max(length(q.xy - vec2<f32>(0.14, yard - 0.14)) - max(roll, px * 0.45), abs(q.z) - 1.85) * 0.8, BT_FURLED);
    }
    let drop = yard - SAIL_FOOT;
    let foot = yard - drop * smoothstep(0.0, 0.85, hoisted);
    if hoisted > 0.03 {
        let v = clamp((q.y - foot) / max(yard - foot, 0.05), 0.0, 1.0);
        let wide = mix(2.0, 1.8, v);
        // The foot is cut in a shallow arch.
        let arch = foot + 0.22 * (1.0 - q.z * q.z / 4.0);
        let sheet = abs(q.x - 0.14 - sail_belly(q.z, v, hoisted)) - max(0.03, px * 0.42);
        o = nearer(o, max(max(sheet * 0.66, abs(q.z) - wide), max(arch - q.y, q.y - yard)), BT_CLOTH);
    }
    return o;
}

// The net's corks, on the water in a slow curve, and the keg with a flag that marks its end.
fn boat_net_sdf(q: vec3<f32>, out: f32, px: f32) -> vec2<f32> {
    let t = u.focus.w;
    // Corks keep their places on the rope, which comes in over the side.
    let k = clamp(round((out - q.z) / NET_STEP), 1.0, max(floor((out - 1.4) / NET_STEP), 1.0));
    let z = out - k * NET_STEP;
    let c = vec3<f32>(1.1 * sin(z * 0.2), 0.03 + 0.05 * sin(t * 1.7 + k * 0.9), z);
    var d = length(q - c) - max(0.12, px * 0.5);
    if z < 1.3 {
        d = 1.0;
    }
    var o = vec2<f32>(d * 0.8, f32(BT_CORK));
    let b = q - vec3<f32>(1.1 * sin(out * 0.2), 0.08 + 0.06 * sin(t * 1.4), out);
    o = nearer(o, length(b * vec3<f32>(1.0, 1.25, 1.0)) * 0.8 - max(0.24, px * 0.5), BT_BUOY);
    o = nearer(o, boat_rod(b, vec3<f32>(0.0), vec3<f32>(0.12, 1.45, 0.0), max(0.03, px * 0.36)), BT_SPAR);
    let flap = 0.06 * sin(t * 5.0 + b.x * 7.0);
    o = nearer(o, sd_box(b - vec3<f32>(0.36, 1.25, flap), vec3<f32>(0.26, 0.17, max(0.03, px * 0.36))) * 0.8, BT_FLAG);
    return o;
}

fn boat_sdf(q: vec3<f32>, kind: u32, variant: u32, px: f32) -> vec2<f32> {
    switch kind {
        case BOAT_HULL: { return boat_hull_sdf(q, variant, px); }
        case BOAT_SAIL: { return boat_sail_sdf(q, bitcast<f32>(variant), px); }
        default: { return boat_net_sdf(q, bitcast<f32>(variant), px); }
    }
}

// --- Paint ---------------------------------------------------------------------------------

// The n-th random value (0..1) of a boat.
fn boat_rnd(seed: u32, n: u32) -> f32 {
    return hash2(vec2<i32>(i32(seed & 0xffffu), i32(seed >> 16u)), 760u + n);
}

fn boat_colour(seed: u32) -> u32 {
    var dyes = array<u32, 5>(MAT_MADDER, MAT_WOAD, MAT_WELD, MAT_LINEN, MAT_MOSS);
    return dyes[u32(boat_rnd(seed, 1u) * 4.999)];
}

// Homespun: most sails are tanned with bark, some left pale, a few striped.
fn sail_paint(q: vec3<f32>, seed: u32, px: f32) -> Paint {
    let pick = boat_rnd(seed, 2u);
    var o = Paint(MAT_TILE, 0.3, 0.0);
    if pick > 0.72 {
        // Broad cloths by turns, with the owner's colour.
        let own = boat_colour(seed);
        let stripe = fract(q.z / 1.6 + 0.25) < 0.5;
        o = Paint(select(MAT_LINEN, select(own, MAT_MADDER, own == MAT_LINEN), stripe), 0.4, 0.0);
    } else if pick > 0.45 {
        o = Paint(MAT_LINEN, 0.7, 0.0);
    } else if pick > 0.25 {
        o = Paint(MAT_OCHRE, 0.0, 0.0);
    }
    // A patch or two in other stuff.
    let at = vec2<f32>(q.z - (boat_rnd(seed, 3u) - 0.5) * 2.2, q.y - 2.2 - 1.6 * boat_rnd(seed, 4u));
    if px < 0.14 && max(abs(at.x) - 0.32, abs(at.y) - 0.26) < 0.0 {
        return Paint(o.mat, o.tone - 1.0, 0.0);
    }
    // Seams between the cloths, and a band of reef points.
    if px < 0.1 && abs(fract(q.z / 0.8 + 0.5) - 0.5) * 0.8 < max(0.02, px * 0.5) {
        o.tone -= 0.8;
    }
    if px < 0.1 && abs(q.y - 2.35) < max(0.035, px * 0.5) && fract(q.z / 0.4) < 0.5 {
        o.tone += 0.9;
    }
    return o;
}

fn boat_paint(q: vec3<f32>, n: vec3<f32>, part: u32, kind: u32, seed: u32, px: f32) -> Paint {
    switch part {
        case BT_CLOTH: { return sail_paint(q, seed, px); }
        case BT_FURLED: {
            var o = sail_paint(vec3<f32>(q.x, 0.0, q.z), seed, 1.0);
            // Tied up at every arm's length.
            if px < 0.16 && abs(fract(q.z / 0.62) - 0.5) < 0.09 {
                return Paint(MAT_BARK, -0.6, 0.0);
            }
            o.tone -= 0.2;
            return o;
        }
        case BT_RIM: { return Paint(MAT_THATCH, select(0.1, 0.8, n.y > 0.4), 0.0); }
        case BT_SPAR: { return Paint(MAT_LITTER, 0.5, 0.0); }
        case BT_ROPE: { return Paint(MAT_THATCH, 0.2, 0.0); }
        case BT_BASKET: {
            let rim = abs(length(vec2<f32>(abs(q.x + 0.75) - 0.31, q.z + 0.12)) - 0.3) < max(0.045, px * 0.4);
            if n.y > 0.6 && !rim {
                // Herring, heads and tails.
                let c = floor(q.xz / max(0.09, px));
                return Paint(MAT_STEEL, select(0.6, 1.8, hash2(vec2<i32>(c), 771u) > 0.45), 0.0);
            }
            return Paint(MAT_THATCH, select(-0.7, 0.0, px > 0.1 || fract(q.y / 0.14) < 0.5), 0.0);
        }
        case BT_HEAP: {
            // Meshes in folds, with a cork showing here and there.
            let c = vec2<i32>(floor(q.xz / max(0.13, px)));
            if px < 0.14 && hash2(c, 772u) > 0.86 {
                return Paint(MAT_THATCH, 1.0, 0.0);
            }
            return Paint(MAT_RUSSET, -0.3 + 1.6 * vnoise(vec2<f32>(q.x * 5.0 + q.y * 7.0, q.z * 3.0), 773u), 0.0);
        }
        case BT_SACK: { return Paint(MAT_THATCH, 0.35 + 0.5 * vnoise(q.xz * 6.0, 774u), 0.0); }
        case BT_CASE: {
            // Slats, and a darker edge between one case and the next.
            let gap = px < 0.12 && fract(q.y / 0.21) < 0.18;
            return Paint(MAT_LITTER, select(0.6, -0.7, gap), 0.0);
        }
        case BT_CORK: { return Paint(MAT_THATCH, 0.9, 0.0); }
        case BT_BUOY: { return Paint(select(MAT_LITTER, MAT_BARK, abs(q.y - 0.1) < 0.07), 0.3, 0.0); }
        case BT_FLAG: { return Paint(boat_colour(seed), 0.7, 0.0); }
        case BT_INSIDE: {
            if n.y > 0.7 {
                // Floor boards run fore and aft.
                let gap = px < 0.09 && abs(fract(q.z / 0.3) - 0.5) > 0.44;
                return Paint(MAT_LITTER, select(0.4, -0.8, gap), 0.2);
            }
            // Ribs.
            let rib = px < 0.12 && fract(q.x / 0.62) < 0.2;
            return Paint(MAT_LITTER, select(-0.3, 0.7, rib), 0.2);
        }
        default: {}
    }
    // Planks: tarred, each lapping the one below, the top one painted.
    let l = boat_lines(q.x / BOAT_LONG);
    let up = (q.y - l.y) / (l.x - l.y);
    if up > 0.78 {
        return Paint(boat_colour(seed), 0.2, 0.0);
    }
    let lap = fract(up * 5.1);
    let shade = (hash2(vec2<i32>(i32(floor(up * 5.1)), i32(floor(q.x / 1.7 + floor(up * 5.1) * 0.4))), 774u) - 0.5) * 0.5;
    let line = px < 0.12 && lap > 0.76;
    return Paint(MAT_BARK, -0.2 + shade - select(0.0, 1.0, line), 0.0);
}

// --- The water about it --------------------------------------------------------------------

const BOAT_WAKE_LONG: f32 = 30.0; // astern (true m)
const BOAT_WAKE_WIDE: f32 = 9.0;

// The water by a boat as a shade of the water's ramp, or -1 where it is left as it is. As
// `wake_shade` (ships.wgsl), for something that slips along at a walk: two thin arms, a little
// lace at the bow, a smooth trail; lying still, a ring or two going out from it.
fn boat_wake(ahead: f32, side: f32, run: f32, go: f32, px: f32) -> f32 {
    let n = abs(side);
    let q = vec2<f32>(ahead + run, side);
    let grain = vnoise(q / vec2<f32>(max(0.9, px * 3.0), max(0.35, px * 1.5)), 781u);
    let hull = boat_lines(ahead / BOAT_LONG).z * 0.86;
    let beside = abs(ahead) < BOAT_LONG;
    let back = BOAT_LONG - ahead; // from the stem
    let old = 1.0 - smoothstep(8.0, BOAT_WAKE_LONG, back);
    var level = -1.0;
    if back > 0.0 && go > 0.05 {
        // Feathered arms: short crests, each lying aslant to the way it goes.
        let arm = n - 0.25 - back * 0.3;
        let feather = 0.5 + 0.5 * cos((ahead + run * 0.0 + n * 0.9) * 2.6);
        let band = exp(-arm * arm / (0.12 + back * 0.03)) * old * go;
        if band * (0.55 + 0.6 * feather) + (grain - 0.5) * 0.35 > 0.62 {
            level = 3.0;
        }
        let trail = 1.0 - smoothstep(0.4, 1.0, n / (0.55 + 0.05 * back));
        if ahead < -BOAT_LONG * 0.8 && trail * old * go > 0.25 + grain * 0.6 {
            level = 3.0;
        }
        // White at the stem and along the side.
        let lace = (1.0 - smoothstep(0.0, max(0.3, px * 1.3), n - hull)) * exp(-back / 3.2) * go;
        if lace > 0.25 + grain * 0.4 {
            level = select(4.0, 5.0, lace > 0.75);
        }
        let boil = exp(-max(-BOAT_LONG - ahead, 0.0) / 2.5) * (1.0 - smoothstep(0.2, 0.65, n)) * go;
        if ahead < -BOAT_LONG + 0.4 && boil > 0.3 + grain * 0.6 {
            level = 4.0;
        }
    }
    if go < 0.6 {
        let away = length(vec2<f32>(max(abs(ahead) - BOAT_LONG * 0.72, 0.0), n)) - 0.7;
        let ring = cos(away * 3.4 - u.focus.w * 1.6);
        if away > 0.0 && ring * exp(-away / 1.7) * (1.0 - go / 0.6) + (grain - 0.5) * 0.25 > 0.3 {
            level = 3.0;
        }
    }
    // The dark line where wood meets water.
    if beside && n - hull < max(0.1, px * 0.7) && level < 4.0 {
        level = 0.0;
    }
    return level;
}

// Whether the boat's hull stands between the sun and a place on the water. `sun`: towards it, in
// the boat's frame. Two slices through the hull are enough.
fn boat_shades(q: vec2<f32>, sun: vec3<f32>) -> bool {
    for (var k = 1; k <= 3; k++) {
        let p = q + sun.xz * (0.24 * f32(k)) / max(sun.y, 0.15);
        if abs(p.x) < BOAT_LONG && abs(p.y) < boat_lines(p.x / BOAT_LONG).z {
            return true;
        }
    }
    return false;
}

// The same for the sail, a flat cloth across the mast at `yaw`.
fn sail_shades(q: vec2<f32>, sun: vec3<f32>, yaw: f32, hoisted: f32) -> bool {
    if hoisted < 0.1 {
        return false;
    }
    let at = turn_in(vec3<f32>(q.x - BOAT_MAST_X, 0.0, q.y), yaw);
    let d = turn_in(sun, yaw);
    if abs(d.x) < 0.02 {
        return false;
    }
    let t = (0.35 - at.x) / d.x;
    let y = t * d.y;
    let yard = mix(YARD_LOW, YARD_HIGH, hoisted);
    return t > 0.0 && y > mix(yard, SAIL_FOOT, smoothstep(0.0, 0.85, hoisted)) && y < yard && abs(at.z + t * d.z) < 1.9;
}
