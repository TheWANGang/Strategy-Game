// ART DIRECTION: the fire on the green (see art/README.md). Prepended to the forest shader.
//
// A flame is hot gas, so it is a body of heat in the world and not a picture of one: `flame_at`
// says how hot it is at a point, and a line of sight adds that up (prop_fields.wgsl
// `see_fire`). Where a lot of heat lies along the line it is pale, at the edges deep red, and it
// is always one of the ember ramp's six shades with a hard edge, like all else here. Tongues,
// the necking and the scraps that tear off the top all come of one thing: noise carried up
// through a body that thins with height.
//
// `heat` is how well it burns: 1 as it mostly does, about 1.7 just after somebody has fed it
// (citizens_village.rs `fire_heat`), less in the rain.

const FIRE_HEIGHT_M: f32 = 1.65;
const FIRE_RADIUS_M: f32 = 0.85;
const FIRE_FPS: f32 = 14.0; // it moves in drawn frames, not smoothly
const FIRE_WIND: vec2<f32> = vec2<f32>(0.57, -0.82);
const FIRE_SPARKS: u32 = 9u;

fn fire_noise(q: vec3<f32>, salt: u32) -> f32 {
    let z = floor(q.y);
    let f = q.y - z;
    let k = salt + (u32(i32(z) + 65536) % 8192u) * 3u;
    return mix(vnoise(q.xz, k), vnoise(q.xz, k + 3u), f * f * (3.0 - 2.0 * f));
}

fn fire_clock() -> f32 {
    return floor(u.focus.w * FIRE_FPS) / FIRE_FPS;
}

// Heat at `q` (m from the middle of the hearth's floor), 0 where there is none.
fn flame_at(q: vec3<f32>, t: f32, heat: f32) -> f32 {
    let high = FIRE_HEIGHT_M * (0.45 + 0.55 * heat);
    let y = q.y / high;
    if y < 0.0 || y > 1.25 {
        return 0.0;
    }
    // It leans with the wind, and the whole of it sways, more the higher.
    let sway = vec2<f32>(vnoise(vec2<f32>(q.y * 0.7 - t * 1.9, 1.5), 301u), vnoise(vec2<f32>(q.y * 0.7 - t * 1.9, 7.5), 302u)) - 0.5;
    let p = q.xz - FIRE_WIND * y * y * 0.28 - sway * y * 0.75;
    let r = length(p) / (FIRE_RADIUS_M * (0.7 + 0.3 * heat));
    // Rising gas quickens, so what it carries is drawn out.
    let rise = q.y * 1.35 - t * 3.6;
    let n = fire_noise(vec3<f32>(p.x * 1.7, rise, p.y * 1.7), 311u) * 0.55
        + fire_noise(vec3<f32>(p.x * 3.9, rise * 2.1 - t * 1.1, p.y * 3.9), 331u) * 0.45;
    let body = 1.0 - r * (0.85 + 1.5 * y) - 0.62 * y;
    return max(body + (n - 0.5) * (1.1 + 2.7 * y), 0.0);
}

// The ember shade for the heat along a line of sight, or -1 for none.
fn flame_shade(sum: f32) -> i32 {
    if sum < 0.09 { return -1; }
    if sum < 0.17 { return 1; }
    if sum < 0.31 { return 2; }
    if sum < 0.52 { return 3; }
    if sum < 0.85 { return 4; }
    return 5;
}

// Spark `k`: where it is (m from the hearth), and how old, 0..1.
fn spark_at(k: u32, t: f32, heat: f32) -> vec4<f32> {
    let life = t * (0.35 + 0.3 * hash2(vec2<i32>(i32(k), 1), 341u)) + hash2(vec2<i32>(i32(k), 2), 341u);
    let born = i32(floor(life));
    let age = fract(life);
    let a = hash2(vec2<i32>(i32(k), born), 342u) * 6.2832 + age * 3.0;
    let r = 0.3 + age * (0.5 + 0.7 * hash2(vec2<i32>(i32(k), born), 343u));
    let c = vec3<f32>(cos(a) * r, 0.6 + age * (1.4 + 1.6 * heat), sin(a) * r);
    // The better it burns the more there are.
    let there = hash2(vec2<i32>(i32(k), born), 344u) < 0.3 + 0.5 * (heat - 0.6);
    return vec4<f32>(c + vec3<f32>(FIRE_WIND.x, 0.0, FIRE_WIND.y) * age * age * 1.8, select(1.0, age, there));
}

// How thick its smoke is at `q`.
fn fire_smoke_at(q: vec3<f32>, t: f32, heat: f32) -> f32 {
    let y = (q.y - FIRE_HEIGHT_M * 0.75) / 4.0;
    if y < 0.0 || y > 1.0 {
        return 0.0;
    }
    let p = q.xz - FIRE_WIND * y * (0.9 + 1.7 * y);
    let r = length(p) / (0.35 + 0.95 * y);
    let n = fire_noise(vec3<f32>(p.x * 1.1, q.y * 0.6 - t * 1.3, p.y * 1.1), 351u);
    return max((1.0 - r) * 0.8 + (n - 0.62) * 1.9, 0.0) * (1.0 - y) * smoothstep(0.0, 0.2, y);
}

// The ember shade of the fire bed or a burning log at `q` (m from the hearth's middle), or -1
// where it is charred black. Coals are lumps, hottest in the middle, that brighten and dull.
fn coal_shade(q: vec3<f32>, t: f32, heat: f32, log: bool) -> i32 {
    let c = vec3<i32>(floor(q / 0.2));
    let id = vec2<i32>(c.x + c.y * 57, c.z - c.y * 31);
    let breath = sin(t * (1.0 + hash2(id, 361u) * 1.6) + hash2(id, 362u) * 6.28) * 0.12;
    let hot = 1.15 - length(q.xz) * 1.15 + (hash2(id, 363u) - 0.5) * 0.9 + breath + (heat - 1.0) * 0.3
        - select(0.0, 0.6 + q.y * 0.3, log);
    if hot < 0.3 { return -1; }
    return min(i32((hot - 0.3) * 4.0), 3);
}
