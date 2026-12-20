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

// --- Water -------------------------------------------------------------------------------

// Flat, stepped depth bands (lake reference): band 5 = surf, 4 = teal shelf edge, 3 = light
// shelf, 2 = mid, 1 = deep. The band is the shade (art/light.wgsl `water_shade`). Shallow
// fords show cobbles. Returns the G-buffer without its dab.
fn water_look(g: GroundSite) -> GOut {
    var out: GOut;
    let depth = g.wet_depth;
    let micro_vis = micro_vis_at(g.art_px_m);
    // Horizontal distance to the shore in art pixels, so the surf line stays one pixel wide at any zoom.
    let shore_px = depth / max(g.bed_grad_m, 1e-3) / g.art_px_m;
    let is_river = g.bank_dist < 8.0;
    var band = 1.0;
    if is_river {
        if depth < 0.95 && micro_vis > 0.05 {
            let cob = eval_micro_clumps(g.xz, 3.2, 0.75);
            if cob.is_stone && cob.h > 0.38 && micro_vis > 0.5 {
                out.albedo = gbuf(MAT_ROCK, (cob.cell_tone - 0.5), 0.0);
                out.normal = vec4<f32>(normalize(vec3<f32>(-cob.grad.x * 0.35, 1.0, -cob.grad.y * 0.35)) * 0.5 + 0.5, 0.76);
                return out;
            }
            band = select(4.0, 5.0, (cob.cell_tone > 0.80 || g.white_plume > 0.35) && micro_vis > 0.4);
        } else {
            // A bright readable stream with a darker channel where it runs deep.
            band = select(3.0, 2.0, g.bank_dist < -14.0);
            // Subtle whitewater on steep rapids, falls, and shallow riffle crests (keeps rivers blue at distance!).
            let ww_vis = 1.0 - smoothstep(4.5, 16.0, g.art_px_m);
            if g.white_plume > 0.25 && ww_vis > 0.05 {
                let foam_n = hash2(vec2<i32>(floor(g.xz / max(g.art_px_m, 1.5))), 83u);
                let wf = g.white_plume * ww_vis;
                if wf > 0.68 && foam_n < 0.78 {
                    band = 5.0;
                } else if wf > 0.32 && foam_n < wf * 0.85 {
                    band = 4.0;
                } else if wf > 0.18 && foam_n < wf * 0.45 {
                    band = min(band + 1.0, 4.0);
                }
            }
            // Flowing ripple dashes moving downstream along `g.flow` (dab rules!).
            let f_spd = length(g.flow);
            let f_dir = select(
                vec2<f32>(-g.bank_grad.y, g.bank_grad.x) / max(length(g.bank_grad), 1e-4),
                g.flow / max(f_spd, 1e-4),
                f_spd > 0.05,
            );
            if dot(f_dir, f_dir) > 0.1 && g.art_px_m < 8.0 {
                let across = vec2<f32>(-f_dir.y, f_dir.x);
                let drift = g.time_s * clamp(f_spd * 0.45, 0.18, 1.6);
                let a = dot(g.xz, f_dir) / (g.art_px_m * 4.0) - drift;
                let c = dot(g.xz, across) / g.art_px_m;
                let dash_prob = 0.032 + clamp(g.white_plume, 0.0, 1.0) * 0.09;
                if hash2(vec2<i32>(i32(floor(a)), i32(floor(c))), 71u) < dash_prob {
                    band = min(band + 1.0, 5.0);
                }
            }
        }
    } else if shore_px < 1.0 {
        band = 5.0;
    } else if shore_px < 2.5 || depth < 4.0 {
        band = 4.0;
    } else if depth < 30.0 {
        band = 3.0;
    } else if depth < 110.0 {
        band = 2.0;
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
    beach_zone: bool,
    stone_prob: f32,    // share of micro clumps that are stones
    clump_cell_m: f32,  // micro clump spacing (m)
}

fn land_site(g: GroundSite) -> LandSite {
    var l: LandSite;
    l.eff_moist = clamp(g.moist + g.concav * 0.14 - g.insolation * 0.05, 0.0, 1.0);
    l.crag_exposure = clamp(-g.concav * 1.35 + g.slope * 1.6 - l.eff_moist * 0.35, 0.0, 1.0);
    let rock_edge = 0.20 + 0.07 * vnoise(g.xz / 310.0, 85u);
    l.is_cliff = g.slope > rock_edge;
    l.clump_cell_m = 3.6;
    l.beach_zone = g.bed < g.sea + 4.0 && l.eff_moist < 0.72;
    l.stone_prob = clamp(
        l.crag_exposure * 0.42
        + select(0.0, 0.22, g.bank_dist < 16.0 && !l.beach_zone)
        + select(0.0, 0.025, l.beach_zone),
        0.005,
        0.65,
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
        // Bedding ledges read as a crisp darker line, not as striped colours.
        let strata_y = g.bed + vnoise(g.xz / 340.0, 86u) * 38.0;
        if micro_vis > 0.05 && fract(strata_y / 14.0) < 0.16 {
            o.ao = 0.3;
        }
        o.surf_class = 0.76;
    } else if micro.is_stone && micro_vis > 0.15 && micro.h > 0.18 {
        o.mat = MAT_ROCK;
        o.surf_class = 0.76;
    } else if g.bed + pick * 6.0 < g.sea + 3.0 && l.eff_moist < 0.72 {
        o.mat = MAT_SAND; // a narrow strand only; the references go straight from land to surf
    } else if g.bank_dist + pick * 8.0 < 10.0 && g.bank_feat > 0.22 && micro_vis > 0.15 {
        // Cut bank on the outside of a bend: steep, bare earth or rock showing.
        o.mat = select(MAT_MUD, MAT_ROCK, g.slope > 0.14 || o.cell_seed > 0.72);
        o.ao = 0.14;
    } else if g.bank_dist + pick * 8.0 < 14.0 && g.bank_feat < -0.18 && micro_vis > 0.15 {
        // Point bar on the inside of a bend: gentle gravel and sand deposit.
        o.mat = select(MAT_SAND, MAT_ROCK, micro.is_stone || o.cell_seed > 0.80);
    } else if g.bank_dist + pick * 10.0 < 4.0 && micro_vis > 0.2 {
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

    // Wet margins along streams: marsh and lush grass.
    if look.from_cover && !on_canopy && g.bank_dist + (cell_seed - 0.5) * 12.0 < 22.0 && micro_vis > 0.2 {
        mat = select(MAT_MARSH, MAT_LUSH, band_noise(xz, art_px_m, 67u) > 0.55);
    }

    // Snow pools first in hollows, before bare ridges.
    let snow_line = 2080.0 - g.concav * 190.0 + macro_patch * 320.0 + broad_patch * 220.0;
    if g.bed + look.pick * 180.0 > snow_line && n.y > 0.45 {
        mat = MAT_SNOW;
        surf_class = 0.50;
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
    let tone = ground_marks(mat, xz, art_px_m) + macro_patch * 1.1 + broad_patch * 0.6 + deco_tone + look.tone;

    var out: GOut;
    out.albedo = gbuf(mat, tone, ao);
    out.normal = vec4<f32>(n * 0.5 + 0.5, surf_class);
    return out;
}
