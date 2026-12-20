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
// r: hardness 0..1, g: soil depth (m), b: bedded 0..1, a: joint spacing (m) (mod.rs `rock_texture`).
@group(0) @binding(4) var rock_tex: texture_2d<f32>;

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

// Bedrock at a point, B-spline blended like elevation so rock boundaries are soft.
fn sample_rock(world_xz: vec2<f32>) -> vec4<f32> {
    let w = i32(p.dims.y);
    let h = i32(p.dims.z);
    let do_wrap = p.misc.z > 0.5;
    let uv = world_xz / p.dims.w - 0.5;
    let i0 = vec2<i32>(floor(uv));
    let f = fract(uv);
    let wx = bspline_w(f.x);
    let wy = bspline_w(f.y);
    var r = vec4<f32>(0.0);
    for (var dy = -1; dy <= 2; dy++) {
        let yy = clamp(i0.y + dy, 0, h - 1);
        for (var dx = -1; dx <= 2; dx++) {
            let xx = wrap_coord(i0.x + dx, w, do_wrap);
            r += textureLoad(rock_tex, vec2<i32>(xx, yy), 0) * (wx[dx + 1] * wy[dy + 1]);
        }
    }
    return r;
}

// --- Fine relief from the bedrock ---
// One rule over all land, no feature types: what the rock is (hardness, bedding, joint
// spacing), how much soil covers it, and how steep and exposed the ground is decide the
// relief. Hard bare rock breaks along its joints into blocks and shows its beds as ledges;
// soft rock under soil weathers smooth. Tors, crags, cliff bands and blocky shores are just
// where these meet. Every term is band-limited to the tile texel (about 0.6 art pixel), so
// detail reaches the art pixel at every zoom and grows in continuously as the view narrows.

fn band(lambda: f32, texel: f32) -> f32 {
    return smoothstep(1.2 * texel, 3.0 * texel, lambda);
}

// Blocks between joints at spacing `s`: cells of a jittered lattice stretched along the
// strike (q.x), so blocks are irregular but share a grain. Each block has a rounded top
// at its own height and a groove where it meets the next. Returns height / s.
fn joint_blocks(q: vec2<f32>, s: f32, salt: u32) -> f32 {
    let g = q / vec2<f32>(s * 1.6, s);
    let c0 = vec2<i32>(floor(g));
    var d1 = 1e9;
    var d2 = 1e9;
    var top = 0.0;
    for (var j = 0; j < 9; j++) {
        let c = c0 + vec2<i32>(j % 3 - 1, j / 3 - 1);
        let o = vec2<f32>(hash2(c, salt), hash2(c, salt + 7u)) * 0.8 + 0.1;
        let d = length(vec2<f32>(c) + o - g);
        if d < d1 {
            d2 = d1;
            d1 = d;
            top = hash2(c, salt + 1u);
        } else if d < d2 {
            d2 = d;
        }
    }
    // Distance to the joint (the bisector between the two nearest centres), in cell units.
    let edge = (d2 - d1) * 0.5;
    return smoothstep(0.0, 0.18, edge) * (0.15 + 0.85 * top * top * top);
}

// Parallel grooves running down the slope `dir`, about one per `lam`: a sum of short
// stripes, each in its own jittered cell and laid in that cell's local frame (so the
// pattern follows the slope as it turns). Returns -1..1, low in the grooves.
fn slope_grooves(xz: vec2<f32>, dir: vec2<f32>, lam: f32, salt: u32) -> f32 {
    let g = xz / lam;
    let c0 = vec2<i32>(floor(g));
    let across = vec2<f32>(-dir.y, dir.x);
    var acc = 0.0;
    var wsum = 0.0;
    for (var j = 0; j < 9; j++) {
        let c = c0 + vec2<i32>(j % 3 - 1, j / 3 - 1);
        let o = vec2<f32>(c) + vec2<f32>(hash2(c, salt), hash2(c, salt + 3u));
        let d = g - o;
        let w = exp(-dot(d, d) * 1.6);
        acc += cos(dot(d, across) * 6.2832 + hash2(c, salt + 5u) * 6.2832) * w;
        wsum += w;
    }
    return acc / max(wsum, 1e-4);
}

fn rock_relief(xz: vec2<f32>, base: f32, rock: vec4<f32>, grad: vec2<f32>, convex: f32, texel: f32) -> vec2<f32> {
    let slope = length(grad);
    let hard = rock.r;
    let soil = rock.g;
    let bedded = rock.b;
    let joint = max(rock.a, 2.0);
    let bare = clamp(1.0 - soil / 1.2, 0.0, 1.0) * (0.35 + 0.65 * max(convex, slope));

    // Weathered surface: amplitude ~ wavelength^H; soft rock smoother, hard rock keeps
    // more of its roughness at small scales.
    let hurst = mix(0.82, 0.66, hard);
    var weather = 0.0;
    var lam = 640.0;
    for (var k = 0u; k < 10u; k++) {
        if lam < texel * 1.2 {
            break;
        }
        let amp = 13.0 * pow(lam / 640.0, hurst);
        weather += (vnoise(xz / lam + vec2<f32>(f32(k) * 7.31, f32(k) * 3.17), 101u + k) * 2.0 - 1.0) * amp * band(lam, texel);
        lam *= 0.5;
    }

    // Joints: two sets at a slowly turning strike; master joints at 4x the spacing.
    let ang = vnoise(xz / 3000.0, 131u) * 3.14159;
    let cs = vec2<f32>(cos(ang), sin(ang));
    let q = vec2<f32>(xz.x * cs.x + xz.y * cs.y, -xz.x * cs.y + xz.y * cs.x);
    let master = joint * 4.0;
    let blocks = joint_blocks(q, master, 151u) * master * 0.18 * band(master, texel)
        + joint_blocks(q, joint, 157u) * joint * 0.35 * band(joint, texel);
    // The blocks sit in their own weathered debris. Where soil and debris are stripped
    // (thin soil, convex or steep, in patches) the tallest stand out first: scattered
    // boulders, then tors, then a whole blockfield as the ground gets barer.
    let tallest = master * 0.18 + joint * 0.35;
    let patchy = smoothstep(0.25, 0.75, vnoise(xz / 260.0, 161u) * 0.7 + vnoise(xz / 70.0, 163u) * 0.3);
    let strip = clamp(bare * (0.2 + 0.95 * patchy), 0.0, 1.0);
    let bury = tallest * (1.0 - strip);
    let k = max(joint * 0.15, texel);
    let stand = max(blocks - bury, 0.0);
    let proud = stand * stand / (stand + k) * hard;

    // Beds: layered rock steps into ledges where a slope cuts through it. The beds dip
    // gently (so ledges cross the contours), vary in thickness, and only the harder beds
    // hold a ledge.
    let t = joint * 3.0;
    let dip = (vec2<f32>(vnoise(xz / 4000.0, 141u), vnoise(xz / 4000.0, 143u)) - 0.5) * 0.12;
    let zr = (base + dot(xz, dip)) / t;
    let z = zr + (vnoise(vec2<f32>(zr * 0.37, 0.5), 147u) - 0.5) * 0.8;
    let bed_i = floor(z);
    let firm = smoothstep(0.35, 0.75, hash2(vec2<i32>(i32(bed_i), 3), 149u));
    let stair = bed_i + smoothstep(0.55, 1.0, fract(z));
    let ledge = (stair - z) * t * firm * band(t, texel);
    let w_bed = bedded * hard * bare * smoothstep(0.12, 0.5, slope);

    // Gullies: runoff cuts grooves straight down the slope, deeper in soft ground and where
    // more water gathers; hard rock holds them to shallow chutes.
    let down = -grad / max(slope, 1e-4);
    let runoff = smoothstep(0.06, 0.45, slope) * (1.0 - 0.6 * hard) * (0.4 + 0.6 * (1.0 - convex));
    var gully = 0.0;
    for (var k = 0u; k < 2u; k++) {
        let lam = select(36.0, 110.0, k == 0u);
        let n = slope_grooves(xz, down, lam, 171u + k * 11u);
        gully -= smoothstep(0.2, -0.85, n) * lam * 0.07 * band(lam, texel);
    }
    gully *= runoff;

    return vec2<f32>(weather + gully + proud + ledge * w_bed, weather / 13.0);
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

    // Fine relief from the bedrock (see `rock_relief`).
    let texel = p.tile_rect.z / p.dims.x;
    let gstep = max(texel, 4.0);
    let gx = sample_macro(world_xz + vec2<f32>(gstep, 0.0)).r * relief - bed;
    let gz = sample_macro(world_xz + vec2<f32>(0.0, gstep)).r * relief - bed;
        let convex = clamp(1.0 - twi_reg * 1.4, 0.0, 1.0);
    let rr = rock_relief(world_xz, bed, sample_rock(world_xz), vec2<f32>(gx, gz) / gstep, convex, texel);
    let swale = rr.y;
    let water_fade = select(1.0, 0.15, water > NO_WATER * 0.5);
    bed += rr.x * water_fade;

    // Combine climatic rainfall, Beven & Kirkby TWI, and meso-swale concavity so flat plateaus
    // naturally partition into wet sedge hollows, loamy glades, dry heath, and stony knolls.
    let meso_swale_wet = clamp(-swale * 0.3, -0.22, 0.24);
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
