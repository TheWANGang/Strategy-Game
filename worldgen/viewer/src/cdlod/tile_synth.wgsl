// Compute shader: synthesizes the unified cached 2.5D terrain/water/river-SDF/TWI substrate (ADR 0029).
// Output texture channels (rgba32float):
//   r: bed_height_m       (terrain height with tapered river channels, riffle fords, and crag relief)
//   g: water_surface_m    (ocean/lake/river water level, or NO_WATER)
//   b: signed_bank_dist_m (< 0 inside river channel, > 0 on dry land; 1e4 if far)
//   a: eco_twi_moisture   (0..1 physical eco-moisture combining rainfall, TWI drainage, regolith concavity & riparian water table)

const NO_WATER: f32 = -1.0e5;
// Valley wall slope (rise per metre away from the bank) and how far a cut can reach.
const WALL_SLOPE: f32 = 0.35;
const VALLEY_M: f32 = 70.0;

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
    half_width_m: vec2<f32>, // at p0, p1
    depth_m: vec2<f32>,
    water_y_m: vec2<f32>,
    s_m: vec2<f32>,          // cumulative arc-length downstream (m)
    curv: vec2<f32>,         // signed bend curvature (-1..1)
    rock_sed: vec2<f32>,     // x: hardness (0..1), y: sed (0..0.95) + mouth_kind
}

@group(0) @binding(0) var<uniform> p: SynthParams;
@group(0) @binding(1) var macro_tex: texture_2d<f32>; // r: elev_m, g: water_m, b: climatic_moist, a: twi_regolith
@group(0) @binding(2) var<storage, read> rivers: array<RiverSeg>;
@group(0) @binding(3) var out_tile: texture_storage_2d<rgba32float, write>;
// r: hardness 0..1, g: soil depth (m), b: bedded 0..1, a: joint spacing (m) (mod.rs `rock_texture`).
@group(0) @binding(4) var rock_tex: texture_2d<f32>;
// r: flow_x (m/s), g: flow_z (m/s), b: bank_feat (-1 bar .. +1 cut bank), a: whitewater (>0) / plume (<0)
@group(0) @binding(5) var out_river: texture_storage_2d<rgba32float, write>;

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

    // Strike frame: rotated coordinates aligned with the bedrock grain.
    let ang = vnoise(xz / 3000.0, 131u) * 3.14159;
    let cs = vec2<f32>(cos(ang), sin(ang));
    let q = vec2<f32>(xz.x * cs.x + xz.y * cs.y, -xz.x * cs.y + xz.y * cs.x);

    // Mountain crags & knife-edge arêtes: domain-warped ridged multifractal noise that ONLY
    // awakens on steep, bare, or convex mountain ground so lowlands stay calm and rolling.
    // Hard rock (granite, basalt, schist) carves sharp buttresses, spurs & horn ridges;
    // soft rock (chalk, shale) stays gentler and rounded.
    let mtn_slope = smoothstep(0.10, 0.44, slope);
    let mtn_mask = clamp(max(mtn_slope, convex * smoothstep(0.06, 0.24, slope)), 0.0, 1.0)
        * (0.28 + 0.72 * bare)
        * (0.22 + 0.78 * hard);
    var crag = 0.0;
    if mtn_mask > 0.01 {
        let warp = vec2<f32>(
            vnoise(xz / 420.0 + vec2<f32>(3.1, 8.7), 191u) - 0.5,
            vnoise(xz / 420.0 + vec2<f32>(11.4, 2.3), 193u) - 0.5,
        ) * 145.0;
        let cq = q + warp;
        var weight = 1.0;
        var r_amp = 46.0;
        var r_lam = 480.0;
        for (var k = 0u; k < 5u; k++) {
            if r_lam < texel * 1.2 {
                break;
            }
            // Rotate each octave so ribs cross asymmetrically instead of aligning on a grid.
            let ca = cos(f32(k) * 1.13 + 0.35);
            let sa = sin(f32(k) * 1.13 + 0.35);
            let rq = vec2<f32>(cq.x * ca - cq.y * sa, cq.x * sa + cq.y * ca) / r_lam;
            // Schist / foliated rock stretches ribs along strike for serrated sawtooth fins.
            let aniso = select(vec2<f32>(1.0, 1.0), vec2<f32>(0.68, 1.38), bedded > 0.2 && bedded < 0.55);
            let n = vnoise(rq * aniso + vec2<f32>(f32(k) * 5.7, f32(k) * 9.1), 211u + k * 7u);
            var ridge = 1.0 - abs(n * 2.0 - 1.0);
            ridge = ridge * ridge * weight;
            weight = clamp(ridge * 1.75, 0.25, 1.0);
            crag += (ridge - 0.32) * r_amp * band(r_lam, texel);
            r_amp *= 0.50;
            r_lam *= 0.48;
        }
        crag *= mtn_mask;
    }

    // Joints: two sets at a slowly turning strike; master joints at 4x the spacing.
    // Skip expensive 9-tap Voronoi loops on deeply buried soil/ocean texels.
    var proud = 0.0;
    if bare > 0.02 && hard > 0.02 {
        let master = joint * 4.0;
        let blocks = joint_blocks(q, master, 151u) * master * 0.26 * band(master, texel)
            + joint_blocks(q, joint, 157u) * joint * 0.42 * band(joint, texel);
        // The blocks sit in their own weathered debris. Where soil and debris are stripped
        // (thin soil, convex or steep, in patches) the tallest stand out first: scattered
        // boulders, then tors, then a whole blockfield as the ground gets barer.
        let tallest = master * 0.26 + joint * 0.42;
        let patchy = smoothstep(0.22, 0.72, vnoise(xz / 260.0, 161u) * 0.7 + vnoise(xz / 70.0, 163u) * 0.3);
        let strip = clamp(bare * (0.25 + 0.95 * patchy), 0.0, 1.0);
        let bury = tallest * (1.0 - strip);
        let k_b = max(joint * 0.14, texel);
        let stand = max(blocks - bury, 0.0);
        proud = stand * stand / (stand + k_b) * hard;
    }

    // Beds: layered rock steps into dramatic broken cliff bands where a slope cuts through it.
    // Strong organic warp + patchy outcrop mask prevent straight corduroy stripes across hillsides.
    let bed_str = max(bedded, hard * 0.22);
    let w_bed = bed_str * hard * bare * smoothstep(0.18, 0.52, slope);
    var ledge = 0.0;
    if w_bed > 0.01 {
        let t = joint * 4.2;
        let dip = (vec2<f32>(vnoise(xz / 4000.0, 141u), vnoise(xz / 4000.0, 143u)) - 0.5) * 0.14;
        let bed_warp = (vnoise(xz / 210.0, 145u) - 0.5) * 32.0 + (vnoise(xz / 58.0, 146u) - 0.5) * 9.0;
        let zr = (base + dot(xz, dip) + bed_warp) / t;
        let z = zr + (vnoise(vec2<f32>(zr * 0.42, xz.x / 520.0), 147u) - 0.5) * 1.1;
        let bed_i = floor(z);
        let outcrop_patch = smoothstep(0.32, 0.74, vnoise(q / 290.0, 155u));
        let firm = smoothstep(0.32, 0.74, hash2(vec2<i32>(i32(bed_i), 3), 149u))
            * smoothstep(0.22, 0.68, vnoise(q / 130.0, 153u))
            * outcrop_patch;
        let stair = bed_i + smoothstep(0.60, 0.98, fract(z));
        ledge = (stair - z) * t * 1.35 * firm * band(t, texel);
    }

    // Couloirs & gullies: runoff and frost-shattering carve organic chutes down steep faces,
    // domain-warped and broken by rock patches so straight slopes never look plowed.
    let runoff = smoothstep(0.06, 0.42, slope) * (1.0 - 0.45 * hard) * (0.45 + 0.55 * (1.0 - convex));
    let chute_mask = smoothstep(0.22, 0.56, slope) * (0.35 + 0.65 * bare);
    let gully_mask = max(runoff, chute_mask * 0.80);
    var gully = 0.0;
    if gully_mask > 0.01 {
        let down = -grad / max(slope, 1e-4);
        let g_warp = vec2<f32>(
            vnoise(xz / 180.0 + vec2<f32>(5.2, 1.9), 183u) - 0.5,
            vnoise(xz / 180.0 + vec2<f32>(9.4, 6.1), 185u) - 0.5,
        ) * 58.0;
        let gxz = xz + g_warp;
        let chute_break = 0.35 + 0.65 * smoothstep(0.25, 0.75, vnoise(xz / 160.0, 187u));
        for (var k = 0u; k < 3u; k++) {
            let lam = select(select(38.0, 96.0, k == 1u), 215.0, k == 0u);
            if lam < texel * 1.2 {
                continue;
            }
            let depth_k = select(0.075, 0.125, k == 0u);
            let n = slope_grooves(gxz, down, lam, 171u + k * 11u);
            gully -= smoothstep(0.22, -0.82, n) * lam * depth_k * band(lam, texel);
        }
        gully *= gully_mask * chute_break;
    }

    return vec2<f32>(weather + crag + gully + proud + ledge * w_bed, weather / 13.0);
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

    // Rivers: one continuous network from smallest rill/stream to great river (river_sdf.rs).
    // Shape drives banks (cut banks outside bends, gravel/sand bars inside bends, alternating
    // pools & riffles), rock drives character (narrow rapids/falls vs wide levees & floodplains),
    // and mouth balance (delta lobes, tidal estuaries, wave-barred spits) shapes where rivers meet the sea.
    var bank_dist = 1.0e4;
    var flow_vec = vec2<f32>(0.0, 0.0);
    var bank_feat = 0.0;
    var white_plume = 0.0;
    let sea_y = p.misc.w * relief;
    let is_open_water = water > NO_WATER * 0.5;
    let rcount = u32(p.misc.y);
    if rcount > 0u {
        let rw = vec2<f32>(
            vnoise(world_xz / 230.0, 51u) - 0.5,
            vnoise(world_xz / 230.0 + vec2<f32>(13.7, 7.3), 53u) - 0.5,
        ) * 28.0;
        let river_xz = world_xz + rw;
        var cut = 0.0;
        var levee_lift = 0.0;
        var mouth_delta_lift = 0.0;
        var mouth_spit_lift = 0.0;
        var surf = NO_WATER;
        var best_flow_w = 0.0;
        let bed0 = bed;
        for (var i = 0u; i < rcount; i++) {
            let seg = rivers[i];
            let hmax = max(seg.half_width_m.x, seg.half_width_m.y);
            let mouth_kind = i32(floor(seg.rock_sed.y));
            let is_mouth = mouth_kind > 0;
            let reach = hmax * select(2.8, 5.5, is_mouth) + VALLEY_M;
            let min_p = min(seg.p0, seg.p1) - reach;
            let max_p = max(seg.p0, seg.p1) + reach;
            if any(river_xz < min_p) || any(river_xz > max_p) {
                continue;
            }
            let dh = sd_segment_h(river_xz, seg.p0, seg.p1);
            let d = dh.x;
            let hw = mix(seg.half_width_m.x, seg.half_width_m.y, dh.y);
            let depth_base = mix(seg.depth_m.x, seg.depth_m.y, dh.y);
            let y = mix(seg.water_y_m.x, seg.water_y_m.y, dh.y);
            let s_along = mix(seg.s_m.x, seg.s_m.y, dh.y);
            let curv = mix(seg.curv.x, seg.curv.y, dh.y);
            let hard = seg.rock_sed.x;
            let sed = fract(seg.rock_sed.y);

            let ba = seg.p1 - seg.p0;
            let seg_len = max(length(ba), 0.1);
            let tang = ba / seg_len;
            let rel = river_xz - (seg.p0 + ba * dh.y);
            // Signed side: `+` is left of downstream direction, `-` is right.
            let cross_s = tang.x * rel.y - tang.y * rel.x;
            let side_sign = select(-1.0, 1.0, cross_s >= 0.0);
            // Outside of bend -> `bend_out > 0` (cut bank); inside -> `bend_out < 0` (point bar).
            let bend_out = clamp(-side_sign * curv * 2.2, -1.0, 1.0);

            bank_dist = smin(bank_dist, d - hw, max(min(hw * 0.6, 14.0), 3.0));

            // Alternating pools (deep, calm) & riffles (shallow, bright whitewater) every ~6 channel widths.
            let pool_wave = sin(s_along / max(hw * 6.0, 18.0));
            let riffle = clamp(pool_wave * 0.5 + 0.5, 0.0, 1.0);
            let depth = depth_base * (1.0 + 0.22 * pool_wave) * (1.0 + 0.20 * bend_out);

            // Asymmetric valley wall: steep bare cut bank on outside of bends & hard rock;
            // gentle gravel/sand point bar on inside of bends & soft rock floodplains.
            let hard_wall = mix(0.62, 1.65, hard);
            let bend_wall = mix(0.45, 1.65, bend_out * 0.5 + 0.5);
            let wall = max(d - hw, 0.0) * WALL_SLOPE * hard_wall * bend_wall;

            // Round channel up to surface at the bank.
            let t = clamp(d / max(hw, 0.5), 0.0, 1.0);
            let profile = y - depth * (1.0 - smoothstep(0.0, 1.0, t)) + wall;
            let fade = 1.0 - smoothstep(0.5, 1.0, (d - hw) / (hw + VALLEY_M * mix(1.35, 0.72, hard)));
            let c = max(bed0 - profile, 0.0) * fade;
            if c > cut {
                cut = c;
                surf = y;
            }

            // Soft-rock natural levees just outside the bank + floodplain moisture & meander scars.
            if !is_open_water && hard < 0.52 && d > hw * 0.95 && d < hw * 3.8 {
                let soft_k = 1.0 - hard * 1.6;
                let lev_bell = exp(-pow((d - hw * 1.45) / max(hw * 0.55, 6.0), 2.0));
                levee_lift = max(levee_lift, lev_bell * (0.65 + 0.55 * sed) * soft_k);
            }

            // Flow speed & direction inside channel (slope + discharge driven), plus subtle whitewater/rapids.
            // Weighted smooth max avoids hard oval boundaries between neighbouring segments.
            let seg_slope = max((seg.water_y_m.x - seg.water_y_m.y) / seg_len, 0.0005);
            let speed = clamp(sqrt(seg_slope * 180.0) * (0.55 + 0.45 * (1.0 - 0.35 * pool_wave)) * (0.6 + 0.7 * hard), 0.25, 3.8);
            let f_w = 1.0 - smoothstep(hw * 0.75, hw * 1.45, d);
            if f_w > best_flow_w {
                best_flow_w = f_w;
                flow_vec = tang * speed;
            }
            // Whitewater appears gracefully on steep rapids/falls (>= 10% grade) and gentle riffle crests.
            let slope_rapid = smoothstep(0.10, 0.28, seg_slope) * (0.30 + 0.70 * hard);
            let riffle_foam = smoothstep(0.72, 0.99, pool_wave) * (0.20 + 0.40 * hard) * smoothstep(0.02, 0.08, seg_slope);
            let seg_white = clamp(slope_rapid * 0.80 + riffle_foam * 0.45, 0.0, 1.0) * f_w;
            // Smooth cosine taper at segment ends so rapids flow seamlessly across joins.
            let end_env = sin(dh.y * 3.14159265);
            white_plume = max(white_plume, seg_white * mix(0.55, 1.0, end_env));

            // Bank geomorphology feature near the banks (`+`: cut bank, `-`: inside gravel/sand bar).
            let near_bank = 1.0 - smoothstep(0.0, max(hw * 1.15, 10.0), abs(d - hw));
            if near_bank > 0.08 {
                let bf = bend_out * near_bank;
                if abs(bf) > abs(bank_feat) {
                    bank_feat = bf;
                }
            }

            // River mouth morphology & cloudy freshwater plume fading into the sea!
            if is_mouth {
                let seaward = river_xz - seg.p1;
                let fwd = dot(seaward, tang);
                let lat = abs(tang.x * seaward.y - tang.y * seaward.x);
                let mouth_r = max(hw * 5.0, 85.0);
                if fwd > -hw * 0.5 && length(seaward) < mouth_r * 1.6 {
                    // Cloudy freshwater plume fades smoothly out into the sea (negative channel `a`).
                    let p_fall = (1.0 - smoothstep(0.0, mouth_r * 1.35, length(seaward)))
                        * (0.45 + 0.55 * sed);
                    if is_open_water && white_plume <= 0.01 {
                        white_plume = min(white_plume, -p_fall);
                    }
                    if mouth_kind == 1 {
                        // Delta: modest branching lobes building low marshy silt/sand islands out into the sea.
                        let ang = atan2(lat, max(fwd, 1.0));
                        let lobe = sin(ang * 5.0 + vnoise(river_xz / 65.0, 93u) * 2.4) * 0.5 + 0.5;
                        let fan = (1.0 - smoothstep(hw * 0.3, mouth_r * 0.65, length(seaward)))
                            * smoothstep(0.45, 0.82, lobe) * (0.45 + 0.45 * sed);
                        mouth_delta_lift = max(mouth_delta_lift, fan * 3.6);
                    } else if mouth_kind == 3 && is_open_water {
                        // Barred / Spit: longshore sand bar pushed across the outer mouth.
                        let along_bar = fwd - hw * 2.2;
                        let spit_env = exp(-pow(along_bar / max(hw * 0.65, 14.0), 2.0))
                            * smoothstep(hw * 0.55, hw * 1.4, lat)
                            * (1.0 - smoothstep(hw * 2.8, hw * 4.4, lat));
                        mouth_spit_lift = max(mouth_spit_lift, spit_env * 6.5);
                    }
                }
            }
        }
        if cut > 0.0 {
            bed = bed0 - cut;
            if bank_dist < 0.0 && water <= NO_WATER * 0.5 {
                water = max(surf, bed + 0.45);
            }
            // Riparian moisture + wider floodplain / meander-scar wet swales on soft ground.
            let rip = 1.0 - smoothstep(-6.0, 92.0, bank_dist);
            let scar = smoothstep(0.58, 0.85, vnoise(world_xz / 95.0, 181u))
                * (1.0 - smoothstep(20.0, 170.0, bank_dist));
            eco_moist = clamp(eco_moist + rip * 0.38 + scar * 0.22, 0.0, 1.0);
        }
        // Apply soft-rock natural levees and delta/spit mouth bars cleanly.
        if levee_lift > 0.0 && bank_dist > 2.0 {
            bed += levee_lift;
        }
        if mouth_delta_lift > 0.0 && bed < sea_y + 2.4 {
            bed = max(bed, sea_y - 3.5 + mouth_delta_lift * 0.9);
            if bed > sea_y + 0.2 {
                water = NO_WATER;
                eco_moist = clamp(eco_moist + 0.35, 0.0, 1.0);
            }
        }
        if mouth_spit_lift > 0.0 && bed < sea_y + 1.8 {
            bed = max(bed, sea_y - 3.2 + mouth_spit_lift * 0.95);
            if bed > sea_y + 0.25 {
                water = NO_WATER;
                eco_moist = 0.25; // dry sandy spit
            }
        }
    }

    textureStore(out_tile, vec2<i32>(gid.xy), vec4<f32>(bed, water, bank_dist, eco_moist));
    textureStore(out_river, vec2<i32>(gid.xy), vec4<f32>(flow_vec.x, flow_vec.y, bank_feat, white_plume));
}
