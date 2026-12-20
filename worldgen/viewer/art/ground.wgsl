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

// Smooth rounded water-cell pattern (organic bubbling caustics & eddies, zero lines/static).
fn water_cells(p: vec2<f32>, salt: u32) -> f32 {
    let n0 = vnoise(p, salt);
    let n1 = vnoise(p * 1.9 + vec2<f32>(4.7, 9.2), salt + 7u);
    return n0 * 0.62 + n1 * 0.38;
}

// Valve-style dual-phase flow advection (Vlachos 2010): two half-cycle offset lookups
// cross-faded with a triangle wave so water flows continuously around bends and confluences
// without conveyor-belt stretching, repeating lines, or seams.
fn valve_flow(xz: vec2<f32>, flow_vel: vec2<f32>, scale_m: f32, time_s: f32, salt: u32) -> f32 {
    let cycle_hz = 0.22;
    let p0 = fract(time_s * cycle_hz);
    let p1 = fract(time_s * cycle_hz + 0.5);
    let w = abs(p0 * 2.0 - 1.0); // 0 -> 1 -> 0 smooth cross-fade
    let adv = flow_vel * (scale_m * 0.42);
    let s0 = water_cells((xz - adv * p0) / scale_m, salt);
    let s1 = water_cells((xz - adv * p1) / scale_m + vec2<f32>(11.3, 5.7), salt);
    return mix(s0, s1, w);
}

// Gentle 2x2 / 4x4 clustered Bayer threshold (0..1) so depth bands feather gracefully
// like classic pixel art instead of hard sticker edges or noisy hash static.
fn bayer4(p: vec2<f32>) -> f32 {
    let q = vec2<i32>(floor(p)) & vec2<i32>(3, 3);
    let x = q.x;
    let y = q.y;
    let i = ((x & 1) << 3) | ((y & 1) << 2) | ((x & 2) << 1) | (y & 2);
    let m = array<f32, 16>(
        0.0, 8.0, 2.0, 10.0,
        12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0,
        15.0, 7.0, 13.0, 5.0,
    );
    return (m[i & 15] + 0.5) / 16.0;
}

// --- Water -------------------------------------------------------------------------------

// Calm, painterly water using stepped palette bands (art/light.wgsl `water_shade`):
// band 5 = delicate shore highlight / rapid foam, 4 = shallow luminous teal, 3 = mid, 2 = deep.
// A continuous depth/shore gradient feathers bands gracefully using Valve dual-phase flow,
// while shoreline steepness drives broken near-white edge highlights. Distant water stays still.
fn water_look(g: GroundSite) -> GOut {
    var out: GOut;
    let depth = g.wet_depth;
    let shore_px = depth / max(g.bed_grad_m, 1e-3) / g.art_px_m;
    let is_river = g.bank_dist < 8.0;
    // Calm zoom-driven LOD: ripples and fine highlights fade smoothly past ~5.5 m/art-px.
    let detail_vis = 1.0 - smoothstep(1.8, 5.5, g.art_px_m);
    let close_vis = 1.0 - smoothstep(1.1, 3.0, g.art_px_m);
    var band = 2.0;

    if is_river {
        // Local flow velocity (falls back gently to tangent of bank gradient near edges).
        let f_spd = length(g.flow);
        let f_dir = select(
            vec2<f32>(-g.bank_grad.y, g.bank_grad.x) / max(length(g.bank_grad), 1e-4),
            g.flow / max(f_spd, 1e-4),
            f_spd > 0.05,
        );
        let flow_vel = f_dir * clamp(f_spd, 0.35, 2.6);

        // Distance inward from the shoreline (m, >= 0 inside water).
        let in_m = max(-g.bank_dist, 0.0);
        let edge_px = in_m / max(g.art_px_m, 0.25);

        // Dual-phase Valve flow fields (active only when close enough to read cleanly).
        var caustic = 0.5;
        var bubble = 0.5;
        if detail_vis > 0.02 {
            let scale_broad = max(g.art_px_m * 6.5, 16.0);
            let scale_bub = max(g.art_px_m * 3.0, 6.5);
            caustic = valve_flow(g.xz, flow_vel, scale_broad, g.time_s, 73u);
            bubble = valve_flow(g.xz, flow_vel * 1.18, scale_bub, g.time_s + 1.3, 83u);
        }

        // Continuous shallow-to-deep factor (0 = deep core, 1 = sunlit shoreline).
        // Inside point bars widen the translucent shallow shelf; cut banks drop off steeply.
        let shelf_w = mix(7.5, 24.0, smoothstep(0.35, -0.35, g.bank_feat));
        let shore_t = exp(-in_m / shelf_w);
        let depth_t = exp(-max(depth, 0.0) / 1.85);
        // Gentle flowing offset softens the band contour so shallows blend organically into deeps.
        let flow_wobble = (caustic - 0.5) * 0.28 * detail_vis;
        var level = 2.0 + clamp(shore_t * 0.68 + depth_t * 0.42 + flow_wobble, 0.0, 1.0) * 2.1;

        // Soft pixel-art Bayer feathering between depth bands (never harsh sticker borders!).
        let dither = (bayer4(g.xz / max(g.art_px_m, 0.5)) - 0.5) * 0.65 * detail_vis;
        band = clamp(floor(level + 0.5 + dither), 2.0, 4.0);

        // Shoreline-driven near-white highlight kiss: crisp & slightly rougher where banks are
        // steep/cut or fast; soft, delicate, and broken along calm sandy point bars.
        let bank_rough = clamp(0.35 + g.bank_feat * 0.45 + smoothstep(0.12, 0.34, g.bed_grad_m) * 0.45, 0.15, 1.0);
        if edge_px < 1.35 + bank_rough * 0.5 && detail_vis > 0.15 {
            let edge_wave = caustic * 0.55 + bubble * 0.45;
            if edge_wave > mix(0.66, 0.44, bank_rough) {
                band = 5.0; // delicate broken white shoreline highlight
            } else {
                band = max(band, 4.0); // luminous shallow rim
            }
        }

        // Compact bubbling foam strictly on steep rapids/falls/confluences.
        if detail_vis > 0.08 {
            let is_steep = g.bed_grad_m > 0.24;
            let rapid_energy = max(g.white_plume, select(0.0, clamp((g.bed_grad_m - 0.20) * 2.6, 0.0, 0.9), is_steep));
            let foam_amt = rapid_energy * detail_vis;
            if foam_amt > 0.30 {
                let cluster = caustic * 0.5 + bubble * 0.5;
                if foam_amt > 0.60 && cluster > 0.62 {
                    band = 5.0;
                } else if cluster > 0.72 - foam_amt * 0.24 {
                    band = max(band, 4.0);
                }
            }
            // Rare close-up sun sparkle that fades naturally with zoom.
            if close_vis > 0.25 && bubble > 0.81 && caustic > 0.58 {
                band = min(band + 1.0, 5.0);
            }
        }
    } else {
        // Lakes & ocean: smooth gradual depth shelf with shoreline-driven lapping highlights.
        let coastal_rough = clamp(0.25 + smoothstep(0.06, 0.26, g.bed_grad_m) * 0.75, 0.20, 1.0);
        let sea_flow = valve_flow(g.xz, vec2<f32>(0.55, 0.25), max(g.art_px_m * 7.0, 20.0), g.time_s, 61u);
        let lap = (sea_flow - 0.5) * 0.55 * detail_vis;
        if shore_px + lap < 0.85 + coastal_rough * 0.35 {
            if detail_vis < 0.2 || sea_flow > mix(0.56, 0.34, coastal_rough) {
                band = 5.0; // crisp broken white shore highlight, thicker on rough/steep coasts
            } else {
                band = 4.0;
            }
        } else {
            let depth_level = 1.0 + clamp(exp(-depth / 18.0) * 0.55 + exp(-depth / 4.2) * 0.45, 0.0, 1.0) * 3.0;
            let dither = (bayer4(g.xz / max(g.art_px_m, 0.5)) - 0.5) * 0.55 * detail_vis;
            band = clamp(floor(depth_level + 0.5 + dither + (sea_flow - 0.5) * 0.28 * detail_vis), 1.0, 4.0);
        }
    }
    // Cloudy freshwater plume fading out into the sea at river mouths (`white_plume < 0`).
    if !is_river && g.white_plume < -0.06 {
        let plume = -g.white_plume;
        let p_noise = band_noise(g.xz, g.art_px_m, 97u);
        if plume + (p_noise - 0.5) * 0.35 > 0.48 {
            band = max(band, 4.0);
        } else if plume + (p_noise - 0.5) * 0.35 > 0.20 {
            band = max(band, 3.0);
        }
    }
    out.albedo = vec4<f32>(f32(MAT_WATER) / 255.0, band / 5.0, 0.0, 0.0);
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

fn land_site(g: GroundSite) -> LandSite {
    var l: LandSite;
    l.eff_moist = clamp(g.moist + g.concav * 0.14 - g.insolation * 0.05, 0.0, 1.0);
    l.crag_exposure = clamp(-g.concav * 1.45 + g.slope * 1.75 - l.eff_moist * 0.35, 0.0, 1.0);
    let rock_edge = 0.19 + 0.065 * vnoise(g.xz / 290.0, 85u);
    // Steep faces AND sharp convex ridge crests/arêtes break out into bare crag rock.
    let ridge_crag = g.concav < -0.14 && g.slope > 0.08 && l.eff_moist < 0.78;
    l.is_cliff = g.slope > rock_edge || ridge_crag;
    // Talus / scree aprons skirt the foot of cliffs before transitioning to heath/forest.
    l.is_scree = !l.is_cliff && g.slope > rock_edge - 0.085 && g.bed > g.sea + 120.0;
    l.clump_cell_m = 3.6;
    l.beach_zone = g.bed < g.sea + 4.0 && l.eff_moist < 0.72;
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

    if l.is_cliff {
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
        o.mat = MAT_ROCK;
        o.tone = select(-0.25, 0.15, o.cell_seed > 0.75);
        o.surf_class = 0.76;
    } else if micro.is_stone && micro_vis > 0.15 && micro.h > 0.18 {
        o.mat = MAT_ROCK;
        o.surf_class = 0.76;
    } else if g.bed + pick * 6.0 < g.sea + 3.0 && l.eff_moist < 0.72 {
        o.mat = MAT_SAND; // a narrow strand only; the references go straight from land to surf
    } else if g.bank_dist + pick * 6.0 < 9.0 && g.bank_feat > 0.24 && micro_vis > 0.15 {
        // Cut bank on the outside of a bend: cohesive dark earth ribbon with grouped rock outcrops.
        let outcrop = vnoise(g.xz / 18.0, 113u) > 0.68 || g.slope > 0.22;
        o.mat = select(MAT_MUD, MAT_ROCK, outcrop);
        o.ao = 0.16;
    } else if g.bank_dist + pick * 6.0 < 12.0 && g.bank_feat < -0.20 && micro_vis > 0.15 {
        // Point bar on the inside of a bend: calm warm sand/shingle crescent with occasional pebbles.
        let pebble = micro.is_stone && micro.h > 0.42;
        o.mat = select(MAT_SAND, MAT_ROCK, pebble);
    } else if g.bank_dist + pick * 8.0 < 3.5 && micro_vis > 0.2 {
        o.mat = MAT_MUD; // a thin wet margin along streams, only where it can be seen
    } else {
        // Ground follows worldgen's land cover; moisture only varies the shade of grass within
        // a meadow. Under a forest canopy the ground is dark forest floor, so gaps between
        // crowns read as shade, not as lawn.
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
            case 5u: { // heath
                o.mat = select(MAT_HEATHER, MAT_GRASS, o.cell_seed > 0.8);
            }
            case 6u: { // wetland
                o.mat = select(MAT_MARSH, MAT_LUSH, o.cell_seed > 0.7);
            }
            case 7u: { // bare: rock on crags, dry steppe elsewhere
                o.mat = select(MAT_STEPPE, MAT_ROCK, l.crag_exposure + pick > 0.45);
            }
            case 8u: {
                o.mat = MAT_SNOW;
            }
            case 9u: { // open fertile floodplain
                o.mat = MAT_LUSH;
            }
            case 3u: { // scrub: grass with patches of heather
                o.mat = select(open_mat, MAT_HEATHER, macro_patch + pick > 0.12 && l.eff_moist < 0.7);
            }
            default: {
                o.mat = open_mat;
                let canopy = cv.canopy * settlement_keep(g.xz - u.origin.xz);
                if canopy + pick * 1.4 > 0.5 {
                    o.mat = MAT_FLOOR;
                }
                o.canopy = canopy;
            }
        }
    }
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
    if look.from_cover && !on_canopy && g.bank_dist + macro_patch * 14.0 < 20.0 && micro_vis > 0.2 {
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
    var deco_tone = 0.0;
    for (var k = 0u; k < deco.counts.y; k++) {
        let q = plot_local(lp, k);
        let half = deco.plots[k * 2u + 1u].xy;
        let kind = deco.plots[k * 2u].w;
        let out_d = max(abs(q.x) - half.x, abs(q.y) - half.y);
        if kind == PLOT_FOOTPRINT {
            // Contact shade: a crisp one-to-two pixel dark band hugging the walls.
            if out_d > 0.0 && out_d < max(art_px_m * 1.5, 1.2) {
                ao = 0.3;
            }
            continue;
        }
        if kind == PLOT_FIELD && out_d + fray < 0.0 {
            // Field strips: long furrows, alternating crop and soil, one crop per field.
            let row = i32(floor((q.y + half.y) / max(2.4, art_px_m * 1.5)));
            let crop = select(MAT_GRASS, MAT_STEPPE, hash2(vec2<i32>(i32(deco.plots[k * 2u].x), i32(deco.plots[k * 2u].y)), 91u) > 0.5);
            mat = select(MAT_SOIL, crop, row % 3 != 0);
            deco_tone = select(-0.4, 0.4, row % 3 == 1);
            continue;
        }
        if out_d + fray < 0.0 {
            if kind == PLOT_GARDEN {
                // Tilled rows across the plot, crops on every other row, a worn rim.
                let row = i32(floor((q.y + half.y) / max(1.6, art_px_m * 1.5)));
                mat = select(MAT_SOIL, MAT_LUSH, row % 2 == 0 && out_d < -1.0);
                deco_tone = select(-0.5, 0.0, row % 2 == 0);
            } else if kind == PLOT_YARD {
                mat = select(MAT_GRASS, MAT_SOIL, cell_seed < 0.55 || out_d < -half.y * 0.4);
            } else if kind == PLOT_GREEN {
                if length(q) < 4.0 * deco.plots[k * 2u + 1u].z + fray {
                    mat = MAT_SOIL; // trodden ground round the hearth
                }
            }
        }
    }
    for (var k = 0u; k < deco.counts.x; k++) {
        let sg = deco.segs[k];
        let d = seg_dist(lp, sg.xy, sg.zw);
        let hw = max(1.4 * 3.0 * max(deco.plots[1].z, 1.0), art_px_m * 0.75);
        if d + fray < hw {
            mat = MAT_SOIL;
            deco_tone = select(0.0, 0.6, d < hw * 0.45);
        }
    }

    // Tone: the authored swatch gives the pixel clusters; broad world patches add a fraction
    // of a step, which only tips clusters near a band edge, so edges come out ragged.
    // Land stays completely still (no time-varying tone shimmer/crawling).
    let tone = ground_marks(mat, xz, art_px_m) + macro_patch * 1.1 + broad_patch * 0.6 + deco_tone + look.tone;

    var out: GOut;
    out.albedo = gbuf(mat, tone, ao);
    out.normal = vec4<f32>(n * 0.5 + 0.5, surf_class);
    return out;
}
