// Compute shader: synthesizes the unified cached 2.5D terrain/water/river-SDF/TWI substrate (ADR 0029).
// Output texture channels (rgba32float):
//   r: bed_height_m       (terrain height with tapered river channels, riffle fords, and crag relief)
//   g: water_surface_m    (ocean/lake/river water level, or NO_WATER)
//   b: signed_bank_dist_m (< 0 inside river channel, > 0 on dry land; 1e4 if far)
//   a: eco_twi_moisture   (0..1 physical eco-moisture combining rainfall, TWI drainage, regolith concavity & riparian water table)

// The ground's synthesis as one function of a world point: `synth_at` gives everything the
// tile cache used to hold, so a shader can evaluate the ground where it needs it. Hosts declare
// `hash2` and `vnoise` (noise.wgsl); the world's bindings are declared here, in group 0.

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

// The world, for `synth_at` (synth.wgsl): params, macro fields, rock, river segments, bins.
@group(0) @binding(8) var<uniform> p: SynthParams;
@group(0) @binding(9) var macro_tex: texture_2d<f32>;
@group(0) @binding(10) var rock_tex: texture_2d<f32>;
@group(0) @binding(11) var<storage, read> rivers: array<RiverSeg>;
@group(0) @binding(12) var<storage, read> river_bins: array<u32>;

fn grad_at(c: vec2<i32>, salt: u32, f: vec2<f32>) -> f32 {
    let a = hash2(c, salt) * 6.2831853;
    return dot(vec2<f32>(cos(a), sin(a)), f);
}

fn gnoise(q: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = grad_at(i, salt, f);
    let b = grad_at(i + vec2<i32>(1, 0), salt, f - vec2<f32>(1.0, 0.0));
    let c = grad_at(i + vec2<i32>(0, 1), salt, f - vec2<f32>(0.0, 1.0));
    let d = grad_at(i + vec2<i32>(1, 1), salt, f - vec2<f32>(1.0, 1.0));
    return clamp(0.5 + 0.75 * mix(mix(a, b, s.x), mix(c, d, s.x), s.y), 0.0, 1.0);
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

// Share of wet corners (0..1, continuous) at the last `sample_macro` point.
var<private> g_wet_share: f32;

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
    var wet_b = 0.0; // B-spline share of wet cells: a smooth, rounded field
    var lvl_b = 0.0;
    for (var dy = -1; dy <= 2; dy++) {
        let yy = clamp(i0.y + dy, 0, h - 1);
        let wy_k = wy[dy + 1];
        for (var dx = -1; dx <= 2; dx++) {
            let xx = wrap_coord(i0.x + dx, w, do_wrap);
            let m = textureLoad(macro_tex, vec2<i32>(xx, yy), 0);
            let wt = wx[dx + 1] * wy_k;
            elev += m.r * wt;
            // Lakes only: the sea is handled below, by the bed alone.
            if m.g > NO_WATER * 0.5 && abs(m.g - p.misc.w) >= 0.05 {
                wet_b += wt;
                lvl_b += m.g * wt;
            }
            moist += m.b * wt;
            twi_reg += m.a * wt;
        }
    }

    let x0 = wrap_coord(i0.x, w, do_wrap);
    let x1 = wrap_coord(i0.x + 1, w, do_wrap);
    let y0 = clamp(i0.y, 0, h - 1);
    let y1 = clamp(i0.y + 1, 0, h - 1);
    // The four nearest cells, to tell whether the sea is next to this point.
    let a = textureLoad(macro_tex, vec2<i32>(x0, y0), 0);
    let b = textureLoad(macro_tex, vec2<i32>(x1, y0), 0);
    let c = textureLoad(macro_tex, vec2<i32>(x0, y1), 0);
    let d = textureLoad(macro_tex, vec2<i32>(x1, y1), 0);

    // Lakes and rivers: the water plane reaches as far as the smooth (B-spline) wet share
    // does, at the wet cells' level, and the shore is wherever the smooth bed crosses it.
    // Where the share fades out, the bed is lifted a few metres above the water so it cannot
    // spill over low ground nearby; the lift follows the smooth share, never the 100 m grid.
    // (A threshold on the 2x2 nearest cells outlined lakes in squares.)
    var water = NO_WATER;
    if wet_b > 0.02 {
        water = lvl_b / max(wet_b, 1e-4);
        elev = mix(max(elev, water + 4.0), elev, smoothstep(0.05, 0.4, wet_b));
        // Well inside the wet share the bed eases under the water, so dry banks blended in by
        // the B-spline don't poke islands and foam rings up through the lake.
        elev = mix(elev, min(elev, water - 3.0), smoothstep(0.4, 0.8, wet_b));
    }
    g_wet_share = smoothstep(0.1, 0.4, wet_b);
    // The sea is one level everywhere: wherever a neighbouring cell is sea, the sea surface
    // stands at sea level and the shoreline is simply where the smooth bed crosses it. (The
    // weighted 2x2 mask above would otherwise cut the coast into 100 m stair steps.)
    let sea = p.misc.w;
    let is_sea = abs(a.g - sea) < 0.05 || abs(b.g - sea) < 0.05 || abs(c.g - sea) < 0.05 || abs(d.g - sea) < 0.05;
    if is_sea {
        water = sea;
    }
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
    // Joints wander: the lattice is warped by a third of a block, so block edges bend and
    // no straight bisector runs on for hundreds of metres.
    let wq = q / s;
    let warp = vec2<f32>(
        vnoise(wq * 0.55 + vec2<f32>(1.7, 9.2), salt + 3u) - 0.5,
        vnoise(wq * 0.55 + vec2<f32>(8.1, 2.6), salt + 5u) - 0.5,
    ) * 0.75;
    let g = (q + warp * s) / vec2<f32>(s * 1.6, s);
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
    // Weathered blocks: shoulders round off over a third of the block (no flat-topped
    // terraces with knife-cut walls).
    return smoothstep(0.0, 0.34, edge) * (0.15 + 0.85 * top * top * top);
}

// --- Fine relief from the bedrock ---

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
        // Each octave on its own rotated lattice: value noise creases along its lattice
        // lines, and octaves sharing one axis add up to square terraces and right angles.
        let ra = f32(k) * 1.23 + 0.31;
        let rq = vec2<f32>(xz.x * cos(ra) - xz.y * sin(ra), xz.x * sin(ra) + xz.y * cos(ra));
        weather += (vnoise(rq / lam + vec2<f32>(f32(k) * 7.31, f32(k) * 3.17), 101u + k) * 2.0 - 1.0) * amp * band(lam, texel);
        lam *= 0.5;
    }

    // Strike frame: constant rotation so coordinates are NEVER sheared/swirled around (0, 0).
    // (Multiplying world `xz` by a spatially varying `R(ang(xz))` amplifies noise frequency by
    // |xz| * |grad(ang)| ~ 20x, creating concentric circular rings and parallel zebra stripes!)
    let ang = 0.42;
    let cs = vec2<f32>(cos(ang), sin(ang));
    let q = vec2<f32>(xz.x * cs.x + xz.y * cs.y, -xz.x * cs.y + xz.y * cs.x);

    // Mountain crags & knife-edge arêtes: non-periodic domain-warped ridged noise + cellular
    // rock facets (Voronoi bisectors) that ONLY awaken on steep, bare, or convex mountain
    // ground. Zero periodic cos()/sin() waves or contour-map rings, so every mountain has
    // unique, asymmetrical buttresses, angular cliff facets, and branching ridge spurs.
    let mtn_slope = smoothstep(0.10, 0.42, slope);
    let mtn_mask = clamp(max(mtn_slope, convex * smoothstep(0.06, 0.24, slope)), 0.0, 1.0)
        * (0.28 + 0.72 * bare)
        * (0.20 + 0.80 * hard);
    var crag = 0.0;
    if mtn_mask > 0.01 {
        // Two-stage domain warp breaks any directional or radial symmetry across flanks.
        let warp1 = vec2<f32>(
            vnoise(xz / 520.0 + vec2<f32>(3.1, 8.7), 191u) - 0.5,
            vnoise(xz / 520.0 + vec2<f32>(11.4, 2.3), 193u) - 0.5,
        ) * 210.0;
        let warp2 = vec2<f32>(
            vnoise((xz + warp1) / 190.0 + vec2<f32>(17.2, 4.9), 197u) - 0.5,
            vnoise((xz + warp1) / 190.0 + vec2<f32>(6.3, 19.1), 199u) - 0.5,
        ) * 68.0;
        let cq = q + warp1 + warp2;

        // Sharp angular cliff facets & branching ribs via rotated multi-octave ridged noise.
        var weight = 1.0;
        var r_amp = 54.0;
        var r_lam = 560.0;
        for (var k = 0u; k < 5u; k++) {
            if r_lam < texel * 1.2 {
                break;
            }
            let ca = cos(f32(k) * 1.37 + 0.42);
            let sa = sin(f32(k) * 1.37 + 0.42);
            let rq = vec2<f32>(cq.x * ca - cq.y * sa, cq.x * sa + cq.y * ca) / r_lam;
            let aniso = select(vec2<f32>(1.0, 1.0), vec2<f32>(0.72, 1.32), bedded > 0.2 && bedded < 0.55);
            let n = gnoise(rq * aniso + vec2<f32>(f32(k) * 5.7, f32(k) * 9.1), 211u + k * 7u);
            // Rounded crest (a hard |x| crease draws a knife line one texel wide).
            let dv = n * 2.0 - 1.0;
            var ridge = 1.2 - sqrt(dv * dv + 0.04);
            ridge = ridge * ridge * weight;
            weight = clamp(ridge * 1.85, 0.20, 1.0);
            crag += (ridge - 0.30) * r_amp * band(r_lam, texel);
            r_amp *= 0.48;
            r_lam *= 0.46;
        }

        // Irregular crag pinnacles & blocky shoulders from Voronoi bisectors (no regular period).
        if bare > 0.12 {
            let v1 = joint_blocks(cq, 140.0, 241u) * 34.0 * band(140.0, texel);
            let v2 = joint_blocks(cq * 0.9 + vec2<f32>(43.0, -71.0), 58.0, 251u) * 15.0 * band(58.0, texel);
            crag += (v1 + v2) * (0.25 + 0.75 * bare) * smoothstep(0.16, 0.48, slope);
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

    // Natural non-periodic drainage hollows on softer slopes (replaces periodic cos() stripes).
    let gully_mask = smoothstep(0.08, 0.42, slope) * (1.0 - 0.55 * hard) * (0.45 + 0.55 * (1.0 - convex));
    var gully = 0.0;
    if gully_mask > 0.01 {
        let gw = vec2<f32>(
            vnoise(xz / 210.0, 183u) - 0.5,
            vnoise(xz / 210.0 + vec2<f32>(9.4, 6.1), 185u) - 0.5,
        ) * 75.0;
        let gp = xz + gw;
        let r0 = 1.0 - abs(vnoise(gp / 170.0, 171u) * 2.0 - 1.0);
        let r1 = 1.0 - abs(vnoise(gp / 68.0 + vec2<f32>(7.3, 13.1), 179u) * 2.0 - 1.0);
        gully = -(pow(r0, 3.0) * 14.0 * band(170.0, texel) + pow(r1, 3.0) * 6.0 * band(68.0, texel)) * gully_mask;
    }

    // No periodic elevation-based `fract(base / t)` terrace rings: they wrap around peaks as
    // concentric circular contours and turn straight flanks into zebra stripes.
    return vec2<f32>(weather + crag + gully + proud, weather / 13.0);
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

fn smax(a: f32, b: f32, k: f32) -> f32 {
    return -smin(-a, -b, k);
}

// Smooth C1 clamp to >= 0 with exact zero for x <= -k and exact x for x >= k.
// Removes the razor-thin dark crease line where a river cut intersects flat coastal sand.
fn smax_zero(x: f32, k: f32) -> f32 {
    if x <= -k {
        return 0.0;
    }
    if x >= k {
        return x;
    }
    let t = (x + k) / (2.0 * k);
    return t * t * k;
}


// River bins: a grid of RIVER_BIN_M squares over the world. river_bins[0..n+1] are offsets
// (past the header) into the same array, then segment indices (mod.rs `river_bins`).
const RIVER_BIN_M: f32 = 1024.0;
fn river_bin(xz: vec2<f32>) -> u32 {
    let nx = i32(ceil(p.dims.y * p.dims.w / RIVER_BIN_M));
    let nz = i32(ceil(p.dims.z * p.dims.w / RIVER_BIN_M));
    let c = clamp(vec2<i32>(floor(xz / RIVER_BIN_M)), vec2<i32>(0), vec2<i32>(nx - 1, nz - 1));
    return u32(c.y * nx + c.x);
}

// World-anchored cellular riverbed boulders & downstream V-wakes for hard-rock stony rivers.
// Returns (boulder_height_m, downstream_wake_foam). Band-limited out at coarse zooms so far rivers stay calm.
fn river_boulders(xz: vec2<f32>, flow_vel: vec2<f32>, hard: f32, depth_m: f32, bank_d: f32, texel: f32) -> vec2<f32> {
    let vis = 1.0 - smoothstep(1.8, 4.4, texel);
    let rock_k = smoothstep(0.42, 0.76, hard);
    if vis <= 0.01 || rock_k <= 0.01 || depth_m <= 0.05 || depth_m > 5.8 {
        return vec2<f32>(0.0);
    }
    let spd = length(flow_vel);
    if spd < 0.32 {
        return vec2<f32>(0.0);
    }
    let fdir = flow_vel / max(spd, 1e-4);
    let fperp = vec2<f32>(-fdir.y, fdir.x);

    let cell_m = 10.5;
    let q = xz / cell_m;
    let base = vec2<i32>(floor(q));
    var best_h = 0.0;
    var wake = 0.0;
    // Boulders cluster naturally in brisk rocky riffles & margins while leaving calm lowland reaches clean.
    let brisk_k = smoothstep(0.32, 0.95, spd);
    let shallow_pref = 1.0 - smoothstep(1.4, 5.4, depth_m);
    let prob = clamp((0.12 + 0.28 * shallow_pref) * rock_k * brisk_k, 0.0, 0.38);

    for (var dz = -1; dz <= 1; dz++) {
        for (var dx = -1; dx <= 1; dx++) {
            let c = base + vec2<i32>(dx, dz);
            let h_spawn = hash2(c, 601u);
            if h_spawn >= prob {
                continue;
            }
            let h_size = hash2(c, 607u);
            let h_jx = hash2(c, 613u);
            let h_jz = hash2(c, 617u);
            let centre = (vec2<f32>(c) + vec2<f32>(0.18 + h_jx * 0.64, 0.18 + h_jz * 0.64)) * cell_m;
            let diff = xz - centre;
            let rad = mix(1.6, 3.3, h_size);
            let r2 = dot(diff, diff) / (rad * rad);
            // Tallest ~45% of boulders in rocky rapids poke 0.3..1.0 m above the water surface!
            let peak = depth_m * mix(0.68, 1.36, h_size) + 0.28 * h_size;
            if r2 < 1.0 {
                let dome = (1.0 - r2 * r2) * peak;
                best_h = max(best_h, dome);
            }
            if peak > depth_m * 0.75 {
                let along = dot(diff, fdir);
                let across = abs(dot(diff, fperp));
                let wake_len = rad * mix(2.4, 4.8, clamp(spd * 0.48, 0.0, 1.0));
                if along > -rad * 0.70 && along < wake_len {
                    let spread = rad * (0.76 + 0.36 * max(along, 0.0) / rad);
                    if across < spread {
                        let u_a = clamp((along + rad * 0.70) / (wake_len + rad * 0.70), 0.0, 1.0);
                        let v_edge = 1.0 - smoothstep(spread * 0.25, spread, across);
                        let w_val = (1.0 - u_a) * v_edge * brisk_k;
                        wake = max(wake, w_val * 0.92);
                    }
                }
            }
        }
    }
    return vec2<f32>(best_h * vis, wake * vis);
}
// feature, whitewater/plume. `texel` (m) band-limits the fine relief.
// Soil relief: the ground between the rock, as fine as the view resolves. Real ground is
// rough at every scale, so each octave's height is a fixed share of its wavelength
// (self-similar), from 64 m down to the tile texel; each fades in as it passes the texel, so
// detail grows continuously with zoom, as the trees do. Erosion shapes it: an octave is damped
// where the octaves above it are already steep (derivative-damped fBm, after Quilez), which
// leaves smooth hollows and sharp crests instead of round lumps.
fn soil_relief(xz: vec2<f32>, grad: vec2<f32>, texel: f32) -> f32 {
    // (Turning the lattice to the fall line looked right on paper, but the turn angle times
    // tens of km of world coordinates swirled into rings wherever the slope bent.)
    let q0 = xz;
    var h = 0.0;
    var dsum = vec2<f32>(0.0);
    var lam = 64.0;
    for (var i = 0u; i < 8u; i++) {
        let w = band(lam, texel);
        if w <= 0.0 {
            break;
        }
        let q = q0 / lam;
        let e = 0.08;
        let n0 = gnoise(q, 700u + i) - 0.5;
        let nx = gnoise(q + vec2<f32>(e, 0.0), 700u + i) - 0.5;
        let nz = gnoise(q + vec2<f32>(0.0, e), 700u + i) - 0.5;
        let dn = vec2<f32>(nx - n0, nz - n0) / e;
        dsum += dn;
        // Rougher below 8 m (amplitude ~ lam^0.6, not lam): tussocks and stones tilt the
        // ground more steeply than hills do, so small bumps catch the sun.
        let amp = 0.06 * select(lam, 8.0 * pow(lam / 8.0, 0.6), lam < 8.0);
        h += w * amp * n0 / (1.0 + 0.6 * dot(dsum, dsum));
        lam *= 0.5;
    }
    return h;
}

fn synth_at(world_xz: vec2<f32>, texel: f32) -> array<vec4<f32>, 2> {
    let macro_s = sample_macro(world_xz);
    let wet_share = g_wet_share;

    let relief = p.misc.x;
    var bed = macro_s.r * relief;
    var water = macro_s.g;
    if water > NO_WATER * 0.5 {
        water *= relief;
    }
    let clim_moist = macro_s.b;
    let twi_reg = macro_s.a;

    // Fine relief from the bedrock (see `rock_relief`).
    let gstep = max(texel, 4.0);
    let gx = sample_macro(world_xz + vec2<f32>(gstep, 0.0)).r * relief - bed;
    let gz = sample_macro(world_xz + vec2<f32>(0.0, gstep)).r * relief - bed;
        let convex = clamp(1.0 - twi_reg * 1.4, 0.0, 1.0);
    let rr = rock_relief(world_xz, bed, sample_rock(world_xz), vec2<f32>(gx, gz) / gstep, convex, texel);
    let swale = rr.y;
    // Relief calms toward sea level, smoothly by height. (A switch on "this cell is next to
    // water" cut a 100 m-cell outline through the relief: a step of several metres along
    // straight edges and right-angle corners.)
    var water_fade = 0.15 + 0.85 * smoothstep(p.misc.w * relief + 0.5, p.misc.w * relief + 8.0, bed);
    if water > NO_WATER * 0.5 {
        // Lake beds and shores calm the same way toward the lake's level, faded in with the
        // (continuous) share of wet corners so no cell edge shows.
        let lake_fade = 0.15 + 0.85 * smoothstep(water + 0.5, water + 8.0, bed);
        water_fade = min(water_fade, mix(1.0, lake_fade, smoothstep(0.0, 0.5, wet_share)));
    }
    bed += rr.x * water_fade;
    bed += soil_relief(world_xz, vec2<f32>(gx, gz) / gstep, min(texel, max(u.eye.w, 0.25))) * water_fade;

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
        ) * 38.0;
        let river_xz = world_xz + rw;
        var cut = 0.0;
        var levee_lift = 0.0;
        var mouth_delta_lift = 0.0;
        var mouth_spit_lift = 0.0;
        var surf_num = 0.0;
        var surf_den = 0.0;
        var flow_sum = vec2<f32>(0.0);
        var flow_den = 0.0;
        let bed0 = bed;
        // Only the segments binned under this point can reach it (mod.rs `river_bins`).
        let bin = river_bin(river_xz);
        let b0 = river_bins[bin];
        let b1 = river_bins[bin + 1u];
        for (var bi = b0; bi < b1; bi++) {
            let seg = rivers[river_bins[bi]];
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
            // Smooth signed cross-channel position (`0` at centerline, `+1` left bank, `-1` right bank):
            // avoids a discontinuous step cliff in `depth` down the river centerline `cross_s == 0`!
            let cross_s = tang.x * rel.y - tang.y * rel.x;
            let side_smooth = clamp(cross_s / max(hw * 0.45, 2.0), -1.0, 1.0);
            // Outside of bend -> `bend_out > 0` (deeper thalweg + cut bank); inside -> `bend_out < 0` (point bar).
            let bend_out = clamp(-side_smooth * curv * 2.2, -1.0, 1.0);

            bank_dist = smin(bank_dist, d - hw, max(min(hw * 0.6, 14.0), 3.0));

            let seg_slope = max((seg.water_y_m.x - seg.water_y_m.y) / seg_len, 0.0005);
            // Stony upland riffle shallowing + continuity thinning over waterfalls (`h ~ 1/v`):
            // brisk hard-rock reaches run shallower over cobble riffles instead of deep shipping troughs,
            // and waterfalls thin to an aerated sheet over the brink!
            let stony_riffle_thin = mix(1.0, 0.56, smoothstep(0.03, 0.11, seg_slope) * hard * clamp(0.4 + 0.6 * (sin(s_along / max(hw * 6.0, 18.0)) * 0.5 + 0.5), 0.0, 1.0));
            let fall_thin = min(stony_riffle_thin, mix(1.0, 0.22, smoothstep(0.11, 0.34, seg_slope)));

            // Alternating pools (deep, calm) & riffles (shallow, bright whitewater) every ~6 channel widths.
            let pool_wave = sin(s_along / max(hw * 6.0, 18.0));
            let riffle = clamp(pool_wave * 0.5 + 0.5, 0.0, 1.0);
            let depth = depth_base * fall_thin * (1.0 + 0.22 * pool_wave) * (1.0 + 0.20 * bend_out);

            // Asymmetric valley wall: fade smoothly to zero across flat sandy beaches near sea level
            // and soften dry upper-meadow rills (`hw < 5 m`) so village greens don't get sharp V-ditches.
            let land_above_sea = smoothstep(0.0, 14.0, bed0 - sea_y);
            let rill_soft = smoothstep(1.8, 5.5, hw);
            let hard_wall = mix(0.62, 1.65, hard);
            let bend_wall = mix(0.45, 1.65, bend_out * 0.5 + 0.5);
            let wall = max(d - hw, 0.0) * WALL_SLOPE * hard_wall * bend_wall * land_above_sea * mix(0.32, 1.0, rill_soft);

            // Round channel up to surface at the bank; on low coastal sand, flare the rim
            // smoothly outward so beaches slope gently into the water (no dark 1-dab scarp line).
            let t = clamp(d / max(hw * mix(1.55, 1.0, land_above_sea), 0.5), 0.0, 1.0);
            let profile = y - depth * (1.0 - smoothstep(0.0, 1.0, t)) + wall;
            let open_fade = select(1.0, smoothstep(-4.5, 2.0, bed0 - sea_y), is_open_water);
            let fade = (1.0 - smoothstep(0.35, 1.0, (d - hw) / (hw + VALLEY_M * mix(1.35, 0.72, hard)))) * open_fade;
            let c = smax_zero(bed0 - profile, 2.8) * fade;
            if c > 0.0 {
                cut = select(smax(cut, c, 0.9), c, cut <= 0.0);
            }
            let surf_reach = hw + max(min(hw * 0.75, 18.0), 5.0);
            if d < surf_reach {
                let u_s = 1.0 - d / surf_reach;
                let w_s = u_s * u_s * (0.25 + hw * 0.15);
                surf_num += w_s * y;
                surf_den += w_s;
            }

            // Soft-rock natural levees only well inland above the coastal plain.
            if !is_open_water && hard < 0.52 && d > hw * 0.95 && d < hw * 3.8 {
                let soft_k = (1.0 - hard * 1.6) * land_above_sea;
                let lev_bell = exp(-pow((d - hw * 1.45) / max(hw * 0.55, 6.0), 2.0));
                levee_lift = max(levee_lift, lev_bell * (0.65 + 0.55 * sed) * soft_k);
            }

            // Flow speed & direction inside channel (slope + discharge driven), blended smoothly
            // across segments so bends and confluences have zero Voronoi velocity seams.
            let speed = clamp(sqrt(seg_slope * 180.0) * (0.55 + 0.45 * (1.0 - 0.35 * pool_wave)) * (0.6 + 0.7 * hard), 0.25, 4.2);
            let f_w = 1.0 - smoothstep(hw * 0.65, hw * 1.45, d);
            if f_w > 0.001 {
                let wf = f_w * f_w;
                flow_sum += tang * (speed * wf);
                flow_den += wf;
            }
            // Whitewater on steep rapids/waterfalls (>= 8% grade), plunge aprons at segment feet, & riffle crests.
            let slope_rapid = smoothstep(0.08, 0.24, seg_slope) * (0.38 + 0.62 * hard);
            let riffle_foam = smoothstep(0.70, 0.98, pool_wave) * (0.22 + 0.42 * hard) * smoothstep(0.02, 0.07, seg_slope);
            let seg_white = clamp(slope_rapid * 0.92 + riffle_foam * 0.48, 0.0, 1.0) * f_w;
            // Plunge-pool carry: keep foam energized past the lower end (`dh.y -> 1`) of steep waterfall segments!
            let end_env = select(sin(dh.y * 3.14159265), mix(0.78, 1.0, sin(dh.y * 3.14159265)), seg_slope > 0.16);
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
        if flow_den > 1e-4 {
            flow_vec = flow_sum / flow_den;
        }
        if cut > 0.0 {
            bed = bed0 - cut;
            if surf_den > 1e-4 {
                let surf = surf_num / surf_den;
                // Emergent mid-stream boulders & submerged riffle cobbles in hard-rock upland rivers.
                let rock_here = sample_rock(world_xz).r;
                let pre_depth = surf - bed;
                if bank_dist < 0.5 && pre_depth > 0.05 && rock_here > 0.46 {
                    let bw = river_boulders(world_xz, flow_vec, rock_here, pre_depth, bank_dist, texel);
                    bed += bw.x;
                    white_plume = max(white_plume, bw.y);
                }
                // Flat cross-sectional river plane: points where a boulder or gravel bar rises above
                // `surf` (`bed >= surf`) stay dry stone/shingle!
                if water <= NO_WATER * 0.5 {
                    if surf > bed + 0.02 {
                        water = surf;
                    }
                } else if surf > water && bank_dist < 4.0 && surf > bed + 0.02 {
                    let join_t = 1.0 - smoothstep(-6.0, 4.0, bank_dist);
                    water = mix(water, surf, join_t);
                }
            }
            // Riparian moisture + wider floodplain / meander-scar wet swales on soft ground.
            let rip = 1.0 - smoothstep(-6.0, 92.0, bank_dist);
            let scar = smoothstep(0.58, 0.85, vnoise(world_xz / 95.0, 181u))
                * (1.0 - smoothstep(20.0, 170.0, bank_dist));
            eco_moist = clamp(eco_moist + rip * 0.38 + scar * 0.22, 0.0, 1.0);
        }
        // Apply soft-rock natural levees and delta/spit mouth bars cleanly, ALWAYS keeping
        // the active river channel open to the sea (never damming a river mouth!).
        let channel_clear = smoothstep(-2.0, 20.0, bank_dist);
        if levee_lift > 0.0 && bank_dist > 2.0 {
            bed += levee_lift;
        }
        if mouth_delta_lift > 0.0 && bed < sea_y + 2.4 {
            bed = max(bed, sea_y - 3.5 + mouth_delta_lift * 0.9 * channel_clear);
            if bed > sea_y + 0.2 && bank_dist > 4.0 {
                water = NO_WATER;
                eco_moist = clamp(eco_moist + 0.35, 0.0, 1.0);
            }
        }
        if mouth_spit_lift > 0.0 && bed < sea_y + 1.8 {
            bed = max(bed, sea_y - 3.2 + mouth_spit_lift * 0.95 * channel_clear);
            if bed > sea_y + 0.25 && bank_dist > 6.0 {
                water = NO_WATER;
                eco_moist = 0.25; // dry sandy spit
            }
        }
    }

    return array<vec4<f32>, 2>(
        vec4<f32>(bed, water, bank_dist, eco_moist),
        vec4<f32>(flow_vec.x, flow_vec.y, bank_feat, white_plume),
    );
}
