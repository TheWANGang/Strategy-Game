// ART DIRECTION: railways (see art/README.md). Prepended to the forest shader
// (src/cdlod/shaders.rs).
//
// Track, structures, engines and carriages, each a signed distance field in a frame that runs
// along the line: x forward, y up from rail level, z across. Sizes are as drawn, twice true
// size like the houses beside them.
//
// Every level stands in for the next, as on the roofs. Close up a track is two bright rails
// over dark sleepers in pale ballast; further out the sleepers join up in twos and fours, never
// finer than a couple of art pixels, and once the rails are gone what is left is a pale line
// with dark ticks across it: the sign a map uses for a railway.
//
// The engine (rail_fields.wgsl) places the solids, draws their boxes and traces this field.

// Keep in step with `Kind` in railway.rs.
const RAIL_TRACK: u32 = 0u;
const RAIL_VIADUCT: u32 = 1u;
const RAIL_PORTAL: u32 = 2u;
const RAIL_PLATFORM: u32 = 3u;
const RAIL_POLE: u32 = 4u;
const RAIL_LOCO: u32 = 5u;
const RAIL_TENDER: u32 = 6u;
const RAIL_COACH: u32 = 7u;
const RAIL_WAGON: u32 = 8u;
const RAIL_TOWER: u32 = 9u;
const RAIL_SIGNAL: u32 = 10u;

const GAUGE_HALF_M: f32 = 1.45;
const SLEEPER_HALF_M: f32 = 2.6;
const SLEEPER_PITCH_M: f32 = 1.35;
const BALLAST_HALF_M: f32 = 3.5; // at the top; it slopes out to the formation
const VIADUCT_HALF_M: f32 = 4.5;
const DECK_M: f32 = 1.0; // rail level over a viaduct's masonry
const PLATFORM_IN_M: f32 = 3.5;
const PLATFORM_OUT_M: f32 = 9.5;
const PLATFORM_TOP_M: f32 = 1.5;
const CHIMNEY_AT: f32 = 0.16; // railway.rs
const WHEEL_M: f32 = 1.45;    // driving wheel's radius
const CAR_HALF_M: f32 = 2.75;

// What a hit belongs to.
const RP_BODY: u32 = 0u;
const RP_ROOF: u32 = 1u;
const RP_IRON: u32 = 2u;  // frames, wheels, smokebox
const RP_LOAD: u32 = 3u;
const RP_BOILER: u32 = 4u;
const RP_RED: u32 = 5u;   // buffer beam
const RP_WHEEL: u32 = 6u;
const RP_BRASS: u32 = 7u;

// Half-size of the box a piece is traced in; it reaches `anchor.w` down.
fn rail_half(r: RailF, px: f32) -> vec3<f32> {
    let hl = r.run.x * 0.5;
    switch r.look.x {
        case RAIL_TRACK: { return vec3<f32>(hl + 0.05, 0.5, max(BALLAST_HALF_M + 1.4, px)); }
        case RAIL_VIADUCT: { return vec3<f32>(hl + 0.05, select(1.2, span_rise(r) + 1.0 + px * 0.5, r.look.y == 1u), VIADUCT_HALF_M + 0.6 + px * 0.5); }
        case RAIL_PORTAL: { return vec3<f32>(2.0, 13.0, 13.0); }
        case RAIL_PLATFORM: { return vec3<f32>(hl + 0.05, 9.0, PLATFORM_OUT_M + 0.5); }
        case RAIL_POLE: { return vec3<f32>(1.0 + px, 14.0, 10.5 + px); }
        case RAIL_TOWER: { return vec3<f32>(3.0 + px, tower_top(r) + 3.5 + px, 8.0 + px); }
        case RAIL_SIGNAL: { return vec3<f32>(1.0 + px, 11.5 + px, 9.5 + px); }
        default: { return vec3<f32>(hl + px * 0.5, 9.4 + px, max(3.3, px)); }
    }
}

fn sd_box2(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
}

// An upright round post, and a round bar along x.
fn sd_post(p: vec3<f32>, r: f32, half_y: f32) -> f32 {
    return max(length(p.xz) - r, abs(p.y) - half_y);
}
fn sd_barrel(p: vec3<f32>, r: f32, half_x: f32) -> f32 {
    return max(length(p.yz) - r, abs(p.x) - half_x);
}

// Keeps the nearer of two parts.
fn nearer(a: vec2<f32>, d: f32, part: u32) -> vec2<f32> {
    return select(a, vec2<f32>(d, f32(part)), d < a.x);
}

fn track_sdf(q: vec3<f32>, r: RailF, px: f32) -> f32 {
    let end = abs(q.x) - r.run.x * 0.5 - 0.03;
    // Never thinner than a dab and a half, so the line holds together from afar.
    let hw = max(BALLAST_HALF_M, px * 0.72);
    let top = -0.45;
    var d = max(q.y - top, (abs(q.z) - hw - (top - q.y) * 1.3) * 0.6);
    if px < 0.9 {
        let rail = sd_box2(vec2<f32>(abs(q.z) - GAUGE_HALF_M, q.y + 0.22), vec2<f32>(max(0.13, px * 0.42), 0.22));
        d = min(d, rail);
    }
    return max(d, end);
}

// An iron span over a canal (look.y 1; `look.w` is its length): how high its arch stands.
fn span_rise(r: RailF) -> f32 {
    return clamp(bitcast<f32>(r.look.w) * 0.17, 2.6, 17.0);
}

// Two bowed girders with the deck hung between them, so nothing stands in the water.
fn span_sdf(q: vec3<f32>, r: RailF, px: f32) -> f32 {
    let long = bitcast<f32>(r.look.w);
    let s = q.x + r.run.w;
    let end = abs(q.x) - r.run.x * 0.5 - 0.03;
    let t = clamp(s / long, 0.0, 1.0);
    let bow = -DECK_M + span_rise(r) * 4.0 * t * (1.0 - t);
    let thin = max(0.16, px * 0.36);
    let side = abs(abs(q.z) - VIADUCT_HALF_M) - max(0.3, px * 0.4);
    let hung = max(q.y - bow, -DECK_M - q.y);
    let gap = long / max(round(long / 7.0), 2.0);
    let a = (fract(s / gap) - 0.5) * gap;
    let hanger = gap * 0.5 - abs(a) - thin;
    // Lattice between the hangers, crossing at half height.
    let lean = (q.y - (bow - DECK_M) * 0.5) * gap / max(bow + DECK_M, 1.0);
    let lattice = min(abs(a - lean), abs(a + lean)) * 0.7 - thin * 0.6;
    var d = max(min(hanger, lattice), hung);
    d = min(d, (abs(q.y - bow) - max(0.45, px * 0.55)) * 0.75);
    d = min(d, abs(q.y + DECK_M + 0.2) - max(0.75, px * 0.6));
    d = max(d, side);
    // The deck, and ties overhead where there is room for a train under them.
    d = min(d, max(abs(q.z) - VIADUCT_HALF_M, abs(q.y + DECK_M + 0.45) - 0.45));
    let tie = max(max(hanger, abs(q.y - bow) - thin), abs(q.z) - VIADUCT_HALF_M);
    d = min(d, max(tie, 9.0 - bow));
    return max(d, end) * 0.8;
}

fn span_paint(q: vec3<f32>, n: vec3<f32>, r: RailF, px: f32) -> Paint {
    if n.y > 0.6 && q.y < -DECK_M + 0.3 && abs(q.z) < VIADUCT_HALF_M - 0.35 {
        return Paint(MAT_BALLAST, -0.3, 0.1);
    }
    let s = q.x + r.run.w;
    // Plates of red lead paint, rust weeping here and there.
    let k = hash2(vec2<i32>(floor(vec2<f32>(s, q.y) / max(1.5, px))), 276u);
    return Paint(MAT_TILE, select(-1.0, 0.1, n.y > 0.5) + (k - 0.5) * 0.7, 0.0);
}

// Arches between piers, counted from the structure's end.
fn viaduct_sdf(q: vec3<f32>, r: RailF, px: f32) -> f32 {
    if r.look.y == 1u {
        return span_sdf(q, r, px);
    }
    let bay = bitcast<f32>(r.look.w);
    let s = q.x + r.run.w;
    let end = abs(q.x) - r.run.x * 0.5 - 0.03;
    let a = (fract(s / bay) - 0.5) * bay;
    let rad = bay * 0.5 - 1.35;
    let crown = -DECK_M - 1.5;
    let arch = select(abs(a), length(vec2<f32>(a, q.y - crown + rad)), q.y > crown - rad) - rad;
    // Piers taper upward a little; the parapet stands on a string course.
    let batter = clamp((-q.y - 6.0) * 0.03, 0.0, 1.2);
    let wall = max(abs(q.z) - VIADUCT_HALF_M + 0.35 - batter, q.y + DECK_M);
    let thick = max(0.3, px * 0.42);
    let parapet = sd_box2(vec2<f32>(abs(q.z) - VIADUCT_HALF_M + thick, q.y + 0.2), vec2<f32>(thick, 1.2));
    let course = sd_box2(vec2<f32>(abs(q.z) - VIADUCT_HALF_M + 0.3, q.y + DECK_M + 0.5), vec2<f32>(0.55, max(0.3, px * 0.4)));
    return max(min(min(max(wall, -arch), parapet), course), end) * 0.85;
}

fn portal_sdf(q: vec3<f32>, r: RailF, px: f32) -> vec2<f32> {
    let wall = sd_box(q - vec3<f32>(0.0, 4.0, 0.0), vec3<f32>(1.0, 8.0, 12.0));
    let mouth = select(abs(q.z), length(vec2<f32>(q.z, q.y - 5.0)), q.y > 5.0) - 4.2;
    var o = vec2<f32>(max(wall, -max(mouth, -q.x - 0.7)), f32(RP_BODY));
    o = nearer(o, sd_box(q - vec3<f32>(-0.4, 12.2, 0.0), vec3<f32>(1.3, max(0.45, px * 0.5), 12.4)), RP_ROOF);
    return o;
}

// A stone-edged platform with a glazed-iron canopy over its middle, ramps at its ends.
fn platform_sdf(q: vec3<f32>, r: RailF, px: f32) -> vec2<f32> {
    let hl = r.run.x * 0.5;
    var top = PLATFORM_TOP_M;
    if r.look.y == 1u {
        top = min(top, (q.x + hl) * 0.16 - 0.9);
    } else if r.look.y == 2u {
        top = min(top, (hl - q.x) * 0.16 - 0.9);
    }
    let mid = (PLATFORM_IN_M + PLATFORM_OUT_M) * 0.5;
    let half = (PLATFORM_OUT_M - PLATFORM_IN_M) * 0.5;
    let end = abs(q.x) - hl - 0.03;
    var o = vec2<f32>(max(max(abs(q.z - mid) - half, q.y - top), end), f32(RP_BODY));
    if r.look.y == 0u {
        // Two leaves meeting in a valley over a row of posts.
        let lean = 7.0 + abs(q.z - mid) * 0.22;
        let leaf = max(max(abs(q.y - lean) - max(0.22, px * 0.4), abs(q.z - mid) - half + 0.2), end);
        o = nearer(o, leaf, RP_ROOF);
        let gap = 8.0;
        let x = (fract((q.x + hl) / gap) - 0.5) * gap;
        let post = max(length(vec2<f32>(x, q.z - mid)) - max(0.2, px * 0.4), max(q.y - 7.0, end));
        o = nearer(o, post, RP_IRON);
    }
    return vec2<f32>(o.x * 0.9, o.y);
}

// A lift bridge's tower (`look.y`: how far the span rises, `look.w`: how far it has risen,
// f32 bits): four braced posts on stone feet, sheaves on top, a counterweight on cables that
// sinks as the span goes up.
fn tower_top(r: RailF) -> f32 {
    return bitcast<f32>(r.look.y) + 12.0;
}

const TOWER_Z_M: f32 = 6.1;

fn tower_sdf(q: vec3<f32>, r: RailF, px: f32) -> vec2<f32> {
    let top = tower_top(r);
    let t = max(0.34, px * 0.42);
    let z = abs(q.z) - TOWER_Z_M;
    let shaft = max(q.y - top, -DECK_M - q.y);
    // Feet of stone down to the ground, clear of the line's own masonry.
    var o = vec2<f32>(max(sd_box2(vec2<f32>(q.x, z), vec2<f32>(2.5, 1.2)), q.y + DECK_M), f32(RP_BODY));
    let posts = max(sd_box2(vec2<f32>(abs(q.x) - 1.7, z), vec2<f32>(t)), shaft);
    o = nearer(o, posts, RP_RED);
    // Bracing up the sides, and portals across above the trains.
    let step = 5.0;
    let y = (fract((q.y + DECK_M) / step) - 0.5) * step;
    let thin = max(0.15, px * 0.34);
    let brace = min(abs(y - q.x * 1.45), abs(y + q.x * 1.45)) * 0.57 - thin;
    let rung = step * 0.5 - abs(y) - thin;
    o = nearer(o, max(max(min(brace, rung), max(abs(z) - thin, abs(q.x) - 1.7)), shaft), RP_RED);
    let across = max(max(rung, abs(abs(q.x) - 1.7) - thin), abs(q.z) - TOWER_Z_M);
    o = nearer(o, max(across, max(10.0 - q.y, q.y - top)), RP_RED);
    // The head: a platform, and a sheave over each girder.
    o = nearer(o, sd_box(q - vec3<f32>(0.0, top, 0.0), vec3<f32>(2.7, max(0.4, px * 0.5), TOWER_Z_M + 0.9)), RP_RED);
    let wheel = max(length(vec2<f32>(q.x, q.y - top - 1.3)) - 1.7, abs(abs(q.z) - VIADUCT_HALF_M) - max(0.35, px * 0.45));
    o = nearer(o, wheel, RP_IRON);
    let hang = top - 2.6 - bitcast<f32>(r.look.w);
    o = nearer(o, sd_box(q - vec3<f32>(0.0, hang, 0.0), vec3<f32>(1.0, 1.7, 4.2)), RP_LOAD);
    let rope = max(length(vec2<f32>(q.x, abs(q.z) - 3.4)) - max(0.1, px * 0.3), max(hang - q.y, q.y - top));
    o = nearer(o, rope, RP_IRON);
    return vec2<f32>(o.x * 0.85, o.y);
}

fn tower_paint(q: vec3<f32>, n: vec3<f32>, part: u32, r: RailF, px: f32) -> Paint {
    let k = hash2(vec2<i32>(floor(vec2<f32>(q.x + q.z, q.y) / max(1.2, px))), 277u);
    switch part {
        case RP_BODY: { return Paint(MAT_ROCK, 0.5 + (k - 0.5) * 0.7, 0.0); }
        case RP_IRON: { return Paint(MAT_IRON, 0.2, 0.0); }
        case RP_LOAD: { return Paint(MAT_ROCK, -0.4 + (k - 0.5) * 0.4, 0.0); }
        default: { return Paint(MAT_TILE, select(-1.0, 0.1, n.y > 0.5) + (k - 0.5) * 0.7, 0.0); }
    }
}

// A semaphore beside the line (`look.y` 1: clear): its arm lies level to hold a train.
const SIGNAL_Z_M: f32 = -6.2;
const SIGNAL_ARM_M: f32 = 9.0;

fn signal_sdf(q: vec3<f32>, r: RailF, px: f32) -> vec2<f32> {
    let t = max(0.2, px * 0.45);
    let p = q - vec3<f32>(0.0, 0.0, SIGNAL_Z_M);
    var o = vec2<f32>(sd_post(p - vec3<f32>(0.0, 3.5, 0.0), t, 6.7), f32(RP_BODY));
    let droop = select(0.0, 0.9, r.look.y == 1u);
    let a = p - vec3<f32>(-t, SIGNAL_ARM_M, 0.0);
    let along = vec2<f32>(-cos(droop), -sin(droop));
    let arm = vec2<f32>(dot(a.zy, along), dot(a.zy, vec2<f32>(-along.y, along.x)));
    o = nearer(o, sd_box(vec3<f32>(a.x, arm.y, arm.x - 1.4), vec3<f32>(max(0.12, px * 0.4), max(0.36, px * 0.5), 1.6)), RP_RED);
    o = nearer(o, length(a - vec3<f32>(0.0, -0.1, 0.55)) - max(0.32, px * 0.5), RP_BRASS);
    return vec2<f32>(o.x * 0.9, o.y);
}

fn signal_paint(q: vec3<f32>, part: u32, r: RailF, px: f32) -> Paint {
    if part == RP_RED {
        let out = SIGNAL_Z_M - q.z;
        return Paint(select(MAT_CRIMSON, MAT_PLASTER, px < 0.5 && abs(out - 2.2) < 0.25), 0.8, 0.0);
    }
    if part == RP_BRASS {
        return Paint(select(MAT_EMBER, MAT_LUSH, r.look.y == 1u), 0.9, 0.0);
    }
    return Paint(MAT_PLASTER, 0.3, 0.0);
}

fn pole_sdf(q: vec3<f32>, px: f32) -> f32 {
    let t = max(0.17, px * 0.45);
    let p = q - vec3<f32>(0.0, 5.0, -9.0);
    let post = sd_post(p, t, 7.0);
    let arms = min(
        sd_box(p - vec3<f32>(0.0, 5.9, 0.0), vec3<f32>(t, t, 1.4)),
        sd_box(p - vec3<f32>(0.0, 4.7, 0.0), vec3<f32>(t, t, 1.1)),
    );
    return min(post, arms);
}

// Wheels of radius `rad` every `gap` m round x = 0, `count` of them.
fn wheels_sdf(q: vec3<f32>, rad: f32, gap: f32, count: f32, px: f32) -> f32 {
    let k = clamp(round(q.x / gap + (count - 1.0) * 0.5), 0.0, count - 1.0) - (count - 1.0) * 0.5;
    let x = q.x - k * gap;
    return max(length(vec2<f32>(x, q.y - rad)) - rad, abs(abs(q.z) - 1.75) - max(0.2, px * 0.3));
}

// An engine: 2-6-0, tall chimney, brass dome, open-backed cab.
fn loco_sdf(q: vec3<f32>, r: RailF, px: f32) -> vec2<f32> {
    let hl = r.run.x * 0.5;
    let front = hl - 0.9;
    // Frames and the running plate along both sides.
    var o = vec2<f32>(sd_box(q - vec3<f32>(-0.2, 2.75, 0.0), vec3<f32>(hl - 0.8, 0.22, 2.55)), f32(RP_BODY));
    o = nearer(o, sd_box(q - vec3<f32>(-0.4, 1.8, 0.0), vec3<f32>(hl - 1.6, 0.9, 1.15)), RP_IRON);
    // Boiler, and the smokebox ahead of it, a little fatter.
    let by = 4.75;
    let b = q - vec3<f32>(0.0, by, 0.0);
    o = nearer(o, sd_barrel(b - vec3<f32>(0.6, 0.0, 0.0), 1.62, hl - 4.4), RP_BOILER);
    o = nearer(o, sd_barrel(b - vec3<f32>(front - 1.7, 0.0, 0.0), 1.76, 1.35), RP_IRON);
    // Firebox shoulders into the cab.
    o = nearer(o, sd_box(b - vec3<f32>(-hl + 5.6, -0.1, 0.0), vec3<f32>(1.5, 1.5, 1.75)) - 0.12, RP_BOILER);
    // Chimney with a lipped cap, at CHIMNEY_AT.
    let c = q - vec3<f32>(hl - r.run.x * CHIMNEY_AT, 7.1, 0.0);
    o = nearer(o, min(sd_post(c, max(0.5, px * 0.45), 1.35), sd_post(c - vec3<f32>(0.0, 1.2, 0.0), max(0.72, px * 0.5), 0.2)), RP_IRON);
    // Dome and safety valve.
    let dome = q - vec3<f32>(0.4, 6.35, 0.0);
    o = nearer(o, min(sd_post(dome, 0.68, 0.45), length(dome - vec3<f32>(0.0, 0.42, 0.0)) - 0.68), RP_BRASS);
    o = nearer(o, sd_post(q - vec3<f32>(-3.4, 6.6, 0.0), 0.3, 0.5), RP_BRASS);
    // Cab: sides with a cut-out, and an arched roof over it.
    let cq = q - vec3<f32>(-hl + 2.5, 5.0, 0.0);
    var cab = sd_box(cq, vec3<f32>(1.75, 2.3, 2.5));
    cab = max(cab, -sd_box(cq - vec3<f32>(-0.6, 0.1, 0.0), vec3<f32>(1.8, 2.0, 2.15)));
    cab = max(cab, -sd_box(cq - vec3<f32>(-0.1, 0.9, 0.0), vec3<f32>(0.85, 0.75, 4.0)));
    o = nearer(o, cab, RP_BODY);
    let roof = max(abs(length(vec2<f32>(q.y - 3.2, q.z)) - 4.55) - max(0.16, px * 0.3), max(abs(cq.x + 0.35) - 2.4, max(abs(q.z) - 2.8, 5.0 - q.y)));
    o = nearer(o, roof, RP_ROOF);
    // Cylinders, buffer beam and buffers.
    o = nearer(o, max(length(vec2<f32>(q.y - 1.75, abs(q.z) - 2.15)) - 0.72, abs(q.x - front + 2.1) - 1.1), RP_BODY);
    o = nearer(o, sd_box(q - vec3<f32>(front + 0.1, 2.3, 0.0), vec3<f32>(max(0.2, px * 0.3), 0.62, 2.6)), RP_RED);
    o = nearer(o, max(length(vec2<f32>(q.y - 2.2, abs(q.z) - 1.75)) - 0.42, abs(q.x - front - 0.5) - 0.4), RP_IRON);
    // Splashers over three coupled wheels, and a small leading pair.
    o = nearer(o, wheels_sdf(q - vec3<f32>(-1.2, 0.0, 0.0), WHEEL_M, 3.5, 3.0, px), RP_WHEEL);
    o = nearer(o, wheels_sdf(q - vec3<f32>(front - 1.5, 0.0, 0.0), 0.85, 1.0, 1.0, px), RP_WHEEL);
    return o;
}

fn bogies(q: vec3<f32>, at: f32, px: f32) -> f32 {
    let b = vec3<f32>(abs(q.x) - at, q.y, q.z);
    return min(wheels_sdf(b, 0.85, 2.6, 2.0, px), sd_box(b - vec3<f32>(0.0, 1.1, 0.0), vec3<f32>(2.0, 0.35, 1.5)));
}

// Lumps of coal: a heap over a wagon's rim.
fn heap(q: vec3<f32>, half: vec2<f32>, rise: f32, px: f32) -> f32 {
    let e = max(abs(q.xz) / half, vec2<f32>(0.0));
    let top = rise * (1.0 - e.x * e.x * e.x) * (1.0 - e.y * e.y);
    let cs = max(0.8, px);
    let lump = hash2(vec2<i32>(floor(q.xz / cs)), 271u) * 0.4;
    return max(q.y - top - lump, max(abs(q.x) - half.x, abs(q.z) - half.y)) * 0.7;
}

fn tender_sdf(q: vec3<f32>, r: RailF, px: f32) -> vec2<f32> {
    let hl = r.run.x * 0.5 - 0.45;
    var o = vec2<f32>(sd_box(q - vec3<f32>(0.0, 3.7, 0.0), vec3<f32>(hl, 1.35, 2.45)) - 0.08, f32(RP_BODY));
    o = nearer(o, sd_box(q - vec3<f32>(0.0, 2.1, 0.0), vec3<f32>(hl, 0.35, 2.3)), RP_IRON);
    o = nearer(o, heap(q - vec3<f32>(0.5, 5.0, 0.0), vec2<f32>(hl - 1.0, 2.0), 1.1, px), RP_LOAD);
    o = nearer(o, wheels_sdf(q, 0.95, 3.0, 3.0, px), RP_WHEEL);
    return o;
}

// A carriage: tall panelled sides under a shallow arched roof with ventilators.
fn coach_sdf(q: vec3<f32>, r: RailF, px: f32) -> vec2<f32> {
    let hl = r.run.x * 0.5 - 0.5;
    var o = vec2<f32>(sd_box(q - vec3<f32>(0.0, 4.35, 0.0), vec3<f32>(hl, 2.35, CAR_HALF_M - 0.1)) - 0.1, f32(RP_BODY));
    let lid = max(length(vec2<f32>(q.y - 2.6, q.z)) - 5.05, max(6.55 - q.y, max(abs(q.x) - hl - 0.15, abs(q.z) - CAR_HALF_M - 0.12)));
    o = nearer(o, lid, RP_ROOF);
    let vx = (fract(q.x / 4.6) - 0.5) * 4.6;
    if px < 0.7 {
        o = nearer(o, max(sd_box(vec3<f32>(vx, q.y - 7.75, q.z), vec3<f32>(0.4, 0.22, 0.35)), abs(q.x) - hl + 1.0), RP_IRON);
    }
    o = nearer(o, sd_box(q - vec3<f32>(0.0, 1.7, 0.0), vec3<f32>(hl, 0.25, 2.0)), RP_IRON);
    o = nearer(o, bogies(q, hl - 3.6, px), RP_WHEEL);
    // Gangway to the next carriage.
    o = nearer(o, sd_box(q - vec3<f32>(0.0, 4.0, 0.0), vec3<f32>(hl + 0.5, 1.9, 0.95)), RP_IRON);
    return o;
}

fn wagon_sdf(q: vec3<f32>, r: RailF, px: f32) -> vec2<f32> {
    let hl = r.run.x * 0.5 - 0.6;
    var o = vec2<f32>(sd_box(q - vec3<f32>(0.0, 1.9, 0.0), vec3<f32>(hl, 0.35, 2.3)), f32(RP_IRON));
    o = nearer(o, wheels_sdf(q, 0.85, r.run.x * 0.5, 2.0, px), RP_WHEEL);
    o = nearer(o, sd_box(q - vec3<f32>(0.0, 1.7, 0.0), vec3<f32>(hl + 0.6, 0.25, 0.4)), RP_IRON);
    if r.look.y == 0u {
        o = nearer(o, sd_box(q - vec3<f32>(0.0, 3.25, 0.0), vec3<f32>(hl, 1.1, 2.5)), RP_BODY);
        o = nearer(o, heap(q - vec3<f32>(0.0, 4.2, 0.0), vec2<f32>(hl - 0.3, 2.25), 1.0, px), RP_LOAD);
    } else if r.look.y == 1u {
        // Three logs, two and one, between stakes.
        let z = abs(q.z) - 1.05;
        let logs = min(length(vec2<f32>(q.y - 3.2, z)) - 0.98, length(vec2<f32>(q.y - 4.85, q.z)) - 0.98);
        o = nearer(o, max(logs, abs(q.x) - hl + 0.3), RP_LOAD);
        let sx = abs(abs(q.x) - hl * 0.6);
        o = nearer(o, max(sd_box2(vec2<f32>(sx, abs(q.z) - 2.25), vec2<f32>(max(0.16, px * 0.35))), abs(q.y - 3.3) - 1.4), RP_IRON);
    } else {
        o = nearer(o, sd_box(q - vec3<f32>(0.0, 4.1, 0.0), vec3<f32>(hl, 1.95, 2.45)), RP_BODY);
        let lid = max(length(vec2<f32>(q.y - 1.8, q.z)) - 5.0, max(5.9 - q.y, max(abs(q.x) - hl - 0.15, abs(q.z) - 2.7)));
        o = nearer(o, lid, RP_ROOF);
    }
    return o;
}

// x: distance, y: part.
fn rail_sdf(q_in: vec3<f32>, r: RailF, px: f32) -> vec2<f32> {
    switch r.look.x {
        case RAIL_TRACK: { return vec2<f32>(track_sdf(q_in, r, px), 0.0); }
        case RAIL_VIADUCT: { return vec2<f32>(viaduct_sdf(q_in, r, px), 0.0); }
        case RAIL_PORTAL: { return portal_sdf(q_in, r, px); }
        case RAIL_PLATFORM: { return platform_sdf(q_in, r, px); }
        case RAIL_POLE: { return vec2<f32>(pole_sdf(q_in, px), 0.0); }
        case RAIL_TOWER: { return tower_sdf(q_in, r, px); }
        case RAIL_SIGNAL: { return signal_sdf(q_in, r, px); }
        default: {}
    }
    // Rolling stock keeps at least a dab's width across and up, so far off a train is still a
    // string of coloured dabs drawing along its line.
    let fat = max(px * 0.62 / CAR_HALF_M, 1.0);
    let q = vec3<f32>(q_in.x, q_in.y / fat, q_in.z / fat);
    var o: vec2<f32>;
    switch r.look.x {
        case RAIL_LOCO: { o = loco_sdf(q, r, px / fat); }
        case RAIL_TENDER: { o = tender_sdf(q, r, px / fat); }
        case RAIL_COACH: { o = coach_sdf(q, r, px / fat); }
        default: { o = wagon_sdf(q, r, px / fat); }
    }
    return vec2<f32>(o.x * 0.9, o.y);
}

// --- Paint ---------------------------------------------------------------------------------

fn track_paint(q: vec3<f32>, r: RailF, px: f32) -> Paint {
    let s = q.x + r.run.w;
    let z = abs(q.z);
    // Rails: worn bright on top. They go once the two would run into one another.
    if px < 0.9 && abs(z - GAUGE_HALF_M) < max(0.13, px * 0.42) + 0.02 {
        return Paint(MAT_STEEL, 0.9, 0.0);
    }
    // Sleepers, joined up in twos, fours, eights as they near the size of a dab.
    let pitch = SLEEPER_PITCH_M * exp2(max(ceil(log2(px * 2.4 / SLEEPER_PITCH_M)), 0.0));
    let bar = max(0.32, px * 0.5);
    let at = abs(fract(s / pitch) - 0.5) * pitch;
    let on_bed = z < max(SLEEPER_HALF_M, px * 0.75);
    if on_bed && at < bar {
        let k = hash2(vec2<i32>(i32(floor(s / pitch)), 3), 272u);
        return Paint(MAT_BARK, -0.5 + (k - 0.5) * 0.8, 0.1);
    }
    // Ballast: broken stone, oil-darkened between the rails.
    let cs = max(0.55, px);
    let c = hash2(vec2<i32>(floor(vec2<f32>(s, q.z) / cs)), 273u);
    let oily = select(0.0, -0.55, z < GAUGE_HALF_M && px < 0.9);
    return Paint(MAT_BALLAST, (c - 0.5) * 1.1 + oily + 0.2, 0.0);
}

// Coursed stone, a railway's plain and even kind; `soot` darkens it.
fn railway_stone(p: vec2<f32>, soot: f32, px: f32) -> Paint {
    let c = laid(p, vec2<f32>(1.6, 0.85), 0.0, px, 274u);
    let grain = smoothstep(0.9, 1.6, c.z);
    if c.x > 0.3 + soot * 0.5 {
        return Paint(MAT_PLASTER, -0.9 + (c.x - 0.6) * mix(0.5, 1.1, grain), 0.0);
    }
    return Paint(MAT_BALLAST, (c.x - 0.1) * 1.2, 0.0);
}

fn viaduct_paint(q: vec3<f32>, n: vec3<f32>, r: RailF, px: f32) -> Paint {
    if r.look.y == 1u {
        return span_paint(q, n, r, px);
    }
    let s = q.x + r.run.w;
    if n.y > 0.6 && q.y < -DECK_M + 0.3 && abs(q.z) < VIADUCT_HALF_M - 0.3 {
        return Paint(MAT_BALLAST, -0.3, 0.1);
    }
    let bay = bitcast<f32>(r.look.w);
    let a = (fract(s / bay) - 0.5) * bay;
    let rad = bay * 0.5 - 1.35;
    let crown = -DECK_M - 1.5;
    if abs(n.z) > 0.7 {
        // The ring of voussoirs round each arch, dressed paler than the walling.
        let ring = length(vec2<f32>(a, q.y - crown + rad)) - rad;
        if q.y > crown - rad && ring < max(1.0, px) && ring > -0.3 {
            let k = floor(atan2(q.y - crown + rad, a) * rad / max(1.1, px));
            return Paint(MAT_PLASTER, -0.1 + (hash2(vec2<i32>(i32(k), 9), 275u) - 0.5) * 0.6, 0.0);
        }
    }
    var o = railway_stone(vec2<f32>(select(q.z, s, abs(n.z) > 0.5), -q.y), 0.0, px);
    if n.y > 0.6 {
        o.tone += 0.5; // the coping
    }
    // Shade under the arch and damp at the piers' feet.
    let under = 1.0 - smoothstep(0.0, 0.5, abs(n.z));
    o.ao = select(0.16 * under, 0.0, q.y > -DECK_M) + 0.12 * smoothstep(-r.anchor.w * 0.4, -r.anchor.w, q.y);
    return o;
}

fn portal_paint(q: vec3<f32>, n: vec3<f32>, part: u32, px: f32) -> Paint {
    if part == RP_ROOF {
        return Paint(MAT_PLASTER, 0.1, 0.0);
    }
    let mouth = select(abs(q.z), length(vec2<f32>(q.z, q.y - 5.0)), q.y > 5.0) - 4.2;
    if mouth < 0.25 {
        return Paint(MAT_IRON, -1.0, 0.45); // the dark inside
    }
    if mouth < max(1.3, px) {
        return Paint(MAT_PLASTER, 0.1, 0.0);
    }
    // Soot above the mouth.
    let soot = (1.0 - smoothstep(0.0, 5.0, mouth)) * step(5.0, q.y);
    return railway_stone(vec2<f32>(q.z, -q.y), soot, px);
}

fn platform_paint(q: vec3<f32>, n: vec3<f32>, part: u32, r: RailF, px: f32) -> Paint {
    if part == RP_IRON {
        return Paint(MAT_ENGINE, 0.2, 0.0);
    }
    if part == RP_ROOF {
        // Boards along the leaves, and a pale scalloped valance on the edge.
        if abs(n.y) < 0.6 {
            let tooth = fract(q.x / max(0.8, px * 2.0)) < 0.5;
            return Paint(MAT_PLASTER, select(0.3, -0.9, tooth), 0.0);
        }
        let b = hash2(vec2<i32>(i32(floor((q.x + r.run.w) / max(1.0, px))), 1), 276u);
        return Paint(MAT_ROCK, 0.1 + (b - 0.5) * 0.7, 0.0);
    }
    if n.y > 0.6 {
        // White-edged on the track side; worn flags behind.
        if q.z < PLATFORM_IN_M + max(0.7, px * 0.8) {
            return Paint(MAT_PLASTER, 0.9, 0.0);
        }
        let c = laid(vec2<f32>(q.x + r.run.w, q.z), vec2<f32>(1.8, 1.4), 0.0, px, 277u);
        return Paint(MAT_BALLAST, 0.7 + (c.x - 0.5) * 0.8, 0.0);
    }
    return railway_stone(vec2<f32>(q.x + r.run.w, -q.y), 0.3, px);
}

// Turning wheels: a pale rim, spokes, and on an engine the coupling rod that joins them.
fn wheel_paint(q: vec3<f32>, r: RailF, px: f32) -> Paint {
    var rad = 0.85;
    var gap = 1.0;
    var x = 0.0;
    let hl = r.run.x * 0.5;
    let coupled = r.look.x == RAIL_LOCO && q.x < 4.0;
    if coupled {
        rad = WHEEL_M;
        gap = 3.5;
        x = q.x + 1.2 - clamp(round((q.x + 1.2) / gap), -1.0, 1.0) * gap;
    } else if r.look.x == RAIL_LOCO {
        x = q.x - (hl - 2.4);
    } else if r.look.x == RAIL_TENDER {
        rad = 0.95;
        x = q.x - clamp(round(q.x / 3.0), -1.0, 1.0) * 3.0;
    } else if r.look.x == RAIL_COACH {
        let b = abs(q.x) - (hl - 4.1);
        x = (abs(b) - 1.3) * sign(b) * sign(q.x);
    } else {
        x = q.x - sign(q.x) * r.run.x * 0.25;
    }
    if px > 0.5 {
        return Paint(MAT_IRON, -0.2, 0.12);
    }
    // Rolling forward turns the top of the wheel forward.
    let turn = -r.run.w / rad;
    if coupled {
        // The crank pins all stand at one angle, so the rod stays level as it goes round.
        let pin = vec2<f32>(cos(turn), sin(turn)) * rad * 0.5;
        if abs(q.y - rad - pin.y) < max(0.17, px * 0.55) && abs(q.x + 1.2 - pin.x) < gap + 0.3 {
            return Paint(MAT_STEEL, 0.9, 0.0);
        }
    }
    let y = q.y - rad;
    let d = length(vec2<f32>(x, y));
    if d > rad - max(0.2, px * 0.7) {
        return Paint(MAT_STEEL, -0.4, 0.0);
    }
    let spokes = select(6.0, 9.0, coupled);
    let a = fract((atan2(y, x) - turn) / 6.2831853 * spokes) - 0.5;
    if d < 0.3 || abs(a) * d * 6.2831853 / spokes < max(0.1, px * 0.35) {
        return Paint(select(MAT_IRON, MAT_CRIMSON, coupled), 0.5, 0.0);
    }
    return Paint(MAT_IRON, -1.0, 0.25);
}

fn load_paint(q: vec3<f32>, n: vec3<f32>, r: RailF, px: f32) -> Paint {
    if r.look.x == RAIL_WAGON && r.look.y == 1u {
        if abs(n.x) > 0.7 {
            return Paint(MAT_THATCH, 0.6, 0.0); // sawn ends
        }
        let k = hash2(vec2<i32>(i32(floor(q.x / max(1.4, px))), i32(floor(q.z / max(0.5, px)))), 278u);
        return Paint(MAT_BARK, 0.7 + (k - 0.5) * 0.9, 0.0);
    }
    let c = hash2(vec2<i32>(floor(q.xz / max(0.6, px))), 279u);
    return Paint(MAT_IRON, -0.8 + c * 1.1, 0.0);
}

fn coach_paint(q: vec3<f32>, n: vec3<f32>, part: u32, r: RailF, px: f32) -> Paint {
    if part == RP_ROOF {
        let k = hash2(vec2<i32>(i32(floor(q.x / max(1.2, px))), 2), 280u);
        return Paint(MAT_BALLAST, 0.3 + (k - 0.5) * 0.4, 0.0);
    }
    if part == RP_IRON {
        return Paint(MAT_IRON, -0.2, 0.15);
    }
    // Crimson below, cream above, a dark line under the eaves; a van is crimson all over.
    let van = (r.look.y & 0xffu) == 1u;
    let shade = 0.12 * smoothstep(6.2, 6.7, q.y);
    let hl = r.run.x * 0.5 - 0.5;
    if abs(n.z) > 0.6 {
        // Compartments: a window either side of a door.
        let bay = 3.4;
        let bays = floor(2.0 * hl / bay);
        let x = (q.x + bays * bay * 0.5) / bay;
        let in_bay = (fract(x) - 0.5) * bay;
        let seen = px < 0.95;
        if x > 0.0 && x < bays {
            let glass = q.y > 4.5 && q.y < 5.95 && abs(in_bay) < select(1.15, 0.6, van);
            if glass && (!van || i32(floor(x)) % 2 == 0) {
                // Whoever has the window seat (railway.rs `Train::riders`): the same person who
                // walks the platform, seen from the chest up.
                let bay_no = u32(floor(x));
                let taken = !van && ((r.look.y >> (8u + bay_no)) & 1u) == 1u;
                if taken && px < 0.4 {
                    let face = vec2<f32>(in_bay - 0.35 * sign(n.z), q.y - 5.3) / 3.3;
                    let who = citizen_bust(face, r.look.w + bay_no * 0x10001u, DRESS_TRAVEL);
                    if who.mat != 0u {
                        return who;
                    }
                }
                // Lamps are lit in a few.
                let lamp = hash2(vec2<i32>(i32(floor(x)), i32(r.look.z)), 281u);
                if lamp > 0.72 && !van {
                    return Paint(MAT_THATCH, 0.9, 0.0);
                }
                return Paint(MAT_IRON, select(0.0, 0.7, q.y - 5.2 > in_bay * 0.8 + 0.2 && px < 0.35), 0.1);
            }
            if seen && px < 0.3 && abs(abs(in_bay) - 1.45) < 0.09 && q.y < 6.2 {
                return Paint(MAT_CRIMSON, -0.9, 0.0); // door seams
            }
        }
    }
    if q.y > 4.15 && !van {
        return Paint(MAT_PLASTER, 0.15, shade);
    }
    if px < 0.4 && abs(q.y - 4.05) < max(0.09, px * 0.5) {
        return Paint(MAT_THATCH, 0.8, 0.0); // the gilt line between
    }
    return Paint(MAT_CRIMSON, 0.6, shade + 0.08 * (1.0 - smoothstep(2.0, 3.0, q.y)));
}

fn engine_paint(q: vec3<f32>, n: vec3<f32>, part: u32, r: RailF, px: f32) -> Paint {
    // Passenger engines are green, goods engines black.
    let coat = select(MAT_ENGINE, MAT_IRON, r.look.y == 1u);
    let hl = r.run.x * 0.5;
    switch part {
        case RP_BRASS: { return Paint(MAT_THATCH, select(0.9, 0.3, r.look.y == 1u), 0.0); }
        case RP_RED: { return Paint(MAT_CRIMSON, 0.9, 0.0); }
        case RP_ROOF: { return Paint(MAT_IRON, 0.3, 0.0); }
        case RP_IRON: {
            // A polished ring round the smokebox door, and the copper cap of the chimney.
            if r.look.x == RAIL_LOCO && q.y > 7.9 && r.look.y == 0u {
                return Paint(MAT_THATCH, 0.2, 0.0);
            }
            let d = length(vec2<f32>(q.y - 4.75, q.z));
            if r.look.x == RAIL_LOCO && n.x > 0.7 && px < 0.35 && abs(d - 1.2) < 0.12 {
                return Paint(MAT_STEEL, 0.4, 0.0);
            }
            return Paint(MAT_IRON, -0.3, select(0.0, 0.18, q.y < 2.6));
        }
        case RP_BOILER: {
            // Lined bands round the barrel.
            let b = abs(fract((q.x + 0.6) / 2.7) - 0.5) * 2.7;
            if px < 0.45 && b < max(0.09, px * 0.5) {
                return Paint(select(MAT_THATCH, MAT_STEEL, r.look.y == 1u), 0.4, 0.0);
            }
            return Paint(coat, 0.75, 0.0);
        }
        default: {}
    }
    // Panels on cab and tender, lined out.
    if px < 0.35 && abs(n.z) > 0.7 {
        let c = select(vec3<f32>(0.0, 3.7, 0.0), vec3<f32>(-hl + 2.5, 4.1, 0.0), r.look.x == RAIL_LOCO);
        let half = select(vec2<f32>(hl - 1.1, 0.95), vec2<f32>(1.35, 1.1), r.look.x == RAIL_LOCO);
        let e = sd_box2(q.xy - c.xy, half);
        if abs(e) < max(0.07, px * 0.45) {
            return Paint(select(MAT_THATCH, MAT_CRIMSON, r.look.y == 1u), 0.4, 0.0);
        }
    }
    return Paint(coat, 0.7, 0.0);
}

fn wagon_paint(q: vec3<f32>, n: vec3<f32>, part: u32, r: RailF, px: f32) -> Paint {
    if part == RP_IRON {
        return Paint(MAT_IRON, -0.1, 0.12);
    }
    let own = hash2(vec2<i32>(i32(r.look.z), 5), 282u);
    if part == RP_ROOF {
        return Paint(MAT_BALLAST, (own - 0.5) * 0.6, 0.0);
    }
    // Planks along the side, iron straps down them; vans in bauxite red or slate.
    let row = i32(floor(q.y / max(0.55, px)));
    let k = hash2(vec2<i32>(row, i32(r.look.z)), 283u);
    let strap = px < 0.5 && abs(abs(fract(q.x / 3.0) - 0.5) * 3.0 - 0.9) < max(0.12, px * 0.5);
    if strap {
        return Paint(MAT_IRON, 0.2, 0.0);
    }
    let mat = select(select(MAT_BARK, MAT_TILE, own > 0.5), select(MAT_TILE, MAT_ROCK, own > 0.6), r.look.y == 2u);
    return Paint(mat, 0.1 + (k - 0.5) * 0.8 + (own - 0.5) * 0.4, 0.0);
}

fn rail_paint(q_in: vec3<f32>, n: vec3<f32>, part: u32, r: RailF, px_in: f32) -> Paint {
    switch r.look.x {
        case RAIL_TRACK: { return track_paint(q_in, r, px_in); }
        case RAIL_VIADUCT: { return viaduct_paint(q_in, n, r, px_in); }
        case RAIL_PORTAL: { return portal_paint(q_in, n, part, px_in); }
        case RAIL_PLATFORM: { return platform_paint(q_in, n, part, r, px_in); }
        case RAIL_POLE: { return Paint(MAT_BARK, 0.3, 0.0); }
        case RAIL_TOWER: { return tower_paint(q_in, n, part, r, px_in); }
        case RAIL_SIGNAL: { return signal_paint(q_in, part, r, px_in); }
        default: {}
    }
    let fat = max(px_in * 0.62 / CAR_HALF_M, 1.0);
    let q = vec3<f32>(q_in.x, q_in.y / fat, q_in.z / fat);
    let px = px_in / fat;
    if part == RP_WHEEL {
        return wheel_paint(q, r, px);
    }
    if part == RP_LOAD {
        return load_paint(q, n, r, px);
    }
    switch r.look.x {
        case RAIL_COACH: { return coach_paint(q, n, part, r, px); }
        case RAIL_WAGON: { return wagon_paint(q, n, part, r, px); }
        default: { return engine_paint(q, n, part, r, px); }
    }
}

// Steam: white and full as it leaves the chimney, then torn by the wind cell by cell. Material
// 0 is a hole. `d`: from the puff's centre; `age`: 0..1, seed, how hard the engine pulls.
fn steam_paint(d: vec3<f32>, n: vec3<f32>, r: f32, age: vec4<f32>, px: f32) -> Paint {
    let cs = max(1.1, px);
    let c = vec3<i32>(floor(d / cs));
    let salt = 284u + u32(age.y * 511.0);
    let k = hash2(vec2<i32>(c.x ^ (c.z * 7919), c.y), salt);
    // It thins from the rim inward, so a torn puff is a smaller rag, not a hollow shell.
    let rim = 1.0 - clamp(dot(n, u.eye.xyz), 0.0, 1.0);
    if k * 0.6 + 0.4 < smoothstep(0.25, 1.0, age.x) * (0.45 + 1.1 * rim) {
        return Paint(0u, 0.0, 0.0);
    }
    // Hard work puts soot in it, right at the chimney.
    let soot = age.z * (1.0 - smoothstep(0.0, 0.09, age.x)) * 1.5;
    // Light passes through steam, so it glows in shade too: it is drawn unlit, with a sunward
    // side and an underside of its own.
    let form = dot(n, u.sun.xyz) * 1.7 + n.y * 0.7 - 0.5;
    return Paint(MAT_SMOKE, clamp(form - soot - 0.4 * age.x + (k - 0.5) * 0.5, -2.5, 2.0), 0.0);
}
