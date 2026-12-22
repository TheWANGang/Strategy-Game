// Where roads meet canals and railways, worked out from the lines alone (ADR 0039).
//
// Whoever lays the lines, a planner or the game, says nothing of crossings and is told nothing.
// When a line changes, `cs_meet` finds where each stretch of road crosses another and settles
// what stands there, and `cs_ramp` grades the road up or down to it. Each frame `cs_show` picks
// those in view and opens each by how near a boat or a train is.

// The works' index (works.wgsl), here to be written.
@group(0) @binding(0) var<storage, read_write> words: array<atomic<u32>>;

// Keep in step with crossings.rs `ShowUniform`, `Mover`.
struct Show {
    origin: vec4<f32>,
    view: vec4<f32>, // target (world x, z), reach, art px (m)
    movers: vec4<u32>, // how many
}
struct Mover {
    line: vec4<f32>, // world x, z of its two ends
    id: vec4<u32>,   // layer, which line or canal
}
@group(0) @binding(1) var<uniform> show: Show;
@group(0) @binding(2) var<storage, read> movers: array<Mover>;
// `CanalInst`s: from 0 on what stands still, from CROSS_MOST on what opens.
@group(0) @binding(3) var<storage, read_write> shown: array<vec4<u32>>;
// Two indirect draws of six corners.
@group(0) @binding(4) var<storage, read_write> draws: array<atomic<u32>, 8>;

fn wu(i: u32) -> u32 { return atomicLoad(&words[i]); }
fn wf(i: u32) -> f32 { return bitcast<f32>(atomicLoad(&words[i])); }
fn put(i: u32, v: f32) { atomicStore(&words[i], bitcast<u32>(v)); }

// A bridge's look and openings: keep in step with canal.wgsl.
const X_ARCH: u32 = 5u;
const X_LEAVES: u32 = 6u;
const X_LEVEL: u32 = 7u;
const X_SWING: u32 = 8u;
const X_CULVERT: u32 = 9u;

// A line deeper in the ground than this is bridged, and one higher above it passed under (m).
const DEEP_M: f32 = 6.0;
const HIGH_M: f32 = 5.5;
// From the rails to a road bridge's roadway (m).
const OVER_RAIL_M: f32 = 11.6;
// How far a crossing's ramps may reach (m).
const RAMP_LONG_M: f32 = 120.0;
// The least sine of the angle between two ways that counts: flatter ones run side by side.
const SKEW_LEAST: f32 = 0.35;
// Half the width of a stream that is only stepped over (m).
const RILL_M: f32 = 1.6;

struct Built {
    kind: u32,
    level: f32,
    half: f32,  // half the roadway, square to what it crosses
    gap: f32,   // half the opening
    rise: f32,
    foot: f32,
    high: f32,
    look: vec3<u32>, // class, stone, id of the line or canal
    wide: f32,
    under: f32, // the road goes under: how high the bank is
    // A swing bridge: how far back from the middle of its span it stands, the length of its
    // tail, and how far its approaches climb to it.
    shift: f32,
    tail: f32,
    climb: f32,
}

fn built(kind: u32, level: f32, half: f32, gap: f32, rise: f32, foot: f32, high: f32, look: vec3<u32>, wide: f32, under: f32) -> Built {
    return Built(kind, level, half, gap, rise, foot, high, look, wide, under, 0.0, 0.0, 0.0);
}

// One leaf that turns on a pivot on the bank: a light one for a footpath, a stout one for cars.
// (As in road_lead.rs `place`.)
fn swing(water: f32, bank: f32, half: f32, look: vec3<u32>, way: f32) -> Built {
    let foot = way == WAY_FOOT;
    let wide = way_half(way);
    let gap = half + 0.6;
    let tail = select(6.0, 4.0, foot);
    let back = (wide + 0.5 + tail) * 0.5;
    let level = bank + 1.2;
    var o = built(X_SWING, level, gap + back + select(5.5, 4.0, foot), gap, 0.0, level - water, 6.5, look, wide, 0.0);
    o.shift = back;
    o.tail = tail;
    o.climb = 0.9;
    return o;
}

// What any line says of itself where another meets it. This is all a crossing is settled by:
// a new layer adds its facts here, and no rule.
struct Facts {
    top: f32,    // the level of its rails, or of its water (m)
    ground: f32, // of the land beside it
    half: f32,   // half of what must be spanned (m)
    beside: f32, // the bank that goes with it, either side
    room: f32,   // what passes along it needs so much height over `top`
    wet: bool,
    opens: u32,  // what passes now and then needs more: 0 never, 1 a barge's mast, 2 a ship's
    look: vec3<u32>, // class, stone, id
}

// The facts of the stretch at word `s` where it is met, `u` along; `half` < 0: it is out of the
// way there, in a tunnel, on a viaduct or an aqueduct, or in other water.
fn facts(layer: u32, s: u32, u: f32) -> Facts {
    var f: Facts;
    f.half = -1.0;
    switch layer {
        case WORKS_RAIL: {
            if wf(s + 8u) != 0.0 { return f; }
            f.top = mix(wf(s + 4u), wf(s + 5u), u);
            f.ground = wf(s + 10u);
            f.half = 6.2;
            f.room = 10.5;
            f.look = vec3<u32>(1u, 0u, u32(wf(s + 11u)));
        }
        case WORKS_CANAL: {
            let way = wf(s + 11u);
            if way == 1.0 || way == 3.0 { return f; }
            f.top = wf(s + 4u);
            f.ground = mix(wf(s + 5u), wf(s + 6u), u);
            f.half = mix(wf(s + 7u), wf(s + 8u), u);
            f.beside = mix(wf(s + 9u), wf(s + 10u), u);
            f.room = 4.2;
            f.wet = true;
            f.opens = u32(wf(s + 12u));
            f.look = vec3<u32>(f.opens, u32(wf(s + 13u)), u32(wf(s + 14u)));
        }
        case WORKS_RIVER: {
            f.top = mix(wf(s + 4u), wf(s + 5u), u);
            f.ground = f.top + 1.0;
            f.half = mix(wf(s + 6u), wf(s + 7u), u);
            f.beside = 1.0;
            f.room = 1.6;
            f.wet = true;
            f.look = vec3<u32>(1u, u32(wf(s + 8u)), 0u);
        }
        default: {}
    }
    return f;
}

// What carries a road of the given sort past a line: the one rule for all of them.
fn settle(f: Facts, road: f32) -> Built {
    let wide = way_half(road);
    let high = f.top - f.ground;
    // It stands high enough on its bank to go under.
    if !f.wet && high > HIGH_M {
        return built(X_ARCH, f.top - 0.95, 6.5 + high / 1.2, wide + 1.8, 0.0, high, 1.6, f.look, 5.2, high);
    }
    // Dry and level with the road: straight across.
    if !f.wet && high > -DEEP_M {
        return built(X_LEVEL, f.top, f.half, f.half, 0.0, 1.0, 3.5, f.look, wide, 0.0);
    }
    if f.opens == 2u {
        let level = f.ground + 2.6;
        let gap = f.half + 1.5;
        return built(X_LEAVES, level, gap + 5.0 + f.beside * 0.5, gap, 0.0, level - f.top, max(gap + 6.0, 16.0), f.look, wide, 0.0);
    }
    // A path is not worth a bridge with a crew, and a hump or a drawbridge is no road for cars.
    if (f.opens > 0u || f.look.x == 0u) && road != WAY_LANE {
        return swing(f.top, f.ground, f.half, f.look, road);
    }
    if f.opens == 1u {
        let level = f.ground + 1.4;
        let gap = f.half + 0.8;
        return built(X_LEAVES, level, gap + 3.0 + f.beside * 0.5, gap, 0.0, level - f.top, max(gap + 6.0, 12.5), f.look, wide, 0.0);
    }
    // A fixed arch, as humped as it must be to leave the room; several where it is wide.
    let span = f.half + max(f.beside - 0.8, 0.8);
    let gap = select(span, 4.5, span > 7.5 && f.wet);
    if !f.wet {
        let level = f.top + f.room + 1.1;
        return built(X_ARCH, level, 10.0 + min(level - f.top, -high) / 0.85, 7.0, 0.6, level - f.top, 4.0, f.look, wide, 0.0);
    }
    let level = f.ground + clamp(f.room - 2.5, 0.6, 1.7);
    let rise = clamp(f.top + f.room + 1.05 - level, 0.5, 2.7);
    return built(X_ARCH, level, span + 4.0, gap, rise, level - f.top, rise + 3.5, f.look, wide, 0.0);
}

@compute @workgroup_size(64)
fn cs_meet(@builtin(global_invocation_id) gid: vec3<u32>) {
    // The roads cross all else; a stream goes under a canal.
    let roads = wu(5u);
    if gid.x >= roads + wu(9u) {
        return;
    }
    let is_road = gid.x < roads;
    let r = select(wu(8u) + (gid.x - roads) * RIVER_WORDS, wu(4u) + gid.x * ROAD_WORDS, is_road);
    let p = vec2<f32>(wf(r), wf(r + 1u));
    let d = vec2<f32>(wf(r + 2u), wf(r + 3u)) - p;
    let dims = vec2<i32>(vec2<u32>(wu(0u), wu(1u)));
    let lo = clamp(vec2<i32>(floor(min(p, p + d) / WORKS_BIN_M)), vec2<i32>(0), dims - 1);
    let hi = clamp(vec2<i32>(floor(max(p, p + d) / WORKS_BIN_M)), vec2<i32>(0), dims - 1);
    for (var z = lo.y; z <= hi.y; z++) {
        for (var x = lo.x; x <= hi.x; x++) {
            let b = WORKS_HEAD + u32(z * dims.x + x);
            for (var k = wu(b); k < wu(b + 1u); k++) {
                let entry = wu(k);
                let layer = entry >> 28u;
                if layer == WORKS_ROAD {
                    break; // they come last
                }
                if !is_road && layer != WORKS_CANAL {
                    continue;
                }
                let s = wu(2u) + (entry & WORKS_AT);
                if !is_road {
                    drain(r, s, vec2<i32>(x, z));
                    continue;
                }
                let q = vec2<f32>(wf(s), wf(s + 1u));
                let e = vec2<f32>(wf(s + 2u), wf(s + 3u)) - q;
                let det = d.x * e.y - d.y * e.x;
                let sine = det / max(length(d) * length(e), 1e-6);
                if abs(sine) < SKEW_LEAST {
                    continue;
                }
                let w = q - p;
                let t = (w.x * e.y - w.y * e.x) / det;
                let u = (w.x * d.y - w.y * d.x) / det;
                if t < 0.0 || t >= 1.0 || u < 0.0 || u >= 1.0 {
                    continue;
                }
                // A pair is met in every bin that lists both: it counts in the one it lies in.
                let at = p + d * t;
                if any(clamp(vec2<i32>(floor(at / WORKS_BIN_M)), vec2<i32>(0), dims - 1) != vec2<i32>(x, z)) {
                    continue;
                }
                let f = facts(layer, s, u);
                if f.half < 0.0 {
                    continue;
                }
                if layer != WORKS_RIVER || f.half >= RILL_M {
                    place(settle(f, wf(r + 12u)), r, t, at, d, e, sine, layer);
                }
            }
        }
    }
}

// Where the stream at word `r` meets the bank of the canal at word `s`, on either side: into it
// there, or on its way under it further out, by the level it has (`culvert_sdf` in
// art/canal.wgsl). `bin`: the one this is asked for.
fn drain(r: u32, s: u32, bin: vec2<i32>) {
    if wf(s + 15u) > 0.5 {
        return; // the canal opens into it
    }
    let p = vec2<f32>(wf(r), wf(r + 1u));
    let d = vec2<f32>(wf(r + 2u), wf(r + 3u)) - p;
    let q = vec2<f32>(wf(s), wf(s + 1u));
    let e = vec2<f32>(wf(s + 2u), wf(s + 3u)) - q;
    let along = normalize(e);
    let right = vec2<f32>(-along.y, along.x);
    // What the canal is beside either end of it.
    let u = clamp(vec2<f32>(dot(p - q, e), dot(p + d - q, e)) / dot(e, e), vec2<f32>(0.0), vec2<f32>(1.0));
    var f = facts(WORKS_CANAL, s, u.x);
    let sine = abs(dot(normalize(d), right));
    if f.half < 0.0 || sine < SKEW_LEAST {
        return;
    }
    let off = vec2<f32>(dot(p - q, right), dot(d, right));
    for (var side = -1.0; side < 2.0; side += 2.0) {
        // How far it is beyond where its mouth would stand, at either end.
        let first = off.x * side - mouth_at(r, s, u, 0.0);
        let last = (off.x + off.y) * side - mouth_at(r, s, u, 1.0);
        if (first < 0.0) == (last < 0.0) {
            continue;
        }
        var t = vec2<f32>(0.0, 1.0);
        for (var k = 0; k < 10; k++) {
            let m = (t.x + t.y) * 0.5;
            let same = ((off.x + off.y * m) * side - mouth_at(r, s, u, m) < 0.0) == (first < 0.0);
            t = select(vec2<f32>(t.x, m), vec2<f32>(m, t.y), same);
        }
        let at = p + d * t.x;
        let dims = vec2<i32>(vec2<u32>(wu(0u), wu(1u)));
        if any(clamp(vec2<i32>(floor(at / WORKS_BIN_M)), vec2<i32>(0), dims - 1) != bin) {
            continue;
        }
        // Between the lines that part this stretch from the next at the canal's bends.
        if dot(at - q, along + next_along(s, q, -1)) < 0.0 || dot(at - q - e, along + next_along(s, q + e, 1)) >= 0.0 {
            continue;
        }
        f = facts(WORKS_CANAL, s, mix(u.x, u.y, t.x));
        mouth(f, r, s, t.x, at, along, dot(at - q, right), dot(d, along) / dot(d, right), sine);
    }
}

fn stream_level(r: u32, t: f32) -> f32 {
    return mix(wf(r + 4u), wf(r + 5u), t);
}

// Down to what level a stream runs into the canal at word `s`; into a lock none does.
fn join_level(s: u32, f: Facts) -> f32 {
    return select(f.top - JOIN_BELOW_M, 1e5, wf(s + 11u) == 2.0);
}

// How far off the canal's middle the mouth of a stream stands with the level it has at `t`.
fn mouth_at(r: u32, s: u32, u: vec2<f32>, t: f32) -> f32 {
    let f = facts(WORKS_CANAL, s, mix(u.x, u.y, t));
    let level = stream_level(r, t);
    return f.half + select(f.beside + culvert_out(f.ground, level), f.beside * 0.55, level > join_level(s, f));
}

// The way of the stretch before or after the one at word `s`, if it goes on from `end`.
fn next_along(s: u32, end: vec2<f32>, by: i32) -> vec2<f32> {
    let o = u32(i32(s) + by * i32(CANAL_WORDS));
    let a = vec2<f32>(wf(o), wf(o + 1u));
    let b = vec2<f32>(wf(o + 2u), wf(o + 3u));
    let joint = select(a, b, by < 0);
    return select(vec2<f32>(0.0), normalize(b - a + vec2<f32>(1e-9, 0.0)), distance(joint, end) < 0.01);
}

fn mouth(f: Facts, r: u32, s: u32, t: f32, at: vec2<f32>, along: vec2<f32>, off: f32, skew: f32, sine: f32) {
    let half = mix(wf(r + 6u), wf(r + 7u), t);
    let level = stream_level(r, t);
    let walled = wf(r + 9u) > 0.5;
    var o = built(X_CULVERT, f.ground, half / sine + 5.0, max(half, 0.9), 0.0, f.ground - f.top, 4.5,
        vec3<u32>(select(0u, 1u, walled), u32(wf(r + 8u)), 0u), 0.0, f.half);
    o.wide = max(abs(off), f.half + f.beside) + 6.0;
    let n = atomicAdd(&words[7u], 1u);
    if n < CROSS_MOST {
        // Its middle is the canal's, along the stream's own way.
        let mid = at - vec2<f32>(-along.y, along.x) * off - along * off * skew;
        write(n, o, mid, along, o.half, sine, skew);
        let c = wu(6u) + n * CROSS_WORDS;
        atomicStore(&words[c + 24u], NO_ROAD);
        put(c + 14u, f.beside);
        put(c + 15u, join_level(s, f) - f.ground);
        // The other side has its own.
        put(c + 16u, select(NO_MOUTH, level - f.ground, off > 0.0));
        put(c + 17u, select(NO_MOUTH, level - f.ground, off < 0.0));
        put(c + 18u, clamp(f.ground - level, 2.0, 20.0) + 2.0);
    }
}

fn place(o: Built, r: u32, t: f32, at: vec2<f32>, d: vec2<f32>, e: vec2<f32>, sine: f32, layer: u32) {
    let n = atomicAdd(&words[7u], 1u);
    if n >= CROSS_MOST {
        return;
    }
    let c = wu(6u) + n * CROSS_WORDS;
    // It runs along the road, or along the bank the road goes under; what it spans may lie askew.
    let under = o.under > 0.0;
    let along = normalize(select(d, e, under));
    let skew = select(1.0, -1.0, under) * dot(d, e) / (length(d) * length(e)) / sine;
    let half = select(o.half / abs(sine) + abs(skew) * o.wide, o.half, under);
    write(n, o, at - along * o.shift, along, half, abs(sine), skew);
    atomicStore(&words[c + 24u], wu(r + 8u));
    put(c + 25u, mix(wf(r + 9u), wf(r + 10u), t) - o.shift);
    atomicStore(&words[c + 26u], layer);
    atomicStore(&words[c + 27u], o.look.z);
}

fn write(n: u32, o: Built, mid: vec2<f32>, along: vec2<f32>, half: f32, sine: f32, skew: f32) {
    let c = wu(6u) + n * CROSS_WORDS;
    put(c, mid.x);
    put(c + 1u, o.level);
    put(c + 2u, mid.y);
    put(c + 3u, atan2(along.y, along.x));
    put(c + 4u, half);
    put(c + 5u, o.wide);
    put(c + 6u, o.gap);
    put(c + 7u, o.rise);
    put(c + 8u, sine);
    put(c + 9u, o.foot);
    put(c + 10u, skew);
    put(c + 11u, o.under);
    put(c + 12u, 0.0);
    put(c + 13u, o.climb);
    put(c + 16u, o.shift);
    put(c + 17u, o.tail);
    put(c + 18u, o.foot + 5.0);
    put(c + 19u, o.high);
    atomicStore(&words[c + 20u], o.kind);
    atomicStore(&words[c + 21u], o.look.x);
    atomicStore(&words[c + 22u], o.look.y);
    atomicStore(&words[c + 23u], n * 97u & 0xffffu);
}

@compute @workgroup_size(64)
fn cs_ramp(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= wu(5u) {
        return;
    }
    let r = wu(4u) + gid.x * ROAD_WORDS;
    let s = vec2<f32>(wf(r + 9u), wf(r + 10u));
    var lo = vec2<f32>(-1e5);
    var hi = vec2<f32>(1e5);
    var under = 0.0;
    var live = false;
    for (var n = 0u; n < min(wu(7u), CROSS_MOST); n++) {
        let c = wu(6u) + n * CROSS_WORDS;
        if wu(c + 24u) != wu(r + 8u) {
            continue;
        }
        let off = abs(s - wf(c + 25u));
        let bank = wf(c + 11u);
        if bank > 0.0 {
            if min(off.x, off.y) < 14.0 + bank / 0.6 {
                under = wf(c + 6u);
                live = true;
            }
            continue;
        }
        let out = max(off - wf(c + 4u), vec2<f32>(0.0));
        if min(out.x, out.y) < RAMP_LONG_M {
            lo = max(lo, wf(c + 1u) - wf(c + 13u) - out * RAMP_GRADE);
            hi = min(hi, wf(c + 1u) - wf(c + 13u) + out * RAMP_GRADE);
            live = true;
        }
    }
    if !live {
        return;
    }
    put(r + 4u, lo.x);
    put(r + 5u, hi.x);
    put(r + 6u, lo.y);
    put(r + 7u, hi.y);
    put(r + 11u, under);
    // Only now need the ground look at it: mark it in the bins it is listed in.
    let p = vec4<f32>(wf(r), wf(r + 1u), wf(r + 2u), wf(r + 3u));
    let dims = vec2<i32>(vec2<u32>(wu(0u), wu(1u)));
    let a = clamp(vec2<i32>(floor((min(p.xy, p.zw) - RAMP_REACH_M) / WORKS_BIN_M)), vec2<i32>(0), dims - 1);
    let b = clamp(vec2<i32>(floor((max(p.xy, p.zw) + RAMP_REACH_M) / WORKS_BIN_M)), vec2<i32>(0), dims - 1);
    let mine = (WORKS_ROAD << 28u) | (r - wu(2u));
    for (var z = a.y; z <= b.y; z++) {
        for (var x = a.x; x <= b.x; x++) {
            let bin = WORKS_HEAD + u32(z * dims.x + x);
            for (var k = wu(bin); k < wu(bin + 1u); k++) {
                if (wu(k) & ~WORKS_LIVE) == mine {
                    atomicOr(&words[k], WORKS_LIVE);
                }
            }
        }
    }
}

fn from_line(p: vec2<f32>, l: vec4<f32>) -> f32 {
    let ba = l.zw - l.xy;
    return length(p - l.xy - ba * clamp(dot(p - l.xy, ba) / max(dot(ba, ba), 1e-4), 0.0, 1.0));
}

@compute @workgroup_size(64)
fn cs_show(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= min(wu(7u), CROSS_MOST) {
        return;
    }
    let c = wu(6u) + gid.x * CROSS_WORDS;
    let at = vec2<f32>(wf(c), wf(c + 2u));
    let half = wf(c + 4u);
    if distance(at, show.view.xy) > show.view.z + half || half < show.view.w {
        return;
    }
    let kind = wu(c + 20u);
    // Shut from OPENS.x m on, open within OPENS.y. Walkers go by the same (`OPENS_M`, road_lead.rs).
    var near = 1e4;
    for (var m = 0u; m < show.movers.x; m++) {
        if movers[m].id.x == wu(c + 26u) && movers[m].id.y == wu(c + 27u) {
            near = min(near, from_line(at, movers[m].line));
        }
    }
    var opens = vec2<f32>(130.0, 60.0);
    if kind == X_LEAVES {
        opens = select(vec2<f32>(46.0, 12.0), vec2<f32>(120.0, 22.0), wu(c + 21u) == 2u);
    }
    if kind == X_SWING {
        opens = vec2<f32>(60.0, 24.0);
    }
    let open = 1.0 - smoothstep(opens.y, opens.x, near);
    let which = select(1u, 0u, kind == X_ARCH || kind == X_CULVERT);
    let n = atomicAdd(&draws[which * 4u + 1u], 1u);
    let o = (which * CROSS_MOST + n) * 6u;
    let pos = vec3<f32>(at.x, wf(c + 1u), at.y) - show.origin.xyz;
    shown[o] = vec4<u32>(bitcast<vec3<u32>>(pos), wu(c + 3u));
    for (var k = 1u; k < 6u; k++) {
        shown[o + k] = vec4<u32>(wu(c + k * 4u), wu(c + k * 4u + 1u), wu(c + k * 4u + 2u), wu(c + k * 4u + 3u));
    }
    shown[o + 3u].x = bitcast<u32>(open);
}
