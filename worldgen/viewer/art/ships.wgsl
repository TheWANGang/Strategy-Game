// ART DIRECTION: warships (see art/README.md). Prepended to the forest shader
// (src/cdlod/shaders.rs).
//
// A modern aircraft carrier: hull, angled flight deck, island, aircraft, crew, and the wake it
// leaves. Each part is a signed distance field in its own frame, in true metres: x forward, y up,
// z to starboard. The hull's frame starts at the waterline, the others' at the deck.
//
// A carrier is known by three things, kept at every zoom: the slab of deck wider than the hull,
// the landing strip slanting across it, and the tower at its starboard edge. To scale, all that
// is worth looking at would be tiny, so what stands on the deck is drawn larger than true
// (`part_size`) and the hull stands higher. Lines, aircraft and crew come in as they outgrow a dab.
//
// The engine (ship_fields.wgsl) places the parts, draws their boxes and traces these fields.

// Keep in step with `Kind` in ships.rs.
const SHIP_HULL: u32 = 0u;
const SHIP_ISLAND: u32 = 1u;
const SHIP_JET: u32 = 2u;
const SHIP_DOME: u32 = 3u;
const SHIP_WAKE: u32 = 4u;
const SHIP_HELO: u32 = 5u;
const SHIP_HAWK: u32 = 6u;    // early-warning aircraft, a dish on its back
const SHIP_TRACTOR: u32 = 7u;
const SHIP_CREW: u32 = 8u;
const SHIP_BLAST: u32 = 9u;   // raised blast deflector
const SHIP_BOAT: u32 = 10u;   // a fishing boat under sail (boats.rs); its frame starts at the water

const DECK_Y: f32 = 23.0; // DECK_M in ships.rs
const SHIP_BOW: f32 = 166.0;
const SHIP_STERN: f32 = -166.0;

// Drawn size over true size, against the hull's.
fn part_size(kind: u32) -> f32 {
    switch kind {
        case SHIP_ISLAND: { return 1.4; }
        case SHIP_JET, SHIP_HELO, SHIP_HAWK: { return 1.3; }
        case SHIP_CREW, SHIP_TRACTOR: { return 1.6; }
        case SHIP_DOME: { return 1.5; }
        default: { return 1.0; }
    }
}

// What a hit belongs to.
const SP_BODY: u32 = 0u;
const SP_DECK: u32 = 1u;
const SP_MAST: u32 = 2u;
const SP_GLASS: u32 = 3u;
const SP_WHITE: u32 = 4u;
const SP_FIN: u32 = 5u;
const SP_ROOF: u32 = 6u;
const SP_DARK: u32 = 7u;
const SP_BAY: u32 = 8u;
const SP_SAIL: u32 = 9u;

struct ShipBox {
    lo: vec3<f32>,
    hi: vec3<f32>,
}

fn ship_box(kind: u32, px: f32) -> ShipBox {
    let g = vec3<f32>(px * 0.6);
    switch kind {
        case SHIP_HULL: { return ShipBox(vec3<f32>(-168.0, -3.0, -45.0), vec3<f32>(168.0, DECK_Y + 0.1, 46.0)); }
        case SHIP_ISLAND: { return ShipBox(vec3<f32>(-15.5, -0.2, -7.0) - g, vec3<f32>(15.5, 47.0, 6.6) + g); }
        case SHIP_JET: { return ShipBox(vec3<f32>(-9.4, 0.0, -7.0) - g, vec3<f32>(9.4, 5.4, 7.0) + g); }
        case SHIP_HELO: { return ShipBox(vec3<f32>(-10.0, 0.0, -7.6) - g, vec3<f32>(8.0, 5.2, 7.6) + g); }
        case SHIP_HAWK: { return ShipBox(vec3<f32>(-9.6, 0.0, -4.6) - g, vec3<f32>(8.6, 6.4, 4.6) + g); }
        case SHIP_TRACTOR: { return ShipBox(vec3<f32>(-1.8, 0.0, -1.1) - g, vec3<f32>(1.8, 1.9, 1.1) + g); }
        case SHIP_CREW: { return ShipBox(vec3<f32>(-0.45, 0.0, -0.45) - g, vec3<f32>(0.45, 2.0, 0.45) + g); }
        case SHIP_BLAST: { return ShipBox(vec3<f32>(-3.0, 0.0, -7.0) - g, vec3<f32>(3.0, 5.4, 7.0) + g); }
        case SHIP_BOAT: { return ShipBox(vec3<f32>(-17.4, -1.5, -5.4) - g, vec3<f32>(17.4, 22.2, 5.4) + g); }
        default: { return ShipBox(vec3<f32>(-1.8, -3.0, -1.8) - g, vec3<f32>(1.8, 4.4, 1.8) + g); }
    }
}

// --- Hull and deck -------------------------------------------------------------------------

const DECK_N: i32 = 13;
// The flight deck's outline: x forward, z to starboard.
const DECK_PLAN: array<vec2<f32>, 13> = array<vec2<f32>, 13>(
    vec2<f32>(166.0, -14.0), vec2<f32>(166.0, 14.0), vec2<f32>(98.0, 23.0), vec2<f32>(76.0, 36.0),
    vec2<f32>(-106.0, 36.0), vec2<f32>(-122.0, 29.0), vec2<f32>(-166.0, 22.0), vec2<f32>(-166.0, -21.0),
    vec2<f32>(-138.0, -27.0), vec2<f32>(-78.0, -42.0), vec2<f32>(60.0, -43.0), vec2<f32>(66.0, -21.0),
    vec2<f32>(98.0, -19.0),
);

// Aircraft lifts hang outside the deck's edge: middle x and z, and how far below deck it stands.
const LIFT_HALF: vec2<f32> = vec2<f32>(10.0, 5.0);
fn lift_at(k: i32) -> vec3<f32> {
    switch k {
        case 0: { return vec3<f32>(58.0, 40.0, 0.0); }
        case 1: { return vec3<f32>(6.0, 40.0, 11.5); }
        case 2: { return vec3<f32>(-90.0, 40.0, 0.0); }
        default: { return vec3<f32>(-104.0, -39.0, 0.0); }
    }
}

// Exact distance to the outline.
fn deck_plan(p: vec2<f32>) -> f32 {
    var plan = DECK_PLAN;
    var d = 1e9;
    var s = 1.0;
    var j = DECK_N - 1;
    for (var i = 0; i < DECK_N; i++) {
        let e = plan[j] - plan[i];
        let w = p - plan[i];
        let b = w - e * clamp(dot(w, e) / dot(e, e), 0.0, 1.0);
        d = min(d, dot(b, b));
        let c = vec3<bool>(p.y >= plan[i].y, plan[j].y > p.y, e.x * w.y > e.y * w.x);
        if all(c) || !any(c) {
            s = -s;
        }
        j = i;
    }
    return s * sqrt(d);
}

// The hull's half width: a fine entry at the waterline, flaring up to carry the deck.
fn hull_half(x: f32, y: f32) -> f32 {
    let up = clamp(y / 20.0, 0.0, 1.0);
    let bow = clamp((x - 20.0) / (132.0 + y * 0.64), 0.0, 1.0);
    let aft = clamp((-x - 105.0) / 61.0, 0.0, 1.0);
    let water = 21.0 * (1.0 - pow(bow, 2.2)) * (1.0 - 0.22 * aft * aft);
    let deck = 21.0 * (1.0 - 0.38 * pow(bow, 4.0));
    return mix(water, deck, up * up);
}

fn hull_sdf(q: vec3<f32>, px: f32) -> vec2<f32> {
    let ends = max(q.x - 152.0 - clamp(q.y, 0.0, 21.0) * 0.64, SHIP_STERN + 2.0 - q.x);
    let hull = max(max((abs(q.z) - hull_half(q.x, q.y)) * 0.75, ends * 0.8), max(q.y - 21.0, -3.0 - q.y));
    let plan = deck_plan(q.xz);
    // The sponsons that brace the overhang: a wall under the edge, then drawn in steeply.
    let drop = max(13.5 - q.y, 0.0);
    var side = max((plan + 2.6 + drop * 2.4) * 0.38, max(q.y - 21.0, 5.0 - q.y));
    side = min(side, hull);
    // Hangar bays open behind the lifts.
    var bay = 1e9;
    for (var k = 0; k < 4; k++) {
        let l = lift_at(k);
        let c = vec3<f32>(l.x, 15.4, l.y - sign(l.y) * 6.5);
        bay = min(bay, sd_box(q - c, vec3<f32>(9.0, 4.6, 4.5)));
    }
    var o = vec2<f32>(max(side, -bay), select(f32(SP_BODY), f32(SP_BAY), bay < 0.12));
    // The deck itself, and the gallery below its edge standing a little proud.
    let slab = max(max(plan, q.y - DECK_Y), 21.4 - q.y);
    o = nearer(o, slab, SP_DECK);
    let walk = max(plan - 1.5, abs(q.y - 20.2) - clamp(px * 0.4, 0.45, 1.4));
    o = nearer(o, max(max(walk, SHIP_STERN - q.x), -bay), SP_ROOF);
    // Lifts, one down at the hangar.
    for (var k = 0; k < 4; k++) {
        let l = lift_at(k);
        let d = sd_box(q - vec3<f32>(l.x, DECK_Y - 0.9 - l.z, l.y), vec3<f32>(LIFT_HALF.x, 0.9, LIFT_HALF.y));
        o = nearer(o, d, SP_DECK);
    }
    return o;
}

// --- Island --------------------------------------------------------------------------------

// Square tower tapering upward: half widths at its foot, taper per metre.
fn tower_sdf(p: vec3<f32>, half: vec2<f32>, lean: f32, y0: f32, y1: f32) -> f32 {
    let s = (p.y - y0) * lean;
    return max(max(abs(p.x) - half.x + s, abs(p.z) - half.y + s) * 0.96, max(y0 - p.y, p.y - y1));
}

fn island_sdf(q: vec3<f32>, px: f32) -> vec2<f32> {
    // Main block, its corners cut, and a lower one aft.
    let m = q - vec3<f32>(2.5, 0.0, 0.0);
    let cut = (abs(m.x) + abs(m.z) - 13.4) * 0.7071;
    var o = vec2<f32>(max(sd_box(m - vec3<f32>(0.0, 6.0, 0.0), vec3<f32>(10.5, 6.5, 4.3)), cut), f32(SP_BODY));
    o = nearer(o, sd_box(q - vec3<f32>(-10.5, 4.4, 0.2), vec3<f32>(4.0, 4.6, 3.6)), SP_BODY);
    // Bridges: each wider than the last, dark roofs between, windows right round (paint).
    o = nearer(o, max(sd_box(q - vec3<f32>(4.0, 14.2, -0.5), vec3<f32>(8.6, 1.7, 5.4)), (abs(q.x - 4.0) + abs(q.z + 0.5) - 11.6) * 0.7071), SP_BODY);
    o = nearer(o, max(sd_box(q - vec3<f32>(4.8, 18.4, -0.4), vec3<f32>(6.8, 1.6, 4.6)), (abs(q.x - 4.8) + abs(q.z + 0.4) - 9.2) * 0.7071), SP_BODY);
    let lip = max(0.28, px * 0.36);
    o = nearer(o, sd_box(q - vec3<f32>(1.6, 12.5, -0.3), vec3<f32>(11.6, lip, 5.4)), SP_ROOF);
    o = nearer(o, sd_box(q - vec3<f32>(3.6, 16.4, -0.4), vec3<f32>(9.0, lip, 5.6)), SP_ROOF);
    o = nearer(o, sd_box(q - vec3<f32>(4.4, 20.3, -0.3), vec3<f32>(7.0, lip, 4.7)), SP_ROOF);
    o = nearer(o, sd_box(q - vec3<f32>(-10.5, 9.1, 0.2), vec3<f32>(4.4, lip, 4.0)), SP_ROOF);
    // Air boss's perch, out over the deck.
    o = nearer(o, sd_box(q - vec3<f32>(-6.0, 14.4, -4.0), vec3<f32>(2.6, 1.6, 2.4)), SP_BODY);
    // Radar tower with flat arrays in its faces (paint), and the mast on it.
    let t = q - vec3<f32>(-3.4, 0.0, 0.2);
    o = nearer(o, tower_sdf(t, vec2<f32>(4.6, 3.8), 0.13, 12.0, 28.0), SP_BODY);
    let thick = max(0.45, px * 0.42);
    o = nearer(o, tower_sdf(t, vec2<f32>(1.5, 1.5) + thick * 0.2, 0.07, 28.0, 41.0), SP_MAST);
    o = nearer(o, sd_post(t - vec3<f32>(0.0, 43.0, 0.0), max(0.3, px * 0.4), 3.2), SP_MAST);
    let yard = max(0.28, px * 0.38);
    o = nearer(o, sd_box(t - vec3<f32>(0.0, 32.0, 0.0), vec3<f32>(1.9, yard, 6.0)), SP_MAST);
    o = nearer(o, sd_box(t - vec3<f32>(0.0, 36.5, 0.0), vec3<f32>(yard, yard, 4.2)), SP_MAST);
    o = nearer(o, sd_post(t - vec3<f32>(0.0, 41.4, 0.0), max(1.0, px * 0.5), 0.6), SP_WHITE);
    // A search radar turning on the bridge roof.
    let r = turn_in(q - vec3<f32>(7.0, 23.6, 0.0), u.focus.w * 0.9);
    o = nearer(o, sd_post(q - vec3<f32>(7.0, 21.6, 0.0), max(0.5, px * 0.4), 1.4), SP_MAST);
    o = nearer(o, sd_box(r, vec3<f32>(max(0.3, px * 0.4), 1.15, 3.6)), SP_DARK);
    // Radomes.
    o = nearer(o, length(q - vec3<f32>(-11.0, 11.4, 0.2)) - 2.5, SP_WHITE);
    o = nearer(o, length(q - vec3<f32>(1.6, 21.8, -3.0)) - 1.3, SP_WHITE);
    o = nearer(o, length(q - vec3<f32>(1.6, 21.8, 2.8)) - 1.3, SP_WHITE);
    return o;
}

// --- Aircraft and what works on them ---------------------------------------------------------

// A twin-tailed strike fighter, 18 m long; `folded`: wingtips up, as parked.
fn jet_sdf(q: vec3<f32>, folded: bool, px: f32) -> vec2<f32> {
    let z = abs(q.z);
    let thin = max(0.16, px * 0.42);
    // Fuselage: a long nose filling out to two engines side by side.
    let fill = smoothstep(9.2, 2.0, q.x);
    let body = max((length(vec2<f32>(q.y - 2.0, q.z)) - mix(0.15, 1.15, fill)) * 0.9, abs(q.x) - 9.1);
    var o = vec2<f32>(body, select(f32(SP_BODY), f32(SP_DARK), q.x > 7.1 || q.x < -8.3));
    o = nearer(o, sd_box(q - vec3<f32>(-2.8, 1.8, 0.0), vec3<f32>(5.2, 0.7, 1.55)) - 0.15, SP_BODY);
    // Wings, swept in front, straight behind, with a strake running up to the cockpit.
    let span = select(6.7, 4.2, folded);
    let chord = max((q.x + (z - 1.0) * 0.62 - 1.8) * 0.85, -4.4 - q.x);
    let strake = max((q.x + (z - 1.0) * 5.0 - 5.0) * 0.196, -q.x);
    o = nearer(o, max(max(min(chord, strake), abs(q.y - 2.2) - thin), z - span), SP_BODY);
    if folded {
        let tip = max((q.x + 1.9 + (q.y - 2.2) * 0.62) * 0.85, -4.4 - q.x);
        o = nearer(o, max(max(tip, abs(z - 4.2) - thin), max(q.y - 4.6, 2.2 - q.y)), SP_BODY);
    }
    // Tailplanes, and two fins leaning out.
    o = nearer(o, max(max((q.x + 5.4 + z * 0.6) * 0.85, -8.8 - q.x), max(abs(q.y - 1.9) - thin, z - 3.6)), SP_BODY);
    let up = q.y - 2.4;
    let fin = max(max((q.x + 3.9 + up * 0.7) * 0.8, -7.4 - q.x), max(abs(z - 1.3 - up * 0.36) * 0.94 - thin, max(q.y - 5.2, -up)));
    o = nearer(o, fin, SP_FIN);
    o = nearer(o, (length((q - vec3<f32>(4.4, 2.8, 0.0)) / vec3<f32>(2.3, 0.95, 0.8)) - 1.0) * 0.75, SP_GLASS);
    return o;
}

// Early-warning aircraft: twin propellers, wings folded back along the body, a dish on top.
fn hawk_sdf(q: vec3<f32>, px: f32) -> vec2<f32> {
    let z = abs(q.z);
    let thin = max(0.18, px * 0.42);
    let fill = 1.0 - smoothstep(5.5, 8.6, q.x) * 0.75 - smoothstep(-3.0, -8.5, q.x) * 0.7;
    var o = vec2<f32>(max((length(vec2<f32>(q.y - 2.2, q.z)) - 1.35 * fill) * 0.85, abs(q.x) - 8.5), f32(SP_BODY));
    o = nearer(o, sd_box(q - vec3<f32>(1.6, 3.2, 0.0), vec3<f32>(1.5, thin, 3.2)), SP_BODY);
    o = nearer(o, max(length(vec2<f32>(q.y - 2.7, z - 3.1)) - 0.65, abs(q.x - 1.8) - 2.6), SP_DARK);
    o = nearer(o, sd_box(vec3<f32>(q.x + 3.6, q.y - 3.1, z - 2.5), vec3<f32>(4.2, 0.95, thin)), SP_BODY);
    o = nearer(o, sd_box(q - vec3<f32>(-7.9, 2.9, 0.0), vec3<f32>(0.9, thin, 3.8)), SP_BODY);
    o = nearer(o, sd_box(vec3<f32>(q.x + 8.0, q.y - 3.1, z - 3.7), vec3<f32>(1.0, 1.1, thin)), SP_FIN);
    o = nearer(o, sd_post(q - vec3<f32>(-1.6, 4.4, 0.0), 0.6, 0.9), SP_BODY);
    o = nearer(o, sd_post(q - vec3<f32>(-1.6, 5.6, 0.0), 3.7, max(0.38, px * 0.45)), SP_WHITE);
    o = nearer(o, sd_box(q - vec3<f32>(6.4, 3.0, 0.0), vec3<f32>(0.8, 0.45, 0.8)), SP_GLASS);
    return o;
}

fn helo_sdf(q: vec3<f32>, px: f32) -> vec2<f32> {
    let thin = max(0.12, px * 0.4);
    var o = vec2<f32>((length((q - vec3<f32>(1.4, 1.9, 0.0)) / vec3<f32>(4.6, 1.35, 1.35)) - 1.0) * 1.2, f32(SP_BODY));
    o = nearer(o, sd_box(q - vec3<f32>(-5.2, 2.3, 0.0), vec3<f32>(4.0, 0.42, 0.38)), SP_BODY);
    o = nearer(o, sd_box(q - vec3<f32>(-9.0, 3.2, 0.0), vec3<f32>(0.7, 1.3, thin)), SP_FIN);
    o = nearer(o, sd_box(q - vec3<f32>(0.4, 3.3, 0.0), vec3<f32>(1.8, 0.5, 0.7)), SP_DARK);
    let a = abs(q.x - 0.4 - q.z) * 0.7071;
    let b = abs(q.x - 0.4 + q.z) * 0.7071;
    let blades = max(max(min(a, b) - max(0.28, px * 0.4), abs(q.y - 4.3) - thin), length(q.xz - vec2<f32>(0.4, 0.0)) - 7.4);
    o = nearer(o, blades, SP_DARK);
    o = nearer(o, sd_box(q - vec3<f32>(4.6, 2.2, 0.0), vec3<f32>(0.9, 0.5, 0.95)), SP_GLASS);
    return o;
}

fn tractor_sdf(q: vec3<f32>) -> vec2<f32> {
    let o = vec2<f32>(sd_box(q - vec3<f32>(0.0, 0.8, 0.0), vec3<f32>(1.7, 0.5, 1.0)), f32(SP_BODY));
    return nearer(o, sd_box(q - vec3<f32>(-0.5, 1.5, 0.0), vec3<f32>(0.6, 0.35, 0.6)), SP_DARK);
}

fn crew_sdf(q: vec3<f32>, px: f32) -> vec2<f32> {
    let r = max(0.28, px * 0.4);
    let o = vec2<f32>(length(q - vec3<f32>(0.0, clamp(q.y, 0.3, 1.2), 0.0)) - r, f32(SP_BODY));
    return nearer(o, length(q - vec3<f32>(0.0, 1.65, 0.0)) - r * 0.95, SP_WHITE);
}

// A gun's or radar's white dome at the deck edge.
fn dome_sdf(q: vec3<f32>, px: f32) -> vec2<f32> {
    let r = max(1.0, px * 0.45);
    let o = vec2<f32>(max(max(abs(q.x), abs(q.z)) - 1.5, abs(q.y + 1.2) - 1.5), f32(SP_BODY));
    return nearer(o, max(length(q - vec3<f32>(0.0, clamp(q.y, 0.6, 2.4), 0.0)) - r, -q.y), SP_WHITE);
}

// --- Fishing boat --------------------------------------------------------------------------

// PLACEHOLDER: the sailing barge of the canals branch (`barge_sdf` and `boat_paint` in its
// art/canal.wgsl), until fishing boats have a look of their own.
const FISHING_LONG: f32 = 17.0; // half the hull's length, and its width
const FISHING_WIDE: f32 = 4.0;

// Flat and broad, a tan mainsail spread by its sprit, a small foresail.
fn fishing_boat_sdf(q: vec3<f32>, px: f32) -> vec2<f32> {
    let hl = FISHING_LONG;
    let bow = clamp((q.x - (hl - 5.0)) / 5.0, 0.0, 1.0);
    let stern = clamp((-q.x - (hl - 2.6)) / 2.6, 0.0, 1.0);
    let w = FISHING_WIDE * sqrt(max(1.0 - bow * bow, 0.0)) * sqrt(max(1.0 - 0.75 * stern * stern, 0.0));
    let sheer = 1.7 + 0.9 * pow(abs(q.x) / hl, 3.0);
    // Closed at both ends and below, so that no ray slips through the drawn-in stem.
    let ends = max(abs(q.x) - hl, -1.5 - q.y);
    var o = vec2<f32>(max(max(abs(q.z) - w, q.y - sheer) * 0.8, ends), f32(SP_BODY));
    o = nearer(o, sd_box(q - vec3<f32>(-hl * 0.12, 2.0, 0.0), vec3<f32>(hl * 0.3, 0.6, FISHING_WIDE * 0.6)), SP_DECK);
    o = nearer(o, sd_box(q - vec3<f32>(-hl * 0.7, 2.2, 0.0), vec3<f32>(hl * 0.12, 0.8, FISHING_WIDE * 0.5)), SP_ROOF);
    let mast_x = hl * 0.36;
    let t = max(0.24, px * 0.42);
    o = nearer(o, sd_post(q - vec3<f32>(mast_x, 11.5, 0.0), t, 10.5), SP_MAST);
    // Mainsail: from the mast aft, its peak held high by the sprit; the wind bellies it.
    let a = (mast_x - q.x) / (hl * 0.95);
    let v = (q.y - 4.0) / 15.0;
    let belly = 2.6 * sin(clamp(a, 0.0, 1.0) * 2.6) * (1.0 - 0.5 * clamp(v, 0.0, 1.0)) + a * 2.2;
    let head = 11.5 + 5.5 * a;
    let leaf = max(
        abs(q.z - belly) - max(0.14, px * 0.4),
        max(max(-a, a - 0.92 + 0.22 * v) * hl * 0.95, max(3.6 + 0.8 * a - q.y, q.y - head)),
    );
    o = nearer(o, leaf * 0.62, SP_SAIL);
    let f = (q.x - mast_x) / (hl * 0.55);
    let fore = max(
        abs(q.z - 1.5 * sin(clamp(f, 0.0, 1.0) * 3.1)) - max(0.12, px * 0.4),
        max(-f * hl * 0.5 + 0.3, max(3.2 - q.y, (q.y - 14.5 + 11.5 * f) * 0.7)),
    );
    return nearer(o, fore * 0.62, SP_SAIL);
}

// x: distance, y: part.
fn ship_sdf(q: vec3<f32>, kind: u32, variant: u32, px: f32) -> vec2<f32> {
    switch kind {
        case SHIP_HULL: { return hull_sdf(q, px); }
        case SHIP_ISLAND: { return island_sdf(q, px); }
        case SHIP_JET: { return jet_sdf(q, variant == 1u, px); }
        case SHIP_HELO: { return helo_sdf(q, px); }
        case SHIP_HAWK: { return hawk_sdf(q, px); }
        case SHIP_TRACTOR: { return tractor_sdf(q); }
        case SHIP_CREW: { return crew_sdf(q, px); }
        case SHIP_BOAT: { return fishing_boat_sdf(q, px); }
        case SHIP_BLAST: {
            // A plate leaning back from the jet in front of it.
            let p = vec2<f32>(q.x * 0.819 + (q.y - 2.5) * 0.574, (q.y - 2.5) * 0.819 - q.x * 0.574);
            return vec2<f32>(sd_box(vec3<f32>(p, q.z), vec3<f32>(max(0.25, px * 0.4), 2.9, 6.5)), 0.0);
        }
        default: { return dome_sdf(q, px); }
    }
}

// --- Paint ---------------------------------------------------------------------------------

// Digits as 3 x 5 cells, a row to three bits, top row highest.
const DIGITS: array<u32, 10> = array<u32, 10>(31599u, 11415u, 29671u, 29647u, 23497u, 31183u, 31215u, 29257u, 31727u, 31695u);

// Whether `p` (0..1 across, 0..1 down) is on a stroke of the two-figure `number`.
fn on_number(p: vec2<f32>, number: u32) -> bool {
    if any(p < vec2<f32>(0.0)) || any(p >= vec2<f32>(1.0)) {
        return false;
    }
    let c = vec2<u32>(p * vec2<f32>(7.0, 5.0));
    if c.x == 3u {
        return false;
    }
    var digits = DIGITS;
    let n = digits[select(number % 10u, (number / 10u) % 10u, c.x < 3u)];
    return ((n >> (14u - c.y * 3u - (c.x % 4u))) & 1u) == 1u;
}

fn on_line(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, w: f32) -> bool {
    let e = b - a;
    return length(p - a - e * clamp(dot(p - a, e) / dot(e, e), 0.0, 1.0)) < w;
}

// The flight deck from above. Three greys tell its uses apart: the strip where they land is
// darkest, the launching and working deck lies between, lifts are pale.
fn deck_paint(p: vec2<f32>, number: u32, px: f32) -> Paint {
    let white = Paint(MAT_LINEN, 0.9, 0.0);
    let w = max(0.45, px * 0.5);
    for (var k = 0; k < 4; k++) {
        let l = lift_at(k);
        let d = sd_box2(p - l.xy, LIFT_HALF);
        if d < 0.3 {
            if d > -max(0.8, px * 0.7) && px < 3.0 {
                let bar = fract((p.x + p.y) / max(3.0, px * 4.0)) < 0.5;
                return Paint(select(MAT_IRON, MAT_WELD, bar), 0.3, 0.0);
            }
            return Paint(MAT_DECK, 1.3, 0.0);
        }
    }
    // A pale coaming picks out the deck's edge.
    let edge = deck_plan(p);
    if edge > -max(0.7, px * 0.8) {
        return Paint(MAT_HAZE, 0.9, 0.0);
    }
    // The landing strip's frame: s along it from the stern, n to starboard of its middle.
    let dir = vec2<f32>(0.9877, -0.1564);
    let r = p - vec2<f32>(-166.0, 4.0);
    let s = dot(r, dir);
    let n = dot(r, vec2<f32>(-dir.y, dir.x));
    let on_strip = abs(n) < 11.5;
    if abs(abs(n) - 11.5) < w * 1.2 {
        return white;
    }
    if px < 5.0 {
        if abs(n) < w * 1.2 && fract(s / 16.0) < 0.6 {
            return Paint(MAT_WELD, 1.2, 0.0);
        }
        // Threshold bars at the round-down.
        if s > 5.0 && s < 17.0 && on_strip && fract(n / 3.6 + 0.25) < 0.5 && abs(n) > 1.6 && px < 1.8 {
            return white;
        }
        if on_number((vec2<f32>(p.y, -p.x) - vec2<f32>(-9.0, -155.0)) / vec2<f32>(18.0, 19.0), number) {
            return white;
        }
    }
    if px < 1.8 {
        // Arresting wires; the foul line; catapult tracks, each in a scorched lane.
        let wire = abs(fract((s - 52.0) / 13.0 + 0.5) - 0.5) * 13.0;
        if s > 46.0 && s < 97.0 && abs(n) < 14.0 && wire < max(0.14, px * 0.5) {
            return Paint(MAT_STEEL, 0.9, 0.0);
        }
        if abs(n - 15.0) < w {
            return Paint(select(MAT_CRIMSON, MAT_LINEN, fract(s / 7.0) < 0.5), 0.9, 0.0);
        }
        let track = max(0.35, px * 0.5);
        if on_line(p, vec2<f32>(66.0, 13.0), vec2<f32>(161.0, 9.0), track)
            || on_line(p, vec2<f32>(66.0, -8.0), vec2<f32>(161.0, -5.0), track)
            || (s > 138.0 && s < 230.0 && (abs(n + 5.0) < track || abs(n - 6.0) < track)) {
            return Paint(MAT_STEEL, 0.3, 0.0);
        }
        if (s > 130.0 && s < 133.0 && (abs(n + 5.0) < 5.0 || abs(n - 6.0) < 5.0))
            || (abs(p.x - 49.0) < 1.8 && abs(p.y - 13.0) < 6.0)
        {
            return Paint(MAT_STEEL, -1.0, 0.0); // blast deflectors, lying flat
        }
    }
    let lane = on_line(p, vec2<f32>(56.0, 13.0), vec2<f32>(163.0, 9.0), 3.0) || on_line(p, vec2<f32>(56.0, -8.0), vec2<f32>(163.0, -5.0), 3.0);
    // Wear runs the way aircraft roll, in long streaks.
    let along = select(p, vec2<f32>(s, n), on_strip);
    let streak = vnoise(along / vec2<f32>(48.0, max(2.2, px * 1.5)), 301u) - 0.5;
    let rubber = (1.0 - smoothstep(2.0, 8.0, abs(n))) * smoothstep(40.0, 70.0, s) * (1.0 - smoothstep(110.0, 165.0, s));
    var tone = select(0.55, -0.35, on_strip) + streak * 0.7 - rubber * 0.9;
    if lane {
        tone -= 0.8;
    }
    // Plates of non-skid laid side by side.
    if px < 0.5 && !on_strip && (abs(fract(p.x / 15.0) - 0.5) > 0.5 - 0.012 || abs(fract(p.y / 12.0) - 0.5) > 0.5 - 0.015) {
        tone -= 0.9;
    }
    return Paint(MAT_DECK, tone, 0.0);
}

fn hull_paint(q: vec3<f32>, n: vec3<f32>, part: u32, number: u32, px: f32) -> Paint {
    if part == SP_DECK {
        if n.y > 0.6 {
            return deck_paint(q.xz, number, px);
        }
        return Paint(MAT_HAZE, 0.7, 0.0);
    }
    if part == SP_ROOF {
        // The gallery: life rafts in white canisters along it, in groups.
        let s = select(q.x, q.z, abs(n.x) > 0.7);
        if n.y < 0.6 && px < 0.9 && fract(s / 34.0) < 0.62 && fract(s / 2.6) < 0.62 {
            return Paint(MAT_LINEN, 0.6, 0.0);
        }
        return Paint(MAT_HAZE, select(-0.3, 0.3, n.y > 0.6), 0.0);
    }
    if part == SP_BAY {
        // Lamplight in the hangar, brightest on its back wall.
        if n.y > 0.6 {
            return Paint(MAT_DECK, 1.2, 0.0);
        }
        return Paint(MAT_WELD, select(-0.4, 0.8, abs(n.z) > 0.6 && fract(q.x / 6.0) > 0.12), 0.0);
    }
    if q.y < max(1.6, px * 0.7) {
        return Paint(MAT_IRON, 0.4, 0.0); // boot topping
    }
    // The number again on each bow, and stern lettering's plate.
    if abs(n.z) > 0.3 && px < 1.2 {
        let at = vec2<f32>((q.x * sign(q.z) - select(-136.0, 118.0, q.z > 0.0)) / 18.0, (18.0 - q.y) / 8.5);
        if q.x > 100.0 && on_number(at, number) {
            return Paint(MAT_LINEN, 0.6, 0.0);
        }
    }
    // Strakes: long plates lapped along the hull, a dark row of openings above.
    if px < 0.8 && abs(q.y - 16.6) < 0.6 && fract(q.x / 11.0) < 0.35 && abs(n.x) < 0.6 {
        return Paint(MAT_IRON, 0.2, 0.0);
    }
    let row = i32(floor(q.y / 4.5));
    let plate = hash2(vec2<i32>(i32(floor(q.x / 26.0 + f32(row) * 0.37)), row), 302u);
    let rust = select(0.0, 0.35, px < 0.8 && vnoise(vec2<f32>(q.x / 2.0, q.y / 14.0), 305u) > 0.78);
    return Paint(MAT_HAZE, 0.35 + (plate - 0.5) * 0.5 - rust, 0.0);
}

fn island_paint(q: vec3<f32>, n: vec3<f32>, part: u32, number: u32, px: f32) -> Paint {
    switch part {
        case SP_WHITE: { return Paint(MAT_STEEL, 1.3, 0.0); }
        case SP_MAST: { return Paint(MAT_STEEL, -0.9, 0.0); }
        case SP_DARK: { return Paint(MAT_IRON, 0.8, 0.0); }
        case SP_ROOF: { return Paint(select(MAT_HAZE, MAT_DECK, n.y > 0.6), select(-0.7, 0.4, n.y > 0.6), 0.0); }
        default: {}
    }
    if n.y < 0.5 {
        let w = max(0.62, px * 0.5);
        let bridge = q.x > -9.0 && (abs(q.y - 14.7) < w || (q.x > -2.2 && abs(q.y - 18.9) < w));
        if bridge && px < 2.4 {
            // Windows, sky in the upper panes.
            let mullion = px < 0.45 && fract((q.x + q.z) / 1.8) > 0.84;
            if mullion {
                return Paint(MAT_HAZE, 0.3, 0.0);
            }
            return Paint(select(MAT_IRON, MAT_WOAD, px < 0.5 && q.y - select(14.7, 18.9, q.y > 17.0) > 0.2), 0.6, 0.0);
        }
        // Flat radar arrays: dark eight-sided plates high on the tower.
        let f = vec2<f32>(select(q.x + 3.4, q.z - 0.2, abs(n.x) > 0.7), q.y - 24.4);
        if q.y > 21.0 && max(max(abs(f.x), abs(f.y)), (abs(f.x) + abs(f.y)) * 0.75) < 2.1 {
            return Paint(MAT_IRON, 0.7, 0.0);
        }
        if abs(n.z) > 0.7 {
            // Forward is to the right seen from starboard, to the left from port.
            let at = vec2<f32>((q.x - 3.0) * sign(n.z) + 5.2, 10.6 - q.y) / vec2<f32>(10.4, 7.6);
            if px < 1.8 && on_number(at, number) {
                return Paint(MAT_LINEN, 1.1, 0.0);
            }
        }
        // Doors and lockers along the foot.
        if px < 0.5 && q.y < 2.2 && fract(q.x / 4.4) < 0.25 {
            return Paint(MAT_STEEL, -0.8, 0.0);
        }
    }
    return Paint(MAT_HAZE, 0.7, 0.0);
}

// Deck crew wear their job's colour.
fn shirt(seed: u32) -> u32 {
    switch seed % 6u {
        case 0u, 1u: { return MAT_WELD; }  // directors
        case 2u: { return MAT_ENGINE; }    // catapults and wires
        case 3u: { return MAT_CRIMSON; }   // ordnance
        case 4u: { return MAT_WOAD; }      // handlers
        default: { return MAT_LINEN; }     // safety
    }
}

fn aircraft_paint(q: vec3<f32>, n: vec3<f32>, part: u32, kind: u32, seed: u32, px: f32) -> Paint {
    switch part {
        case SP_GLASS: { return Paint(MAT_WOAD, select(-1.6, 0.4, n.y > 0.8 && px < 0.4), 0.0); }
        case SP_DARK: { return Paint(MAT_STEEL, -1.3, 0.0); }
        case SP_WHITE: { return Paint(MAT_STEEL, 0.9, 0.0); }
        case SP_FIN: {
            // Squadrons stand together, each with its own colour.
            var coat = array<u32, 4>(MAT_IRON, MAT_CRIMSON, MAT_WOAD, MAT_WELD);
            return Paint(coat[seed % 4u], 0.8, 0.0);
        }
        default: {}
    }
    if kind == SHIP_HELO {
        return Paint(MAT_HAZE, -0.4, 0.0);
    }
    if kind == SHIP_JET && px < 0.4 && n.y > 0.7 && abs(q.z) < 1.0 && q.x < 1.5 && q.x > -7.5 {
        return Paint(MAT_HAZE, 0.2, 0.0); // a darker spine
    }
    return Paint(MAT_HAZE, 1.1, 0.0);
}

fn fishing_boat_paint(q: vec3<f32>, part: u32, seed: u32, px: f32) -> Paint {
    let own = hash2(vec2<i32>(i32(seed & 0xffffu), 5), 305u);
    let trim = select(MAT_CRIMSON, MAT_WOAD, own > 0.5);
    switch part {
        case SP_BODY: {
            // Tarred below, a painted strake along the gunwale and a bright stem.
            if q.y > 1.15 {
                return Paint(select(trim, MAT_THATCH, q.x > FISHING_LONG * 0.8), 0.8, 0.0);
            }
            let plank = hash2(vec2<i32>(i32(floor(q.x / max(1.6, px))), i32(floor(q.y / max(0.45, px)))), 306u);
            return Paint(MAT_BARK, -0.9 + (plank - 0.5) * 0.6, 0.1);
        }
        case SP_ROOF: { return Paint(MAT_THATCH, 0.7, 0.0); }
        case SP_SAIL: {
            // Cloth dressed with ochre and oil: seams from head to foot.
            let seam = fract(q.x / 1.9) * 1.9 < max(0.2, px * 0.7);
            let old = vnoise(q.xy / 3.5, 309u);
            return Paint(MAT_TILE, 0.7 + (old - 0.5) - select(0.0, 0.6, seam), 0.0);
        }
        default: { return Paint(MAT_BARK, 0.7, 0.0); }
    }
}

fn ship_paint(q: vec3<f32>, n: vec3<f32>, part: u32, kind: u32, seed: u32, number: u32, px: f32) -> Paint {
    switch kind {
        case SHIP_HULL: { return hull_paint(q, n, part, number, px); }
        case SHIP_ISLAND: { return island_paint(q, n, part, number, px); }
        case SHIP_JET, SHIP_HELO, SHIP_HAWK: { return aircraft_paint(q, n, part, kind, seed, px); }
        case SHIP_TRACTOR: { return Paint(select(MAT_WELD, MAT_IRON, part == SP_DARK), 0.6, 0.0); }
        case SHIP_CREW: { return Paint(shirt(seed), 0.8, 0.0); }
        case SHIP_BLAST: { return Paint(MAT_STEEL, -0.7, 0.0); }
        case SHIP_BOAT: { return fishing_boat_paint(q, part, seed, px); }
        default: { return Paint(select(MAT_HAZE, MAT_STEEL, part == SP_WHITE), 0.9, 0.0); }
    }
}

// --- Wake ----------------------------------------------------------------------------------

// Waves from one point pushed along the water, `back` metres behind it and `n` to a side, where
// `k0` = g / v^2: Kelvin's pattern, by stationary phase. Two waves reach every place inside the
// wedge: long ones whose crests curve across the track, and short ones that peel off to the side.
// They meet, steepest, along the wedge's edge (n / back = 0.3536), which is what makes the arms.
fn kelvin(back: f32, n: f32, k0: f32, px: f32) -> f32 {
    if back < 4.0 {
        return 0.0;
    }
    let r = max(n / back, 0.004);
    let inside = 1.0 - 8.0 * r * r;
    let root = sqrt(max(inside, 0.0));
    // Slopes of the two crests' travel off the track.
    let across = (1.0 - root) / (4.0 * r);
    let aside = min((1.0 + root) / (4.0 * r), 12.0);
    // Past the edge the waves die away within a breadth or so.
    let out = max(r - 0.35355, 0.0) * back;
    let fade = exp(-out / (7.0 + back * 0.02)) / sqrt(1.0 + back / 150.0);
    let edge = 1.0 / pow(max(abs(inside), 0.05), 0.25);
    let phase_a = k0 * (back + n * across) * sqrt(1.0 + across * across);
    let phase_b = k0 * (back + n * aside) * sqrt(1.0 + aside * aside);
    // A wave shorter than a few dabs, or than the ship is wide, isn't there to be seen.
    let len_b = 6.28318 / (k0 * (1.0 + aside * aside));
    let seen_b = smoothstep(max(px * 14.0, 46.0), max(px * 24.0, 88.0), len_b);
    return fade * edge * (0.50 * cos(phase_a + 0.785) + 0.62 * seen_b * cos(phase_b - 0.785));
}

// How far the wake is drawn as a whole and not wave by wave: 0 close up, where each crest is wide
// enough to follow, 1 from high above, where they run together. In between the two are mixed.
fn wake_merge(px: f32) -> f32 {
    return smoothstep(1.3, 5.0, px);
}

// The arms as seen from high above: the crests along the wedge's edge run together into one soft
// band, thick and thin by turns, ragged on its inner side. 0..1.
fn wake_arms(back: f32, n: f32, q: vec2<f32>, side: f32, px: f32) -> f32 {
    if back < 10.0 {
        return 0.0;
    }
    let step = max(px * 9.0, 30.0);
    let lane = 40.0 * sign(side);
    let wander = (vnoise(vec2<f32>(q.x / (step * 2.3), lane), 311u) - 0.5) * (4.0 + back * 0.025);
    let clump = vnoise(vec2<f32>(q.x / step, lane + n / (step * 0.8)), 312u) * 0.6
        + vnoise(vec2<f32>(q.x / (step * 3.7), lane), 313u) * 0.4;
    let off = n - back * 0.335 - wander;
    let wide = max(px * 1.7, 9.0 + back * 0.03);
    // Sharp outside, trailing off inward.
    let band = select(exp(off / (wide * 1.9)), exp(-off * off / (wide * wide * 0.5)), off > 0.0);
    return band * smoothstep(0.22, 0.72, clump) * smoothstep(10.0, 110.0, back) * exp(-back / 1100.0);
}

// Foam's grain at `q` (along the track, across it), 0..1: threads and holes drawn out along the
// track, each octave a little askew so no direction shows.
fn foam_grain(q: vec2<f32>, px: f32) -> f32 {
    let c = max(2.2, px * 1.4);
    let bend = (vnoise(q / 37.0, 306u) - 0.5) * 16.0;
    let p = vec2<f32>(q.x + bend, q.y + bend * 0.6);
    let threads = 1.0 - abs(vnoise(p / vec2<f32>(c * 5.0, c * 1.7), 303u) * 2.0 - 1.0);
    let rags = vnoise(vec2<f32>(p.x + p.y * 0.7, p.y - p.x * 0.25) / (c * 3.4), 304u);
    let fine = vnoise(p / c, 305u);
    return threads * 0.38 + rags * 0.40 + fine * 0.22;
}

// The water a ship has passed over, as a shade of the water's ramp (0..5), or -1 where the sea
// is left as it is. `ahead`: metres along the ship's track, 0 amidships; `side`: metres off it;
// `run`: how far the ship has come, so `ahead + run` is a fixed place on the track, and foam
// stays where it was made while the ship moves on.
fn wake_shade(ahead: f32, side: f32, run: f32, speed: f32, px: f32) -> f32 {
    let n = abs(side);
    let go = clamp(speed / 12.0, 0.0, 1.0);
    let q = vec2<f32>(ahead + run, side);
    let grain = foam_grain(q, px);
    let broad = vnoise(q / vec2<f32>(95.0, 60.0), 307u);

    // Waves from the bow and, in answer, from the stern; the two agree in places and cancel in
    // others, and the sea they run through breaks them up.
    let k0 = 9.81 / max(speed * speed, 1.0);
    // The sea bends the crests and breaks them into lengths, so no two run parallel for long.
    let bend = vec2<f32>(vnoise(q / 58.0, 314u), vnoise(q / 41.0, 315u)) - 0.5;
    let wa = ahead + bend.x * 30.0;
    let wn = max(n + bend.y * 16.0, 0.0);
    let bow = kelvin(150.0 - wa, wn, k0, px);
    let stern = kelvin(-140.0 - wa, wn, k0, px);
    let lengths = smoothstep(0.25, 0.65, vnoise(q / 27.0, 316u));
    let old = 1.0 - smoothstep(700.0, 1350.0, 150.0 - ahead);
    let merge = wake_merge(px);
    let waves = (bow - 0.75 * stern) * go * old * (0.45 + 1.1 * broad) * (0.35 + 0.8 * lengths) + (grain - 0.5) * 0.45;
    let arms = wake_arms(150.0 - ahead, n, q, side, px) * go * old * clamp(1.15 + (grain - 0.5) * 3.2, 0.0, 1.7);
    // Close up the crests ride on the same soft arms.
    let wave = mix(waves + arms * 0.7, arms, merge);

    var foam = 0.0;
    // Astern: water churned by the screws. It wanders, swells and pinches, and goes from a
    // boil to rags to scattered threads.
    let back = SHIP_STERN - ahead;
    if back > -6.0 {
        let b = max(back, 0.0);
        let sway = (vnoise(vec2<f32>(q.x / 85.0, 3.0), 308u) - 0.5) * min(b * 0.10, 22.0);
        let swell = 0.65 + 0.7 * vnoise(vec2<f32>(q.x / 46.0, 9.0 + sign(side - sway) * 4.0), 309u);
        let half = max((15.0 + 1.25 * sqrt(b)) * swell, px * 0.7);
        let off = abs(side - sway) / half;
        let made = 0.52 * exp(-b / 1000.0) + 0.36 * exp(-b / 130.0);
        // From above the wash is the wake: it holds together longer.
        foam = (made + merge * 0.16 * exp(-b / 700.0)) * (1.0 - smoothstep(0.35, 1.25, off)) * (0.7 + 0.6 * broad) * (1.0 - smoothstep(900.0, 1300.0, b));
    }
    // Thrown out by the bow: a sheet that breaks along the side, then drifts off as two ragged
    // trails that outlast the ship's passing.
    let aft = 153.0 - ahead;
    if aft > -3.0 {
        let hull = select(0.0, hull_half(ahead, 0.0), ahead > SHIP_STERN);
        let trail = 4.0 + 20.0 * smoothstep(0.0, 130.0, aft) + aft * 0.055;
        let wide = 3.0 + 6.0 * smoothstep(0.0, 60.0, aft) + aft * 0.03;
        let patchy = smoothstep(0.25, 0.75, vnoise(vec2<f32>(q.x / 33.0, 20.0 + sign(side) * 5.0), 310u));
        let thrown = exp(-max(aft - 25.0, 0.0) / 230.0) * mix(1.0, patchy, smoothstep(30.0, 140.0, aft));
        foam = max(foam, 0.95 * thrown * (1.0 - smoothstep(0.3, 1.0, abs(n - trail) / wide)));
        // Lace close along the waterline.
        if ahead > SHIP_STERN {
            foam = max(foam, (0.45 + 0.6 * exp(-aft / 60.0)) * (1.0 - smoothstep(0.0, max(5.0, px), n - hull)));
        }
    }
    // The steepest crests spill.
    foam = max(foam, 0.8 * (1.0 - merge) * smoothstep(0.62, 1.15, wave)) * go;

    let white = foam - grain * 0.85;
    if white > 0.24 {
        return 5.0;
    }
    if white > 0.08 {
        return 4.0;
    }
    if (white > -0.06 && foam > 0.1) || wave > 0.62 {
        return 3.0;
    }
    if wave > 0.30 {
        return 2.0;
    }
    // Troughs show dark on a pale shelf; the deep is dark already.
    return select(-1.0, 1.0, wave < -0.42);
}
