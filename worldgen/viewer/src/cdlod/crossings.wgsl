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

// A line deeper in the ground than this is bridged, and one higher above it passed under (m).
const DEEP_M: f32 = 6.0;
const HIGH_M: f32 = 5.5;
// From the rails to a road bridge's roadway (m).
const OVER_RAIL_M: f32 = 11.6;
// How far a crossing's ramps may reach (m).
const RAMP_LONG_M: f32 = 120.0;
// The least sine of the angle between two ways that counts: flatter ones run side by side.
const SKEW_LEAST: f32 = 0.35;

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
}

fn over_canal(s: u32, u: f32) -> Built {
    let water = wf(s + 4u);
    let bank = mix(wf(s + 5u), wf(s + 6u), u);
    let half = mix(wf(s + 7u), wf(s + 8u), u);
    let path = mix(wf(s + 9u), wf(s + 10u), u);
    let class_ = u32(wf(s + 12u));
    let look = vec3<u32>(class_, u32(wf(s + 13u)), u32(wf(s + 14u)));
    if class_ == 0u {
        let gap = half + path - 0.8;
        return Built(X_ARCH, bank + 1.7, gap + 4.5, gap, 2.7, bank + 1.7 - water, 6.2, look, 3.2, 0.0);
    }
    let ship = class_ == 2u;
    let level = bank + select(1.4, 2.6, ship);
    let gap = half + select(0.8, 1.5, ship);
    return Built(X_LEAVES, level, gap + select(3.0, 5.0, ship) + path * 0.5, gap, 0.0, level - water, max(gap + 6.0, select(12.5, 16.0, ship)), look, 3.2, 0.0);
}

fn over_rail(s: u32, u: f32) -> Built {
    let level = mix(wf(s + 4u), wf(s + 5u), u);
    let high = level - wf(s + 10u);
    let look = vec3<u32>(1u, 0u, u32(wf(s + 11u)));
    if high > HIGH_M {
        return Built(X_ARCH, level - 0.95, 6.5 + high / 1.2, 5.0, 0.0, high, 1.6, look, 5.2, high);
    }
    if high < -DEEP_M {
        return Built(X_ARCH, level + OVER_RAIL_M, 10.0 + min(OVER_RAIL_M, -high) / 0.85, 7.0, 0.6, OVER_RAIL_M, 4.0, look, 3.2, 0.0);
    }
    return Built(X_LEVEL, level, 6.2, 6.2, 0.0, 1.0, 3.5, look, 3.2, 0.0);
}

@compute @workgroup_size(64)
fn cs_meet(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= wu(5u) {
        return;
    }
    let r = wu(4u) + gid.x * ROAD_WORDS;
    let p = vec2<f32>(wf(r), wf(r + 1u));
    let d = vec2<f32>(wf(r + 2u), wf(r + 3u)) - p;
    let dims = vec2<i32>(vec2<u32>(wu(0u), wu(1u)));
    let lo = clamp(vec2<i32>(floor(min(p, p + d) / WORKS_BIN_M)), vec2<i32>(0), dims - 1);
    let hi = clamp(vec2<i32>(floor(max(p, p + d) / WORKS_BIN_M)), vec2<i32>(0), dims - 1);
    for (var z = lo.y; z <= hi.y; z++) {
        for (var x = lo.x; x <= hi.x; x++) {
            let b = 8u + u32(z * dims.x + x);
            for (var k = wu(b); k < wu(b + 1u); k++) {
                let entry = wu(k);
                let layer = entry >> 28u;
                if layer == WORKS_ROAD {
                    break; // they come last
                }
                let s = wu(2u) + (entry & WORKS_AT);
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
                let way = wf(s + select(11u, 8u, layer == WORKS_RAIL));
                // Tunnels, viaducts, aqueducts and river mouths are out of a road's way.
                if (layer == WORKS_RAIL && way != 0.0) || (layer == WORKS_CANAL && (way == 1.0 || way == 3.0)) {
                    continue;
                }
                var o: Built;
                if layer == WORKS_RAIL { o = over_rail(s, u); } else { o = over_canal(s, u); }
                place(o, r, t, at, d, e, sine, layer);
            }
        }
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
    put(c, at.x);
    put(c + 1u, o.level);
    put(c + 2u, at.y);
    put(c + 3u, atan2(along.y, along.x));
    put(c + 4u, half);
    put(c + 5u, o.wide);
    put(c + 6u, o.gap);
    put(c + 7u, o.rise);
    put(c + 8u, abs(sine));
    put(c + 9u, o.foot);
    put(c + 10u, skew);
    put(c + 11u, o.under);
    put(c + 12u, 0.0);
    put(c + 18u, o.foot + 5.0);
    put(c + 19u, o.high);
    atomicStore(&words[c + 20u], o.kind);
    atomicStore(&words[c + 21u], o.look.x);
    atomicStore(&words[c + 22u], o.look.y);
    atomicStore(&words[c + 23u], n * 97u & 0xffffu);
    atomicStore(&words[c + 24u], wu(r + 8u));
    put(c + 25u, mix(wf(r + 9u), wf(r + 10u), t));
    atomicStore(&words[c + 26u], layer);
    atomicStore(&words[c + 27u], o.look.z);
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
            lo = max(lo, wf(c + 1u) - out * RAMP_GRADE);
            hi = min(hi, wf(c + 1u) + out * RAMP_GRADE);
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
            let bin = 8u + u32(z * dims.x + x);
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
    let open = 1.0 - smoothstep(opens.y, opens.x, near);
    let which = select(1u, 0u, kind == X_ARCH);
    let n = atomicAdd(&draws[which * 4u + 1u], 1u);
    let o = (which * CROSS_MOST + n) * 6u;
    let pos = vec3<f32>(at.x, wf(c + 1u), at.y) - show.origin.xyz;
    shown[o] = vec4<u32>(bitcast<vec3<u32>>(pos), wu(c + 3u));
    for (var k = 1u; k < 6u; k++) {
        shown[o + k] = vec4<u32>(wu(c + k * 4u), wu(c + k * 4u + 1u), wu(c + k * 4u + 2u), wu(c + k * 4u + 3u));
    }
    shown[o + 3u].x = bitcast<u32>(open);
}
