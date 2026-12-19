// Compute shader: synthesizes the unified cached 2.5D terrain/water/river-SDF/TWI substrate (ADR 0029).
// Output texture channels (rgba32float):
//   r: bed_height_m       (terrain height with tapered river channels, riffle fords, and crag relief)
//   g: water_surface_m    (ocean/lake/river water level, or NO_WATER)
//   b: signed_bank_dist_m (< 0 inside river channel, > 0 on dry land; 1e4 if far)
//   a: eco_twi_moisture   (0..1 physical eco-moisture combining rainfall, TWI drainage, regolith concavity & riparian water table)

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
    taper_ford: f32, // taper_p0 + (is_ford ? 2.0 : 0.0)
}

@group(0) @binding(0) var<uniform> p: SynthParams;
@group(0) @binding(1) var macro_tex: texture_2d<f32>; // r: elev_m, g: water_m, b: climatic_moist, a: twi_regolith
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

fn bspline_w(t: f32) -> vec4<f32> {
    let oms = 1.0 - t;
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(
        oms * oms * oms,
        3.0 * t3 - 6.0 * t2 + 4.0,
        -3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0,
        t3,
    ) / 6.0;
}

fn wrap_coord(ix: i32, w: i32, do_wrap: bool) -> i32 {
    return select(clamp(ix, 0, w - 1), ((ix % w) + w) % w, do_wrap);
}

fn sample_macro(world_xz: vec2<f32>) -> vec4<f32> {
    let w = i32(p.dims.y);
    let h = i32(p.dims.z);
    let do_wrap = p.misc.z > 0.5;
    let cell = p.dims.w;
    let uv = world_xz / cell - 0.5;
    let i0 = vec2<i32>(floor(uv));
    let f = fract(uv);

    // C2-continuous 4x4 uniform cubic B-spline for elevation, moisture, and TWI/regolith
    // (evaluated ONCE in cached tile synthesis -> eliminates 100 m macro grid creases at zero per-frame cost!).
    let wx = bspline_w(f.x);
    let wy = bspline_w(f.y);
    var elev = 0.0;
    var moist = 0.0;
    var twi_reg = 0.0;
    for (var dy = -1; dy <= 2; dy++) {
        let yy = clamp(i0.y + dy, 0, h - 1);
        let wy_k = wy[dy + 1];
        for (var dx = -1; dx <= 2; dx++) {
            let xx = wrap_coord(i0.x + dx, w, do_wrap);
            let m = textureLoad(macro_tex, vec2<i32>(xx, yy), 0);
            let wt = wx[dx + 1] * wy_k;
            elev += m.r * wt;
            moist += m.b * wt;
            twi_reg += m.a * wt;
        }
    }

    // Water surface blends strictly over the immediate 2x2 wet cell neighbourhood so dry banks never pull water down.
    let s = f * f * (3.0 - 2.0 * f);
    let x0 = wrap_coord(i0.x, w, do_wrap);
    let x1 = wrap_coord(i0.x + 1, w, do_wrap);
    let y0 = clamp(i0.y, 0, h - 1);
    let y1 = clamp(i0.y + 1, 0, h - 1);
    let a = textureLoad(macro_tex, vec2<i32>(x0, y0), 0);
    let b = textureLoad(macro_tex, vec2<i32>(x1, y0), 0);
    let c = textureLoad(macro_tex, vec2<i32>(x0, y1), 0);
    let d = textureLoad(macro_tex, vec2<i32>(x1, y1), 0);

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
    return vec4<f32>(elev, water, moist, twi_reg);
}

// Returns (distance_to_segment, along_segment_param_h in 0..1).
fn sd_segment_h(pt: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let pa = pt - a;
    let ba = b - a;
    let denom = max(dot(ba, ba), 1e-4);
    let h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
    return vec2<f32>(length(pa - ba * h), h);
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
    let clim_moist = macro_s.b;
    let twi_reg = macro_s.a;

    // Meso-geomorphology: thin-soil convex crags/knolls vs. smooth regolith-filled concave swales.
    // Even on upland plateaus, low TWI/regolith exposes rocky ribs while high TWI forms damp basins.
    let rugged = smoothstep(35.0, 620.0, max(bed, 0.0));
    let thin_soil = clamp(1.0 - twi_reg * 1.25, 0.0, 1.0);
    let n1 = vnoise(world_xz / 520.0, 11u) * 2.0 - 1.0;
    let n2 = vnoise(world_xz / 170.0, 17u) * 2.0 - 1.0;
    let n3 = vnoise(world_xz / 58.0, 23u) * 2.0 - 1.0;
    let ridge = 1.0 - abs(n1);
    let crag_rib = (1.0 - abs(n2)) * thin_soil * (6.0 + 18.0 * rugged);
    let swale = n1 * 0.55 + n2 * 0.30 + n3 * 0.15;
    let micro = swale * (7.0 + 44.0 * rugged) + (ridge - 0.5) * 30.0 * rugged + crag_rib;
    let water_fade = select(1.0, 0.15, water > NO_WATER * 0.5);
    bed += micro * water_fade;

    // Combine climatic rainfall, Beven & Kirkby TWI, and meso-swale concavity so flat plateaus
    // naturally partition into wet sedge hollows, loamy glades, dry heath, and stony knolls.
    let meso_swale_wet = clamp(-swale * 0.22 - (ridge - 0.5) * 0.16, -0.22, 0.24);
    var eco_moist = clamp(clim_moist * 0.56 + twi_reg * 0.44 + meso_swale_wet, 0.0, 1.0);

    // Analytical river SDF carving with upstream spring tapering and natural gravel riffle fords.
    var bank_dist = 1.0e4;
    let rcount = u32(p.misc.y);
    if water <= NO_WATER * 0.5 && rcount > 0u {
        let rw = vec2<f32>(
            vnoise(world_xz / 230.0, 51u) - 0.5,
            vnoise(world_xz / 230.0 + vec2<f32>(13.7, 7.3), 53u) - 0.5,
        ) * 70.0;
        let river_xz = world_xz + rw;
        var carve = 0.0;
        var river_water = NO_WATER;
        var ford_blend = 0.0;
        for (var i = 0u; i < rcount; i++) {
            let seg = rivers[i];
            let pad = seg.half_width_m * 3.0 + 90.0;
            let min_p = min(seg.p0, seg.p1) - pad;
            let max_p = max(seg.p0, seg.p1) + pad;
            if any(river_xz < min_p) || any(river_xz > max_p) {
                continue;
            }
            let is_ford = seg.taper_ford >= 1.5;
            let taper_p0 = seg.taper_ford - select(0.0, 2.0, is_ford);
            let dh = sd_segment_h(river_xz, seg.p0, seg.p1);
            let d = dh.x;
            // Fords widen slightly over gravel bars; springs taper gracefully down to ~2 m.
            let ford_bell = select(0.0, sin(dh.y * 3.14159265), is_ford);
            let hw = max(seg.half_width_m * 0.60 * mix(taper_p0, 1.0, dh.y) * (1.0 + 0.25 * ford_bell), 2.0);
            let sd = d - hw;
            bank_dist = smin(bank_dist, sd, 14.0);
            if d < hw * 2.35 {
                let t = clamp(d / hw, 0.0, 2.35);
                // Natural pool-and-riffle bathymetry: shallow gravel bar on fords, deep pools elsewhere.
                let eff_depth = seg.depth_m * mix(taper_p0, 1.0, dh.y) * (1.0 - 0.58 * ford_bell);
                let channel = (1.0 - smoothstep(0.0, 1.0, t)) * eff_depth;
                let valley = (1.0 - smoothstep(0.55, 2.35, t)) * (seg.depth_m * 0.44);
                let c = channel + valley;
                if c > carve {
                    carve = c;
                    river_water = min(bed, seg.water_y_m) + eff_depth * 0.12;
                    ford_blend = ford_bell;
                }
            }
        }
        if carve > 0.0 {
            bed -= carve;
            if bank_dist < 0.0 && river_water > NO_WATER * 0.5 {
                // Shallow wading depth (0.45..0.85 m) across gravel fords; deeper across pools.
                let min_depth = mix(1.25, 0.48, ford_blend);
                water = max(bed + min_depth, min(bed + carve * mix(0.44, 0.26, ford_blend), river_water));
            }
            let rip = 1.0 - smoothstep(-6.0, 92.0, bank_dist);
            eco_moist = clamp(eco_moist + rip * 0.38, 0.0, 1.0);
        }
    }

    textureStore(out_tile, vec2<i32>(gid.xy), vec4<f32>(bed, water, bank_dist, eco_moist));
}
