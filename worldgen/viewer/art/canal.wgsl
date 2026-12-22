// ART DIRECTION: canals (see art/README.md). Prepended to the forest shader
// (src/cdlod/shaders.rs).
//
// Locks, aqueducts and boats, each a signed distance field: x along (a lock's runs
// downstream), y up from the water (a lock's lower pound), z across. Sizes are as drawn, twice
// true size like the houses beside them.
//
// One lock at three sizes, and each size says who built it. A village's is a stone box with
// black-and-white timber gates, pushed open by their long beams. A river's has the same gates
// grown heavy, winding gear on them, bollards along the coping. A ship lock is a pair of
// chambers side by side, one filling as the other empties, with riveted iron gates, a control
// house on the pier between and lamps down the walls.
//
// Walls are the country's own stone, and the wet tells the tale: below the upper level they
// are dark and weeded, and the lower the water the more of that shows.

// Keep in step with canal.rs: `Kind`, `Class`, `Stone`.
const CANAL_LOCK: u32 = 0u;
const CANAL_TROUGH: u32 = 1u;
const CANAL_BOAT: u32 = 2u;
const CANAL_WAKE: u32 = 3u;
const CANAL_BOW: u32 = 4u;
// What carries a road over a canal or a railway. x runs along the road, y up from the ends of
// its roadway. dims: half the roadway's length and width, half the opening, how far it humps;
// works: how square it stands to what it spans (sine of the angle), down to the water or the
// rails, metres the opening shifts along per metre across, how high a bank it holds;
// state.x: how far open.
const CANAL_ARCH: u32 = 5u;
const CANAL_LEAVES: u32 = 6u;
const CANAL_LEVEL: u32 = 7u;
// A swing bridge. Also state.y: how far its approaches climb; reach.x, y: how far on from the
// solid's middle that of the opening is, and the length of the tail behind the pivot.
const CANAL_SWING: u32 = 8u;
// Where a stream meets a canal: x runs along the canal, y up from its bank; dims.y: how far off
// its middle the solid reaches; works.w: half the channel; state.z: the bank's width; state.w: a
// stream above this runs into the canal, a lower one goes under; reach.x, y: its level on
// the side of +z and of -z. Class 1: walled in, as in towns.
const CANAL_CULVERT: u32 = 9u;
const CLASS_NARROW: u32 = 0u;
const CLASS_BROAD: u32 = 1u;
const CLASS_SHIP: u32 = 2u;
const STONE_BRICK: u32 = 0u;
const STONE_PALE: u32 = 1u;
const STONE_BUFF: u32 = 2u;
const STONE_DARK: u32 = 3u;
const MITRE: f32 = 0.36;

// What a hit belongs to.
const CP_WALL: u32 = 0u;
const CP_WATER: u32 = 1u;
const CP_GATE: u32 = 2u;
const CP_BEAM: u32 = 3u;
const CP_IRON: u32 = 4u;
const CP_COPING: u32 = 5u;
const CP_HOUSE: u32 = 6u;
const CP_ROOF: u32 = 7u;
const CP_HULL: u32 = 8u;
const CP_DECK: u32 = 9u;
const CP_CABIN: u32 = 10u;
const CP_LOAD: u32 = 11u;
const CP_SAIL: u32 = 12u;
const CP_MAST: u32 = 13u;
const CP_FUNNEL: u32 = 14u;
const CP_LAMP: u32 = 15u;
const CP_ROAD: u32 = 16u;
const CP_WHITE: u32 = 17u;
const CP_DISC: u32 = 18u;
const CP_VOID: u32 = 19u;

// Half its length and width on the ground.
fn canal_half(c: CanalF, px: f32) -> vec2<f32> {
    switch c.look.x {
        case CANAL_LOCK: {
            let beam = c.dims.y * 1.5 + 2.0;
            return vec2<f32>(c.dims.x + max(c.reach.x, c.reach.y), max(c.works.z, c.dims.z + c.dims.y) + c.works.x + select(beam, 2.0, c.look.y == CLASS_SHIP));
        }
        case CANAL_TROUGH: { return vec2<f32>(c.dims.x + 0.1 + c.works.z * abs(c.state.x) * c.dims.x, c.works.z + 4.5 + 0.5 * abs(c.state.x) * c.dims.x * c.dims.x); }
        case CANAL_ARCH: { return vec2<f32>(c.dims.x + 0.1, c.dims.y + 1.2 + px * 0.5); }
        case CANAL_LEAVES: { return vec2<f32>(c.dims.x + 0.1, c.dims.y + select(2.0, 12.0, c.look.y == CLASS_SHIP) + px * 0.5); }
        case CANAL_CULVERT: { return vec2<f32>(c.dims.x + abs(c.works.z) * c.dims.y + 0.4, c.dims.y + 1.2 + px * 0.5); }
        case CANAL_SWING: { return vec2<f32>(c.dims.x + 0.1, 2.0 * c.dims.z / c.works.x + 2.0 * c.dims.y + 1.5 + px * 0.5); }
        case CANAL_LEVEL: { return vec2<f32>(c.dims.x + 2.5 + px * 0.5, c.dims.y + 2.0 + px * 0.5); }
        case CANAL_WAKE: { return vec2<f32>(c.dims.x + 0.05, max(c.dims.y, px)); }
        case CANAL_BOW: { return vec2<f32>(c.dims.x * 1.1 + px, c.dims.y * 2.6 + px); }
        default: { return vec2<f32>(c.dims.x + px * 0.5, max(c.dims.y + select(0.6, 7.0, c.look.y == CLASS_BROAD), px)); }
    }
}

// --- Locks -----------------------------------------------------------------------------------

// Half the inside width between the walls at x: they draw in from the channel to the chamber.
fn lock_width(x: f32, c: CanalF) -> f32 {
    let inside = c.dims.z + c.dims.y;
    let point = c.dims.y * MITRE + 1.5;
    let up = (-x - c.dims.x - point) / (c.reach.x - point);
    let down = (x - c.dims.x - 1.5) / (c.reach.y - 1.5);
    return mix(inside, c.works.z, clamp(max(up, down), 0.0, 1.0));
}

// The top of the walls at x: the upper level's coping as far as the lower gates, then down.
fn lock_top(x: f32, c: CanalF) -> f32 {
    let t = smoothstep(0.0, 1.0, (x - c.dims.x - 1.5) / (c.reach.y - 1.5));
    return c.dims.w * (1.0 - t) + c.works.y;
}

// The state of the chamber on this side: water over the lower level, gates, flow. A pair works
// against each other: one empties into the other's filling, which saves the upper pound's water.
fn lock_state(z: f32, c: CanalF) -> vec4<f32> {
    if c.dims.z > 0.0 && z < 0.0 {
        return vec4<f32>(c.dims.w - c.state.x, c.state.z, c.state.y, -c.state.w);
    }
    return c.state;
}

// Across one chamber from its middle.
fn chamber_z(z: f32, c: CanalF) -> f32 {
    return select(z, abs(z) - c.dims.z, c.dims.z > 0.0);
}

// Water level at a point between the walls.
fn lock_water(q: vec3<f32>, c: CanalF) -> f32 {
    let s = lock_state(q.z, c);
    let lean = max(c.dims.y - abs(chamber_z(q.z, c)), 0.0) * MITRE;
    if q.x < -c.dims.x - lean {
        return c.dims.w;
    }
    return select(0.0, s.x, q.x < c.dims.x - lean);
}

// One pair of mitred leaves hung at (hinge, +-half), `open` 0 shut .. 1 back in the walls.
// `zc`: across, from the chamber's middle; `y0`..`y1`: foot and top.
fn gate_sdf(q: vec3<f32>, zc: f32, hinge: f32, half: f32, open: f32, y0: f32, y1: f32, class_: u32, px: f32) -> vec2<f32> {
    let turn = mix(atan(MITRE), 1.5, open);
    let dir = vec2<f32>(-sin(turn), -cos(turn));
    let rel = vec2<f32>(q.x - hinge, abs(zc) - half);
    let a = dot(rel, dir);
    let b = rel.x * dir.y - rel.y * dir.x;
    let long = half * sqrt(1.0 + MITRE * MITRE);
    let ship = class_ == CLASS_SHIP;
    let thick = max(select(select(0.26, 0.42, class_ == CLASS_BROAD), 1.1, ship), px * 0.5);
    var o = vec2<f32>(sd_box(vec3<f32>(a - long * 0.5, q.y - (y0 + y1) * 0.5, b), vec3<f32>(long * 0.5, (y1 - y0) * 0.5, thick)), f32(CP_GATE));
    if ship {
        // A walk along the top behind an iron rail.
        o = nearer(o, sd_box(vec3<f32>(a - long * 0.5, q.y - y1 - 0.1, b), vec3<f32>(long * 0.5, 0.2, thick + 0.5)), CP_COPING);
        if px < 0.9 {
            let post = abs(fract(a / 2.4) - 0.5) * 2.4;
            let rail = min(abs(q.y - y1 - 2.2), post);
            o = nearer(o, max(max(rail - max(0.12, px * 0.4), abs(abs(b) - thick - 0.3) - 0.12), max(abs(q.y - y1 - 1.1) - 1.3, abs(a - long * 0.5) - long * 0.5)), CP_IRON);
        }
        return o;
    }
    // The balance beam: from the meeting post back over the hinge and out over the bank.
    let back = half * 1.45 + 1.0;
    let beam_t = max(select(0.3, 0.42, class_ == CLASS_BROAD), px * 0.55);
    let taper = beam_t * (1.0 + 0.35 * clamp(-a / back, 0.0, 1.0));
    o = nearer(o, sd_box(vec3<f32>(a - (long - back) * 0.5, q.y - y1 - 0.75, b), vec3<f32>((long + back) * 0.5, taper, taper)), CP_BEAM);
    // Paddle gear: a rack standing on the beam, and its wheel.
    let gear = vec3<f32>(a - long * 0.55, q.y - y1 - 1.7, b);
    o = nearer(o, sd_box(gear, vec3<f32>(max(0.13, px * 0.4), 0.95, max(0.13, px * 0.4))), CP_IRON);
    return o;
}

fn lock_sdf(q: vec3<f32>, c: CanalF, px: f32, still: bool) -> vec2<f32> {
    let class_ = c.look.y;
    let ship = class_ == CLASS_SHIP;
    let hl = c.dims.x;
    let half = c.dims.y;
    let lift = c.dims.w;
    let wall = max(c.works.x, px * 1.2);
    let free = c.works.y;
    let az = abs(q.z);
    let w = lock_width(q.x, c);
    let top = lock_top(q.x, c);
    let ends = max(-hl - c.reach.x - q.x, q.x - hl - c.reach.y);
    // The side walls, their coping standing a little proud.
    let lip = max(0.45, px * 0.6);
    var o = vec2<f32>(max(max(max(w - az, az - w - wall), q.y - top + lip), ends), f32(CP_WALL));
    o = nearer(o, max(max(max(w - 0.18 - az, az - w - wall - 0.15), max(q.y - top, top - lip - q.y)), ends), CP_COPING);
    let zc = chamber_z(q.z, c);
    if c.dims.z > 0.0 {
        // The pier between a pair, rounded to the water at both ends.
        let pier = c.dims.z - half;
        let long = hl + half * MITRE + 7.0;
        let nose = length(vec2<f32>(max(abs(q.x) - long, 0.0), q.z)) - pier;
        let pier_top = lift + free;
        o = nearer(o, max(nose, q.y - pier_top + lip), CP_WALL);
        o = nearer(o, max(nose - 0.18, max(q.y - pier_top, pier_top - lip - q.y)), CP_COPING);
    }
    // The cill the upper gates shut on: with the chamber empty it stands bare.
    let lean = max(half - abs(zc), 0.0) * MITRE;
    let cill = max(max(q.x + hl + lean - 1.2, -hl - half * MITRE - 6.5 - q.x), max(q.y - lift + min(c.works.w * 0.6, 4.0), az - w));
    o = nearer(o, cill, CP_WALL);
    // Water: a step at each pair of gates, which hide it.
    let water = max(max(q.y - lock_water(q, c), az - w - 0.1), max(-hl - half * MITRE - 6.5 - q.x, q.x - hl - 2.5));
    o = nearer(o, water, CP_WATER);

    if !still {
        let st = lock_state(q.z, c);
        let hinge = half + 0.1;
        let upper = gate_sdf(q, zc, -hl, hinge, st.y, lift - c.works.w * 0.6, lift + free * 0.7, class_, px);
        if upper.x < o.x {
            o = upper;
        }
        let lower = gate_sdf(q, zc, hl, hinge, st.z, -1.0, lift + free * 0.7, class_, px);
        if lower.x < o.x {
            o = lower;
        }
    }
    if ship {
        // The control house on the pier: a white tower with a glazed room under a hipped roof.
        let base = lift + free;
        let h = q - vec3<f32>(0.0, base, 0.0);
        let hz = (c.dims.z - half) * 0.82;
        o = nearer(o, sd_box(h - vec3<f32>(0.0, 4.5, 0.0), vec3<f32>(11.0, 4.5, hz)), CP_HOUSE);
        o = nearer(o, sd_box(h - vec3<f32>(0.0, 11.5, 0.0), vec3<f32>(4.5, 3.2, hz)), CP_HOUSE);
        let low_roof = max(max(abs(h.x) - 11.9 + max(h.y - 9.0, 0.0) * 1.6, abs(h.z) - hz - 0.8 + max(h.y - 9.0, 0.0) * 1.1), max(8.9 - h.y, h.y - 11.0)) * 0.55;
        o = nearer(o, low_roof, CP_ROOF);
        let hip = max(max(abs(h.x) - 5.5 + max(h.y - 14.8, 0.0) * 1.2, abs(h.z) - hz - 0.9 + max(h.y - 14.8, 0.0) * 1.0), max(14.6 - h.y, h.y - 18.6)) * 0.6;
        o = nearer(o, hip, CP_ROOF);
        // Lamp standards down the walls.
        let gap = 24.0;
        let lx = (fract(q.x / gap) - 0.5) * gap;
        let lz = az - w - wall * 0.55;
        let in_row = abs(q.x) - hl;
        let ly = q.y - top;
        let t = max(0.22, px * 0.4);
        o = nearer(o, max(max(length(vec2<f32>(lx, lz)) - t, ly - 8.0), in_row) * 0.8, CP_IRON);
        o = nearer(o, max(length(vec3<f32>(lx, ly - 8.4, lz)) - max(0.75, px * 0.7), in_row) * 0.8, CP_LAMP);
        // Winch houses by each gate.
        let gx = abs(abs(q.x) - hl) - 0.0;
        o = nearer(o, sd_box(vec3<f32>(gx, q.y - lift - free - 1.6, lz), vec3<f32>(3.0, 1.6, 1.8)), CP_HOUSE);
        o = nearer(o, sd_box(vec3<f32>(gx, q.y - lift - free - 3.4, lz), vec3<f32>(3.5, 0.35, 2.3)), CP_ROOF);
    } else {
        // Bollards on the coping, worn by the ropes.
        let gap = select(9.0, 11.0, class_ == CLASS_BROAD);
        let bx = (fract(q.x / gap) - 0.5) * gap;
        let r = max(select(0.24, 0.34, class_ == CLASS_BROAD), px * 0.42);
        let b = vec3<f32>(bx, q.y - top - 0.4, az - w - wall * 0.6);
        o = nearer(o, max(sd_post(b, r, 0.55), abs(q.x) - hl * 0.8) * 0.8, CP_IRON);
        if class_ == CLASS_NARROW {
            // A plank bridge over the tail, for whoever works the gates.
            let bq = q - vec3<f32>(hl + 1.9, lift + free + 0.25, 0.0);
            let deck = sd_box(bq, vec3<f32>(max(0.7, px * 0.6), 0.14, w + wall));
            o = nearer(o, deck, CP_BEAM);
            let post = abs(fract(q.z / 1.9) - 0.5) * 1.9;
            let bar = max(min(abs(bq.y - 1.6) - max(0.09, px * 0.35), post - max(0.09, px * 0.3)), max(abs(bq.y - 0.85) - 0.85, abs(q.z) - w - wall));
            o = nearer(o, max(bar, abs(bq.x - 0.65) - max(0.09, px * 0.35)), CP_BEAM);
        }
    }
    return vec2<f32>(o.x * 0.85, o.y);
}

// --- Aqueducts -------------------------------------------------------------------------------

const TROUGH_WALK_M: f32 = 3.0;

fn trough_sdf(q_in: vec3<f32>, c: CanalF, px: f32) -> vec2<f32> {
    let q = vec3<f32>(q_in.x, q_in.y, q_in.z - 0.5 * c.state.x * q_in.x * q_in.x);
    let bay = c.state.z;
    let s = q.x + c.state.y;
    let ends = abs(q.x) - c.dims.x - 0.05;
    let free = c.works.y;
    // A walk along the right side; a parapet on both.
    let lo = -c.works.z - 1.2;
    let hi = c.works.z + TROUGH_WALK_M + 1.0;
    let mid = (lo + hi) * 0.5;
    let wide = (hi - lo) * 0.5;
    let foot = -c.works.w - 0.9;
    let a = (fract(s / bay) - 0.5) * bay;
    let rad = bay * 0.5 - 1.3;
    let arch = select(abs(a), length(vec2<f32>(a, q.y - foot + rad)), q.y > foot - rad) - rad;
    let batter = clamp((-q.y - 8.0) * 0.03, 0.0, 1.2);
    let body = max(abs(q.z - mid) - wide + 0.4 - batter, q.y - free);
    let channel = max(abs(q.z) - c.works.z, -c.works.w - q.y);
    var o = vec2<f32>(max(max(body, -arch), -channel), f32(CP_WALL));
    o = nearer(o, max(q.y, abs(q.z) - c.works.z - 0.1), CP_WATER);
    o.x = max(o.x, select(-arch, -1e4, q.y > foot + 0.2));
    let t = max(0.32, px * 0.42);
    o = nearer(o, sd_box2(vec2<f32>(abs(q.z - mid) - wide + t, q.y - free - 0.55), vec2<f32>(t, 0.75)), CP_COPING);
    o = nearer(o, sd_box2(vec2<f32>(abs(q.z - mid) - wide + 0.3, q.y - foot - 0.3), vec2<f32>(0.55, max(0.3, px * 0.4))), CP_COPING);
    return vec2<f32>(max(o.x, ends) * 0.85, o.y);
}

// --- Boats -----------------------------------------------------------------------------------

// Half the hull's width at x: full amidships, drawn in to the stem and rounded at the stern.
fn hull_half(x: f32, hl: f32, half: f32, bow: f32, stern: f32) -> f32 {
    let f = clamp((x - (hl - bow)) / bow, 0.0, 1.0);
    let b = clamp((-x - (hl - stern)) / stern, 0.0, 1.0);
    return half * sqrt(max(1.0 - f * f, 0.0)) * sqrt(max(1.0 - 0.75 * b * b, 0.0));
}

// A narrow boat: a long open hold under cloths, a cabin aft with its stove pipe.
fn narrowboat_sdf(q: vec3<f32>, c: CanalF, px: f32) -> vec2<f32> {
    let hl = c.dims.x;
    let w = hull_half(q.x, hl, c.dims.y, 3.4, 1.6);
    let sheer = 0.95 + 0.7 * pow(clamp(q.x / hl, 0.0, 1.0), 4.0);
    var o = vec2<f32>(max(abs(q.z) - w, q.y - sheer) * 0.8, f32(CP_HULL));
    o = nearer(o, sd_box(q - vec3<f32>(-hl * 0.62, 1.6, 0.0), vec3<f32>(hl * 0.24, 0.95, c.dims.y * 0.78)), CP_CABIN);
    o = nearer(o, sd_box(q - vec3<f32>(-hl * 0.62, 2.62, 0.0), vec3<f32>(hl * 0.26, max(0.1, px * 0.3), c.dims.y * 0.86)), CP_DECK);
    // Cloths stretched over a ridge plank, or a heap of coal.
    let x = (q.x - hl * 0.2) / (hl * 0.52);
    let ridge = select(1.0, 1.0 + 0.35 * sin(q.x * 1.3), (c.look.w & 1u) == 1u);
    let cloth = max(q.y - 0.8 - 1.5 * ridge * (1.0 - abs(q.z) / c.dims.y) , abs(x) * hl * 0.52 - hl * 0.52);
    o = nearer(o, max(cloth, abs(q.z) - c.dims.y * 0.86) * 0.7, CP_LOAD);
    o = nearer(o, sd_post(q - vec3<f32>(-hl * 0.62, 3.1, c.dims.y * 0.4), max(0.17, px * 0.4), 0.6), CP_FUNNEL);
    // The tiller, a bright bar over the stern.
    o = nearer(o, sd_box(q - vec3<f32>(-hl * 0.92, 2.0, 0.0), vec3<f32>(0.9, max(0.08, px * 0.35), max(0.08, px * 0.35))), CP_MAST);
    return o;
}

// A sailing barge: flat and broad, a tan mainsail spread by its sprit, a small foresail.
fn barge_sdf(q: vec3<f32>, c: CanalF, px: f32) -> vec2<f32> {
    let hl = c.dims.x;
    let w = hull_half(q.x, hl, c.dims.y, 5.0, 2.6);
    let sheer = 1.7 + 0.9 * pow(abs(q.x) / hl, 3.0);
    var o = vec2<f32>(max(abs(q.z) - w, q.y - sheer) * 0.8, f32(CP_HULL));
    o = nearer(o, sd_box(q - vec3<f32>(-hl * 0.12, 2.0, 0.0), vec3<f32>(hl * 0.3, 0.6, c.dims.y * 0.6)), CP_DECK);
    o = nearer(o, sd_box(q - vec3<f32>(-hl * 0.7, 2.2, 0.0), vec3<f32>(hl * 0.12, 0.8, c.dims.y * 0.5)), CP_CABIN);
    let mast_x = hl * 0.36;
    let t = max(0.24, px * 0.42);
    o = nearer(o, sd_post(q - vec3<f32>(mast_x, 11.5, 0.0), t, 10.5), CP_MAST);
    // Mainsail: from the mast aft, its peak held high by the sprit; the wind bellies it.
    let u_ = (mast_x - q.x) / (hl * 0.95);
    let v = (q.y - 4.0) / 15.0;
    let belly = 2.6 * sin(clamp(u_, 0.0, 1.0) * 2.6) * (1.0 - 0.5 * clamp(v, 0.0, 1.0)) + u_ * 2.2;
    let head = 11.5 + 5.5 * u_;
    let leaf = max(abs(q.z - belly) - max(0.14, px * 0.4), max(max(-u_, u_ - 0.92 + 0.22 * v) * hl * 0.95, max(3.6 + 0.8 * u_ - q.y, q.y - head)));
    o = nearer(o, leaf * 0.62, CP_SAIL);
    let fu_ = (q.x - mast_x) / (hl * 0.55);
    let fbelly = 1.5 * sin(clamp(fu_, 0.0, 1.0) * 3.1);
    let fore = max(abs(q.z - fbelly) - max(0.12, px * 0.4), max(-fu_ * hl * 0.5 + 0.3, max(3.2 - q.y, (q.y - 14.5 + 11.5 * fu_) * 0.7)));
    o = nearer(o, fore * 0.62, CP_SAIL);
    return o;
}

// A steamer: black hull, white house amidships, one tall buff funnel, a mast at each hold.
fn steamer_sdf(q: vec3<f32>, c: CanalF, px: f32) -> vec2<f32> {
    let hl = c.dims.x;
    let w = hull_half(q.x, hl, c.dims.y, hl * 0.42, hl * 0.2);
    let rise = max(step(hl * 0.74, q.x), step(hl * 0.8, -q.x));
    let deck = 5.4 + 1.9 * rise + 1.2 * pow(abs(q.x) / hl, 4.0);
    var o = vec2<f32>(max(abs(q.z) - w - clamp(q.y, 0.0, 6.0) * 0.06, q.y - deck) * 0.72, f32(CP_HULL));
    // The deck just inside the bulwark.
    o = nearer(o, max(abs(q.z) - w + 0.5, abs(q.y - deck) - 0.12) * 0.72, CP_DECK);
    let by = c.dims.y;
    o = nearer(o, sd_box(q - vec3<f32>(-hl * 0.08, 7.0, 0.0), vec3<f32>(hl * 0.2, 1.8, by * 0.8)), CP_CABIN);
    o = nearer(o, sd_box(q - vec3<f32>(0.0, 10.2, 0.0), vec3<f32>(hl * 0.1, 1.5, by * 0.62)), CP_CABIN);
    o = nearer(o, sd_box(q - vec3<f32>(hl * 0.05, 12.6, 0.0), vec3<f32>(hl * 0.035, 1.0, by * 0.9)), CP_CABIN);
    let f = q - vec3<f32>(-hl * 0.1 , 14.5, 0.0);
    o = nearer(o, sd_post(vec3<f32>(f.x + (f.y) * 0.08, f.y, f.z), 1.7, 6.8) * 0.95, CP_FUNNEL);
    let mx = abs(q.x + hl * 0.03) - hl * 0.52;
    let t = max(0.3, px * 0.42);
    o = nearer(o, sd_post(vec3<f32>(mx, q.y - 16.0, q.z), t, 11.5), CP_MAST);
    // Derricks slung back over the hatches.
    let dy = q.y - 9.0 - abs(mx + 6.0) * 0.0;
    o = nearer(o, max(max(abs(q.z) - t, abs(dy + (mx + 0.0) * 0.8) - t), abs(mx + 5.0) - 5.0) * 0.7, CP_MAST);
    let hatch = abs(abs(q.x + hl * 0.03) - hl * 0.42);
    o = nearer(o, sd_box(vec3<f32>(hatch, q.y - 6.0, q.z), vec3<f32>(hl * 0.07, 0.6, by * 0.45)), CP_LOAD);
    // Boats on the house.
    let lb = vec3<f32>(q.x + hl * 0.2, q.y - 9.6, abs(q.z) - by * 0.62);
    o = nearer(o, length(lb * vec3<f32>(0.3, 1.0, 1.0)) - 0.95, CP_CABIN);
    return o;
}

// x: distance, y: part. `still`: only what never moves (for the kept shadow map).
// --- Where roads cross -----------------------------------------------------------------------

// The roadway of an arched bridge.
fn arch_top(x: f32, c: CanalF) -> f32 {
    let t = x / c.dims.x;
    return c.dims.w * (1.0 - t * t);
}

// How far outside the nearest opening a point is: a flat arch over the way under it, and as
// many more beside it as there is room for. Also where its crown is.
fn arch_open(x_in: f32, y: f32, z: f32, c: CanalF) -> f32 {
    let x = x_in - z * c.works.z;
    let half = c.dims.z / c.works.x;
    let bay = half * 2.0 + 1.8;
    let most = max(floor((c.dims.x - half - 1.5) / bay), 0.0);
    let ax = x - clamp(round(x / bay), -most, most) * bay;
    let crown = c.dims.w - 1.05;
    let rise = min(half * 0.75, crown + c.works.y - 0.6);
    let up = max(y - crown + rise, 0.0) / rise;
    return (length(vec2<f32>(ax / half, up)) - 1.0) * min(half, rise);
}

// A stone bridge, humped over its arch, with a parapet either side.
fn arch_sdf(q: vec3<f32>, c: CanalF, px: f32) -> vec2<f32> {
    let hw = c.dims.y;
    let top = arch_top(q.x, c);
    let ends = abs(q.x) - c.dims.x;
    let az = abs(q.z);
    let wide = hw + 0.55;
    var o = vec2<f32>(max(max(az - wide, q.y - top), -arch_open(q.x, q.y, q.z, c)), select(f32(CP_WALL), f32(CP_ROAD), q.y > top - 0.3 && az < hw));
    let t = max(0.3, px * 0.42);
    o = nearer(o, max(az - wide, max(wide - 2.0 * t - az, max(q.y - top - 1.15, top - 0.4 - q.y))), CP_COPING);
    return vec2<f32>(max(o.x, ends) * 0.75, o.y);
}

// A bridge that opens for masts: two leaves hinged at the banks. A barge canal's are timber,
// each lifted by a white beam overhead; a ship canal's are iron girders that tip on their tails
// between stone piers.
fn leaves_sdf(q: vec3<f32>, c: CanalF, px: f32) -> vec2<f32> {
    let ship = c.look.y == CLASS_SHIP;
    let hw = c.dims.y;
    let az = abs(q.z);
    let gap = c.dims.z / c.works.x;
    let u = gap - abs(q.x - q.z * c.works.z); // from the hinge toward the middle
    let turn = c.state.x * 1.43;
    let dir = vec2<f32>(cos(turn), sin(turn));
    let a = u * dir.x + q.y * dir.y;
    let b = q.y * dir.x - u * dir.y;
    let long = gap - 0.08;
    let thin = max(0.16, px * 0.42);
    // The banks' masonry, and the road on it.
    let stand = select(hw + 0.8, hw + 1.6, ship);
    var o = vec2<f32>(max(max(az - stand, q.y), max(u + 0.1, abs(q.x) - c.dims.x)), select(f32(CP_WALL), f32(CP_ROAD), q.y > -0.35 && az < hw));
    let deep = select(0.3, 0.6, ship);
    o = nearer(o, sd_box(vec3<f32>(a - long * 0.5, b + deep, q.z), vec3<f32>(long * 0.5, deep, hw)), CP_DECK);
    if ship {
        let k = clamp(a / long, 0.0, 1.0);
        let tall = 1.2 + 4.2 * (1.0 - k) * (1.0 - k);
        var girder = max(max(abs(az - hw) - max(0.28, thin), b - tall), max(-1.4 - b, max(-a - 5.0, a - long)));
        if px < 0.8 {
            // Open work between the ribs.
            let w = abs(fract(a / 4.0) - 0.5) * 4.0;
            girder = max(girder, -max(max(w - 1.55, b - tall + 0.5), 0.35 - b));
        }
        o = nearer(o, girder, CP_IRON);
        // A pier house on either side of each hinge, with a cap of slate.
        let h = vec3<f32>(u + 4.2, q.y - 3.0, az - hw - 5.2);
        o = nearer(o, sd_box(h, vec3<f32>(3.4, 6.5, 3.2)), CP_WALL);
        o = nearer(o, max(max(abs(h.x) * 0.7 + h.y - 9.6, abs(h.z) * 0.7 + h.y - 9.4), max(6.2 - h.y, max(abs(h.x) - 3.9, abs(h.z) - 3.7))) * 0.8, CP_ROOF);
        return vec2<f32>(o.x * 0.85, o.y);
    }
    let rail = max(abs(az - hw + 0.1) - thin, max(max(abs(b - 1.15) - thin, -a), a - long));
    o = nearer(o, rail, CP_WHITE);
    // The gallows over the hinge, and the beam that rocks on it, tail and all.
    let high = 8.6;
    let foot = vec3<f32>(u + 0.7, q.y - high * 0.5, az - hw - 0.35);
    o = nearer(o, sd_box(foot, vec3<f32>(max(0.36, thin), high * 0.5, max(0.36, thin))), CP_WHITE);
    o = nearer(o, sd_box(vec3<f32>(u + 0.7, q.y - high, q.z), vec3<f32>(max(0.4, thin), max(0.4, thin), hw + 0.7)), CP_WHITE);
    let r = vec2<f32>(u + 0.7, q.y - high - 0.4);
    let ba = r.x * dir.x + r.y * dir.y;
    let bb = r.y * dir.x - r.x * dir.y;
    let reach = long * 0.72;
    let tail = 6.5;
    o = nearer(o, sd_box(vec3<f32>(ba - (reach - tail) * 0.5, bb, az - hw + 0.4), vec3<f32>((reach + tail) * 0.5, max(0.3, thin), max(0.24, thin))), CP_WHITE);
    o = nearer(o, sd_box(vec3<f32>(ba + tail - 1.0, bb, q.z), vec3<f32>(1.1, 0.6, hw - 0.3)), CP_BEAM);
    // Chains from the beams' ends to the leaf: they hang straight however it stands.
    let hook = vec2<f32>(reach * dir.x - 0.35, reach * dir.y);
    let chain = max(length(vec2<f32>(u - hook.x, az - hw + 0.4)) - max(0.1, px * 0.33), abs(q.y - hook.y - (high + 0.4) * 0.5) - (high + 0.4) * 0.5);
    o = nearer(o, chain, CP_IRON);
    return vec2<f32>(o.x * 0.85, o.y);
}

// Where a stream meets a canal, each side for itself. One that goes under has a headwall with as
// many low arches as it needs. One that joins runs in through a gap in the bank: in the country
// that is left as the water made it, with planks for the towpath; where people live it is walled,
// with a sluice at its mouth and a stone footbridge.
fn culvert_sdf(q: vec3<f32>, c: CanalF, px: f32) -> vec2<f32> {
    let water = select(c.reach.y, c.reach.x, q.z > 0.0);
    if water >= NO_MOUTH {
        return vec2<f32>(1e3, 0.0);
    }
    let z = abs(q.z);
    let x = q.x - q.z * c.works.z;
    let ax_ = abs(x);
    let half = c.dims.z / c.works.x;
    let thin = max(0.13, px * 0.42);
    if water > c.state.w {
        if half > 7.0 {
            return vec2<f32>(1e3, 0.0); // a river of its own
        }
        let mid = c.works.w + c.state.z * 0.55;
        if c.look.y == 0u {
            // Two planks wide, on a trestle either side.
            let long = half + 1.6;
            var o = vec2<f32>(sd_box(vec3<f32>(x, q.y - 0.42, z - mid), vec3<f32>(long, 0.14, 0.95)), f32(CP_DECK));
            o = nearer(o, max(max(abs(abs(z - mid) - 0.9) - thin, abs(q.y - 1.45) - thin), ax_ - long), CP_BEAM);
            o = nearer(o, max(max(abs(abs(z - mid) - 0.9) - thin, abs(ax_ - long * 0.62) - thin), abs(q.y - 0.2) - 1.3), CP_BEAM);
            return vec2<f32>(o.x * 0.75, o.y);
        }
        let on = c.works.w + c.state.z + 2.0;
        // Its walls, from the canal's edge out past the bank.
        let run = abs(z - (c.works.w + on) * 0.5 - 0.1) - (on - c.works.w) * 0.5;
        var o = vec2<f32>(max(max(abs(ax_ - half - 0.45) - 0.5, q.y - 0.25), run), f32(CP_WALL));
        o = nearer(o, max(max(abs(ax_ - half - 0.45) - 0.65, abs(q.y - 0.3) - max(0.16, thin)), run - 0.1), CP_COPING);
        // The footbridge: a slab on the walls between low parapets.
        let slab = max(ax_ - half - 0.9, abs(z - mid) - 1.35);
        o = nearer(o, max(slab, abs(q.y - 0.35) - 0.2), CP_ROAD);
        o = nearer(o, max(max(slab, 1.05 - abs(z - mid)), abs(q.y - 0.85) - 0.45), CP_COPING);
        // The sluice: a frame over the mouth and its paddle, drawn up.
        let gate = abs(z - on + 1.2);
        o = nearer(o, max(max(abs(ax_ - half + 0.1) - max(0.2, thin), gate - max(0.2, thin)), abs(q.y - 0.6) - 2.6), CP_BEAM);
        o = nearer(o, max(max(ax_ - half - 0.3, gate - max(0.22, thin)), abs(q.y - 3.2) - max(0.22, thin)), CP_BEAM);
        o = nearer(o, max(max(ax_ - half + 0.2, gate - 0.1), abs(q.y - 1.5) - 0.8), CP_DECK);
        o = nearer(o, max(max(abs(x) - thin, gate - thin), abs(q.y - 2.7) - 0.6), CP_IRON);
        return vec2<f32>(o.x * 0.75, o.y);
    }
    let top = min(water + CULVERT_HEAD_M, max(0.0, water + 1.6));
    let b = z - c.works.w - c.state.z - culvert_out(0.0, water);
    let bays = max(ceil(half / 3.6), 1.0);
    let bay = half / bays; // half of each
    let k = clamp(floor(x / (2.0 * bay) + 0.5 * bays), 0.0, bays - 1.0);
    let ax = x - (k + 0.5) * 2.0 * bay + half;
    let clear = max(bay - 0.3, 0.45);
    let rise = min(clear * 0.9, top - water - 0.7);
    let up = max(q.y - water, 0.0) / rise;
    let hole = (length(vec2<f32>(ax / clear, up)) - 1.0) * min(clear, rise);
    let wall = max(max(abs(b) - 0.55, q.y - top), ax_ - half - 1.0);
    var o = vec2<f32>(max(wall, -hole), f32(CP_WALL));
    // Wing walls spread from it along the stream, down to its banks.
    let wing = max(abs(ax_ - half - 0.6 - max(b, 0.0) * 0.45) * 0.91 - 0.42, abs(b - 2.4) - 2.4);
    let low = mix(top, water + 0.7, clamp(b / 4.8, 0.0, 1.0));
    o = nearer(o, max(wing, q.y - low + 0.2), CP_WALL);
    o = nearer(o, max(wing - 0.15, abs(q.y - low) - max(0.2, thin)), CP_COPING);
    o = nearer(o, max(hole, abs(b + 0.35) - 0.15), CP_VOID);
    o = nearer(o, max(max(abs(b) - 0.75, abs(q.y - top) - max(0.22, thin)), ax_ - half - 1.2), CP_COPING);
    return vec2<f32>(o.x * 0.75, o.y);
}

// A swing bridge's approaches: up to the deck over the last 4 m of either.
fn swing_top(x: f32, c: CanalF) -> f32 {
    return -c.state.y * clamp(1.0 - (c.dims.x - abs(x)) / 4.0, 0.0, 1.0);
}

// Metres along a swing bridge's leaf from its pivot, and across it, however it is turned.
fn swing_leaf(q: vec3<f32>, c: CanalF) -> vec2<f32> {
    let turn = c.state.x * 1.5708;
    let dir = vec2<f32>(cos(turn), sin(turn));
    let rel = vec2<f32>(q.x - c.reach.x + c.dims.z / c.works.x + c.dims.y + 0.5, q.z);
    return vec2<f32>(dot(rel, dir), rel.y * dir.x - rel.x * dir.y);
}

// A bridge that turns aside on a pivot on the bank until it lies along the water. A footpath's
// is white timber hung from two posts; a car road's is green iron, deepest over the pivot, and
// has a barrier at each end that comes down before it moves.
fn swing_sdf(q: vec3<f32>, c: CanalF, px: f32) -> vec2<f32> {
    let hw = c.dims.y;
    let foot = hw < 2.5;
    let az = abs(q.z);
    let gap = c.dims.z / c.works.x;
    let tail = c.reach.y;
    let thin = max(0.1, px * 0.42);
    let x = q.x - c.reach.x - q.z * c.works.z; // from the middle of the water
    let back = c.reach.x - gap - hw - 0.5 - tail; // where the leaf's tail ends
    // The banks' masonry: low under the leaf and its tail, up to the road beyond.
    let top = select(-1.0, swing_top(q.x, c), q.x < back - 0.1 || x > 0.0);
    var o = vec2<f32>(max(max(az - hw - 0.7, q.y - top), max(gap - abs(x), abs(q.x) - c.dims.x)), select(f32(CP_WALL), f32(CP_ROAD), q.y > top - 0.3 && az < hw && top > -0.95));
    let l = swing_leaf(q, c);
    let a = l.x;
    let ab = abs(l.y);
    let long = 2.0 * gap + hw + 0.4;
    let mid = (long - tail) * 0.5;
    let reach = (long + tail) * 0.5;
    o = nearer(o, max(length(vec2<f32>(a, l.y)) - hw * 0.8, abs(q.y + 0.7) - 0.4), CP_IRON);
    o = nearer(o, sd_box(vec3<f32>(a - mid, q.y + 0.22, l.y), vec3<f32>(reach, 0.22, hw)), CP_DECK);
    let ends = abs(a - mid) - reach;
    if foot {
        var rail = max(min(abs(q.y - 1.2), abs(q.y - 0.6)) - thin, ends);
        rail = min(rail, max(abs(abs(fract(a / 2.4) - 0.5) - 0.5) * 2.4 - thin, max(ends, abs(q.y - 0.6) - 0.6)));
        o = nearer(o, max(rail, abs(ab - hw + 0.1) - thin), CP_WHITE);
        // The posts over the pivot, and the rods that hold up nose and tail.
        o = nearer(o, max(max(abs(a), abs(ab - hw - 0.05)) - max(0.2, thin), abs(q.y - 2.2) - 2.2), CP_WHITE);
        o = nearer(o, max(max(abs(a), abs(q.y - 4.3)) - max(0.17, thin), ab - hw - 0.1), CP_WHITE);
        let run = select(tail * 0.9, long * 0.8, a > 0.0);
        let rod = max(abs(q.y - 4.3 * (1.0 - abs(a) / run)) * 0.8 - max(0.05, px * 0.3), max(abs(ab - hw - 0.05) - max(0.05, px * 0.3), -q.y));
        o = nearer(o, rod, CP_IRON);
        o = nearer(o, sd_box(vec3<f32>(a + tail - 0.7, q.y - 0.2, ab - hw - 0.2), vec3<f32>(0.7, 0.5, 0.35)), CP_BEAM);
        return vec2<f32>(o.x * 0.8, o.y);
    }
    let k = clamp(1.0 - abs(a) / select(tail * 1.6, long, a > 0.0), 0.0, 1.0);
    let tall = 1.0 + 2.3 * k * k;
    var girder = max(max(abs(ab - hw + 0.05) - max(0.18, thin), q.y - tall), max(-0.6 - q.y, ends));
    if px < 0.5 {
        // Open work between the ribs.
        let w = abs(fract(a / 2.6) - 0.5) * 2.6;
        girder = max(girder, -max(max(w - 1.05, q.y - tall + 0.35), 0.3 - q.y));
    }
    o = nearer(o, girder, CP_IRON);
    o = nearer(o, sd_box(vec3<f32>(a + tail - 1.2, q.y - 0.5, ab - hw - 0.45), vec3<f32>(1.2, 1.0, 0.45)), CP_WALL);
    // The barriers: up while the road is open.
    let near = q.x < c.reach.x;
    let bx = select(q.x - c.reach.x - gap - 1.2, q.x - back + 1.2, near);
    let bz = select(-q.z, q.z, near) + hw + 0.45;
    let lift = 1.4 * (1.0 - smoothstep(0.0, 0.12, c.state.x));
    let up = vec2<f32>(cos(lift), sin(lift));
    let pole = vec2<f32>(bz * up.x + (q.y - 1.3) * up.y, (q.y - 1.3) * up.x - bz * up.y);
    let span = 2.0 * hw + 0.6;
    o = nearer(o, sd_box(vec3<f32>(bx, q.y - 0.7, bz), vec3<f32>(max(0.28, thin), 0.9, max(0.28, thin))), CP_WHITE);
    let red = abs(fract(pole.x / 2.4) - 0.5) < 0.2;
    o = nearer(o, max(max(abs(bx), abs(pole.y)) - max(0.13, thin), abs(pole.x - span * 0.5) - span * 0.5), select(CP_WHITE, CP_DISC, red));
    return vec2<f32>(o.x * 0.8, o.y);
}

// A level crossing: boards between the rails, and two white gates that close either the road
// or the line.
fn level_sdf(q_in: vec3<f32>, c: CanalF, px: f32) -> vec2<f32> {
    let hw = c.dims.y;
    var o = vec2<f32>(sd_box(q_in + vec3<f32>(0.0, 0.42, 0.0), vec3<f32>(c.dims.x, 0.36, hw)), f32(CP_DECK));
    // The second gate is the first turned half round.
    let q = select(q_in, vec3<f32>(-q_in.x, q_in.y, -q_in.z), q_in.x > 0.0);
    let hinge = vec2<f32>(-c.dims.x - 0.6, -hw - 0.7);
    let turn = c.state.x * 1.5708;
    let dir = vec2<f32>(cos(turn), sin(turn));
    let rel = q.xz - hinge;
    let a = dot(rel, dir);
    let b = rel.y * dir.x - rel.x * dir.y;
    let long = 2.0 * hw + 1.2;
    let t = max(0.15, px * 0.42);
    let frame = max(abs(a - long * 0.5) - long * 0.5, abs(b) - t);
    var bars = min(abs(q.y - 2.3), abs(q.y - 0.7)) - t;
    bars = min(bars, abs(abs(a - long * 0.5) - long * 0.5 + t) - t);
    // A brace from the foot of the post to the head.
    bars = min(bars, abs(q.y - 0.7 - 1.6 * a / long) - t);
    o = nearer(o, max(max(frame, bars), max(q.y - 2.3 - t, 0.5 - q.y)), CP_WHITE);
    for (var k = 0; k < 2; k++) {
        let z = select(-hw - 0.7, hw + 0.7, k == 1);
        o = nearer(o, sd_post(vec3<f32>(q.x - hinge.x, q.y - 0.9, q.z - z), max(0.32, px * 0.45), 2.4), CP_WHITE);
    }
    o = nearer(o, max(length(vec2<f32>(a - long * 0.5, q.y - 1.6)) - max(0.75, px * 0.8), abs(b) - t - 0.08), CP_DISC);
    return vec2<f32>(o.x * 0.85, o.y);
}

// `p` runs along the face and down it.
fn crossing_paint(q: vec3<f32>, n: vec3<f32>, part: u32, c: CanalF, px: f32) -> Paint {
    let along = select(q.z, q.x, abs(n.z) > 0.5);
    switch part {
        case CP_WHITE: { return Paint(MAT_PLASTER, 0.9, 0.0); }
        case CP_DISC: { return Paint(MAT_TILE, 0.3, 0.0); }
        case CP_VOID: { return Paint(MAT_ENGINE, -2.0, 0.4); }
        case CP_IRON: { return Paint(MAT_ENGINE, 0.5, 0.0); }
        case CP_BEAM: { return Paint(MAT_BARK, 0.0, 0.0); }
        case CP_ROOF: { return Paint(MAT_ENGINE, 0.9, 0.0); }
        case CP_COPING: { return coping_paint(q.x, c.look.z, c.look.y, px); }
        case CP_ROAD: {
            let k = hash2(vec2<i32>(floor(q.xz / max(0.9, px))), 311u);
            if c.look.x == CANAL_ARCH && c.works.w > 0.0 {
                return Paint(MAT_BALLAST, (k - 0.5) * 0.7, 0.0); // it carries the railway
            }
            return Paint(MAT_SOIL, 0.75 + (k - 0.5) * 0.7, 0.0);
        }
        case CP_DECK: {
            let x = select(q.x, swing_leaf(q, c).x, c.look.x == CANAL_SWING);
            let k = hash2(vec2<i32>(i32(floor(x / max(0.7, px))), 5), 312u);
            return Paint(MAT_BARK, 0.75 + (k - 0.5) * 1.0, 0.0);
        }
        default: {}
    }
    if c.look.x == CANAL_ARCH && abs(n.z) > 0.7 {
        // The ring of the arch in dressed stone.
        let ring = arch_open(q.x, q.y, q.z, c);
        if ring < max(0.9, px) && q.y > c.dims.w - 1.05 - c.dims.z * 0.75 {
            let k = floor(q.x / max(0.9, px));
            return Paint(MAT_PLASTER, -0.1 + (hash2(vec2<i32>(i32(k), 9), 313u) - 0.5) * 0.6, 0.0);
        }
    }
    let wet = select(0.0, 0.6, c.look.x != CANAL_LEVEL && q.y < 0.9 - c.works.y && (c.look.x != CANAL_CULVERT || q.y < 0.9 + select(c.reach.y, c.reach.x, q.z > 0.0)));
    var o = canal_stone(vec2<f32>(along, -q.y), c.look.z, c.look.y, wet, px);
    o.ao = 0.2 * (1.0 - smoothstep(0.0, 0.5, abs(n.z))) * step(q.y, -0.5);
    return o;
}

fn canal_sdf(q: vec3<f32>, c: CanalF, px: f32, still: bool) -> vec2<f32> {
    switch c.look.x {
        case CANAL_LOCK: { return lock_sdf(q, c, px, still); }
        case CANAL_TROUGH: { return trough_sdf(q, c, px); }
        case CANAL_ARCH: { return arch_sdf(q, c, px); }
        case CANAL_LEAVES: { return leaves_sdf(q, c, px); }
        case CANAL_CULVERT: { return culvert_sdf(q, c, px); }
        case CANAL_SWING: { return swing_sdf(q, c, px); }
        case CANAL_LEVEL: { return level_sdf(q, c, px); }
        case CANAL_WAKE, CANAL_BOW: { return vec2<f32>(q.y, f32(CP_WATER)); }
        default: {}
    }
    var o: vec2<f32>;
    switch c.look.y {
        case CLASS_NARROW: { o = narrowboat_sdf(q, c, px); }
        case CLASS_BROAD: { o = barge_sdf(q, c, px); }
        default: { o = steamer_sdf(q, c, px); }
    }
    return vec2<f32>(o.x * 0.9, o.y);
}

// --- Paint -----------------------------------------------------------------------------------

// Walling in the country's stone, in courses as big as the work: brick by the course, ashlar
// for barges, great blocks for ships. `wet`: 0 dry .. 1 just uncovered.
fn canal_stone(p: vec2<f32>, stone: u32, class_: u32, wet: f32, px: f32) -> Paint {
    var cell = select(vec2<f32>(1.5, 0.75), vec2<f32>(2.4, 1.2), class_ == CLASS_BROAD);
    if class_ == CLASS_SHIP {
        cell = vec2<f32>(6.0, 3.0);
    }
    if stone == STONE_BRICK && class_ != CLASS_SHIP {
        cell = vec2<f32>(0.8, 0.4);
    }
    let l = laid(p, cell, 0.0, px, 291u);
    let grain = smoothstep(0.9, 1.8, l.z);
    let v = (l.x - 0.5) * mix(0.5, 1.1, grain);
    let joint = l.z > 2.6 && l.y < 1.2 / l.z;
    var o: Paint;
    switch stone {
        case STONE_BRICK: { o = Paint(MAT_TILE, 0.1 + v, 0.0); }
        case STONE_PALE: { o = Paint(MAT_PLASTER, -0.8 + v, 0.0); }
        case STONE_BUFF: { o = Paint(MAT_SAND, -0.9 + v, 0.0); }
        default: { o = Paint(MAT_BALLAST, -0.2 + v, 0.0); }
    }
    if joint {
        o.tone -= 0.8;
    }
    // Weed and slime where the water has just been.
    if wet > 0.0 {
        let slime = hash2(vec2<i32>(floor(p / vec2<f32>(max(0.7, px), max(1.6, px)))), 292u);
        if slime < wet * 0.55 {
            return Paint(MAT_MOSS, -1.6 + slime, 0.1);
        }
        o.tone -= 1.1 * wet;
    }
    return o;
}

// The dressed edge that boats and ropes rub: always the palest thing about a lock.
fn coping_paint(s: f32, stone: u32, class_: u32, px: f32) -> Paint {
    let long = max(select(1.8, 5.0, class_ == CLASS_SHIP), px * 2.0);
    let k = hash2(vec2<i32>(i32(floor(s / long)), 5), 293u);
    let seam = fract(s / long) * long < px * 0.9 && px < 0.5;
    let mat = select(MAT_PLASTER, MAT_SAND, stone == STONE_BUFF);
    let base = select(0.5, -0.2, stone == STONE_DARK);
    return Paint(mat, base + (k - 0.5) * 0.6 - select(0.0, 0.8, seam), 0.0);
}

// Water held by walls. `foam` 0..1; `sun`: toward it, in the solid's frame; `deep` m of water;
// `shaded`: a wall stands between it and the sun.
fn held_water(at: vec2<f32>, foam: f32, deep: f32, shaded: bool, time_s: f32, px: f32) -> Paint {
    // The same bands as on the ground (art/ground.wgsl `water_look`).
    let absorb = 0.55 * exp(-deep / WATER_ABSORB_M) + 0.45 * exp(-deep / (WATER_ABSORB_M * 9.0));
    var level = 0.6 + 2.7 * absorb;
    let sp = max(px, 0.35);
    // Slow glints, each fading in and out where it lies.
    let c = vec2<i32>(floor(at / vec2<f32>(sp * 5.0, sp)));
    let r = hash2(c, 294u);
    let glint = fract(r * 7.0 + time_s * 0.13);
    if r > 0.93 && glint < 0.45 {
        level += 0.9;
    }
    if shaded {
        level -= 1.0;
    }
    if foam > 0.02 {
        // Boils: rounds of white that swell, drift off and break.
        let q1 = at / max(2.6, px * 5.0) + vec2<f32>(time_s * 0.9, 0.0);
        let q2 = at / max(1.2, px * 2.4) - vec2<f32>(time_s * 0.6, time_s * 0.75);
        let boil = vnoise(q1, 295u) * 0.6 + vnoise(q2, 296u) * 0.4;
        if boil > 1.02 - foam * 0.62 {
            level = 5.0;
        } else if boil > 0.92 - foam * 0.62 {
            level = max(level, 4.0);
        }
    }
    return Paint(MAT_WATER, clamp(floor(level + 0.5), 0.0, 5.0) - 3.0, 0.0);
}

fn lock_paint(q: vec3<f32>, n: vec3<f32>, part: u32, c: CanalF, px: f32, sun: vec3<f32>, time_s: f32) -> Paint {
    let class_ = c.look.y;
    let stone = c.look.z;
    let hl = c.dims.x;
    let half = c.dims.y;
    let lift = c.dims.w;
    let st = lock_state(q.z, c);
    let zc = chamber_z(q.z, c);
    switch part {
        case CP_WATER: {
            let level = lock_water(q, c);
            let lean = max(half - abs(zc), 0.0) * MITRE;
            // Shade of the wall toward the sun.
            let rise = lift + c.works.y - level;
            let reach = rise / max(sun.y, 0.1) * abs(sun.z);
            let zl = select(q.z, (abs(q.z) - c.dims.z) * sign(q.z), c.dims.z > 0.0);
            let shaded = select(half - zl, half + zl, sun.z < 0.0) < reach && abs(q.x) < hl + 3.0;
            var foam = 0.0;
            let inside = q.x > -hl - lean && q.x < hl - lean;
            if inside && st.w > 0.0 {
                // Filling: it wells up under the upper gates and runs down the chamber.
                foam = st.w * (1.0 - smoothstep(-hl, hl * 0.7, q.x)) * 1.15;
            } else if q.x >= hl - lean && st.w < 0.0 {
                foam = -st.w * 1.1;
            }
            // Gates always leak a little.
            if inside && st.y < 0.05 && q.x + hl + lean < 1.6 {
                foam = max(foam, 0.35 * clamp((lift - st.x) / lift, 0.0, 1.0));
            }
            return held_water(q.xz, foam, c.works.w * 0.8, shaded, time_s, px);
        }
        case CP_GATE: {
            if class_ == CLASS_SHIP {
                // Iron plates in rows, riveted ribs, a tide of rust to the water's reach.
                let rows = max(2.6, px * 2.0);
                let row = floor(q.y / rows);
                let rib = fract(q.y / rows) * rows < max(0.4, px);
                let rust = hash2(vec2<i32>(i32(floor(q.z / max(1.2, px))), i32(row)), 297u);
                if rust > 0.82 && q.y < lift - 1.0 {
                    return Paint(MAT_TILE, -1.2, 0.0);
                }
                return Paint(MAT_ENGINE, select(0.3, 1.1, rib) + (rust - 0.5) * 0.5, 0.0);
            }
            // Tarred planks and rails; water spurts through the joints of a shut gate that
            // holds a head.
            let board = max(0.55, px);
            let k = hash2(vec2<i32>(i32(floor(q.z / board)), 7), 298u);
            let rail = fract(q.y / 2.2) * 2.2 < max(0.35, px * 0.8);
            let lower = q.x > 0.0;
            let head = select(lift - st.x, st.x, lower);
            let shut = select(st.y, st.z, lower) < 0.05;
            if shut && head > 0.8 && k > 0.84 && n.x > 0.2 {
                let run = hash2(vec2<i32>(i32(floor(q.z / board)), i32(floor(q.y / max(0.8, px) + time_s * 7.0))), 299u);
                if run > 0.3 {
                    return Paint(MAT_SNOW, -0.8, 0.0);
                }
            }
            let below = q.y < select(lift, st.x, lower) - 0.3;
            return Paint(MAT_BARK, select(0.0, 0.6, rail) + (k - 0.5) * 0.7 - select(0.0, 0.5, below), 0.05);
        }
        case CP_BEAM: {
            // Black beams with white ends, to be seen in the dark.
            let tip = abs(zc) > half * 1.9 || (abs(q.x) > hl + half * 1.1 && class_ != CLASS_SHIP);
            if tip {
                return Paint(MAT_PLASTER, 1.0, 0.0);
            }
            return Paint(MAT_BARK, select(-0.6, 0.4, n.y > 0.6), 0.0);
        }
        case CP_IRON: { return Paint(MAT_IRON, 0.2, 0.0); }
        case CP_LAMP: { return Paint(MAT_THATCH, 1.6, 0.0); }
        case CP_COPING: {
            if class_ == CLASS_SHIP && abs(abs(q.z) - lock_width(q.x, c)) < max(0.8, px) {
                // A painted warning edge along the drop.
                let stripe = fract(q.x / max(5.0, px * 4.0)) < 0.5;
                return Paint(select(MAT_IRON, MAT_THATCH, stripe), select(0.2, 0.9, stripe), 0.0);
            }
            return coping_paint(q.x, stone, class_, px);
        }
        case CP_HOUSE: {
            let y = q.y - lift - c.works.y;
            let glazed = abs(y - 12.0) < 1.5 || abs(y - 2.6) < 1.2 || abs(y - 6.4) < 1.2;
            let across = select(q.z, q.x, abs(n.z) > 0.6);
            let pane = abs(fract(across / 2.8) - 0.5) < 0.32;
            if glazed && pane && abs(n.y) < 0.5 && abs(q.x) < 12.0 {
                return Paint(MAT_IRON, 0.4, 0.05);
            }
            return Paint(MAT_PLASTER, 0.5, 0.0);
        }
        case CP_ROOF: {
            let l = laid(vec2<f32>(q.x + q.z, q.y), vec2<f32>(0.9, 0.6), 0.2, px, 301u);
            return Paint(select(MAT_TILE, MAT_BALLAST, stone == STONE_DARK), 0.4 + (l.x - 0.5) * 0.8, 0.0);
        }
        default: {}
    }
    // Walls. Below the upper level the chamber's faces are wet by turns.
    let face = vec2<f32>(select(q.z, q.x, abs(n.z) > 0.5), -q.y);
    // (From the point of the upper gates: the sill under them is as wet as the walls.)
    let in_chamber = q.x > -hl - half * MITRE - 2.0 && q.x < hl + 2.0;
    var wet = 0.0;
    if in_chamber && n.y < 0.5 {
        wet = 1.0 - smoothstep(lift - 0.8, lift + 0.1, q.y);
        // Drier the longer since the water left.
        wet *= 0.65 + 0.35 * (1.0 - smoothstep(0.0, max(lift, 1.0), q.y - st.x));
    } else if n.y < 0.5 {
        wet = 1.0 - smoothstep(0.2, 0.9, q.y - select(0.0, lift, q.x < 0.0));
    }
    var o = canal_stone(face, stone, class_, wet, px);
    // A ladder let into the wall.
    if in_chamber && abs(n.z) > 0.6 && px < 0.7 {
        let lx = abs(abs(q.x) - hl * 0.5);
        if lx < 0.5 && fract(q.y / 0.8) < 0.45 {
            return Paint(MAT_IRON, 0.0, 0.1);
        }
    }
    return o;
}

fn trough_paint(q_in: vec3<f32>, n: vec3<f32>, part: u32, c: CanalF, px: f32, time_s: f32) -> Paint {
    let q = vec3<f32>(q_in.x, q_in.y, q_in.z - 0.5 * c.state.x * q_in.x * q_in.x);
    let s = q.x + c.state.y;
    if part == CP_WATER {
        return held_water(vec2<f32>(s, q.z), 0.0, c.works.w, false, time_s, px);
    }
    if part == CP_COPING {
        return coping_paint(s, c.look.z, c.look.y, px);
    }
    if n.y > 0.6 && q.z > c.works.z {
        let k = hash2(vec2<i32>(floor(vec2<f32>(s, q.z) / max(0.7, px))), 302u);
        return Paint(MAT_SOIL, 0.6 + (k - 0.5) * 0.7, 0.0); // the towpath
    }
    let foot = -c.works.w - 0.9;
    let bay = c.state.z;
    let a = (fract(s / bay) - 0.5) * bay;
    let rad = bay * 0.5 - 1.3;
    let ring = length(vec2<f32>(a, q.y - foot + rad)) - rad;
    if abs(n.z) > 0.7 && q.y > foot - rad && q.y < foot + 1.0 && ring < max(1.0, px) && ring > -0.3 {
        let k = floor(atan2(q.y - foot + rad, a) * rad / max(1.0, px));
        return Paint(MAT_PLASTER, -0.1 + (hash2(vec2<i32>(i32(k), 9), 303u) - 0.5) * 0.6, 0.0);
    }
    // The odd weep of lime down the face from the trough.
    let weep = hash2(vec2<i32>(i32(floor(s / max(0.9, px))), 11), 304u);
    let wet = select(0.0, 0.7, weep > 0.9 && q.y < 0.0 && abs(n.z) > 0.6);
    var o = canal_stone(vec2<f32>(select(q.z, s, abs(n.z) > 0.5), -q.y), c.look.z, c.look.y, wet, px);
    o.ao = 0.14 * (1.0 - smoothstep(0.0, 0.5, abs(n.z))) * step(q.y, foot);
    return o;
}

fn boat_paint(q: vec3<f32>, n: vec3<f32>, part: u32, c: CanalF, px: f32) -> Paint {
    let class_ = c.look.y;
    let own = hash2(vec2<i32>(i32(c.look.w), 5), 305u);
    let hl = c.dims.x;
    let plank = hash2(vec2<i32>(i32(floor(q.x / max(1.6, px))), i32(floor(q.y / max(0.45, px)))), 306u);
    switch part {
        case CP_HULL: {
            if class_ == CLASS_SHIP {
                if q.y < 0.9 {
                    return Paint(MAT_CRIMSON, 0.2, 0.1); // boot topping
                }
                let line = abs(q.y - 4.7) < max(0.28, px * 0.5);
                return Paint(select(MAT_IRON, MAT_PLASTER, line), select(-0.1 + (plank - 0.5) * 0.25, 0.9, line), 0.0);
            }
            // Tarred below, a painted strake along the gunwale and a bright stem.
            let strake = q.y > select(0.55, 1.15, class_ == CLASS_BROAD);
            if strake {
                let mat = select(MAT_CRIMSON, MAT_ENGINE, own > 0.5);
                return Paint(select(mat, MAT_THATCH, q.x > hl * 0.8), 0.8, 0.0);
            }
            return Paint(MAT_BARK, -0.9 + (plank - 0.5) * 0.6, 0.1);
        }
        case CP_CABIN: {
            if class_ == CLASS_SHIP {
                let port = abs(fract(q.x / 2.6) - 0.5) < 0.24 && abs(fract(q.y / 3.4) - 0.5) < 0.2;
                return Paint(select(MAT_PLASTER, MAT_IRON, port && abs(n.z) > 0.6 && px < 0.9), select(0.9, 0.3, port), 0.0);
            }
            // Panels: one colour framed in another, with a pale rose in the middle of each.
            let bay = 2.4;
            let u_ = (fract(q.x / bay) - 0.5) * bay;
            let v = q.y - 1.65;
            if abs(n.z) > 0.6 && abs(u_) < 0.85 && abs(v) < 0.5 {
                if u_ * u_ + v * v < 0.09 && px < 0.5 {
                    return Paint(MAT_PLASTER, 1.2, 0.0);
                }
                return Paint(select(MAT_CRIMSON, MAT_ENGINE, own < 0.5), 0.9, 0.0);
            }
            return Paint(select(MAT_THATCH, MAT_CRIMSON, own < 0.5), 0.7, 0.0);
        }
        case CP_DECK: {
            let mat = select(MAT_BARK, MAT_SAND, class_ == CLASS_SHIP);
            let board = hash2(vec2<i32>(i32(floor(q.z / max(0.6, px))), 4), 307u);
            return Paint(select(mat, MAT_CRIMSON, class_ == CLASS_NARROW), select(0.6, -0.4, class_ == CLASS_SHIP) + (board - 0.5) * 0.6, 0.0);
        }
        case CP_LOAD: {
            if class_ == CLASS_NARROW && (c.look.w & 1u) == 1u {
                let k = hash2(vec2<i32>(floor(q.xz / max(0.5, px))), 308u);
                return Paint(MAT_IRON, -0.7 + k, 0.0); // coal
            }
            let fold = fract(q.x / 2.3) * 2.3 < max(0.25, px * 0.8);
            return Paint(MAT_BALLAST, select(0.7, -0.5, fold), 0.0);
        }
        case CP_SAIL: {
            // Cloth dressed with ochre and oil: seams from head to foot, one pale patch.
            let seam = fract(q.x / 1.9) * 1.9 < max(0.2, px * 0.7);
            let old = vnoise(q.xy / 3.5, 309u);
            return Paint(MAT_TILE, 0.7 + (old - 0.5) * 1.0 - select(0.0, 0.6, seam), 0.0);
        }
        case CP_FUNNEL: {
            if class_ == CLASS_SHIP {
                let top = q.y > 18.6;
                let band = q.y > 16.2 && q.y < 17.6;
                return Paint(select(select(MAT_THATCH, MAT_CRIMSON, band), MAT_IRON, top), select(0.8, -0.4, top), 0.0);
            }
            return Paint(select(MAT_IRON, MAT_THATCH, abs(q.y - 3.3) < 0.15), 0.0, 0.0);
        }
        default: { return Paint(MAT_BARK, 0.7, 0.0); }
    }
}

// The water a boat has churned: broken white close astern, fraying at its edges and settling
// into flecks. A piece (canal.rs `wake`) lies along the canal's middle.
// `dims`: half length, half width, metres astern at each end; `works`: how stirred the water
// is and the boat's line, at each end; `state.x`: the boat's half width. Material 0 is a hole.
fn wake_paint(q: vec3<f32>, c: CanalF, px: f32) -> Paint {
    let t = clamp(q.x / max(c.dims.x, 0.01) * 0.5 + 0.5, 0.0, 1.0);
    let half = c.state.x;
    let back = clamp(mix(c.dims.z, c.dims.w, t) / (half * 15.0), 0.0, 1.0);
    let off = abs(q.z - mix(c.works.z, c.works.w, t)) / (half * (0.66 + 0.7 * back));
    if abs(q.x) > c.dims.x || off > 1.0 {
        return Paint(0u, 0.0, 0.0);
    }
    // World-fixed, so the water stays where it was stirred and the boat draws away from it.
    let along = vec2<f32>(cos(c.pos_yaw.w), sin(c.pos_yaw.w));
    let w = c.pos_yaw.xz + u.origin.xz + along * q.x + vec2<f32>(-along.y, along.x) * q.z;
    let boil = vnoise(w / max(half * 0.42, px * 3.0), 311u) * 0.65 + vnoise(w / max(half * 0.14, px * 1.4), 313u) * 0.35;
    let stir = mix(c.works.x, c.works.y, t) * (1.0 - back) * (1.0 - off * off);
    if boil > 0.12 + stir * 0.66 || stir < 0.03 {
        return Paint(0u, 0.0, 0.0);
    }
    return Paint(MAT_WATER, select(1.0, 2.0, boil < stir * 0.42), 0.0);
}

// The wave a boat throws aside at its stem: a curl of white either side that peels off the
// bows, highest at the shoulder, and breaks up along the hull. Higher and longer the faster it
// goes (`dims.z`: how hard it works the water).
fn bow_paint(q: vec3<f32>, c: CanalF, px: f32) -> Paint {
    let half = c.dims.y;
    let force = c.dims.z;
    let s = (c.dims.x * 1.01 - q.x) / (half * (1.6 + 3.6 * force)); // from the stem to its tail
    if s < 0.0 || s > 1.0 {
        return Paint(0u, 0.0, 0.0);
    }
    var bow = 3.4;
    if c.look.y == CLASS_BROAD {
        bow = 5.0;
    } else if c.look.y == CLASS_SHIP {
        bow = c.dims.x * 0.42;
    }
    let hull = hull_half(min(q.x, c.dims.x), c.dims.x, half, bow, 1.6);
    let crest = hull + half * force * 0.85 * pow(s, 1.2);
    let thick = half * 0.5 * force * smoothstep(0.03, 0.22, s) * (1.0 - s);
    let in_ = (crest + thick * 0.5 - abs(q.z)) / max(thick, px * 0.6); // 0 at its outer edge, 1 inside
    if in_ < 0.0 || in_ > 1.7 || thick < px * 0.25 {
        return Paint(0u, 0.0, 0.0);
    }
    let along = vec2<f32>(cos(c.pos_yaw.w), sin(c.pos_yaw.w));
    let w = c.pos_yaw.xz + u.origin.xz + along * q.x + vec2<f32>(-along.y, along.x) * q.z;
    let foam = vnoise(w / max(half * 0.16, px * 1.5), 312u);
    // Solid at the shoulder, more and more broken aft and on its inner side.
    let whole = 1.25 - s * 0.95 - max(in_ - 0.6, 0.0) * 0.6;
    if foam > whole {
        return Paint(0u, 0.0, 0.0);
    }
    return Paint(MAT_WATER, select(1.0, 2.0, foam < whole - 0.2 - 0.45 * in_), 0.0);
}

fn canal_paint(q: vec3<f32>, n: vec3<f32>, part: u32, c: CanalF, px: f32, sun: vec3<f32>, time_s: f32) -> Paint {
    switch c.look.x {
        case CANAL_LOCK: { return lock_paint(q, n, part, c, px, sun, time_s); }
        case CANAL_TROUGH: { return trough_paint(q, n, part, c, px, time_s); }
        case CANAL_ARCH, CANAL_LEAVES, CANAL_LEVEL, CANAL_SWING, CANAL_CULVERT: { return crossing_paint(q, n, part, c, px); }
        case CANAL_WAKE: { return wake_paint(q, c, px); }
        case CANAL_BOW: { return bow_paint(q, c, px); }
        default: { return boat_paint(q, n, part, c, px); }
    }
}
