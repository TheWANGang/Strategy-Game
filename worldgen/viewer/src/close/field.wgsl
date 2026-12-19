// The world field on the GPU: ground height, water and ground cover anywhere in the
// world, exactly as field.rs computes them. Positions are view metres (from the hamlet's
// corner); `u.field.xy` turns them into world metres. Inside the hamlet's detail chunk the
// ground is the chunk's own, blended in over its border.

@group(0) @binding(4) var coarse: texture_2d<f32>;      // ground, water (or NO_WATER), °C, slope
@group(0) @binding(5) var coarse_mats: texture_2d<u32>; // material, second, blend, forest
@group(0) @binding(6) var chunk_ground: texture_2d<f32>;
@group(0) @binding(7) var coarse_albedo: texture_2d<f32>; // the map's colour (sRGB), tree kind

const NO_WATER: f32 = -1.0e5;
const OCTAVES: i32 = 10;
const LONGEST_M: f32 = 1600.0;
const CHUNK_BLEND_M: f32 = 40.0;

fn bspline(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(
        (1.0 - t) * (1.0 - t) * (1.0 - t) / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    );
}

fn coarse_cell(c: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(coarse));
    return textureLoad(coarse, clamp(c, vec2<i32>(0), size - 1), 0);
}

// Smoothed coarse values at world metres: ground, water share, water level, slope.
fn field_smooth(w: vec2<f32>) -> vec4<f32> {
    let uv = w / u.field.z - 0.5;
    let i = floor(uv);
    let wu = bspline(uv.x - i.x);
    let wv = bspline(uv.y - i.y);
    var g = 0.0;
    var share = 0.0;
    var level = 0.0;
    var slope = 0.0;
    for (var b = 0; b < 4; b++) {
        for (var a = 0; a < 4; a++) {
            let c = coarse_cell(vec2<i32>(i) + vec2<i32>(a - 1, b - 1));
            let wt = wu[a] * wv[b];
            g += c.x * wt;
            slope += c.w * wt;
            if c.y > NO_WATER * 0.5 {
                share += wt;
                level += c.y * wt;
            }
        }
    }
    if share > 1e-4 {
        level /= share;
    } else {
        level = NO_WATER;
    }
    return vec4<f32>(g, share, level, slope);
}

// Fine relief (field.rs `relief`).
fn field_relief(w: vec2<f32>, grade: f32, share: f32, shortest: f32) -> f32 {
    let rugged = smoothstep(0.06, 0.6, grade);
    let k = (0.004 + 0.076 * rugged) * (1.0 - smoothstep(0.15, 0.5, share));
    var sum = 0.0;
    var wl = LONGEST_M;
    for (var o = 0; o < OCTAVES; o++) {
        if wl < shortest {
            break;
        }
        let n = vnoise(w / wl, 90u + u32(o)) * 2.0 - 1.0;
        let ridge = 1.0 - 2.0 * abs(n);
        sum += (n + (ridge - n) * rugged * 0.7) * wl * k * 0.5;
        wl *= 0.5;
    }
    return sum;
}

// How much of the hamlet's chunk ground to use here: 1 inside, 0 outside.
fn chunk_weight(p: vec2<f32>) -> f32 {
    let size = u.field.w;
    if size <= 0.0 {
        return 0.0;
    }
    let edge = min(min(p.x, p.y), min(size - p.x, size - p.y));
    return clamp(edge / CHUNK_BLEND_M, 0.0, 1.0);
}

fn chunk_ground_at(p: vec2<f32>) -> f32 {
    let size = i32(textureDimensions(chunk_ground).x);
    let f = clamp(p / u.chunk.w - 0.5, vec2<f32>(0.0), vec2<f32>(f32(size - 1)));
    let i0 = vec2<i32>(floor(f));
    let i1 = min(i0 + 1, vec2<i32>(size - 1));
    let t = f - vec2<f32>(i0);
    let a = textureLoad(chunk_ground, i0, 0).x;
    let b = textureLoad(chunk_ground, vec2<i32>(i1.x, i0.y), 0).x;
    let c = textureLoad(chunk_ground, vec2<i32>(i0.x, i1.y), 0).x;
    let d = textureLoad(chunk_ground, i1, 0).x;
    return mix(mix(a, b, t.x), mix(c, d, t.x), t.y);
}

// Ground height at view metres `p`, leaving out relief shorter than `shortest` metres.
fn world_ground_lod(p: vec2<f32>, shortest: f32) -> f32 {
    let w = p + u.field.xy;
    let s = field_smooth(w);
    var h = s.x + field_relief(w, s.w / u.field.z, s.y, shortest);
    if s.y > 0.0 {
        let shore = s.y - 0.5 + (vnoise(w / 60.0, 95u) * 2.0 - 1.0) * 0.12;
        if shore > 0.0 {
            h = min(h, s.z - shore * 8.0 - 0.3);
        }
    }
    let c = chunk_weight(p);
    if c > 0.0 {
        h = mix(h, chunk_ground_at(p), c);
    }
    return h;
}

fn world_ground(p: vec2<f32>) -> f32 {
    return world_ground_lod(p, 0.0);
}

// Water surface at view metres, or NO_WATER.
fn world_water(p: vec2<f32>) -> f32 {
    let s = field_smooth(p + u.field.xy);
    if s.y <= 0.0 {
        return NO_WATER;
    }
    return s.z;
}

// Ground cover of the cell under view metres `p`.
fn world_mats(p: vec2<f32>) -> vec4<u32> {
    let size = vec2<i32>(textureDimensions(coarse_mats));
    let c = clamp(vec2<i32>(floor((p + u.field.xy) / u.field.z)), vec2<i32>(0), size - 1);
    return textureLoad(coarse_mats, c, 0);
}

// The map's colour at view metres (sRGB, as the far view draws it): cell colours blended
// smoothly, so every zoom starts from the same colours.
fn world_albedo(p: vec2<f32>) -> vec3<f32> {
    let uv = (p + u.field.xy) / u.field.z - 0.5;
    let i = floor(uv);
    let wu = bspline(uv.x - i.x);
    let wv = bspline(uv.y - i.y);
    let size = vec2<i32>(textureDimensions(coarse_albedo));
    var c = vec3<f32>(0.0);
    for (var b = 0; b < 4; b++) {
        for (var a = 0; a < 4; a++) {
            let k = clamp(vec2<i32>(i) + vec2<i32>(a - 1, b - 1), vec2<i32>(0), size - 1);
            c += textureLoad(coarse_albedo, k, 0).rgb * (wu[a] * wv[b]);
        }
    }
    return c;
}

// Tree density of the cell (0 to 1).
fn world_forest(p: vec2<f32>) -> f32 {
    return f32(world_mats(p).w) / 255.0;
}
