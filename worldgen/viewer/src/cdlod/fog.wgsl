// The fog of the unknown, traced once per art pixel into its own target (fog.rs), which the
// light pass lays over the picture by depth. Runs at 1/ART_PX of the screen, on a grid pinned to
// the world, so a fog dab moves with the land while panning.
//
// The bank is a height field over the ground the player can guess: y = base + body * billows.
// Only the vision map feeds it, which holds nothing of the land past `HINT_M`.

struct FogU {
    grid: vec4<f32>, // xy: screen pixel of texel (0, 0)'s corner, z: art pixel side, w: time (s)
    top: vec4<f32>,  // x: no fog stands above this (local m), y: nor below this, zw: 2 / screen size
}
@group(0) @binding(15) var<uniform> fogu: FogU;

// One octave: soft heaps on a jittered lattice, bent out of round, that run into each other
// where they meet (a smooth maximum) over a haze that fills the gaps between them.
fn heaps(q0: vec2<f32>, salt: u32) -> f32 {
    let q = q0 + (vec2<f32>(vnoise(q0 * 1.9, salt + 5u), vnoise(q0 * 1.9, salt + 6u)) - 0.5) * 0.22;
    let i = vec2<i32>(floor(q));
    var sum = exp(FOG_HAZE * FOG_BLEND);
    for (var k = 0; k < 9; k++) {
        let c = i + vec2<i32>(k % 3 - 1, k / 3 - 1);
        let o = vec2<f32>(hash2(c, salt), hash2(c, salt + 1u)) * 0.8 + 0.1;
        // Each heap swells and sinks at its own pace.
        let r2 = 0.5 + 0.5 * sin(fogu.grid.w * (0.2 + 0.25 * hash2(c, salt + 2u)) + 6.283 * hash2(c, salt + 3u));
        let v = vec2<f32>(c) + o - q;
        let r = 0.48 + 0.42 * hash2(c, salt + 4u);
        let z = max(1.0 - dot(v, v) / (r * r), 0.0);
        sum += exp(FOG_BLEND * (1.0 - (1.0 - z) * (1.0 - z)) * r * 1.2 * (0.7 + 0.3 * r2)) - 1.0;
    }
    return log(sum) / FOG_BLEND;
}

struct FogAt {
    y: f32,    // the bank's surface (m)
    fold: f32, // 0..1 height within the billows
    d: f32,
}

// `finest`: the smallest heap (m) worth adding. Smaller ones count as their mean, so the bank
// keeps its height as detail comes in.
fn fog_at(xz: vec2<f32>, finest: f32) -> FogAt {
    let v = vision_at(xz);
    // The front is torn: tongues and bays a few hundred metres long, creeping.
    let t = fogu.grid.w;
    // They reach only outward: what is unknown stays covered.
    let w = smoothstep(0.35, 0.85, vnoise(xz / 420.0 + FOG_WIND * t * 0.02, 811u)) * 230.0
        + vnoise(xz / 120.0 - FOG_WIND * t * 0.03, 812u) * 70.0;
    let d = v.x + w * (1.0 - smoothstep(150.0, 400.0, v.x));
    let body = fog_body(d);
    var y = 0.0;
    var fold = 0.0;
    var folds = 0.0;
    for (var k = 0; k < FOG_OCTAVES; k++) {
        let size = FOG_SIZE[k];
        let tall = FOG_TALL[k] * fog_stands(size, d + 40.0);
        let on = smoothstep(1.0, 1.8, size / finest);
        var h = 0.5;
        if on > 0.0 {
            h = mix(0.5, heaps(xz / size - FOG_WIND * (t * fog_speed(size) / size), 821u + u32(k) * 7u), on);
        }
        y += h * tall;
        // The folds that show are those of the smaller heaps.
        let w = on / (1.0 + 0.004 * size);
        fold += h * w;
        folds += w;
    }
    var o: FogAt;
    o.fold = fold / max(folds, 1e-3);
    // The dark deepens in patches, not in rings round the known land.
    o.d = d + (vnoise(xz / 2300.0, 815u) + 0.5 * vnoise(xz / 900.0, 816u) - 0.75) * min(max(d, 0.0), 2600.0) * 1.1;
    // Below the ground on known land, and falling away from there.
    o.y = v.z - 14.0 + body + y + min(d + FOG_SPILL_M * 0.5, 0.0) * 1.4;
    return o;
}

@vertex
fn vs_fog(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

// x: depth of the fog's surface (2: none here), y: its shade (0..5).
@fragment
fn fs_fog(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = fogu.grid.xy + (floor(frag.xy) + 0.5) * fogu.grid.z;
    let ndc = vec2<f32>(px.x * fogu.top.z - 1.0, 1.0 - px.y * fogu.top.w);
    let p0 = (u.inv_view_proj * vec4<f32>(ndc, 0.5, 1.0)).xyz;
    let dir = -normalize(u.eye.xyz);
    let art = max(u.eye.w, 0.25);
    // Down the view ray from the highest fog there is.
    var p = p0 + dir * ((p0.y - fogu.top.x) / -dir.y);
    let coarse = max(art * 9.0, 60.0);
    let len = (fogu.top.x - fogu.top.y) / -dir.y;
    var s = 0.0;
    var hit = false;
    for (var i = 0; i < 110; i++) {
        let q = p + dir * s;
        let fine = select(coarse, art * 9.0, i > 5);
        let gap = q.y - fog_at(q.xz + u.origin.xz, fine).y;
        if gap < art * 0.35 {
            hit = true;
            break;
        }
        s += max(gap * 0.42, art * 0.3);
        if s > len {
            break;
        }
    }
    if !hit {
        return vec4<f32>(2.0, 0.0, 0.0, 0.0);
    }
    let q = p + dir * s;
    let xz = q.xz + u.origin.xz;
    let e = art * 1.5;
    let f = fog_at(xz, art * 9.0);
    let hx = fog_at(xz + vec2<f32>(e, 0.0), art * 9.0).y - fog_at(xz - vec2<f32>(e, 0.0), art * 9.0).y;
    let hz = fog_at(xz + vec2<f32>(0.0, e), art * 9.0).y - fog_at(xz - vec2<f32>(0.0, e), art * 9.0).y;
    let n = normalize(vec3<f32>(-hx, 2.0 * e, -hz));
    var fi: FogIn;
    fi.turn = dot(n, u.sun.xyz) - u.sun.y;
    fi.height = f.fold;
    fi.d = f.d;
    // The bank's own shadow, softly: how far the way to the sun clears the heaps.
    var clear = 1.0;
    for (var k = 1; k <= 6; k++) {
        let r = 22.0 * exp2(f32(k) * 0.75);
        let g = q.y + u.sun.y * r - fog_at(xz + u.sun.xz * r, max(coarse, r * 0.5)).y;
        clear = min(clear, 0.5 + g / (r * 0.35));
    }
    fi.lit = clamp(clear, 0.0, 1.0);
    var level = fog_level(fi);
    if any_weather() {
        let known = weather_on_fog(f.d);
        if known > 0.0 {
            let w = vec3<f32>(xz.x, q.y, xz.y);
            level += known * (2.0 * lightning_at(xz) - fog_gloom(cloud_at(w), storm_at(xz) * sky_at(xz)));
        }
    }
    let clip = u.view_proj * vec4<f32>(q, 1.0);
    return vec4<f32>(clip.z, clamp(floor(level + 0.5), 0.0, 5.0), 0.0, 1.0);
}

// How much of the sun the bank leaves a point outside it (0 or 1).
fn fog_sun(world_xz: vec2<f32>, y: f32) -> f32 {
    for (var k = 1; k <= 7; k++) {
        let r = 14.0 * exp2(f32(k) * 0.6);
        if y + u.sun.y * r < fog_at(world_xz + u.sun.xz * r, 60.0).y - 6.0 {
            return 0.0;
        }
    }
    return 1.0;
}
