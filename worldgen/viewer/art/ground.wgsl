// ART DIRECTION: ground and water (see art/README.md). Prepended to the terrain shader
// (src/cdlod/cdlod.wgsl).
//
// The terrain shader (engine) finds the dab a pixel belongs to and measures the ground at its
// centre: height, water depth, distance to a river bank, slope, hollowness, moisture, land
// cover. This file decides what that ground looks like: which material, which tone, where
// rock breaks through, how water bands, how a settlement wears its ground. Engine helpers
// it may use: `sample_tile`, `cover_at`, `band_noise`, `vnoise`, `hash2`, `eval_micro_clumps`,
// `pixel_axes`, the `swatches` texture, the settlement `deco` buffer and `gbuf`.

// What the engine measured at a ground dab.
struct GroundSite {
    xz: vec2<f32>,        // world m
    bed: f32,             // ground height (m)
    bank_dist: f32,       // signed distance to a river bank (m), < 0 in the channel
    moist: f32,           // 0..1, worldgen moisture (TWI)
    slope: f32,           // 1 - n.y of the terrain
    concav: f32,          // -1 (knoll, crag) .. 1 (hollow, swale)
    cavity: f32,          // fine bend one dab across: < 0 crest, > 0 hollow (~ -1..1)
    insolation: f32,      // -1 (shaded aspect) .. 1 (sunny aspect)
    wet_depth: f32,       // water depth (m), > 0 in water
    bed_grad_m: f32,      // terrain gradient (m per m)
    bank_grad: vec2<f32>, // gradient of bank_dist (points away from the river)
    flow: vec2<f32>,      // downstream water velocity (m/s) from river_tex
    bank_feat: f32,       // -1 inside point bar .. +1 outside cut bank
    white_plume: f32,     // > 0 rapid/riffle/fall whitewater; < 0 cloudy sea plume
    art_px_m: f32,        // the art pixel, in metres
    sea: f32,             // sea level (m)
    time_s: f32,
    stream: u32,          // place along and across the stream (synth.wgsl `stream_coords`)
}

// --- Fine relief -----------------------------------------------------------------------------

// The soil's own bumps, one dab across, shape the ground the way leaf cells shape a crown:
// crests take a step of light, hollows a step of shade, and on turf the sharpest crests on a
// slope break to stones while damp hollows go lush. Calm where the material is calm (sand,
// snow). Returns the material and a tone in whole steps.
fn relief_look(id: u32, g: GroundSite) -> vec2<f32> {
    var amp = 1.0;
    switch id { case 4u, 6u: { amp = 0.0; } case 2u, 10u: { amp = 0.5; } default: {} }
    // From far off a dab is a whole hillside: its bend is the landform's, which the light shows.
    let far = far_view(g.art_px_m);
    let cav = g.cavity * (1.0 - 0.8 * far);
    var mat = id;
    let turf = id == MAT_GRASS || id == MAT_HEATHER || id == MAT_STEPPE || id == MAT_TURF || id == MAT_LING || id == MAT_MOOR;
    if turf && cav < -RELIEF_STONE_CAV && g.slope > 0.12 {
        mat = MAT_ROCK;
    } else if turf && cav > RELIEF_LUSH_CAV && g.moist > 0.45 {
        mat = MAT_LUSH;
    }
    return vec2<f32>(f32(mat), clamp(round(-cav * RELIEF_TONE), -2.0, 2.0) * amp);
}

// --- Facets ------------------------------------------------------------------------------

// The clump of size `sz` (nesting level k) that a point lies in. Turf, litter and stones grow in
// clumps, not in squares: each level's lattice is turned its own way and its edges wander by
// about half a clump, down to the art pixel, which stays a square dab.
fn clump_cell(xz: vec2<f32>, sz: f32, k: i32) -> vec2<i32> {
    if k == 0 {
        return vec2<i32>(floor(xz / sz));
    }
    let a = 0.5 + f32(k) * 1.1;
    let q = vec2<f32>(xz.x * cos(a) - xz.y * sin(a), xz.x * sin(a) + xz.y * cos(a)) / sz;
    let w = vec2<f32>(vnoise(q * 1.3, 760u + u32(k)), vnoise(q * 1.3 + vec2<f32>(31.7, 11.3), 764u + u32(k))) - 0.5;
    return vec2<i32>(floor(q + w * 1.5));
}

// The ground's lit grain, read the way the tree crowns read: world-fixed cells, never under an
// art pixel, each tilted its own way (three nested sizes, so tilts gather into clusters and
// the pattern is the same at every zoom). The light pass shades each cell as one facet.
fn ground_facet(id: u32, n: vec3<f32>, xz: vec2<f32>, px: f32) -> vec3<f32> {
    var amp = GROUND_FACET_TILT;
    switch id { case 4u, 6u: { amp = 0.0; } case 2u, 10u: { amp *= 0.6; } case 15u: { amp = 0.0; } default: {} }
    amp *= 1.0 - 0.65 * far_view(px);
    if amp <= 0.0 || (id >= MAT_CONIFER && id != MAT_FLOOR && id < MAT_LING) {
        return n;
    }
    // Closer than that the pattern carries on down: finer cells come in as they pass two art
    // pixels and the ones that would fill the view as flat plates give way to them.
    let cs = max(LEAF_CELL_M, px);
    var t = vec2<f32>(0.0);
    for (var k = -4; k < 3; k++) {
        let sz = cs * exp2(f32(k));
        let fine = select(1.0, smoothstep(1.6, 3.2, sz / px) * 0.8, k < 0);
        let w = pow(0.6, f32(max(k, 0))) * fine * (1.0 - smoothstep(9.0, 22.0, sz / px));
        if w <= 0.0 {
            continue;
        }
        let c = clump_cell(xz, sz, k + select(0, 9, k < 0));
        t += (vec2<f32>(hash2(c, 780u + u32(k + 16) - 16u), hash2(c, 790u + u32(k + 16) - 16u)) - 0.5) * w;
    }
    return normalize(n + vec3<f32>(t.x, 0.0, t.y) * amp);
}

// --- Grain ---------------------------------------------------------------------------------

// The ground's grain, read the way the tree crowns read: world-fixed cells, never under an
// art pixel, each taking its own whole shade step, in three nested sizes (1, 2 and 4 cells)
// so steps gather into clusters. How much grain a material carries is its own: tufted grass,
// litter and rock are busy, sand and snow lie calm.
fn ground_grain(id: u32, xz: vec2<f32>, px: f32) -> f32 {
    var amp = 1.0;
    switch id {
        case 4u, 6u: { amp = 0.0; }    // sand, snow
        case 2u, 10u: { amp = 0.5; }   // steppe, mud
        default: {}
    }
    if amp <= 0.0 {
        return 0.0;
    }
    let cs = max(LEAF_CELL_M, px);
    var t = 0.0;
    for (var k = 0; k < 3; k++) {
        let c = clump_cell(xz, cs * exp2(f32(k)), k);
        t += hash2(c, 770u + u32(k)) - 0.5;
    }
    return round(t * 1.2) * amp;
}

// --- Tone marks ---------------------------------------------------------------------------

// World-pinned marks at octaves of 1 to 128 m: a dab shows a mark if its centre falls inside
// one. Each mark takes a shade step from the material's authored swatch (art/swatches/).
fn ground_marks(id: u32, xz: vec2<f32>, px: f32) -> f32 {
    let ax = pixel_axes();
    let fore = max(u.eye.y, 0.3);
    var tone = 0.0;
    // Coarse octaves first, so finer marks sit on top.
    for (var k = 7; k >= 0; k--) {
        let sp = exp2(f32(k));
        let ratio = sp / px;
        let vis = smoothstep(1.0, 2.0, ratio) * (1.0 - smoothstep(8.0, 16.0, ratio));
        if vis <= 0.0 {
            continue;
        }
        // A mark spans about 0.4 of its spacing, as whole pixels (1 to 3).
        let size_px = clamp(round(0.4 * ratio), 1.0, 3.0);
        let base = vec2<i32>(floor(xz / sp));
        for (var dz = -1; dz <= 1; dz++) {
            for (var dx = -1; dx <= 1; dx++) {
                let c = base + vec2<i32>(dx, dz);
                let salt = u32(k) * 7u + 101u;
                if hash2(c, salt) >= vis {
                    continue;
                }
                let m = (vec2<f32>(c) + vec2<f32>(hash2(c, salt + 1u), hash2(c, salt + 2u))) * sp;
                // The mark's offset from this pixel's centre, in pixels on screen.
                let d = xz - m;
                let o = vec2<f32>(dot(d, ax[0]), dot(d, ax[1]) * fore) / px;
                let half = 0.5 * size_px;
                if o.x >= -half && o.x < half && o.y >= -half && o.y < half {
                    // Shade step from the authored swatch, at a texel chosen by the mark.
                    let q = vec2<i32>(i32(hash2(c, salt + 3u) * 32.0), i32(hash2(c, salt + 4u) * 32.0));
                    let v = textureLoad(swatches, vec2<i32>(q.x, q.y + (i32(id) - 1) * 32), 0).r;
                    tone = round((v - 0.5) * 4.0);
                }
            }
        }
    }
    return tone;
}

// --- Broad patches and close-up visibility ---------------------------------------------

// Micro-relief (tufts, cobbles) is vivid up close and fades out before it shrinks below
// an art pixel.
fn micro_vis_at(art_px_m: f32) -> f32 {
    return 1.0 - smoothstep(1.6, 5.2, art_px_m);
}

// Calm landform-scale variation, -0.5..0.5.
fn macro_patch_at(xz: vec2<f32>) -> f32 {
    return vnoise(xz / 340.0, 3u) * 0.65 + vnoise(xz / 115.0, 5u) * 0.35 - 0.5;
}

fn broad_patch_at(xz: vec2<f32>) -> f32 {
    return vnoise(xz / 1200.0, 9u) - 0.5;
}

// How much longer than wide the things a current carries are drawn out. Longer threads hide
// their own motion: sliding along its length, a thread looks still until its end goes by.
const CARRY_STRETCH: f32 = 3.0;

// A pattern of size `lam` carried by the current at its true speed `v` (m/s, in the stretched
// frame). It is carried for one and a half of its own lengths at 2 m/s, then fades into a
// fresh one: carried for ever, water running faster mid-stream than at the banks would shear
// it to threads. Neighbouring patches fade at different times, and the two layers keep their
// contrast while they cross, so nothing pulses.
fn valve_flow(q: vec2<f32>, v: vec2<f32>, lam: f32, time_s: f32, salt: u32) -> f32 {
    let period = max(lam * CARRY_STRETCH * 1.5 / 2.0, 1.2);
    let t = time_s / period + vnoise(q / (lam * 5.0), salt + 5u) * 2.0;
    var sum = 0.0;
    var norm = 0.0;
    for (var k = 0; k < 2; k++) {
        let tk = t + f32(k) * 0.5;
        let life = fract(tk);
        let w = 1.0 - abs(life * 2.0 - 1.0);
        let born = u32(i32(floor(tk)) * 2 + k); // each a new pattern, so none repeats
        sum += (gnoise((q - v * (period * (life - 0.5))) / lam, salt + 101u * (born % 4096u)) - 0.5) * w;
        norm += w * w;
    }
    return sum / sqrt(norm) + 0.5;
}

fn fn_proj(xz: vec2<f32>, dir: vec2<f32>, perp: vec2<f32>, scale_m: f32, aniso: f32) -> vec2<f32> {
    return vec2<f32>(dot(xz, dir) / (scale_m * aniso), dot(xz, perp) / (scale_m / max(sqrt(aniso), 1.0)));
}

// World-pinned 4x4 Bayer threshold snapped to the same power-of-two spacing as `dab_at`
// (cdlod.wgsl), so dithering never slides or moiré-aliases as the camera pans or zooms.
fn bayer4_world(xz: vec2<f32>, art_px_m: f32) -> f32 {
    let sp = exp2(floor(log2(max(art_px_m, 0.5))));
    let q = vec2<i32>(floor(xz / sp)) & vec2<i32>(3, 3);
    let i = ((q.x & 1) << 3) | ((q.y & 1) << 2) | ((q.x & 2) << 1) | (q.y & 2);
    let m = array<f32, 16>(
        0.0, 8.0, 2.0, 10.0,
        12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0,
        15.0, 7.0, 13.0, 5.0,
    );
    return (m[i & 15] + 0.5) / 16.0;
}

// --- Water -------------------------------------------------------------------------------

// ONE unified water system for rivers, estuaries, lakes, and ocean (zero `is_river` branch
// or capsule end-cap depth override). Everything flows from three physical fields:
//   - depth `h = max(wet_depth, 0.0)` -> smooth stepped palette band (1 deep .. 4 shallow)
//   - flow `g.flow` -> single dual-phase Valve advection (gentle coastal drift when still)
//   - actual shoreline distance `h / |grad b|` + slope -> broken white edge kiss (band 5)
// Flow-carried detail as a fractal: octaves of the two-phase flow map from `l0` metres down,
// each fading in once it spans a few art pixels (as the ground's soil relief does), so
// zooming in adds finer foam and ripples instead of magnifying the same ones, and far views
// skip the octaves they can't show. Spread back over 0..1 (gradient noise bunches at 0.5).
fn flow_fbm(q: vec2<f32>, v: vec2<f32>, t: f32, salt: u32, l0: f32, px: f32) -> f32 {
    var sum = 0.0;
    var norm = 0.0;
    var lam = l0;
    var a = 1.0;
    for (var i = 0u; i < 5u; i++) {
        // Octaves under ~2 art px would only add single-dab speckle.
        let w = smoothstep(2.0 * px, 4.0 * px, lam);
        if w <= 0.0 {
            break;
        }
        // All are carried at the water's own speed; small ones live shorter (valve_flow).
        sum += (valve_flow(q, v, lam, t, salt + i * 13u) - 0.5) * a * w;
        norm += a * w;
        lam *= 0.5;
        a *= 0.62;
    }
    return clamp(sum / max(norm, 1e-3) * 2.6 + 0.5, 0.0, 1.0);
}

// What shows a current on water without foam, in shades added (0 = plain water):
//  - glints: single marks an art pixel wide, carried at the water's speed, each drawn out by
//    the way it goes in a quarter second, so fast water has long quick ones and slow water
//    short slow ones; more of them the faster it runs;
//  - bank ripples: held up by the bank, they stand still while the water runs past. The
//    slowest a ripple can travel is 0.23 m/s (capillary-gravity waves), so faster water
//    trails them off the bank at the angle whose sine is 0.23 / v, sharper as it speeds up.
// `edge_m`: distance in from the bank.
fn current_marks(sn: vec2<f32>, v: f32, t: f32, px: f32, edge_m: f32) -> f32 {
    let sp = exp2(floor(log2(px) + 0.5)); // marks keep their size on screen at every zoom
    let far = 1.0 - smoothstep(1.5, 4.0, px);
    if far <= 0.0 {
        return 0.0;
    }
    var mark = 0.0;

    let row = floor(sn.y / sp);
    let run = v * 0.25;
    let len = clamp(run, sp * 2.0, sp * 9.0);
    let gap = sp * 26.0;
    let life_s = 2.4;
    let age = t / life_s + hash2(vec2<i32>(i32(row), 7), 811u);
    let born = i32(floor(age));
    let life = fract(age);
    let along = sn.x - v * life_s * (life - 0.5);
    let cell = vec2<i32>(i32(floor(along / gap)), i32(row));
    let seed = 821u + u32(born & 1023) * 7u;
    let start = hash2(cell, seed) * (gap - len);
    let x = along - f32(cell.x) * gap - start;
    // A glint grows from nothing and shrinks away, so none pops.
    let grown = len * smoothstep(0.0, 0.25, life) * (1.0 - smoothstep(0.75, 1.0, life));
    if hash2(cell, seed + 3u) < 0.10 + 0.16 * smoothstep(0.2, 2.0, v) && x >= 0.0 && x < grown {
        mark = 1.0;
    }

    if v > 0.25 && edge_m > 0.0 {
        let reach = 0.6 + v * 0.9;
        let si = 0.23 / v;
        let across = edge_m * sqrt(max(1.0 - si * si, 0.0)) / si; // downstream shift per metre out
        let gapr = max(0.9, px * 7.0);
        let ph = (sn.x - across * 0.45 + (gnoise(sn / 3.0, 881u) - 0.5) * 2.0) / gapr;
        let held = hash2(vec2<i32>(i32(floor(ph)), select(0, 1, sn.y > 0.0)), 883u);
        if fract(ph) < px / gapr * 1.2 && held < 0.4 && edge_m < reach * (0.5 + held) * (0.85 + 0.15 * sin(t * 3.0 + held * 40.0)) {
            mark = 1.0;
        }
    }
    return mark * far;
}

// How far white water is drawn out along the stream.
const FOAM_STRETCH: f32 = 1.9;

fn water_look(g: GroundSite) -> GOut {
    var out: GOut;
    let depth = max(g.wet_depth, 0.0);
    let px = max(g.art_px_m, 0.25);
    let shore_px = depth / max(g.bed_grad_m, 1e-3) / px;
    let detail_vis = 1.0 - smoothstep(1.8, 5.5, g.art_px_m);
    let f_spd = length(g.flow);
    // Waves break on open water only: a wide shallow ford is far from its banks too, but its
    // water runs (rivers carry flow; the sea and lakes don't here).
    let is_open_coast = g.bank_dist > 12.0 && g.bed + depth < g.sea + 0.3;

    // Colour holds still: light is absorbed with depth (Beer-Lambert), so shallows show the
    // bed and deep water goes dark, smoothly. The light pass steps it into the palette with
    // a world-fixed dither, so a level never flickers between shades.
    // Two absorption lengths (red/green light goes within metres, blue carries tens), so
    // water keeps darkening into deep pools and estuaries instead of flattening past ~7 m.
    let absorb = 0.55 * exp(-depth / WATER_ABSORB_M) + 0.45 * exp(-depth / (WATER_ABSORB_M * 9.0));
    var level = 0.6 + 2.7 * absorb;

    // The frame the pattern is laid out in: along (s) and across (n) the stream itself, so it
    // follows the bends. The sea and lakes have no stream: there a fixed frame, and the
    // current (an outflow) carries the pattern through it. (Turning world coordinates to face
    // the current broke the pattern to speckle: far from the origin a slight turn of the
    // current moves such a coordinate by hundreds of metres.)
    let speed = max(f_spd, 0.12);
    let sn = stream_coords(g.stream);
    let in_stream = g.stream != 0u;
    let s_m = select(dot(g.xz, vec2<f32>(0.8, 0.6)), sn.x, in_stream);
    let n_m = select(g.xz.x * 0.6 - g.xz.y * 0.8, sn.y, in_stream);
    let drift = select(g.flow, vec2<f32>(0.10, 0.07), f_spd < 0.05);
    let v_sn = select(
        vec2<f32>(dot(drift, vec2<f32>(0.8, 0.6)), drift.x * 0.6 - drift.y * 0.8),
        vec2<f32>(speed, 0.0),
        in_stream,
    );
    // Two kinds of motion make water read as flowing (not noise undulating in place):
    // 1. Things carried by the current - foam lines, slicks - are long and thin along the
    //    flow (Perlin & Neyret flow noise) and slide downstream at its speed.
    let q = vec2<f32>(s_m / CARRY_STRETCH, n_m);
    let v = vec2<f32>(v_sn.x / CARRY_STRETCH, v_sn.y);
    // Depth shades meet along the current, not at fixed contours: the same carried pattern
    // pushes each band edge up- or down-stream, so edges fray into streaks that drift.
    // (Broad streaks only: fine ones turn band edges into speckle.)
    let streaks = flow_fbm(q, v, g.time_s, 79u, 24.0, px * 3.0);
    level += (streaks - 0.5) * 0.5 * smoothstep(0.05, 0.4, f_spd);
    // 2. Standing waves stay put while the water runs through them: crests across the flow
    //    at the wavelength the speed sets (deep-water waves standing in a current of speed v:
    //    lambda = 2 pi v^2 / g), broken and bent by a slow noise so crests are short arcs,
    //    strongest in fast water. Their crests catch the sky, their troughs hold shade.
    let lam = clamp(6.2832 * speed * speed / 9.81, 0.5, 9.0);
    let bend = (gnoise(vec2<f32>(s_m / (lam * 3.0), n_m / (lam * 1.5)), 75u) - 0.5) * 5.0;
    let crest = cos(6.2832 * s_m / lam + bend + 0.6 * sin(g.time_s * 1.3));
    let break_up = gnoise(vec2<f32>(s_m / (lam * 2.0), n_m / lam), 77u);
    // They stand only near critical flow (Froude ~ 1: undular waves); slower water is glassy,
    // faster water tears into white instead (synth.wgsl river_rules).
    let fr = f_spd / sqrt(9.81 * max(depth, 0.05));
    let wave_amp = smoothstep(0.6, 0.95, fr) * (1.0 - smoothstep(1.5, 2.2, fr))
        * smoothstep(0.35, 0.6, break_up)
        * smoothstep(0.5 * px, 1.5 * px, lam * 0.25);
    // Only crests show (one shade up); troughs stay the water's own colour, so calm water
    // is calm and the eye reads a few bright arcs instead of a checkerboard of shades.
    if crest * wave_amp > 0.75 {
        level = min(level + 0.8, 3.4);
    }
    // Foam (white_plume: synth.wgsl river_rules - Froude, collars, wakes, falls - and the
    // surf zone, where waves break at depth < H / 0.78) is the same carried pattern pushed
    // past a lower threshold: clots crowd into rafts, so white
    // drifts, clumps and thins with the current and its edges are never straight.
    var foam = max(g.white_plume, 0.0);
    if is_open_coast {
        // Waves running into an outflowing current steepen (wave action is conserved; they
        // are blocked as the current nears a quarter of their speed), so they break over
        // deeper water across a river mouth: the white bar line.
        let c_w = sqrt(9.81 * max(depth, 0.3));
        let h_eff = SEA_WAVE_H_M * (1.0 + 2.5 * clamp(f_spd / c_w, 0.0, 0.25));
        let zone = h_eff / 0.78;
        if depth < zone {
            let x = depth / zone;
            let roll = fract(x * 3.0 + g.time_s * 0.12);
            foam = max(foam, select(0.25, 0.8, roll < mix(0.45, 0.15, x)) * (1.0 - x * 0.6));
        }
    }
    // White water is what a boat's wake is (`wake_paint` in art/canal.wgsl): soft clots that the
    // current carries, a pale rim round a white heart, crowding where the water is stirred and
    // thinning to flecks as it settles. They are drawn out along the stream only a little, and
    // never into lines.
    let drawn = vec2<f32>(s_m / FOAM_STRETCH, n_m);
    let sweep = vec2<f32>(v_sn.x / FOAM_STRETCH, v_sn.y);
    let clots = valve_flow(drawn, sweep, max(3.4, px * 6.0), g.time_s, 83u) * 0.65
        + valve_flow(drawn, sweep, max(1.15, px * 2.4), g.time_s, 89u) * 0.35;
    let boil = clamp((clots - 0.5) * 1.9 + 0.5, 0.0, 1.0);
    // It comes and goes along the stream in reaches, so no rapid is one even sheet.
    let reach = valve_flow(drawn, sweep, max(11.0, px * 14.0), g.time_s, 97u);
    let stir = min(foam, 0.85) * (0.55 + 0.9 * smoothstep(0.3, 0.7, reach));
    if foam > 0.03 && boil < stir * 0.55 {
        level = 5.0;
    } else if foam > 0.03 && boil < 0.1 + stir * 0.68 {
        level = max(level, 4.0);
    } else if in_stream && f_spd > 0.08 {
        // Calm water keeps its own colour; what moves on it is small and thin.
        level += current_marks(sn, speed, g.time_s, px, -g.bank_dist);
    }

    // A pale rim where water thins onto land.
    if shore_px < 0.9 {
        level = max(level, 3.6);
    }

    if g.white_plume < -0.06 {
        let plume = -g.white_plume;
        let p_noise = band_noise(g.xz, g.art_px_m, 97u);
        if plume + (p_noise - 0.5) * 0.35 > 0.48 {
            level = max(level, 3.5);
        } else if plume + (p_noise - 0.5) * 0.35 > 0.20 {
            level = max(level, 2.8);
        }
    }
    out.albedo = vec4<f32>(f32(MAT_WATER) / 255.0, clamp(level, 0.0, 5.0) / 5.0, 0.0, 0.0);
    out.normal = vec4<f32>(0.5, 1.0, 0.5, 0.20);
    return out;
}

// --- Land: where rock and tufts show -------------------------------------------------------

struct LandSite {
    eff_moist: f32,     // moisture after hollows and aspect
    crag_exposure: f32, // 0..1, how bare and broken the ground is
    is_cliff: bool,
    is_scree: bool,
    beach_zone: bool,
    stone_prob: f32,    // share of micro clumps that are stones
    clump_cell_m: f32,  // micro clump spacing (m)
}

// Rise over run from `slope` (1 - n.y).
fn slope_tan(s: f32) -> f32 {
    let c = max(1.0 - s, 0.05);
    return sqrt(max(1.0 / (c * c) - 1.0, 0.0));
}

fn land_site(g: GroundSite) -> LandSite {
    var l: LandSite;
    l.eff_moist = clamp(g.moist + g.concav * 0.14 - g.insolation * 0.05, 0.0, 1.0);
    l.crag_exposure = clamp(-g.concav * 1.45 + g.slope * 1.75 - l.eff_moist * 0.35, 0.0, 1.0);
    let rock_edge = 0.19 + 0.065 * vnoise(g.xz / 290.0, 85u);
    // Steep faces AND sharp convex ridge crests/arêtes break out into bare crag rock
    // (never low sandy beaches right near sea level, which otherwise draw a 1-dab dark wire line).
    let above_beach = g.bed > g.sea + 5.5;
    let ridge_crag = above_beach && g.concav < -0.14 && g.slope > 0.08 && l.eff_moist < 0.78;
    // A steep shore stays rock right down to the water: sea cliffs, not sand ramps.
    // Sea cliffs: steep ground in the lowest 60 m is wave- and salt-bared rock.
    let sea_cliff = g.bed < g.sea + 60.0 && slope_tan(g.slope) > 0.42 + 0.1 * vnoise(g.xz / 120.0, 87u);
    l.is_cliff = (g.slope > rock_edge && (above_beach || slope_tan(g.slope) > 0.6)) || (g.slope > 0.42) || ridge_crag || sea_cliff;
    // Talus / scree aprons skirt the foot of cliffs before transitioning to heath/forest.
    l.is_scree = !l.is_cliff && g.slope > rock_edge - 0.085 && g.bed > g.sea + 120.0;
    l.clump_cell_m = 3.6;
    l.beach_zone = g.bed < g.sea + 4.0 && l.eff_moist < 0.72 && slope_tan(g.slope) < 0.12;
    l.stone_prob = clamp(
        l.crag_exposure * 0.45
        + select(0.0, 0.28, l.is_scree)
        + select(0.0, 0.22, g.bank_dist < 16.0 && !l.beach_zone)
        + select(0.0, 0.025, l.beach_zone),
        0.005,
        0.72,
    );
    return l;
}

// Height of the micro-relief the engine marches (0 = none). Clumps show only while they span
// a few pixels: smaller, they would alias as the camera turns. Lush ground is tuftier.
fn micro_amp_at(g: GroundSite, l: LandSite) -> f32 {
    let micro_vis = micro_vis_at(g.art_px_m);
    if micro_vis <= 0.01 || l.is_cliff {
        return 0.0;
    }
    let clump_px = smoothstep(2.0, 3.5, l.clump_cell_m / g.art_px_m);
    if l.beach_zone {
        return micro_vis * clump_px * 0.35;
    }
    return micro_vis * clump_px * mix(0.45, 1.35, smoothstep(0.22, 0.72, l.eff_moist));
}

// How strongly the micro-relief tilts the normal, per unit of its gradient and amplitude.
const MICRO_NORMAL_TILT: f32 = 0.08;

// --- Habitats: what grows and lies on the ground ---------------------------------------------

// The ground of a habitat: a base, patches of a second thing, and flecks of a third.
struct HabitatMix {
    base: u32,
    second: u32,
    second_share: f32,
    patch_m: f32,  // patch spacing (m)
    fleck: u32,
    fleck_share: f32,
}

// Sea, rocky shore, beach and dunes: ground the waves and the wind keep bare.
fn habitat_is_strand(h: u32) -> bool {
    return h <= 1u || (h >= 6u && h <= 8u);
}

// Open ground, by habitat (worldgen landscape.rs `Habitat`). `open` is plain turf, drier or
// lusher with the site's moisture.
fn habitat_mix(h: u32, open: u32) -> HabitatMix {
    switch h {
        case 2u: { return HabitatMix(open, MAT_LUSH, 0.35, 14.0, MAT_MARSH, 0.15); } // lake shore
        case 3u: { return HabitatMix(open, MAT_LUSH, 0.35, 14.0, MAT_MARSH, 0.15); } // tarn shore
        case 4u: { return HabitatMix(open, MAT_LUSH, 0.35, 14.0, MAT_MARSH, 0.15); } // riverside
        case 5u: { return HabitatMix(MAT_TURF, MAT_ROCK, 0.28, 12.0, MAT_BLOOM, 0.05); } // sea cliff top
        case 6u: { return HabitatMix(MAT_ROCK, MAT_LICHEN, 0.3, 9.0, MAT_RUBBLE, 0.2); } // rocky shore
        case 7u: { return HabitatMix(MAT_SAND, MAT_MARRAM, 0.25, 12.0, MAT_RUBBLE, 0.05); } // beach
        case 8u: { return HabitatMix(MAT_SAND, MAT_MARRAM, 0.5, 10.0, MAT_MOOR, 0.08); } // dunes
        case 9u: { return HabitatMix(MAT_MARSH, MAT_PEAT, 0.22, 9.0, MAT_LING, 0.12); } // salt marsh
        case 10u: { return HabitatMix(MAT_PEAT, MAT_MARSH, 0.4, 9.0, MAT_LUSH, 0.1); } // mangrove
        case 11u: { return HabitatMix(MAT_REED, MAT_PEAT, 0.2, 8.0, MAT_MARSH, 0.2); } // reedbed
        case 12u: { return HabitatMix(MAT_MARSH, MAT_REED, 0.4, 16.0, MAT_MOSS, 0.15); } // fen
        case 13u: { return HabitatMix(MAT_MOOR, MAT_PEAT, 0.3, 8.0, MAT_MOSS, 0.3); } // bog
        case 14u: { return HabitatMix(MAT_MARSH, MAT_PEAT, 0.3, 9.0, MAT_MOSS, 0.2); } // swamp wood
        case 15u: { return HabitatMix(MAT_LUSH, MAT_MARSH, 0.25, 14.0, MAT_BLOOM, 0.03); } // riverside wood
        case 16u: { return HabitatMix(open, MAT_LUSH, 0.25, 22.0, MAT_BLOOM, 0.04); } // mixed broadleaf
        case 17u: { return HabitatMix(MAT_TURF, open, 0.4, 26.0, MAT_LITTER, 0.1); } // beech wood
        case 18u: { return HabitatMix(open, MAT_BRACKEN, 0.38, 18.0, MAT_MOOR, 0.12); } // oak and birch
        case 19u: { return HabitatMix(open, MAT_LING, 0.36, 16.0, MAT_NEEDLES, 0.12); } // pine wood
        case 20u: { return HabitatMix(MAT_LUSH, MAT_MOSS, 0.35, 14.0, MAT_BRACKEN, 0.14); } // temperate rainforest
        case 21u: { return HabitatMix(open, MAT_MOSS, 0.25, 14.0, MAT_NEEDLES, 0.12); } // mountain conifers
        case 22u: { return HabitatMix(MAT_TURF, MAT_FLOOR, 0.38, 9.0, MAT_RUBBLE, 0.12); } // dwarf scrub
        case 23u: { return HabitatMix(MAT_MOSS, MAT_LICHEN, 0.35, 14.0, MAT_NEEDLES, 0.15); } // taiga
        case 24u: { return HabitatMix(MAT_STEPPE, MAT_FLOOR, 0.3, 9.0, MAT_LITTER, 0.1); } // evergreen oak
        case 25u: { return HabitatMix(MAT_STEPPE, MAT_FLOOR, 0.42, 7.0, MAT_BLOOM, 0.05); } // maquis
        case 26u: { return HabitatMix(MAT_STEPPE, MAT_RUBBLE, 0.28, 7.0, MAT_LING, 0.14); } // garrigue
        case 27u: { return HabitatMix(MAT_STEPPE, MAT_MOOR, 0.35, 18.0, MAT_LITTER, 0.1); } // dry woodland
        case 28u: { return HabitatMix(MAT_LUSH, MAT_MOSS, 0.25, 14.0, MAT_BRACKEN, 0.1); } // subtropical forest
        case 29u: { return HabitatMix(MAT_TURF, MAT_STEPPE, 0.18, 16.0, MAT_BLOOM, 0.09); } // chalk grassland
        case 30u: { return HabitatMix(MAT_MOOR, MAT_GRASS, 0.38, 18.0, MAT_BRACKEN, 0.12); } // acid grassland
        case 31u: { return HabitatMix(MAT_LING, MAT_MOOR, 0.3, 11.0, MAT_GRASS, 0.12); } // heathland
        case 32u: { return HabitatMix(MAT_MOOR, MAT_LING, 0.32, 38.0, MAT_PEAT, 0.07); } // moorland
        case 33u: { return HabitatMix(MAT_STEPPE, MAT_MOOR, 0.4, 30.0, MAT_BLOOM, 0.03); } // steppe
        case 34u: { return HabitatMix(MAT_STEPPE, MAT_SAND, 0.35, 20.0, MAT_RUBBLE, 0.08); } // semi-desert
        case 35u: { return HabitatMix(MAT_SAND, MAT_MUD, 0.2, 24.0, MAT_SNOW, 0.2); } // salt flat
        case 36u: { return HabitatMix(MAT_SOIL, MAT_STEPPE, 0.35, 14.0, MAT_RUBBLE, 0.12); } // badlands
        case 37u: { return HabitatMix(MAT_TURF, MAT_LUSH, 0.3, 14.0, MAT_BLOOM, 0.1); } // alpine meadow
        case 38u: { return HabitatMix(MAT_HEATHER, MAT_LICHEN, 0.35, 10.0, MAT_RUBBLE, 0.14); } // alpine heath
        case 39u: { return HabitatMix(MAT_RUBBLE, MAT_LICHEN, 0.42, 9.0, MAT_TURF, 0.04); } // fell field
        case 40u: { return HabitatMix(MAT_RUBBLE, MAT_ROCK, 0.3, 13.0, MAT_LICHEN, 0.1); } // scree
        case 41u: { return HabitatMix(MAT_ROCK, MAT_RUBBLE, 0.25, 10.0, MAT_GRASS, 0.12); } // cliff
        case 42u: { return HabitatMix(MAT_RUBBLE, MAT_TURF, 0.32, 5.0, MAT_ROCK, 0.12); } // limestone pavement
        case 44u: { return HabitatMix(MAT_LICHEN, MAT_MOOR, 0.35, 16.0, MAT_PEAT, 0.08); } // tundra
        default: { return HabitatMix(open, open, 0.0, 20.0, open, 0.0); }
    }
}

// The floor under a closed canopy.
fn habitat_floor(h: u32) -> HabitatMix {
    switch h {
        case 14u: { return HabitatMix(MAT_PEAT, MAT_MARSH, 0.4, 9.0, MAT_MOSS, 0.2); } // swamp wood
        case 15u: { return HabitatMix(MAT_LUSH, MAT_FLOOR, 0.35, 12.0, MAT_PEAT, 0.08); } // riverside wood
        case 17u: { return HabitatMix(MAT_LITTER, MAT_FLOOR, 0.25, 12.0, MAT_MOSS, 0.08); } // beech wood
        case 18u: { return HabitatMix(MAT_FLOOR, MAT_BRACKEN, 0.4, 13.0, MAT_LITTER, 0.12); } // oak and birch
        case 19u: { return HabitatMix(MAT_NEEDLES, MAT_FLOOR, 0.28, 11.0, MAT_LING, 0.1); } // pine wood
        case 20u: { return HabitatMix(MAT_MOSS, MAT_FLOOR, 0.35, 11.0, MAT_BRACKEN, 0.14); } // temperate rainforest
        case 21u: { return HabitatMix(MAT_NEEDLES, MAT_MOSS, 0.3, 11.0, MAT_FLOOR, 0.15); } // mountain conifers
        case 23u: { return HabitatMix(MAT_MOSS, MAT_NEEDLES, 0.35, 12.0, MAT_LICHEN, 0.15); } // taiga
        case 24u: { return HabitatMix(MAT_LITTER, MAT_FLOOR, 0.35, 11.0, MAT_STEPPE, 0.1); } // evergreen oak
        case 27u: { return HabitatMix(MAT_STEPPE, MAT_LITTER, 0.35, 12.0, MAT_FLOOR, 0.12); } // dry woodland
        default: { return HabitatMix(MAT_FLOOR, MAT_LITTER, 0.3, 13.0, MAT_MOSS, 0.1); }
    }
}

// Which of the mix lies at a dab. Patches wander at their own size and at half of it; `seed`
// is noise a few art pixels across. Patches too small to draw give way to the base, so far
// views settle on each habitat's own colour instead of speckling.
fn habitat_pick(m: HabitatMix, xz: vec2<f32>, px: f32, seed: f32) -> u32 {
    let vis = smoothstep(1.5, 4.0, m.patch_m / px);
    let p = vnoise(xz / m.patch_m, 121u) * 0.6 + vnoise(xz / (m.patch_m * 0.45), 123u) * 0.4 + (seed - 0.5) * 0.25;
    if p > 1.0 - vis * (0.5 + (m.second_share - 0.5) * 0.65) {
        return m.second;
    }
    let fine = hash2(clump_cell(xz, max(1.4, px), 1), 125u);
    if fine < m.fleck_share * (1.0 - smoothstep(1.5, 5.0, px)) {
        return m.fleck;
    }
    return m.base;
}

// --- Land: one material per dab (ADR 0028 §3) --------------------------------------------

struct GroundLook {
    mat: u32,
    surf_class: f32, // 0.50 land, 0.76 cliff / crag (the light pass draws crag lips on it)
    ao: f32,         // contact shade
    tone: f32,       // extra tone on top of the marks (crowns, settlement wear)
    cell_seed: f32,  // band-limited world noise used to fray borders
    pick: f32,       // threshold jitter
    canopy: f32,     // forest canopy over this ground (0 none): the engine draws far trees here
    from_cover: bool, // the material came from land cover (not rock, strand or mud)
}

// `pick` jitters thresholds by world-fixed noise band-limited to the art pixel, so borders
// interleave as tufts instead of blending colours, are ragged at two pixels and up, and stay
// put as the camera turns or zooms.
fn ground_material(g: GroundSite, l: LandSite, micro: MicroSample) -> GroundLook {
    var o: GroundLook;
    let micro_vis = micro_vis_at(g.art_px_m);
    let macro_patch = macro_patch_at(g.xz);
    o.cell_seed = band_noise(g.xz, g.art_px_m, 47u);
    o.pick = (o.cell_seed - 0.5) * 0.16 + macro_patch * 0.05;
    o.mat = MAT_STEPPE;
    o.surf_class = 0.50;
    o.ao = 0.0;
    o.tone = 0.0;
    o.canopy = 0.0;
    o.from_cover = false;
    let pick = o.pick;
    let habitat = habitat_at(g.xz, g.art_px_m);

    if g.bank_dist < -0.35 && g.bed > g.sea + 1.5 {
        // Emergent mid-stream boulder or cobble bar inside an active river channel: wet dark river stone!
        o.mat = MAT_ROCK;
        o.tone = select(-0.45, 0.10, g.concav < -0.18);
        o.ao = 0.18;
        o.surf_class = 0.76;
    } else if l.is_cliff {
        o.mat = MAT_ROCK;
        // Organic crag shading from physical curvature & irregular rock-mass noise
        // (no fract(bed) contour rings!).
        let in_chute = g.concav > 0.16 && g.slope > 0.22;
        let fissure = vnoise(g.xz / 145.0, 89u) * 0.6 + vnoise(g.xz / 48.0, 91u) * 0.4;
        if in_chute || fissure < 0.22 {
            o.ao = select(0.20, 0.32, in_chute);
        } else if g.concav < -0.18 {
            o.tone = 0.45; // wind-scoured convex rock rib catches light
        }
        let facet = band_noise(g.xz, g.art_px_m, 93u);
        if facet > 0.72 {
            o.tone -= 0.35;
        }
        o.surf_class = 0.76;
    } else if l.is_scree && (o.cell_seed > 0.56 - g.slope * 0.65 || (micro.is_stone && micro_vis > 0.15)) {
        // Broken scree & talus apron at cliff feet: clustered boulders and rubble before meadow/forest.
        o.mat = select(MAT_RUBBLE, MAT_ROCK, vnoise(g.xz / 13.0, 127u) + pick > 0.62);
        o.tone = select(-0.25, 0.15, o.cell_seed > 0.75);
        o.surf_class = 0.76;
    } else if g.bank_feat > 1.5 {
        // A boulder standing out of the stream (synth.wgsl river_rules).
        o.mat = MAT_ROCK;
        o.surf_class = 0.76;
    } else if micro.is_stone && micro_vis > 0.15 && micro.h > 0.18 {
        o.mat = MAT_ROCK;
        o.surf_class = 0.76;
    } else if habitat_is_strand(habitat) && g.bed + pick * 6.0 < g.sea + 3.0 && l.eff_moist < 0.72 && slope_tan(g.slope) + pick * 0.4 < 0.11 {
        // A strand only where the shore is gentle; a low fen or meadow behind it keeps its
        // own ground.
        o.mat = MAT_SAND;
    } else if g.bed + pick * 4.0 < g.sea + 2.0 && slope_tan(g.slope) > 0.22 {
        // Steep low shore: a wave-washed rock platform and boulders, not sand.
        // Weed hangs on it up to about the high-tide line.
        o.mat = select(MAT_ROCK, MAT_WRACK, g.bed + pick * 5.0 < g.sea + 0.9);
        o.surf_class = 0.76;
        o.tone = select(-0.2, 0.2, o.cell_seed > 0.6);
    } else if g.bank_dist + pick * 6.0 < 8.5 && g.bank_feat > 0.26 && micro_vis > 0.15 {
        // Cut bank on the outside of a bend: warm eroded earth ribbon with grouped rock outcrops
        // (avoids cold purple-grey MAT_MUD asphalt collars framing inland streams).
        let outcrop = vnoise(g.xz / 18.0, 113u) > 0.68 || g.slope > 0.24;
        o.mat = select(MAT_SOIL, MAT_ROCK, outcrop);
        o.ao = 0.12;
    } else if g.bank_dist + pick * 6.0 < 12.0 && g.bank_feat < -0.20 && micro_vis > 0.15 {
        // Point bar on the inside of a bend: calm warm sand/shingle crescent with occasional pebbles.
        let pebble = micro.is_stone && micro.h > 0.42;
        o.mat = select(MAT_SAND, MAT_ROCK, pebble);
    } else if g.bank_dist + pick * 7.0 < 2.8 && micro_vis > 0.22 {
        // Gentle stream margin: warm sandy soil on drier banks, lush turf/marsh only where wet.
        o.mat = select(MAT_SAND, MAT_SOIL, l.eff_moist > 0.58);
    } else {
        // Ground follows worldgen's habitat; moisture only varies the shade of plain turf.
        // Under a forest canopy lies that wood's own floor, so gaps between crowns don't read
        // as lawn.
        o.from_cover = true;
        let cv = cover_at(g.xz);
        let m_pick = l.eff_moist + pick * 0.75;
        var open_mat = MAT_GRASS;
        if m_pick < 0.36 {
            open_mat = MAT_STEPPE;
        } else if m_pick > 0.62 {
            open_mat = MAT_LUSH;
        }
        switch cv.kind {
            case 8u: {
                o.mat = MAT_SNOW;
            }
            case 9u: { // open fertile floodplain
                o.mat = MAT_LUSH;
            }
            default: {
                o.mat = habitat_pick(habitat_mix(habitat, open_mat), g.xz, g.art_px_m, o.cell_seed);
                // Crags stand out of any thin-soiled ground.
                if cv.kind == COVER_BARE && l.crag_exposure + pick > 0.45 {
                    o.mat = MAT_ROCK;
                }
                let canopy = cv.canopy * settlement_keep(g.xz - u.origin.xz);
                // Under bare deciduous crowns in winter the floor shows only in patches.
                let bare = species_is_deciduous(cv.sp_a) && cv.sp_a != SP_LARCH && leaf_amount(0.0) < 0.3;
                if bare {
                    o.mat = MAT_GRASS;
                }
                if canopy + pick * 1.4 > select(0.5, 0.85, bare) {
                    // From far off the floor is only the shade at a wood's edge.
                    o.mat = select(habitat_pick(habitat_floor(habitat), g.xz, g.art_px_m, o.cell_seed), MAT_FLOOR, far_view(g.art_px_m) > o.cell_seed);
                }
                o.canopy = canopy;
            }
        }
    }
    return o;
}

// --- Worked ground close up ------------------------------------------------------------------
//
// Trodden earth and paving are made things, with sizes people know: a stone is a stone's
// size, a rut is a wheel wide. So close up they are drawn as those things, on calm ground, and
// not as noise. Sizes share the exaggeration of people and houses (about 2).

// Surface class of ground with a shape of its own: the light pass adds no facets to it.
const SURF_WORKED: f32 = 0.55;

struct Worked {
    mat: u32,
    tone: f32,
    tilt: vec2<f32>, // of the normal, x and z
}

// How far (m) the edge of anything worn or laid strays from the line it was planned on.
fn edge_wander(xz: vec2<f32>) -> f32 {
    return (vnoise(xz / 5.5, 141u) - 0.5) * 3.4 + (vnoise(xz / 1.7, 142u) - 0.5) * 1.3 + (vnoise(xz / 0.5, 143u) - 0.5) * 0.35;
}

// Bare earth: broad damp and dry patches, small scuffs, and a scatter of pebbles and straw.
fn earth_look(xz: vec2<f32>, px: f32) -> Worked {
    var o = Worked(MAT_SOIL, 0.0, vec2<f32>(0.0));
    let near = 1.0 - smoothstep(0.14, 0.34, px);
    o.tone = (vnoise(xz / 4.3, 151u) - 0.5) * 1.3 + (vnoise(xz / 1.3, 152u) - 0.5) * 0.7;
    if near <= 0.0 {
        return o;
    }
    o.tone += ((vnoise(xz / 0.45, 153u) - 0.5) * 1.3 + (vnoise(xz / 0.16, 163u) - 0.5) * 0.7) * near;
    let cell = 0.62;
    let base = vec2<i32>(floor(xz / cell));
    for (var k = 0; k < 9; k++) {
        let c = base + vec2<i32>(k % 3 - 1, k / 3 - 1);
        let r = hash2(c, 154u);
        // Pebbles keep company; straw blows about.
        let some = 0.12 + 0.34 * smoothstep(0.45, 0.8, vnoise(vec2<f32>(c) * cell / 3.1, 155u));
        let at = (vec2<f32>(c) + vec2<f32>(hash2(c, 156u), hash2(c, 157u))) * cell;
        let d = xz - at;
        if r < some * near {
            let rad = 0.05 + 0.11 * hash2(c, 158u) * hash2(c, 159u) + 0.3 * px;
            if dot(d, d) < rad * rad {
                o.mat = select(MAT_SOIL, MAT_RUBBLE, hash2(c, 160u) < 0.55);
                o.tone = 0.5 + hash2(c, 161u) * 0.7;
                o.tilt = d / rad * 0.7;
            }
        } else if r > 1.0 - 0.09 * near {
            let a = hash2(c, 162u) * 6.2832;
            let along = dot(d, vec2<f32>(cos(a), sin(a)));
            let across = dot(d, vec2<f32>(-sin(a), cos(a)));
            if abs(along) < 0.16 && abs(across) < 0.5 * px {
                o.mat = MAT_THATCH;
                o.tone = 0.6;
            }
        }
    }
    return o;
}

// Fieldstones trodden into the earth, each the shape it was found, no rows. Mostly it is still
// the earth one sees: stones lie in patches, sunk and lost where most feet go, and the whole
// stays within a shade or so, so that people and things stand out from it.
fn paving_look(q: vec2<f32>, xz: vec2<f32>, px: f32, inside: f32) -> Worked {
    var o = earth_look(xz, px);
    let near = 1.0 - smoothstep(0.15, 0.27, px);
    let size = 0.92;
    let g = q / size;
    let base = vec2<i32>(floor(g));
    // The nearest stone's middle, and how far it is to the joint with the next.
    var d1 = 1e9;
    var id = base;
    var to = vec2<f32>(0.0);
    for (var k = 0; k < 9; k++) {
        let c = base + vec2<i32>(k % 3 - 1, k / 3 - 1);
        let m = vec2<f32>(c) + 0.5 + (vec2<f32>(hash2(c, 173u), hash2(c, 174u)) - 0.5) * 0.72 - g;
        let d = dot(m, m);
        if d < d1 {
            d1 = d;
            id = c;
            to = m;
        }
    }
    var joint = 1e9;
    for (var k = 0; k < 25; k++) {
        let c = id + vec2<i32>(k % 5 - 2, k / 5 - 2);
        if all(c == id) {
            continue;
        }
        let m = vec2<f32>(c) + 0.5 + (vec2<f32>(hash2(c, 173u), hash2(c, 174u)) - 0.5) * 0.72 - g;
        joint = min(joint, dot((to + m) * 0.5, normalize(m - to)));
    }
    let own = hash2(id, 177u);
    let edge = joint * size - 0.03 - 0.06 * own - (vnoise(xz / 0.21, 175u) - 0.5) * 0.07;
    let mid = xz + to * size;
    let worn = vnoise(mid / 7.5, 171u) * 0.65 + vnoise(mid / 2.4, 172u) * 0.35;
    if worn + (own - 0.5) * 0.30 > 0.47 + 0.10 * min(inside, 3.0) / 3.0 {
        return o;
    }
    let patch_tone = (vnoise(xz / 4.3, 178u) - 0.5) * 0.7;
    if edge < 0.35 * px {
        o.tone = mix(o.tone, -0.75, near);
        return o;
    }
    o.mat = select(MAT_SOIL, MAT_RUBBLE, hash2(id, 180u) < 0.10);
    o.tone = 0.25 + patch_tone + (own - 0.5) * mix(0.3, 0.7, near);
    o.tilt = -to * (1.0 - smoothstep(0.03, 0.2, edge)) * 0.5 * near;
    return o;
}

// Far crowns drawn on the ground (engine handover, canopy.wgsl) read this much steeper than
// their height field, as the canopy's own shading would show them.
const CANOPY_RELIEF: f32 = 2.0;

// Settlement plots (settlement.rs writes them into `deco`).
const PLOT_YARD: f32 = 1.0;
const PLOT_GARDEN: f32 = 2.0;
const PLOT_GREEN: f32 = 3.0;
const PLOT_FOOTPRINT: f32 = 4.0;
const PLOT_FIELD: f32 = 5.0;
const PLOT_TOFT: f32 = 6.0;
const PLOT_PAVED: f32 = 7.0;
const PLOT_BANK: f32 = 8.0;
// A field strip as ploughed (m, as drawn), and how far its ends swing: teams of oxen turned
// early, which bent old strips into a long S.
const STRIP_M: f32 = 14.0;
const STRIP_SWING: f32 = 0.09;

// How far from the water the bank stays green (m): a rush-grown edge that swells and pinches
// out along the stream, not a collar of one width.
fn bank_green_m(xz: vec2<f32>, seed: f32) -> f32 {
    let swell = vnoise(xz / 47.0, 131u) * 0.6 + vnoise(xz / 17.0, 133u) * 0.4;
    return 1.5 + 30.0 * max(swell - 0.3, 0.0) + (seed - 0.5) * 7.0;
}

// --- Buildings from afar -----------------------------------------------------------------
//
// Once a building is about two art pixels wide it is no longer traced (art/houses.wgsl): the
// ground draws it, the way it draws far crowns. It is still the same gabled volume, met where
// the line of sight through the dab meets it, with the same slopes to the sun, the same
// materials and its own shadow, so one building at a time changes hands without a jump. What
// is under construction or in ruins shows as a share of its dabs.

// Where a line rising from ground point `p` (building's frame: x along, y across; `lean` m
// aside per m up) comes out of a gabled volume: the height (< 0 for none) and the normal there.
fn gable_hit(p: vec2<f32>, lean: vec2<f32>, half: vec2<f32>, wall: f32, roof: f32) -> vec4<f32> {
    var best = vec4<f32>(-1.0, 0.0, 1.0, 0.0);
    let rise = roof / half.y;
    for (var s = -1.0; s < 2.0; s += 2.0) {
        let den = 1.0 + s * rise * lean.y;
        let h = (wall + roof - s * rise * p.y) / select(den, 1e-3, abs(den) < 1e-3);
        let at = p + lean * h;
        if h > best.x && h >= wall && s * at.y >= 0.0 && abs(at.x) <= half.x {
            best = vec4<f32>(h, normalize(vec3<f32>(0.0, 1.0, s * rise)));
        }
    }
    let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), lean > vec2<f32>(0.0));
    let up = (side * half - p) / select(lean, vec2<f32>(1e-3), abs(lean) < vec2<f32>(1e-3));
    if up.y > best.x && up.y <= wall && abs(p.x + lean.x * up.y) <= half.x {
        best = vec4<f32>(up.y, 0.0, 0.0, side.y);
    }
    let across = abs(p.y + lean.y * up.x);
    if up.x > best.x && across <= half.y && up.x <= wall + roof * (1.0 - across / half.y) {
        best = vec4<f32>(up.x, side.x, 0.0, 0.0);
    }
    return best;
}

struct FarRoof {
    mat: u32,     // 0: no building here
    tone: f32,
    n: vec3<f32>, // world
    shade: f32,   // how deep the dab lies in the shadow of buildings, 0 or 1
}

fn far_roof(lp: vec2<f32>, px: f32, cell_seed: f32) -> FarRoof {
    var o = FarRoof(0u, 0.0, vec3<f32>(0.0, 1.0, 0.0), 0.0);
    let to_eye = u.eye.xz / max(u.eye.y, 0.25);
    let to_sun = u.sun.xz / max(u.sun.y, 0.25);
    var high = 0.0;
    for (var t = 0u; t < deco.counts.w; t++) {
        if !in_box(lp, deco_town(t, 0u)) {
            continue;
        }
        let span = vec2<u32>(deco_town(t, 1u).yz);
        for (var g = span.x; g < span.y; g++) {
            if !in_box(lp, deco_group(g, 0u)) {
                continue;
            }
            let rng = vec2<u32>(deco_group(g, 1u).xy);
            for (var k = rng.x; k < rng.y; k++) {
                let a = deco_roof(k, 0u);
                let b = deco_roof(k, 1u);
                let look = u32(b.w);
                let undone = f32((look >> 4u) & 31u) / 31.0;
                let ruin = f32((look >> 9u) & 31u) / 31.0;
                let age = f32((look >> 14u) & 31u) / 31.0;
                let own = f32((look >> 19u) & 31u) / 31.0 - 0.5;
                // Swollen as a trace swells it (house_fields.wgsl `trace_house`), and never under
                // a pixel, so the roofs of a street run together into rows.
                let pitch = b.z / b.x;
                let swell = 0.3 * px;
                let half = max(vec2<f32>(a.w, b.x) + swell, vec2<f32>(px * 0.55));
                let wall = b.y + swell * (sqrt(1.0 + pitch * pitch) - pitch);
                let roof = pitch * half.y;
                let along = vec2<f32>(cos(a.z), sin(a.z));
                let across = vec2<f32>(-along.y, along.x);
                let d = lp - a.xy;
                let p = vec2<f32>(dot(d, along), dot(d, across));
                // How much of it stands.
                let stands = min(1.0 - undone, 1.0 - ruin * 0.9);
                if cell_seed > stands * 1.02 {
                    continue;
                }
                let sunward = gable_hit(p, vec2<f32>(dot(to_sun, along), dot(to_sun, across)), half, wall, roof);
                if sunward.x > 0.0 {
                    o.shade = 1.0;
                }
                let lean = vec2<f32>(dot(to_eye, along), dot(to_eye, across));
                var hit = gable_hit(p, lean, half, wall, roof);
                if hit.x <= high {
                    continue;
                }
                high = hit.x;
                // A wall too low for a pixel of its own is lost under the eaves.
                if hit.z < 0.05 && b.y < px * (0.9 + 0.5 * own) {
                    let side = select(-1.0, 1.0, p.y + lean.y * hit.x > 0.0);
                    hit = vec4<f32>(hit.x, normalize(vec3<f32>(0.0, 1.0, side * pitch)));
                }
                o.n = vec3<f32>(along.x * hit.y + across.x * hit.w, hit.z, along.y * hit.y + across.y * hit.w);
                if hit.z > 0.05 && undone < 0.25 && ruin < 0.35 {
                    let kind = look & 3u;
                    o.mat = select(select(MAT_ROCK, MAT_TILE, kind == 1u), MAT_THATCH, kind == 0u);
                    o.tone = select(-0.3 * age, 0.35 - 0.9 * age, kind == 0u) + own * 0.45 + (cell_seed - 0.5) * 0.3;
                } else if hit.z > 0.05 {
                    // Bare rafters, or what is left of them.
                    o.mat = MAT_BARK;
                    o.tone = own * 0.5 - 0.2;
                } else {
                    let kind = (look >> 2u) & 3u;
                    o.mat = select(MAT_PLASTER, MAT_BARK, kind == 2u);
                    if kind == 1u && cell_seed < 0.4 {
                        o.mat = MAT_ROCK;
                    }
                    o.tone = -0.35 - 0.5 * age + own * 0.6;
                }
            }
        }
    }
    if o.mat != 0u {
        // A slope turned from the sun is darker by its normal alone; a wall also lies in shade.
        o.shade = select(0.0, 0.5, o.n.y < 0.05 && dot(o.n, u.sun.xyz) < 0.05);
    }
    return o;
}

// The last word on a ground dab, after the engine has drawn far crowns over it
// (`on_canopy`; their tone is already in `look.tone`): wet stream margins, snow, settlement
// wear and the tone marks. `n` is the normal the light pass will use. Returns the G-buffer
// without its dab.
fn ground_finish(g: GroundSite, look_in: GroundLook, n: vec3<f32>, on_canopy: bool) -> GOut {
    var look = look_in;
    let micro_vis = micro_vis_at(g.art_px_m);
    let macro_patch = macro_patch_at(g.xz);
    let broad_patch = broad_patch_at(g.xz);
    let art_px_m = g.art_px_m;
    let xz = g.xz;
    let cell_seed = look.cell_seed;
    var mat = look.mat;
    var surf_class = look.surf_class;
    var ao = look.ao;

    // Subtle damp waterline darkening only right at bare rock/sand/mud edges (never muddy grey grass).
    let is_bare_shore = mat == MAT_ROCK || mat == MAT_SAND || mat == MAT_MUD;
    let wet_rim = is_bare_shore && ((g.bank_dist < 2.2 && g.bank_dist >= 0.0) || (g.bed < g.sea + 0.9 && g.wet_depth <= 0.0));
    if wet_rim && micro_vis > 0.18 {
        ao = max(ao, 0.09);
    }
    if look.from_cover && !on_canopy && g.bank_dist < bank_green_m(xz, cell_seed) && micro_vis > 0.2 {
        let marsh_patch = vnoise(xz / 42.0, 67u) + (cell_seed - 0.5) * 0.25;
        mat = select(MAT_LUSH, MAT_MARSH, marsh_patch > 0.60);
    }

    // Alpine snow: clings in concave couloirs, bowls & upper benches while steep dark rock ribs
    // and cliff risers poke cleanly through.
    let snow_line = 1320.0 - g.concav * 380.0 + macro_patch * 280.0 + broad_patch * 180.0;
    let snow_holds = n.y > 0.54 && !(g.concav < -0.22 && g.slope > 0.28);
    if g.bed + look.pick * 160.0 > snow_line && snow_holds {
        mat = MAT_SNOW;
        surf_class = 0.50;
        ao = min(ao, 0.08);
    }

    // Settlement ground: worn paths, yards, gardens and the green (ADR 0028 §8). Every
    // edge is jittered by the same band-limited seed, so worn ground frays into grass as
    // clusters.
    let lp = xz - u.origin.xz;
    let fray = (cell_seed - 0.5) * 2.2 * art_px_m;
    // How what is worn or made gives way to the land beside it: its edge wanders, and breaks up
    // into patches where the land's own cover comes back. One measure (-0.5 to 0.5) for them all,
    // so that where two of them meet they thin out alike.
    let creep_in = vnoise(xz / 9.0, 104u) * 0.55 + vnoise(xz / 2.7, 105u) * 0.3 + cell_seed * 0.15 - 0.5;
    let wander = edge_wander(xz) * (1.0 - far_view(art_px_m));
    var deco_tone = 0.0;
    var paved = false;
    var earth = false;   // bare ground close enough to show what lies on it
    var worked = false;
    var tilt = vec2<f32>(0.0);
    // Marks spread, and are lost, in patches: at each spot at its own moment.
    let moment = clamp((vnoise(xz / 7.0, 99u) * 0.75 + cell_seed * 0.25 - 0.1) / 0.8, 0.0, 0.99);
    // Only the towns and groups whose box holds this pixel, plots first and then paths, so
    // later marks win.
    for (var t = 0u; t < deco.counts.w; t++) {
    if !in_box(lp, deco_town(t, 0u)) {
        continue;
    }
    let span = vec2<u32>(deco_town(t, 1u).xy);
    let groups = span.y - span.x;
    for (var gi = 0u; gi < groups * 2u; gi++) {
        let grp = span.x + gi % groups;
        if !in_box(lp, deco_group(grp, 0u)) {
            continue;
        }
        let row = deco_group(grp, 1u);
        let rng = vec4<u32>(row);
        let path_hw = select(3.45, fract(row.x) * 16.0, fract(row.x) > 0.0);
        if gi < groups {
            for (var k = rng.z; k < rng.w; k++) {
                let q = plot_local(lp, k);
                let half = deco_plot(k, 1u).xy;
                let there = deco_plot(k, 1u).z; // how much of it is there
                let kind = deco_plot(k, 0u).w;
                let out_d = max(abs(q.x) - half.x, abs(q.y) - half.y);
                if kind == PLOT_FOOTPRINT {
                    // Contact shade: a crisp one-to-two pixel dark band hugging the walls, while
                    // there are pixels to spare for it.
                    if min(half.x, half.y) > art_px_m && out_d > 0.0 && out_d < max(art_px_m * 1.5, 1.2) && moment < there {
                        ao = 0.3;
                    }
                    continue;
                }
                if kind == PLOT_FIELD && out_d + fray * 1.5 < 0.0 {
                    // A furlong: strips side by side, each household's its own crop, ridged
                    // along their length; the grass balks between them hold the lines.
                    let bend = STRIP_SWING * half.x * sin(q.x / half.x * 3.14159);
                    let v = (q.y + half.y + bend) / STRIP_M;
                    let strip = floor(v);
                    let from_balk = (0.5 - abs(v - strip - 0.5)) * STRIP_M;
                    let headland = half.x - abs(q.x) < 5.0;
                    // The plot's own size is as good a name as any, and stays put.
                    let name = vec2<i32>(i32(strip), i32(half.x * 64.0) ^ i32(half.y * 4096.0));
                    // Broken strip by strip, each from one end to the other.
                    let furthest = clamp((there * 1.6 - hash2(name, 92u)) / 0.6, 0.0, 1.0);
                    if q.x + fray > (furthest * 2.0 - 1.0) * (half.x + art_px_m * 3.0) {
                        continue;
                    }
                    let crop = hash2(name, 91u);
                    if headland || from_balk + fray * 0.4 < max(0.9, art_px_m * 0.5) {
                        mat = MAT_GRASS;
                        deco_tone = -0.35;
                        continue;
                    }
                    let furrow = max(2.0, art_px_m * 2.0);
                    let ridge = fract((q.y + bend) / furrow) - 0.5;
                    let ridged = smoothstep(4.0, 1.5, art_px_m) * sign(ridge) * 0.4;
                    if crop < 0.34 {
                        mat = MAT_THATCH; // ripe corn
                        deco_tone = 0.25 + ridged * 0.7 + (cell_seed - 0.5) * 0.5;
                    } else if crop < 0.58 {
                        mat = MAT_SOIL; // ploughed
                        deco_tone = -0.5 + ridged;
                    } else if crop < 0.82 {
                        mat = MAT_LUSH; // beans, peas, young corn
                        deco_tone = 0.2 + ridged * 0.8;
                    } else {
                        mat = MAT_GRASS; // fallow, grazed
                        deco_tone = 0.3;
                    }
                    continue;
                }
                // Beds are dug one by one, a yard wears outwards: the rest comes in patches.
                let whole = kind == PLOT_GARDEN || kind == PLOT_YARD;
                // What feet and carts made has no corners.
                let trodden = kind == PLOT_PAVED || kind == PLOT_GREEN || kind == PLOT_BANK;
                let round = min(7.0, min(half.x, half.y) * 0.6);
                let corner = length(max(abs(q) - half + round, vec2<f32>(0.0))) - round;
                let edge_d = select(out_d, max(out_d, corner) + wander, trodden);
                if edge_d + fray < 0.0 && (whole || moment < there) {
                    earth = false;
                    worked = false;
                    tilt = vec2<f32>(0.0);
                    if kind == PLOT_PAVED {
                        paved = true;
                        let look_p = paving_look(q, xz, art_px_m, -edge_d);
                        mat = look_p.mat;
                        deco_tone = look_p.tone;
                        tilt = look_p.tilt;
                        worked = true;
                    } else if kind == PLOT_TOFT {
                        // Grazed close: an even green, with the hedge's line along its edges
                        // (which stands in for the hedge once that is too thin to draw).
                        mat = select(MAT_GRASS, MAT_LUSH, vnoise(xz / 9.0, 93u) > 0.55);
                        deco_tone = 0.1;
                        if out_d > -max(1.2, art_px_m * 0.8) && q.y > -half.y + 6.0 {
                            mat = MAT_LUSH;
                            deco_tone = -0.9;
                            ao = max(ao, 0.12);
                        }
                    } else if kind == PLOT_GARDEN {
                        // Beds with trodden ways between, each bed one crop in rows.
                        let bed = vec2<f32>(4.6, 6.4);
                        let b = (q + half) / bed;
                        let edge = (0.5 - abs(fract(b) - 0.5)) * bed;
                        if hash2(vec2<i32>(floor(b)) + vec2<i32>(i32(half.x * 64.0), 0), 100u) * 0.99 >= there {
                            continue;
                        }
                        let kind_b = hash2(vec2<i32>(floor(b)) + vec2<i32>(i32(half.x * 64.0), 0), 94u);
                        let row = fract(q.y / max(1.3, art_px_m * 2.0)) < 0.5;
                        mat = MAT_SOIL;
                        deco_tone = -0.4;
                        if min(edge.x, edge.y) < max(0.5, art_px_m * 0.4) {
                            deco_tone = 0.5;
                        } else if row && kind_b > 0.25 {
                            mat = select(select(MAT_LUSH, MAT_MARSH, kind_b > 0.6), MAT_HEATHER, kind_b > 0.88);
                            deco_tone = 0.3;
                        }
                    } else if kind == PLOT_YARD {
                        // Worn from the street to the door, thinning into the grass.
                        let wear = -out_d / max(min(half.x, half.y), 0.1) + (vnoise(xz / 3.5, 95u) - 0.5) * 0.9;
                        if wear + (cell_seed - 0.5) * 0.5 > 0.42 + 1.6 * (1.0 - there) {
                            mat = MAT_SOIL;
                            deco_tone = 0.35;
                            earth = true;
                        }
                    } else if kind == PLOT_BANK {
                        // The street's own dust by the street, thinning to patches and
                        // sandier towards the water; between them the bank is left as it is.
                        let t = q.y / half.y * 0.5 + 0.5;
                        let wear = 1.05 - 0.85 * t + (vnoise(xz / 6.5, 97u) - 0.5) * 1.0 + (cell_seed - 0.5) * 0.45;
                        if wear > 0.42 && g.wet_depth <= 0.0 {
                            mat = select(MAT_SOIL, MAT_SAND, cell_seed > 0.9 - 0.3 * t);
                            deco_tone = 0.5 + (wear - 0.9) * 0.4 + (vnoise(xz / 2.6, 98u) - 0.5) * 0.5;
                            earth = true;
                        }
                    } else if kind == PLOT_GREEN {
                        // Grazed at the edges, trodden bare and sun-baked in the middle.
                        mat = select(MAT_GRASS, MAT_LUSH, vnoise(xz / 9.0, 93u) > 0.6);
                        deco_tone = 0.15;
                        let bare = 1.0 - length(q / half) + (vnoise(xz / 5.0, 95u) - 0.5) * 0.7;
                        if bare + (cell_seed - 0.5) * 0.3 > 0.3 {
                            mat = MAT_SOIL;
                            deco_tone = 0.6;
                            earth = true;
                        }
                    }
                }
            }
        } else {
            for (var k = rng.x; k < rng.y; k++) {
                let sg = deco_seg(k);
                let d = seg_dist(lp, sg.xy, sg.zw);
                let hw = max(path_hw, art_px_m * 0.75);
                // Grass keeps a hold between the ruts, and comes in from the sides.
                let tuft = path_hw > 3.0 && creep_in > 0.12 && d < hw * 0.16;
                let from_edge = d + fray + wander * 0.45 + creep_in * hw * 0.35 - hw;
                if from_edge < 0.0 && !paved && !tuft {
                    // Trodden to dust along the middle, with a wheel's rut on either side where
                    // carts go.
                    let dust = smoothstep(0.62, 0.3, (d + wander * 0.3) / hw + (vnoise(xz / 1.9, 144u) - 0.5) * 0.5);
                    mat = select(MAT_SOIL, MAT_SAND, dust > 0.55 && art_px_m > 0.3);
                    deco_tone = 0.35 + 0.6 * dust;
                    let rut = abs(d - 1.45 + (vnoise(xz / 3.3, 145u) - 0.5) * 0.7);
                    if path_hw > 3.0 && rut < 0.26 && vnoise(xz / 2.4, 146u) > 0.36 && art_px_m < 0.3 {
                        deco_tone -= 0.9;
                    }
                    earth = true;
                    worked = false;
                }
            }
        }
    }
    }

    if earth && !on_canopy {
        let e = earth_look(xz, art_px_m);
        worked = art_px_m < 0.34;
        deco_tone = select(deco_tone, 0.0, e.mat != MAT_SOIL) + e.tone;
        mat = select(mat, e.mat, e.mat != MAT_SOIL);
        tilt = e.tilt;
    }
    let trodden_mat = mat;

    // A railway's strip and its earthworks (rail_ground.wgsl): trodden ballast beside the
    // track, bare beds of earth and stone on a cutting's face, sown grass on a bank. Under
    // knee height the ground keeps its own cover.
    let rail = rail_near(xz);
    if rail.way == WAY_EARTH && rail.d < 1e3 && !on_canopy {
        let bed = rail.level - RAIL_BED_M;
        let out = rail.d - rail.hw;
        let cess = min(rail.hw, 6.2);
        if rail.d + fray * 0.5 + max(creep_in, -0.2) * 3.0 < max(cess, art_px_m * 0.8) {
            mat = select(MAT_BALLAST, MAT_SOIL, cell_seed > 0.6);
            deco_tone = -0.1;
            surf_class = 0.50;
        } else if g.bed - bed > 0.8 && abs(g.bed - (bed + out * CUT_SLOPE)) < 0.4 {
            // The face shows what the hill is made of: beds of stone between bands of earth,
            // level along the cutting. Turf hangs over the top and creeps down the gullies,
            // and scree gathers along the foot.
            let creep = out / 11.0 + (vnoise(xz / 9.0, 98u) - 0.5) * 1.1 + (cell_seed - 0.5) * 0.35;
            let bed_at = (g.bed + (vnoise(xz / 38.0, 99u) - 0.5) * 3.0) / 2.8;
            let layer = fract(bed_at);
            let thick = 0.22 + 0.3 * hash2(vec2<i32>(i32(floor(bed_at)), 3), 97u);
            mat = MAT_SOIL;
            deco_tone = -0.5 + 0.8 * layer;
            if layer > 1.0 - thick {
                mat = MAT_ROCK;
                deco_tone = 0.5;
            }
            if out < 1.8 + fray {
                mat = select(MAT_SOIL, MAT_RUBBLE, cell_seed > 0.35);
                deco_tone = -0.3;
            } else if creep > 0.62 {
                mat = select(MAT_STEPPE, MAT_GRASS, creep > 0.74);
                deco_tone = 0.0;
            }
            surf_class = 0.50;
        } else if bed - g.bed > 0.8 && abs(g.bed - (bed - out * BANK_SLOPE)) < 0.4 && out / 12.0 + creep_in < 0.55 {
            mat = select(MAT_GRASS, MAT_STEPPE, cell_seed > 0.62);
            surf_class = 0.50;
            ao = 0.0;
        }
    }

    // A canal's bank (canal_ground.wgsl): coping or rough grass at the water, a trodden
    // towpath on one side, a mown one on the other, setts round a lock.
    let cn = canal_near(xz);
    if cn.d < 1e3 && (cn.way == CUT_EARTH || cn.way == CUT_CHAMBER) && !on_canopy {
        let edge = cn.d - cn.hw;
        let yard = cn.path > mix(5.5, 12.0, cn.class_ * 0.5);
        let level = abs(g.bed - cn.bank) < 0.5;
        if edge > -1.0 && edge + max(creep_in, -0.1) * cn.path * 0.9 < cn.path && level {
            let across = edge / max(cn.path, 0.1);
            let walled = cn.class_ > 0.5 || yard;
            mat = select(MAT_GRASS, MAT_TURF, vnoise(xz / 7.0, 101u) > 0.5);
            deco_tone = 0.15;
            surf_class = 0.50;
            ao = 0.0;
            let lip = max(0.7, art_px_m * 0.9);
            if walled && edge < lip {
                // Dressed stone along the edge.
                mat = select(MAT_PLASTER, MAT_SAND, cn.stone == 2.0);
                deco_tone = select(0.4, -0.3, cn.stone == 3.0) + (cell_seed - 0.5) * 0.6;
            } else if edge < lip && cell_seed > 0.45 {
                mat = select(MAT_REED, MAT_LUSH, cell_seed > 0.75);
            } else if yard && edge + fray * 0.4 + creep_in * 5.0 < mix(4.5, 16.0, cn.class_ * 0.5) {
                // Setts, grass in a few joints.
                let sett = max(1.0 + cn.class_, art_px_m);
                let r = hash2(vec2<i32>(floor(xz / sett)), 102u);
                mat = select(MAT_BALLAST, MAT_GRASS, r < 0.07 - 0.03 * cn.class_);
                deco_tone = 0.5 + (r - 0.5) * 0.7;
            } else if cn.side > 0.0 && abs(edge - min(cn.path * 0.5, 2.6)) + fray * 0.2 + creep_in * 1.6 < 1.25 {
                // Trodden as wide as a horse, however wide the bank.
                mat = select(MAT_SOIL, MAT_SAND, cell_seed > 0.75);
                deco_tone = 0.45 - creep_in;
            }
        } else if edge >= cn.path && abs(g.bed - cn.bank) > 0.7
            && (edge - cn.path) / 14.0 + creep_in < 0.5
            && (abs(g.bed - (cn.bank + canal_ease(edge - cn.path) * CANAL_CUT_SLOPE)) < 0.4 || abs(g.bed - (cn.bank - canal_ease(edge - cn.path) * CANAL_BANK_SLOPE)) < 0.4) {
            // Sides sown with grass, rougher up the slope; a tall cutting shows its rock.
            let tall = g.bed - cn.bank;
            let bare = tall > 9.0 && vnoise(xz / 11.0, 103u) + (cell_seed - 0.5) * 0.3 > 0.52;
            mat = select(select(MAT_GRASS, MAT_STEPPE, cell_seed > 0.6), MAT_ROCK, bare);
            surf_class = 0.50;
            ao = 0.0;
        }
    }

    let roof = far_roof(lp, art_px_m, cell_seed);
    // As deep as a cast shadow (art/light.wgsl SHADOW_DROP).
    ao = max(ao, roof.shade * 0.48);
    if roof.mat != 0u {
        return GOut(gbuf(roof.mat, roof.tone, roof.shade * 0.48), vec4<f32>(roof.n * 0.5 + 0.5, 0.92), vec4<f32>(0.0));
    }

    // Tone: the authored swatch gives the pixel clusters; broad world patches add a fraction
    // of a step, which only tips clusters near a band edge, so edges come out ragged.
    // Land stays completely still (no time-varying tone shimmer/crawling).
    // (What is laid or trodden keeps its own marks; swatch noise over them was camouflage.)
    var rl = vec2<f32>(f32(mat), 0.0);
    var marks = 0.0;
    // (A railway or canal laid over a lane hides how it was worn.)
    worked = worked && mat == trodden_mat;
    if !worked {
        rl = relief_look(mat, g);
        marks = ground_marks(u32(rl.x), xz, art_px_m) * (1.0 - 0.5 * far_view(art_px_m));
    }
    mat = u32(rl.x);
    let tone = marks + rl.y + macro_patch * 1.1 + broad_patch * 0.6 + deco_tone + look.tone;

    var out: GOut;
    out.albedo = gbuf(mat, tone, ao);
    if worked && mat != MAT_SNOW {
        let laid = normalize(vec3<f32>(n.x + tilt.x, n.y, n.z + tilt.y));
        out.normal = vec4<f32>(laid * 0.5 + 0.5, SURF_WORKED);
        return out;
    }
    out.normal = vec4<f32>(n * 0.5 + 0.5, surf_class);
    return out;
}
