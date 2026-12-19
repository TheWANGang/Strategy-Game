// Compute shader: synthesizes the unified cached terrain/water/river-SDF tile (ADR 0029).
// Output texture channels (rgba32float):
//   r: bed_height_m       (terrain height with river channels carved in)
//   g: water_surface_m    (ocean/lake/river water level, or NO_WATER)
//   b: signed_bank_dist_m (< 0 inside river channel, > 0 on dry land; 1e4 if far)
//   a: moisture           (0..1, boosted along riparian corridors)

const NO_WATER: f32 = -1.0e5;

struct SynthParams {
    // xy: canonical world min corner (m), zw: tile span in metres
    tile_rect: vec4<f32>,
    // x: tile res (texels), y: world width (cells), z: world height (cells), w: cell_m
    dims: vec4<f32>,
    // x: relief_scale, y: river_count, z: wrap_x (0/1), w: sea_level_m
    misc: vec4<f32>,
}

struct RiverSeg {
    p0: vec2<f32>,
    p1: vec2<f32>,
    half_width_m: f32,
    depth_m: f32,
    water_y_m: f32,
    _pad: f32,
}

@group(0) @binding(0) var<uniform> p: SynthParams;
@group(0) @binding(1) var macro_tex: texture_2d<f32>; // r: elev_m, g: water_m (or NO_WATER), b: moisture, a: temp_c
@group(0) @binding(2) var<storage, read> rivers: array<RiverSeg>;
@group(0) @binding(3) var out_tile: texture_storage_2d<rgba32float, write>;

fn hash2(c: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x9E3779B1u) ^ (bitcast<u32>(c.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

fn vnoise(q: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash2(i, salt);
    let b = hash2(i + vec2<i32>(1, 0), salt);
    let c = hash2(i + vec2<i32>(0, 1), salt);
    let d = hash2(i + vec2<i32>(1, 1), salt);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn sample_macro(world_xz: vec2<f32>) -> vec4<f32> {
    let w = i32(p.dims.y);
    let h = i32(p.dims.z);
    let cell = p.dims.w;
    let uv = world_xz / cell - 0.5;
    let i0 = vec2<i32>(floor(uv));
    let f = fract(uv);
    let s = f * f * (3.0 - 2.0 * f);

    let x0 = select(clamp(i0.x, 0, w - 1), ((i0.x % w) + w) % w, p.misc.z > 0.5);
    let x1 = select(clamp(i0.x + 1, 0, w - 1), (((i0.x + 1) % w) + w) % w, p.misc.z > 0.5);
    let y0 = clamp(i0.y, 0, h - 1);
    let y1 = clamp(i0.y + 1, 0, h - 1);

    let a = textureLoad(macro_tex, vec2<i32>(x0, y0), 0);
    let b = textureLoad(macro_tex, vec2<i32>(x1, y0), 0);
    let c = textureLoad(macro_tex, vec2<i32>(x0, y1), 0);
    let d = textureLoad(macro_tex, vec2<i32>(x1, y1), 0);

    let elev = mix(mix(a.r, b.r, s.x), mix(c.r, d.r, s.x), s.y);
    let moist = mix(mix(a.b, b.b, s.x), mix(c.b, d.b, s.x), s.y);
    let temp = mix(mix(a.a, b.a, s.x), mix(c.a, d.a, s.x), s.y);

    // Water level blends only across wet samples so dry banks don't pull water down.
    var wsum = 0.0;
    var wlev = 0.0;
    let wt00 = (1.0 - s.x) * (1.0 - s.y);
    let wt10 = s.x * (1.0 - s.y);
    let wt01 = (1.0 - s.x) * s.y;
    let wt11 = s.x * s.y;
    if a.g > NO_WATER * 0.5 { wsum += wt00; wlev += a.g * wt00; }
    if b.g > NO_WATER * 0.5 { wsum += wt10; wlev += b.g * wt10; }
    if c.g > NO_WATER * 0.5 { wsum += wt01; wlev += c.g * wt01; }
    if d.g > NO_WATER * 0.5 { wsum += wt11; wlev += d.g * wt11; }
    let water = select(NO_WATER, wlev / max(wsum, 1e-4), wsum > 0.25);
    return vec4<f32>(elev, water, moist, temp);
}

fn sd_segment(pt: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = pt - a;
    let ba = b - a;
    let denom = max(dot(ba, ba), 1e-4);
    let h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
    return length(pa - ba * h);
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

@compute @workgroup_size(16, 16, 1)
fn cs_synth(@builtin(global_invocation_id) gid: vec3<u32>) {
    let res = u32(p.dims.x);
    if gid.x >= res || gid.y >= res {
        return;
    }

    let uv = (vec2<f32>(gid.xy) + 0.5) / p.dims.x;
    let world_xz = p.tile_rect.xy + uv * p.tile_rect.zw;
    let macro_s = sample_macro(world_xz);

    let relief = p.misc.x;
    var bed = macro_s.r * relief;
    var water = macro_s.g;
    if water > NO_WATER * 0.5 {
        water *= relief;
    }
    var moist = macro_s.b;

    // Gentle coherent relief scaled by elevation so plains stay calm and mountains sculpt cleanly.
    let rugged = smoothstep(40.0, 650.0, max(bed, 0.0));
    let n1 = vnoise(world_xz / 550.0, 11u) * 2.0 - 1.0;
    let n2 = vnoise(world_xz / 180.0, 17u) * 2.0 - 1.0;
    let n3 = vnoise(world_xz / 65.0, 23u) * 2.0 - 1.0;
    let ridge = 1.0 - abs(n1);
    let micro = (n1 * 0.55 + n2 * 0.30 + n3 * 0.15) * (8.0 + 48.0 * rugged) + (ridge - 0.5) * 32.0 * rugged;
    let water_fade = select(1.0, 0.15, water > NO_WATER * 0.5);
    bed += micro * water_fade;

    // Analytical river SDF carving (only when above sea level).
    // Domain-warp query coords so D8 grid segments meander organically.
    var bank_dist = 1.0e4;
    let rcount = u32(p.misc.y);
    if water <= NO_WATER * 0.5 && rcount > 0u {
        let rw = vec2<f32>(
            vnoise(world_xz / 240.0, 51u) - 0.5,
            vnoise(world_xz / 240.0 + vec2<f32>(13.7, 7.3), 53u) - 0.5,
        ) * 76.0;
        let river_xz = world_xz + rw;
        var carve = 0.0;
        var river_water = NO_WATER;
        for (var i = 0u; i < rcount; i++) {
            let seg = rivers[i];
            // Fast AABB reject before segment math.
            let pad = seg.half_width_m * 3.0 + 90.0;
            let min_p = min(seg.p0, seg.p1) - pad;
            let max_p = max(seg.p0, seg.p1) + pad;
            if any(river_xz < min_p) || any(river_xz > max_p) {
                continue;
            }
            let d = sd_segment(river_xz, seg.p0, seg.p1);
            let hw = max(seg.half_width_m * 0.62, 6.0);
            let sd = d - hw;
            bank_dist = smin(bank_dist, sd, 16.0);
            if d < hw * 2.3 {
                let t = clamp(d / hw, 0.0, 2.3);
                // Smooth U-shaped channel + gently sloping valley wall.
                let channel = (1.0 - smoothstep(0.0, 1.0, t)) * seg.depth_m;
                let valley = (1.0 - smoothstep(0.6, 2.3, t)) * (seg.depth_m * 0.48);
                let c = channel + valley;
                if c > carve {
                    carve = c;
                    river_water = min(bed, seg.water_y_m) + seg.depth_m * 0.12;
                }
            }
        }
        if carve > 0.0 {
            bed -= carve;
            if bank_dist < 0.0 && river_water > NO_WATER * 0.5 {
                water = max(bed + 1.2, min(bed + carve * 0.42, river_water));
            }
            // Riparian corridor boosts moisture for natural green ribbons through dry land.
            let rip = 1.0 - smoothstep(-6.0, 95.0, bank_dist);
            moist = clamp(moist + rip * 0.40, 0.0, 1.0);
        }
    }

    textureStore(out_tile, vec2<i32>(gid.xy), vec4<f32>(bed, water, bank_dist, moist));
}
