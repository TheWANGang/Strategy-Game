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
    foam: vec2<f32>,         // foam afloat, in layers (river_sdf.rs `drift_foam`)
}

// The world, for `synth_at` (synth.wgsl): params, macro fields, rock, river segments, bins.
@group(0) @binding(8) var<uniform> p: SynthParams;
@group(0) @binding(9) var macro_tex: texture_2d<f32>;
@group(0) @binding(10) var rock_tex: texture_2d<f32>;
@group(0) @binding(13) var drain_tex: texture_2d<f32>; // 1 where the cell carries a stream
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

// How far the shore through a point is moved: coves, points and bays from 300 m down, each a
// like share of its length.
fn shore_warp(xz: vec2<f32>) -> vec2<f32> {
    var w = vec2<f32>(0.0);
    var lam = 300.0;
    for (var k = 0u; k < 4u; k++) {
        w += vec2<f32>(gnoise(xz / lam, 43u + k * 2u) - 0.5, gnoise(xz / lam, 44u + k * 2u) - 0.5) * lam * 0.55;
        lam *= 0.4;
    }
    return w;
}

// The land at a point. Where the map has water near by, the land is bent by `shore_warp`, so
// lake shores and coasts wander at every scale; away from water it lies as mapped. (Straight
// off the map, shores showed its 100 m cells: smooth lobes and steps of one size.)
fn sample_macro(world_xz: vec2<f32>) -> vec4<f32> {
    let uv = world_xz / p.dims.w - 0.5;
    let i0 = vec2<i32>(floor(uv));
    let wx = bspline_w(fract(uv.x));
    let wy = bspline_w(fract(uv.y));
    var share = 0.0; // of the ground here that is mapped as water
    for (var k = 0; k < 16; k++) {
        let xx = wrap_coord(i0.x + (k & 3) - 1, i32(p.dims.y), p.misc.z > 0.5);
        let yy = clamp(i0.y + (k >> 2u) - 1, 0, i32(p.dims.z) - 1);
        if textureLoad(macro_tex, vec2<i32>(xx, yy), 0).g > NO_WATER * 0.5 {
            share += wx[k & 3] * wy[k >> 2u];
        }
    }
    var at = world_xz;
    if share > 0.0 {
        at += shore_warp(world_xz) * smoothstep(0.0, 0.3, share);
    }
    return macro_at(at);
}

// How deep the wide bed of the sea lies at a point (m), without the small relief: `sample_macro`
// for a place known to be under the sea, at a fraction of its cost.
fn broad_sea_depth(world_xz: vec2<f32>) -> f32 {
    let w = i32(p.dims.y);
    let h = i32(p.dims.z);
    let do_wrap = p.misc.z > 0.5;
    let uv = (world_xz + shore_warp(world_xz)) / p.dims.w - 0.5;
    let i0 = vec2<i32>(floor(uv));
    let wx = bspline_w(fract(uv.x));
    let wy = bspline_w(fract(uv.y));
    var bed = 0.0;
    for (var k = 0; k < 16; k++) {
        let xx = wrap_coord(i0.x + (k & 3) - 1, w, do_wrap);
        let yy = clamp(i0.y + (k >> 2u) - 1, 0, h - 1);
        bed += textureLoad(macro_tex, vec2<i32>(xx, yy), 0).r * wx[k & 3] * wy[k >> 2u];
    }
    return (p.misc.w - bed) * p.misc.x;
}

fn macro_at(world_xz: vec2<f32>) -> vec4<f32> {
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
    var wet_b = 0.0;   // B-spline share of lake cells: a smooth, rounded field
    var lvl_b = 0.0;
    var depth_b = 0.0; // B-spline lake depth below `m.g`
    var is_sea = false; // a cell the ground here is blended from is sea
    for (var dy = -1; dy <= 2; dy++) {
        let yy = clamp(i0.y + dy, 0, h - 1);
        let wy_k = wy[dy + 1];
        for (var dx = -1; dx <= 2; dx++) {
            let xx = wrap_coord(i0.x + dx, w, do_wrap);
            let m = textureLoad(macro_tex, vec2<i32>(xx, yy), 0);
            let wt = wx[dx + 1] * wy_k;
            let is_lake_cell = m.g > NO_WATER * 0.5 && abs(m.g - p.misc.w) >= 0.05;
            // Interpolate the filled basin surface `max(m.r, m.g + 0.22)` across lake cells so a
            // deep lake bed `m.r` never drags the surrounding dry shore down into a circular
            // B-spline moat requiring a raised ring wall!
            elev += select(m.r, max(m.r, m.g + 0.22), is_lake_cell) * wt;
            is_sea = is_sea || (abs(m.g - p.misc.w) < 0.05 && wt > 1e-4);
            if is_lake_cell {
                wet_b += wt;
                lvl_b += m.g * wt;
                depth_b += max(m.g - m.r, 2.4) * wt;
            }
            moist += m.b * wt;
            twi_reg += m.a * wt;
        }
    }

    // Lakes. How far inside or outside its shore a point lies comes from the heights on both
    // sides: a lake cell counts its depth below the level, a dry one its rise above it, and
    // the shore is where the two balance. So water spreads up low banks and stops short at
    // steep ones. (An outline of the lake cells alone traced the cells: round lobes of one
    // size, whatever the ground.) Land beside a lake always counts as above it, so a lake
    // never spills through its rim, however far the ground falls beyond the outlet.
    var water = NO_WATER;
    if wet_b > 1e-4 {
        let level = lvl_b / wet_b;
        let mean_depth = depth_b / wet_b;
        var shore = 0.0; // < 0 in the lake
        for (var k = 0; k < 16; k++) {
            let xx = wrap_coord(i0.x + (k & 3) - 1, w, do_wrap);
            let yy = clamp(i0.y + (k >> 2u) - 1, 0, h - 1);
            let m = textureLoad(macro_tex, vec2<i32>(xx, yy), 0);
            let is_lake_cell = m.g > NO_WATER * 0.5 && abs(m.g - p.misc.w) >= 0.05;
            shore += wx[k & 3] * wy[k >> 2u]
                * select(clamp(m.r - level, 1.5, 4.0), -clamp(m.g - m.r, 6.0, 14.0), is_lake_cell);
        }
        // The rim, down to the ground beyond it where that falls away.
        elev = mix(elev, max(elev, level + 0.15 + 0.1 * max(shore, 0.0)), smoothstep(0.01, 0.10, wet_b));
        if shore < 0.0 {
            water = level;
            elev = mix(elev, min(elev, level - mean_depth), smoothstep(0.0, 6.0, -shore));
        }
    }
    g_wet_share = smoothstep(0.1, 0.4, wet_b);
    // The sea is one level everywhere: wherever the ground is blended from a sea cell, the sea
    // stands at its level and the shoreline is simply where the smooth bed crosses it. (Testing
    // only the nearest cells cut it off along straight cell edges.)
    let sea = p.misc.w;
    if is_sea && water < NO_WATER * 0.5 {
        water = sea;
    }
    return vec4<f32>(elev, water, moist, twi_reg);
}

// Where the lip of step `k` crosses a stream, in mean step lengths from its source: its own
// place in its stretch, on an uneven line across the channel. Always within (k, k + 1).
fn step_lip(k: f32, across: f32) -> f32 {
    let place = hash2(vec2<i32>(i32(k), 7), 63u) - 0.5;
    let line = vnoise(vec2<f32>(across, k * 3.7), 61u) - 0.5;
    return k + 0.5 + place * 0.66 + line * 0.32;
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

// Joint blocks where the spacing itself varies from place to place. The blocks lie on fixed
// lattices, one for each doubling of the spacing, and one gives way to the next as the spacing
// grows. (Dividing the place by a varying spacing slides the lattice under it: kilometres from
// the origin, blocks were drawn out into fine parallel lines along the spacing's contours.)
fn joint_blocks_at(q: vec2<f32>, s: f32, salt: u32) -> f32 {
    let level = log2(max(s, 0.5));
    let k = floor(level);
    let up = smoothstep(0.3, 0.7, level - k);
    let s0 = exp2(k);
    let salt0 = salt + u32(k + 1.0) * 31u;
    var h = 0.0;
    if up < 1.0 {
        h += joint_blocks(q, s0, salt0) * (1.0 - up);
    }
    if up > 0.0 {
        h += joint_blocks(q, s0 * 2.0, salt0 + 31u) * up;
    }
    return h;
}

// How much a point lies in a stream's valley (0..1): the B-spline share of cells that carry
// a stream, so it is smooth and about two cells wide.
fn valley_share(world_xz: vec2<f32>) -> f32 {
    let w = i32(p.dims.y);
    let h = i32(p.dims.z);
    let uv = world_xz / p.dims.w - 0.5;
    let i0 = vec2<i32>(floor(uv));
    let wx = bspline_w(fract(uv.x));
    let wy = bspline_w(fract(uv.y));
    var s = 0.0;
    for (var dy = -1; dy <= 2; dy++) {
        let yy = clamp(i0.y + dy, 0, h - 1);
        for (var dx = -1; dx <= 2; dx++) {
            let xx = wrap_coord(i0.x + dx, w, p.misc.z > 0.5);
            s += textureLoad(drain_tex, vec2<i32>(xx, yy), 0).r * (wx[dx + 1] * wy[dy + 1]);
        }
    }
    return smoothstep(0.08, 0.4, s);
}

// Slopes grade down to the stream that carved them: relief of long wavelength gives way in a
// valley (it laid ridges tens of metres high across streams, which then had to slot through
// them), while the rock's small-scale texture stays.
fn graded(lam: f32, valley: f32) -> f32 {
    return 1.0 - valley * smoothstep(20.0, 80.0, lam);
}

// --- Fine relief from the bedrock ---

fn rock_relief(xz: vec2<f32>, base: f32, rock: vec4<f32>, grad: vec2<f32>, convex: f32, texel: f32, valley: f32) -> vec2<f32> {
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
        // Gradient noise: value noise is flat along its lattice lines, and those flats line
        // up into evenly spaced parallel ribs down a slope.
        weather += (gnoise(rq / lam + vec2<f32>(f32(k) * 7.31, f32(k) * 3.17), 101u + k) * 2.0 - 1.0) * amp * band(lam, texel) * graded(lam, valley);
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
            crag += (ridge - 0.30) * r_amp * band(r_lam, texel) * graded(r_lam, valley);
            r_amp *= 0.48;
            r_lam *= 0.46;
        }

        // Irregular crag pinnacles & blocky shoulders from Voronoi bisectors (no regular period).
        if bare > 0.12 {
            let v1 = joint_blocks(cq, 140.0, 241u) * 34.0 * band(140.0, texel) * graded(140.0, valley);
            let v2 = joint_blocks(cq * 0.9 + vec2<f32>(43.0, -71.0), 58.0, 251u) * 15.0 * band(58.0, texel) * graded(58.0, valley);
            crag += (v1 + v2) * (0.25 + 0.75 * bare) * smoothstep(0.16, 0.48, slope);
        }

        crag *= mtn_mask;
    }

    // Joints: two sets at a slowly turning strike; master joints at 4x the spacing.
    // Skip expensive 9-tap Voronoi loops on deeply buried soil/ocean texels.
    var proud = 0.0;
    if bare > 0.02 && hard > 0.02 {
        let master = joint * 4.0;
        let blocks = joint_blocks_at(q, master, 151u) * master * 0.26 * band(master, texel)
            + joint_blocks_at(q, joint, 157u) * joint * 0.42 * band(joint, texel);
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

    // Natural concave hillside swales on softer slopes via derivative-damped gradient noise
    // (after Quilez): carves open hollows without `1 - |2n - 1|` zero-contour folding, which
    // previously dug closed 6-14 m circular ring moats around every `vnoise > 0.5` patch!
    let gully_mask = smoothstep(0.10, 0.44, slope) * (1.0 - 0.55 * hard) * (0.45 + 0.55 * (1.0 - convex));
    var gully = 0.0;
    if gully_mask > 0.01 {
        var gd = vec2<f32>(0.0);
        let q0 = xz / 190.0;
        let e = 0.08;
        let n0 = gnoise(q0, 171u) - 0.5;
        let d0 = vec2<f32>(gnoise(q0 + vec2<f32>(e, 0.0), 171u) - 0.5 - n0,
                           gnoise(q0 + vec2<f32>(0.0, e), 171u) - 0.5 - n0) / e;
        gd += d0;
        let s0 = min(n0, 0.0) * 16.0 / (1.0 + 0.75 * dot(gd, gd)) * band(190.0, texel) * graded(190.0, valley);

        let q1 = xz / 76.0 + vec2<f32>(7.3, 13.1);
        let n1 = gnoise(q1, 179u) - 0.5;
        let d1 = vec2<f32>(gnoise(q1 + vec2<f32>(e, 0.0), 179u) - 0.5 - n1,
                           gnoise(q1 + vec2<f32>(0.0, e), 179u) - 0.5 - n1) / e;
        gd += d1;
        let s1 = min(n1, 0.0) * 6.5 / (1.0 + 0.75 * dot(gd, gd)) * band(76.0, texel) * graded(76.0, valley);
        gully = (s0 + s1) * gully_mask;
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


// The art pixel (m) rivers are drawn for, in quarter octaves: a lattice point is kept while the
// zoom stays within a step (ground_expand.wgsl keys on `river_zoom_step`), so all agree.
fn river_zoom_step() -> i32 {
    return i32(round(log2(max(u.eye.w, 0.25)) * 4.0));
}

// Half-width a stream is drawn at, 0 when the view is too coarse to show it. Rivers thin out
// with distance as on a map: Toepfer's radical law keeps streams in number as the square root
// of the scale, and the number wider than w falls about as 1/w (Horton), so the narrowest
// stream kept widens with the square root of the art pixel. A kept stream has at least a
// readable line, broader for bigger rivers, and its true width once that is wider.
fn river_drawn_hw(hw: f32) -> f32 {
    let a = exp2(f32(river_zoom_step()) * 0.25);
    let rel = hw / (0.7 * sqrt(a));
    let shown = smoothstep(0.8, 1.2, rel);
    let line = min(a * (0.45 + 0.35 * log2(max(rel, 1.0))), 64.0);
    return shown * sqrt(hw * hw + line * line);
}

// River bins: a grid of RIVER_BIN_M squares over the world. river_bins[0..n+1] are offsets
// (past the header) into the same array, then segment indices (mod.rs `river_bins`).
const RIVER_BIN_M: f32 = 256.0;
fn river_bin(xz: vec2<f32>) -> u32 {
    let nx = i32(ceil(p.dims.y * p.dims.w / RIVER_BIN_M));
    let nz = i32(ceil(p.dims.z * p.dims.w / RIVER_BIN_M));
    let c = clamp(vec2<i32>(floor(xz / RIVER_BIN_M)), vec2<i32>(0), vec2<i32>(nx - 1, nz - 1));
    return u32(c.y * nx + c.x);
}

// [0]: bed, water surface, signed bank distance, eco moisture; [1]: river flow xz, bank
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
        let amp = 0.11 * select(lam, 8.0 * pow(lam / 8.0, 0.6), lam < 8.0);
        h += w * amp * n0 / (1.0 + 0.6 * dot(dsum, dsum));
        lam *= 0.5;
    }
    return h;
}

// --- Mouth rules ---------------------------------------------------------------------------
// A river entering the sea leaves as a turbulent plane jet: its width grows ~0.22 per unit run
// and its centre speed falls as sqrt(b0 / b) (momentum kept, mass entrained). The bed shear,
// ~speed^2, scours a trough out along the jet until the speed falls to what the shelf's
// sediment holds; the silt it carries thins as it mixes (exp over a few mouth widths). Fresh
// water is lighter than the sea, so a slow river (densimetric Froude < 1) spreads thin and
// wide on top; a fast one stays a jet. Returns (speed, scour m, silt 0..1, weight).
fn mouth_rules(fwd: f32, lat: f32, hw: f32, depth0: f32, v0: f32, sed: f32, sea_depth: f32) -> vec4<f32> {
    let v = v0 * pow(RIVER_FLOW_SCALE, 0.4);
    let fr_d = v / sqrt(9.81 * 0.025 * max(depth0, 0.3));
    let spread = mix(0.5, 0.22, smoothstep(0.6, 1.4, fr_d)); // buoyant plumes fan wider
    let b = hw + spread * fwd;
    let u = v * sqrt(hw / b);
    let across = exp(-lat * lat / (b * b));
    let reach = hw * 40.0;
    let w = across * (1.0 - smoothstep(reach * 0.5, reach, fwd));
    let scour = depth0 * (u * u) / max(v * v, 1e-3) * across * (1.0 - smoothstep(depth0, depth0 * 4.0, sea_depth));
    let silt = (0.35 + 0.65 * sed) * exp(-fwd / (hw * 12.0)) * across;
    return vec4<f32>(u, scour, silt, w);
}

// --- River rules --------------------------------------------------------------------------
// Boulders (Shields): the current moves every stone under ~13 x depth x slope, so the stones
// that stay are at least that big. They are jointed blocks (cut by five joint planes, edges
// worn rounder the further downstream), on a world-fixed cell lattice sized by that stone, and
// sit on the bed. Flow speed from Manning, bent round each block (no flow into it), and white
// water where the local Froude number passes 1: collars round blocks near the surface, standing
// waves over ones just under it, wakes behind, and the plunge under each step lip.
// Returns (bed, flow xz, white).
// How much water the rivers carry, x the usual (1). Depth goes as flow^0.6 and speed as
// flow^0.4 (Manning at fixed width); jets, run-up and white water follow. (Later: rain.)
const RIVER_FLOW_SCALE: f32 = 1.0;

// The water surface river_rules leaves (jets and run-up lift it off the bed's level).
var<private> g_rr_water: f32;
// The share of the stream that goes over the last fall here, against its mean (0.2 .. 2.6): the
// water squeezes through the gaps between the stones of a step.
var<private> g_gap: f32;

fn river_rules(xz: vec2<f32>, bed_in: f32, water_in: f32, hw: f32, depth_in: f32, slope: f32, hard: f32,
               tang: vec2<f32>, lip: f32, drop: f32, s_along: f32, texel: f32, x_top: f32, y_top: f32) -> vec4<f32> {
    var bed = bed_in;
    let depth = depth_in * pow(RIVER_FLOW_SCALE, 0.6);
    let water = water_in + depth - depth_in;
    var surf = water;
    let d_stay = clamp(13.0 * depth * slope, 0.03, 2.5);
    // Boulder share by channel type: few in pool-riffle, many in step-pool and cascade.
    // Rills (shallow, narrow) carry gravel, not boulders.
    let share = mix(0.02, 0.28, smoothstep(0.01, 0.09, slope)) * mix(0.6, 1.1, hard)
        * smoothstep(0.25, 0.6, depth) * smoothstep(1.0, 2.5, hw);
    let cell = exp2(ceil(log2(max(d_stay * 3.0, 0.4))));
    let wear = 1.0 - exp(-s_along / 4000.0);
    var top = 0.0;
    var near_sd = 1.0e4;
    var near_n = vec2<f32>(0.0);
    var near_r = 1.0;
    var wake = 0.0;
    let ci = vec2<i32>(floor(xz / cell));
    for (var oy = -1; oy <= 1; oy++) {
        for (var ox = -1; ox <= 1; ox++) {
            let c = ci + vec2<i32>(ox, oy);
            if hash2(c, 801u) > share {
                continue;
            }
            let ctr = (vec2<f32>(c) + 0.2 + 0.6 * vec2<f32>(hash2(c, 802u), hash2(c, 803u))) * cell;
            let r = min(d_stay * 0.5 * (1.0 + 1.6 * pow(hash2(c, 804u), 3.0)), cell * 0.48);
            let q = xz - ctr;
            let a0 = hash2(c, 805u) * 6.2831853;
            var sd = -1.0e4;
            var sn = vec2<f32>(1.0, 0.0);
            for (var j = 0; j < 5; j++) {
                let a = a0 + f32(j) * 1.2566371 + (hash2(c, 806u + u32(j)) - 0.5) * 0.7;
                let nj = vec2<f32>(cos(a), sin(a));
                let dj = dot(q, nj) - r * (0.7 + 0.35 * hash2(c, 811u + u32(j)));
                if dj > sd {
                    sd = dj;
                    sn = nj;
                }
            }
            let bevel = max(r * mix(0.2, 0.75, wear), texel * 0.5);
            let tilt = (vec2<f32>(hash2(c, 817u), hash2(c, 818u)) - 0.5) * 0.5;
            let h = r * (1.1 + 0.6 * hash2(c, 819u)) * smoothstep(0.0, bevel, -sd) * (1.0 + dot(q, tilt) / max(r, 0.01) * 0.4);
            top = max(top, h);
            if sd < near_sd {
                near_sd = sd;
                near_n = sn;
                near_r = r;
            }
            // Wake: a narrowing streak downstream of a block that reaches near the surface.
            let along = dot(q, tang);
            let lat = abs(q.x * tang.y - q.y * tang.x);
            let reach_top = smoothstep(0.5, 0.9, r * 1.3 / max(depth, 0.05));
            if along > 0.0 && along < r * 3.0 && lat < r * (0.8 - 0.2 * along / r) {
                wake = max(wake, (1.0 - along / (r * 3.0)) * reach_top);
            }
        }
    }
    bed += top;
    // Manning, v = h^(2/3) S^(1/2) / n, with the roughness of mountain streams measured by
    // Jarrett (1984): n = 0.39 S^0.38 R^-0.16, so steep boulder beds stay sub-critical
    // (Fr < 1) on average and white water comes from the boulders and steps themselves.
    let h_loc0 = max(water - bed, 0.05);
    let n_man = max(0.39 * pow(slope, 0.38) * pow(h_loc0, -0.16), 0.025);
    let v = clamp(pow(h_loc0, 0.6667) * sqrt(slope) / n_man, 0.1, 7.0) * pow(RIVER_FLOW_SCALE, 0.4);
    // What floats rides the reach's current, the speed over its whole depth. (Carried at the
    // speed of each spot's own film of water, foam beside a stone drifted a metre from its
    // neighbours and tore to dots.)
    let n_reach = max(0.39 * pow(slope, 0.38) * pow(max(depth, 0.05), -0.16), 0.025);
    let v_carry = clamp(pow(max(depth, 0.05), 0.6667) * sqrt(slope) / n_reach, 0.1, 7.0) * pow(RIVER_FLOW_SCALE, 0.4);
    // Bend the flow round the nearest block (remove the part into it) and speed it past.
    var fv = tang * v;
    let grip = 1.0 - smoothstep(0.0, near_r * 1.2, near_sd);
    let into = min(dot(fv, -near_n), 0.0);
    fv = fv + near_n * into * grip;
    fv *= 1.0 + 0.5 * grip;
    // Over a rock just awash the film is too thin to make a wave: it slides over wet stone
    // (its white comes from the collar rule round the block, not from Froude).
    let h_loc = max(water - bed, 0.12);
    // White needs the whole flow to be supercritical (Froude on the reach depth): a shallow
    // bar in a calm ford gives local Fr > 1 too, but there the water only ripples (those
    // standing ripples are drawn in water_look), it doesn't tear into foam.
    let fr = length(fv) / sqrt(9.81 * max(depth, 0.12)) * sqrt(clamp(depth / h_loc, 1.0, 2.0));
    // Supercritical flow alone is smooth (a glassy chute); it tears into white only well past
    // Fr = 1, where the surface can no longer hold the waves the bed throws up.
    var white = smoothstep(1.4, 2.4, fr);
    white = max(white, wake * smoothstep(0.35, 0.8, fr));
    // Collar: the ring of water round a block standing near or above the surface.
    if near_sd > 0.0 && near_sd < near_r * 0.45 && top + bed_in > water - 0.25 {
        white = max(white, 0.9);
    }
    // Run-up: water striking a block climbs its upstream face by its speed head v^2/2g.
    let along_n = dot(fv, near_n);
    if near_sd < near_r * 0.6 && along_n < 0.0 {
        let head = dot(fv, fv) / 19.62;
        let rise = head * (1.0 - max(near_sd, 0.0) / (near_r * 0.6)) * smoothstep(0.0, 0.5, -along_n / max(length(fv), 0.01));
        surf = max(surf, water + rise);
        white = max(white, smoothstep(0.05, 0.3, rise));
    }
    // Falls: water leaves the top of each step at its speed (at least the critical speed
    // sqrt(g h) a free overfall reaches) and falls on a parabola, y = y_top - g x^2 / 2v^2,
    // so it lands v sqrt(2 drop / g) out from the lip: faster water throws further. Where it
    // lands, the impact (speed sqrt(v^2 + 2 g drop)) makes a hydraulic jump (Belanger:
    // h2 / h1 = (sqrt(1 + 8 Fr^2) - 1) / 2) that boils up out of the pool, white with the
    // energy it loses. A higher flow (RIVER_FLOW_SCALE) throws further and boils higher.
    if drop > 0.05 && x_top < 1.0e3 {
        let v_lip = max(v_carry, sqrt(9.81 * max(depth, 0.05)));
        let x_land = v_lip * sqrt(2.0 * drop / 9.81);
        let y_jet = y_top - 9.81 * x_top * x_top / (2.0 * v_lip * v_lip);
        let y_low = y_top - drop;
        // Falling water starts to trap air where it lands at about 1 m/s, a drop of 5 cm.
        let fall_white = smoothstep(0.05, 0.4, drop);
        if x_top < x_land {
            surf = max(surf, y_jet);
            white = max(white, clamp(0.35 + 0.35 * g_gap, 0.0, 0.95) * fall_white);
        }
        let v_imp = sqrt(v_lip * v_lip + 19.62 * drop);
        let h1 = max(v_lip * max(depth, 0.05) / v_imp, 0.02);
        let fr1 = v_imp / sqrt(9.81 * h1);
        let h2 = h1 * (sqrt(1.0 + 8.0 * fr1 * fr1) - 1.0) * 0.5;
        let boil_w = max(h2 * 2.0, 0.6);
        let dx = x_top - x_land;
        let boil = min(h2 * 0.35, drop * 0.4) * exp(-dx * dx / (boil_w * boil_w));
        surf = max(surf, y_low + boil);
        // White from where it lands, fading over a few jump heights downstream.
        // Downstream the air leaves again: bubbles rise at about 0.25 m/s while the flow carries
        // them on, so it falls off over v h / 0.25 m. Deep fast water trails foam far, a
        // shallow pool clears at once.
        let clear_l = max(v_carry * max(depth, 0.05) / 0.25, boil_w * 0.5) * g_gap;
        white = max(white, smoothstep(-boil_w, 0.0, dx) * exp(-max(dx, 0.0) / clear_l) * fall_white * min(0.55 + 0.45 * g_gap, 1.0));
    } else if drop > 0.05 {
        white = max(white, 0.85 * (1.0 - smoothstep(-drop * 0.3, drop * 1.5, lip)));
    }
    g_rr_water = surf;
    return vec4<f32>(bed, fv * (v_carry / max(length(fv), 0.01)), white);
}

// The land before any stream cuts it: the macro surface, the bedrock's fine relief and the
// soil, band-limited to `texel` (the soil to `soil_texel`). `synth_at` builds on it, and the
// river levels are read from it (`cs_river_ground`), so a stream's water lies on this ground.
struct GroundBase {
    bed: f32,
    water: f32, // lake or sea level, or NO_WATER
    swale: f32,
    clim_moist: f32,
    twi_reg: f32,
}

fn ground_base(world_xz: vec2<f32>, texel: f32, soil_texel: f32) -> GroundBase {
    let macro_s = sample_macro(world_xz);
    let wet_share = g_wet_share;

    let relief = p.misc.x;
    var bed = macro_s.r * relief;
    var water = macro_s.g;
    if water > NO_WATER * 0.5 {
        water *= relief;
    }
    let twi_reg = macro_s.a;

    // Fine relief from the bedrock (see `rock_relief`).
    let gstep = max(texel, 4.0);
    let gx = sample_macro(world_xz + vec2<f32>(gstep, 0.0)).r * relief - bed;
    let gz = sample_macro(world_xz + vec2<f32>(0.0, gstep)).r * relief - bed;
    let convex = clamp(1.0 - twi_reg * 1.4, 0.0, 1.0);
    let rr = rock_relief(world_xz, bed, sample_rock(world_xz), vec2<f32>(gx, gz) / gstep, convex, texel, valley_share(world_xz));
    // Relief calms toward sea level, smoothly by height. (A switch on "this cell is next to
    // water" cut a 100 m-cell outline through the relief: a step of several metres along
    // straight edges and right-angle corners.)
    // Relief calms toward sea and lake levels over a broad 36 m vertical ramp (a tight 7.5 m
    // ramp multiplied by negative `rr.x` folded rising shores backward into contour trenches
    // and inland sea-level sinkholes).
    let sea_lvl = p.misc.w * relief;
    var water_fade = 0.15 + 0.85 * smoothstep(sea_lvl + 0.5, sea_lvl + 36.0, bed);
    var clearance = max(bed - sea_lvl, 0.0);
    if water > NO_WATER * 0.5 {
        let lake_fade = 0.15 + 0.85 * smoothstep(water + 0.5, water + 32.0, bed);
        water_fade = min(water_fade, mix(1.0, lake_fade, smoothstep(0.0, 0.5, wet_share)));
        clearance = min(clearance, mix(clearance, max(bed - water, 0.0), smoothstep(0.0, 0.5, wet_share)));
    }
    var dr = rr.x * water_fade;
    if bed > sea_lvl + 0.25 {
        dr = max(dr, -clearance * 0.58 - 0.20);
    }
    bed += dr;
    bed += soil_relief(world_xz, vec2<f32>(gx, gz) / gstep, soil_texel) * water_fade;
    return GroundBase(bed, water, rr.y, macro_s.b, twi_reg);
}

// Streams are drawn through a warp, so their lines wander off the smoothed cell path: a point
// `xz` is tested against the network at `xz + river_warp(xz)`. They wander at every scale, each
// bend a like share of its length (a single slow warp left the network's straight segments
// showing: ruled banks for 50 m, then a corner). The shares add to well under 1, so the warp
// never folds over itself.
fn river_warp(xz: vec2<f32>) -> vec2<f32> {
    var w = vec2<f32>(
        vnoise(xz / 230.0, 51u) - 0.5,
        vnoise(xz / 230.0 + vec2<f32>(13.7, 7.3), 53u) - 0.5,
    ) * 38.0;
    var lam = 80.0;
    for (var k = 0u; k < 3u; k++) {
        w += vec2<f32>(gnoise(xz / lam, 55u + k * 2u) - 0.5, gnoise(xz / lam, 56u + k * 2u) - 0.5) * lam * 0.22;
        lam *= 0.36;
    }
    return w;
}

// River levels (river_sdf.rs `RiverLevels`): the ground under each probe on a stream's line.
// The line drawn at network point q is where x + river_warp(x) = q.
// The view's ground heights (river_level.rs `GroundHeights`) are read the same way, on a grid.
struct RiverProbe {
    xz: vec2<f32>,
    texel: f32,
    on_stream: f32, // 1: where the stream line through xz is drawn; 0: xz itself
}
@group(2) @binding(0) var<storage, read> rg_probe: array<RiverProbe>;
@group(2) @binding(1) var<storage, read_write> rg_ground: array<f32>;

@compute @workgroup_size(64)
fn cs_river_ground(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= arrayLength(&rg_ground) {
        return;
    }
    let q = rg_probe[i];
    var x = q.xz;
    if q.on_stream > 0.5 {
        for (var k = 0; k < 5; k++) {
            x = q.xz - river_warp(x);
        }
    }
    // Through a lake the stream runs at the lake's level, not along its bed.
    let g = ground_base(x, q.texel, q.texel);
    rg_ground[i] = select(g.bed, max(g.bed, g.water), g.water > NO_WATER * 0.5);
}

// The ground a railway is planned over (railway.rs `Survey`), streams and all: bed, water
// level, bank distance and moisture under each probe.
@compute @workgroup_size(64)
fn cs_rail_ground(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= arrayLength(&rg_ground) / 4u {
        return;
    }
    let g = synth_at(rg_probe[i].xz, rg_probe[i].texel)[0];
    for (var k = 0u; k < 4u; k++) {
        rg_ground[i * 4u + k] = g[k];
    }
}

// Where the last `synth_at` point lies along its stream (m from the source) and across it (m,
// + left of the current), packed; 0 where there is none. The water's pattern is laid out in
// these, so it follows every bend (`stream_coords` reads them back).
var<private> g_stream: u32;

fn pack_stream(s: f32, n: f32) -> u32 {
    let su = u32(clamp(round(s * 32.0), 0.0, 1048575.0));
    let nu = u32(clamp(round(n * 16.0) + 2048.0, 1.0, 4095.0));
    return (su << 12u) | nu;
}

fn stream_coords(k: u32) -> vec2<f32> {
    return vec2<f32>(f32(k >> 12u) / 32.0, (f32(k & 4095u) - 2048.0) / 16.0);
}

fn synth_at(world_xz: vec2<f32>, texel: f32) -> array<vec4<f32>, 2> {
    g_stream = 0u;
    // The scale drawn on screen (`texel` is the coarser one the look was tuned at).
    let fine = min(texel, exp2(f32(river_zoom_step()) * 0.25));
    let gb = ground_base(world_xz, texel, fine);
    let relief = p.misc.x;
    var bed = gb.bed;
    var water = gb.water;
    let swale = gb.swale;
    let clim_moist = gb.clim_moist;
    let twi_reg = gb.twi_reg;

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
    let in_body = is_open_water && bed < water; // under the lake or sea itself
    // The same, eased over the shore: how far this ground belongs to the lake or sea.
    let under_sea = select(0.0, 1.0 - smoothstep(-0.5, 0.5, bed - water), is_open_water);
    let rcount = u32(p.misc.y);
    if rcount > 0u {
        let river_xz = world_xz + river_warp(world_xz);
        var cut = 0.0;
        var levee_lift = 0.0;
        var mouth_delta_lift = 0.0;
        var mouth_scour = 0.0;
        var surf_num = 0.0;
        var crest_num = 0.0;
        var edge = 1.0e4; // m outside the nearest channel's edge
        var in_reach = false;
        var flow_sum = vec2<f32>(0.0);
        var flow_den = 0.0;
        let bed0 = bed;
        // The bank's own roughness: roots, slumps and stones push the water's edge in and out
        // at every scale from 16 m down to a dab.
        var edge_n = array<f32, 6>(0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for (var k = 0; k < 6; k++) {
            let lam = 16.0 * exp2(-f32(k));
            edge_n[k] = (gnoise(world_xz / lam, 471u + u32(k)) - 0.5) * 2.0 * band(lam, fine);
        }
        // The nearest reach, for the river rules below, and the blend of all profiles.
        var r_w = 0.0;
        var prof_num = 0.0;
        var prof_fade = 0.0;
        var prof_den = 0.0;
        var r_hw = 0.0;
        var r_depth = 0.0;
        var r_slope = 0.0;
        var r_hard = 0.0;
        var r_tang = vec2<f32>(1.0, 0.0);
        var r_lip = 1.0e4;
        var r_drop = 0.0;
        var r_xtop = 1.0e4;
        var r_ytop = 0.0;
        var r_s = 0.0;
        var r_n = 0.0;
        var r_gap = 1.0;
        var foam_num = 0.0; // foam afloat, blended by nearness like the water it floats on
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
            let hw_true = mix(seg.half_width_m.x, seg.half_width_m.y, dh.y);
            let hw = river_drawn_hw(hw_true);
            // (None on the middle line; no bite deeper than a share of the stream's width.)
            var rough = 0.0;
            for (var k = 0; k < 6; k++) {
                rough += edge_n[k] * min(16.0 * exp2(-f32(k)) * 0.16, hw_true * 0.22);
            }
            let d = max(dh.x + rough * smoothstep(0.0, hw, dh.x), 0.0);
            if hw < hw_true * 0.5 {
                // Too small to show from here: only its green valley.
                bank_dist = smin(bank_dist, max(d - hw_true, 1.0), 3.0);
                continue;
            }
            let depth_base = mix(seg.depth_m.x, seg.depth_m.y, dh.y);
            // The water line is one line down the whole stream: past a segment's ends it
            // carries on at the segment's fall (held at its end it dug a round pit at every
            // joint of a steep stream, a fall's height below the line). Bounded to a
            // segment's length each way, and never past a mouth into the sea.
            let ab = seg.p1 - seg.p0;
            let h_raw = dot(river_xz - seg.p0, ab) / max(dot(ab, ab), 1e-4);
            let h_line = clamp(h_raw, -1.0, select(2.0, 1.0, is_mouth));
            var y = mix(seg.water_y_m.x, seg.water_y_m.y, h_line);
            let s_along = mix(seg.s_m.x, seg.s_m.y, h_line);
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
            // Alternating pools (deep, calm) & riffles (shallow, bright whitewater) every ~6 channel widths.
            let pool_wave = sin(s_along / max(hw_true * 6.0, 18.0));
            let riffle = clamp(pool_wave * 0.5 + 0.5, 0.0, 1.0);
            let depth = depth_base * (1.0 + 0.22 * pool_wave) * (1.0 + 0.20 * bend_out);

            // Channel type from the reach slope (Montgomery & Buffington 1997): below ~3% the
            // water slopes evenly (plane bed, pool-riffle); steeper reaches fall in steps
            // (step-pool, cascade) one to four widths apart, longer in hard rock. Each pool is
            // flat and drops at a jagged lip, so the step height is slope x spacing: steep
            // hard-rock reaches make waterfalls, steep soft ones make cascades.
            let reach_slope = max((seg.water_y_m.x - seg.water_y_m.y) / seg_len, 0.0005);
            // Steps need stones that span the channel, so only narrow streams step; a wide
            // river at the same slope runs as a rapid over a plane bed.
            let w_step = smoothstep(0.025, 0.045, reach_slope) * (1.0 - smoothstep(4.0, 8.0, hw_true));
            var lip = 1.0e4;
            var drop = 0.0;
            var gap = 1.0;
            var x_top = 1.0e4; // m past the top of the last fall
            var y_top = 0.0;   // the water level at that top
            let y_even = y; // the water line before steps: banks follow this, not the steps
            if w_step > 0.0 {
                // Mean spacing in octaves, so it holds along a stream: `s_along` runs to
                // kilometres, and a spacing that drifted with the width would slide every step.
                // Above ~6.5% (a cascade) pools are about a width long, and the falls between
                // them lie skewed and staggered rather than square across.
                let casc = smoothstep(0.05, 0.10, reach_slope);
                let spacing = mix(hw_true * 2.0 * mix(1.0, 3.5, hard), hw_true * 2.0, casc);
                let step_l = exp2(round(log2(max(spacing, mix(2.0, 1.0, casc)))));
                // A step stands where big stones happened to jam, so each lip has its own place:
                // pools are long and short, and a fall is as high as the pools beside it are
                // long. (Lips at even spacing drew a corrugated stream.)
                // Beyond the water's edge a pool keeps the level it has at the edge, so it meets
                // its bank along one line. (Each strip carrying on at its own level laid slivers
                // of water over the banks.)
                let across = clamp(cross_s / max(hw, 1.0), -1.0, 1.0);
                // In a cascade the falls cross aslant, each at its own angle up to about 45
                // degrees, so they never stack up in even rows. (Steeper, a fall turns into a
                // ribbon running down the stream, and the pools into slivers side by side.)
                let skew = (vnoise(vec2<f32>(s_along / (step_l * 4.0), 0.5), 67u) - 0.5) * 2.0 * casc;
                let drift = skew * across * hw / step_l;
                let u = s_along / step_l + drift;
                var k = floor(u);
                if step_lip(k, across) > u {
                    k -= 1.0;
                }
                let l0 = step_lip(k - 1.0, across);
                let l1 = step_lip(k, across);
                let l2 = step_lip(k + 1.0, across);
                let l3 = step_lip(k + 2.0, across);
                let fall_u = reach_slope * step_l * w_step * band(step_l, fine); // the line's fall per unit of `u`
                // Flat pool, then the fall over the last stretch of the step at about 1:1, so
                // the face is never vertical (the dab lattice is a heightfield: a vertical
                // face stretches one dab into a fin). The pool is cut into the slope: it
                // stands at the line's level where its fall begins and lies below the line
                // upstream of that (a plunge pool), never above it, where the banks are.
                let rf = clamp(fall_u / step_l, 0.08, 0.5);
                let t0 = l1 - rf * (l1 - l0); // tops of the falls: the last, this pool's, the next
                let t1 = l2 - rf * (l2 - l1);
                let t2 = l3 - rf * (l3 - l2);
                let y_line = y;
                let on_fall = u > t1;
                let top = select(t0, t1, on_fall);
                drop = fall_u * select(t1 - t0, t2 - t1, on_fall);
                y = y_line + fall_u * (u - t1) - fall_u * (t2 - t1) * smoothstep(t1, l2, u);
                x_top = (u - top) * step_l;
                let fall_k = select(k, k + 1.0, on_fall);
                let g = vnoise(vec2<f32>(cross_s / max(hw * 0.45, 0.3), fall_k * 5.3), 69u);
                gap = 0.2 + 2.4 * smoothstep(0.25, 0.85, g);
                y_top = y_line + fall_u * (u - top);
                // Distance below the foot of the last fall (negative on a fall itself).
                lip = (u - select(l1, l2, on_fall)) * step_l;
            }

            // Asymmetric valley wall: fade smoothly to zero across flat sandy beaches near sea level
            // and soften dry upper-meadow rills (`hw < 1.4 m`) so village greens don't get sharp V-ditches.
            let land_above_sea = smoothstep(0.0, 14.0, bed0 - sea_y);
            let rill_soft = smoothstep(0.45, 1.4, hw);
            let hard_wall = mix(0.62, 1.65, hard);
            let bend_wall = mix(0.45, 1.65, bend_out * 0.5 + 0.5);
            let wall = max(d - hw, 0.0) * WALL_SLOPE * hard_wall * bend_wall * land_above_sea * mix(0.32, 1.0, rill_soft);

            // Round channel up to surface at the bank; on low coastal sand, flare the rim
            // smoothly outward so beaches slope gently into the water (no dark 1-dab scarp line).
            let t = clamp(d / max(hw * mix(1.55, 1.0, land_above_sea), 0.5), 0.0, 1.0);
            // The water's edge stands at the pool's own level, so the channel keeps its width
            // through a step; the bank eases from there back to the even fall line (carrying
            // the steps up the walls drew ribs on every bank).
            let y_bank = mix(y, y_even, smoothstep(1.0, 1.7, d / max(hw, 0.5)));
            let profile = y_bank - depth * (1.0 - smoothstep(0.0, 1.0, t)) + wall;
            let open_fade = select(1.0, smoothstep(-4.5, 2.0, bed0 - sea_y), is_open_water);
            let fade = (1.0 - smoothstep(0.35, 1.0, (d - hw) / (hw + VALLEY_M * mix(1.35, 0.72, hard)))) * open_fade;
            // The ground is shaped by the reach it lies along: profiles blend by nearness, the
            // nearest reach far outweighing the rest. (Taking the deepest cut over all reaches
            // let the valley of a steep stream's lower reach, whose sides rise more gently
            // than the stream falls, dig a trench beside its upper reach and leave it perched.)
            let w_near = pow(1.0 / (d + 0.5), 4.0);
            prof_num += w_near * profile;
            // Water, bed and bank all blend by the same nearness, so they belong together.
            crest_num += w_near * y_even;
            surf_num += w_near * y;
            foam_num += w_near * mix(seg.foam.x, seg.foam.y, dh.y);
            edge = min(edge, d - hw);
            prof_fade += w_near * fade;
            prof_den += w_near;
            if w_near > r_w {
                r_w = w_near;
                r_hw = hw;
                r_depth = depth;
                r_slope = reach_slope;
                r_hard = hard;
                r_tang = tang;
                r_lip = lip;
                r_drop = drop;
                r_xtop = x_top;
                r_ytop = y_top;
                r_s = s_along;
                r_n = cross_s;
                r_gap = gap;
            }
            // How far its water may spread: as far as its level was read (river_sdf.rs `water_reach`).
            in_reach = in_reach || d < hw * 1.5 + 0.5;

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
            // Whitewater appears gracefully on steep rapids/falls (>= 10% grade) and gentle riffle crests.
            let slope_rapid = 0.0; // rapids come from the Froude rule after the loop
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
                // Outflow into the sea (mouth_rules): jet flow, scour trough, silt plume.
                if fwd > 0.0 && is_open_water {
                    let m = mouth_rules(fwd, lat, hw, depth_base, speed, sed, max(sea_y - bed0, 0.0));
                    let wj = m.w;
                    if wj > 0.001 {
                        flow_sum += tang * (m.x * wj * wj);
                        flow_den += wj;
                    }
                    mouth_scour = max(mouth_scour, m.y);
                    if white_plume <= 0.01 {
                        white_plume = min(white_plume, -m.z);
                    }
                }
                if fwd > -hw * 0.5 && length(seaward) < mouth_r * 1.6 {
                    if mouth_kind == 1 {
                        // Delta: modest branching lobes building low marshy silt/sand islands out into the sea.
                        let ang = atan2(lat, max(fwd, 1.0));
                        let lobe = sin(ang * 5.0 + vnoise(river_xz / 65.0, 93u) * 2.4) * 0.5 + 0.5;
                        let fan = (1.0 - smoothstep(hw * 0.3, mouth_r * 0.65, length(seaward)))
                            * smoothstep(0.45, 0.82, lobe) * (0.45 + 0.45 * sed);
                        mouth_delta_lift = max(mouth_delta_lift, fan * 3.6);
                    }
                }
            }
        }
        if flow_den > 1e-4 {
            flow_vec = flow_sum / flow_den;
        }
        if r_hw > 0.0 && bank_dist < r_hw * 0.5 + 1.0 && !in_body {
            g_stream = pack_stream(r_s, r_n);
        }
        if prof_den > 0.0 {
            let max_cut = r_hw * 2.6 + r_depth * 2.2 + 0.85;
            cut = min(smax_zero(bed0 - prof_num / prof_den, 2.8) * (prof_fade / prof_den), max_cut);
        }
        if cut > 0.0 {
            bed = bed0 - cut;
            // Whose water stands here. A lake or the sea covers the ground that lay below its
            // level before any channel was dug; ground a channel dug out carries the channel's
            // water, at the channel's level. So a river leaving a lake runs down from it, one
            // entering it backs up to it, and at the coast, where the river has come down to
            // sea level, the two are the same. The channel's water stands only within its own
            // reach, not over all the valley it cut.
            if in_reach {
                let channel = surf_num / prof_den;
                if is_open_water {
                    water = mix(channel, water, under_sea);
                } else if channel > bed + 0.02 {
                    water = channel;
                }
            }
            // Riparian moisture + wider floodplain / meander-scar wet swales on soft ground.
            let rip = 1.0 - smoothstep(-6.0, 92.0, bank_dist);
            let scar = smoothstep(0.58, 0.85, vnoise(world_xz / 95.0, 181u))
                * (1.0 - smoothstep(20.0, 170.0, bank_dist));
            eco_moist = clamp(eco_moist + rip * 0.38 + scar * 0.22, 0.0, 1.0);
        }
        // A river builds its banks up to the level it floods to (natural levees), so water never
        // stands over lower ground beside its channel. The bank rises from the channel's edge to
        // just above the water and eases back to the land within a width or so.
        if prof_den > 0.0 {
            let lev = (1.0 - under_sea) * smoothstep(0.0, 0.15 * r_hw, edge) * (1.0 - smoothstep(0.6 * r_hw + 0.5, 1.8 * r_hw + 2.0, edge));
            bed = mix(bed, max(bed, crest_num / prof_den + 0.1), lev);
        }
        // River rules after the reach is known: boulders, flow round them, white water.
        // Not under a lake or the sea: there the open water rules.
        if r_hw > 0.0 && bank_dist < r_hw * 0.5 + 1.0 && !in_body {
            g_gap = r_gap;
            let bed_calm = bed;
            let rr2 = river_rules(river_xz, bed, water, r_hw, r_depth, r_slope, r_hard, r_tang, r_lip, r_drop, r_s, texel, r_xtop, r_ytop);
            bed = rr2.x;
            if water > NO_WATER * 0.5 {
                // Jets, boils and run-up are the stream's own water thrown up: full over its deep
                // middle, rounding off to its level as it thins out toward its edge.
                water = mix(water, g_rr_water, smoothstep(0.02, 0.9 * r_depth + 0.02, water - bed_calm));
            }
            if bed > water + 0.02 && bank_dist < 0.0 && rr2.x > bed0 - cut + 0.05 {
                bank_dist = 0.05; // a boulder top: dry rock in the stream
                bank_feat = 2.0;
            }
            flow_vec = rr2.yz;
            white_plume = max(white_plume, max(rr2.w, 1.0 - exp(-foam_num / max(prof_den, 1e-9))));
        }
        // Apply soft-rock natural levees and delta/spit mouth bars cleanly, ALWAYS keeping
        // the active river channel open to the sea (never damming a river mouth!).
        let channel_clear = smoothstep(-2.0, 20.0, bank_dist);
        // The outflow jet scours its own trough out over the shelf (mouth_rules).
        if mouth_scour > 0.0 && water > NO_WATER * 0.5 {
            bed -= mouth_scour * under_sea; // under the sea only, not the banks
        }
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
    }

    return array<vec4<f32>, 2>(
        rail_earthworks(world_xz, vec4<f32>(bed, water, bank_dist, eco_moist)),
        vec4<f32>(flow_vec.x, flow_vec.y, bank_feat, white_plume),
    );
}
