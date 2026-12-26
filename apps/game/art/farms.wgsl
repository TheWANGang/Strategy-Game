// ART DIRECTION: farmland as it lies on the ground (see art/README.md). Prepended to the terrain
// shader (src/cdlod/shaders.rs); what stands on it is art/farm_plants.wgsl.
//
// A farm is one plot with a kind, a random number and a mark for how far its harvest has come
// (`Farm` in settlement.rs). The planner picks the kind from the lie of the land; this file
// makes the rest up from the number, so no two farms of a kind are laid out alike:
//   strips     long S-shaped ribbons, each household's its own crop, grass balks between
//   closes     one field split again and again into small hedged ones
//   grain      a single great field, reaped from one end
//   meadow     flowers and tall grass, mown into swathes from one end
//   orchard    trees in rows on short grass
//   vineyard   rows on stakes over bare stony earth
//   pasture    grazed grass, tussocks, a trodden gate
//   garden     little beds of everything, with trodden ways between
//   dye        ribbons of flowers: lavender, flax, mustard, poppies
//   hops       tall poles over ridged earth
//
// Rules: crops are broad calm colours with the rows as a shade on them, never speckle; rows
// double their spacing rather than fall under two pixels, on one lattice, so nothing slides
// as the view zooms; and what separates fields (balk, hedge, path) stays a pixel wide for as
// long as the field itself can be seen.

// Keep in step with `Farm` in settlement.rs.
const FARM_STRIPS: u32 = 0u;
const FARM_CLOSES: u32 = 1u;
const FARM_GRAIN: u32 = 2u;
const FARM_MEADOW: u32 = 3u;
const FARM_ORCHARD: u32 = 4u;
const FARM_VINEYARD: u32 = 5u;
const FARM_PASTURE: u32 = 6u;
const FARM_GARDEN: u32 = 7u;
const FARM_DYE: u32 = 8u;
const FARM_HOPS: u32 = 9u;

// Spacing of what is planted, along and across the rows (m, as drawn), and the headland round
// it. Keep in step with `ORCHARD_M`, `VINE_M`, `HOP_M` and `HEADLAND_M` in settlement.rs.
const ORCHARD_M: vec2<f32> = vec2<f32>(11.0, 12.0);
const VINE_M: vec2<f32> = vec2<f32>(9.0, 5.0);
const HOP_M: vec2<f32> = vec2<f32>(6.0, 7.0);
const HEADLAND_M: f32 = 7.0;

// A field strip as ploughed (m, as drawn), and how far its ends swing: teams of oxen turned
// early, which bent old strips into a long S.
const STRIP_M: f32 = 14.0;
const STRIP_SWING: f32 = 0.09;

const CROP_WHEAT: u32 = 0u;
const CROP_BARLEY: u32 = 1u;
const CROP_YOUNG: u32 = 2u;
const CROP_PLOUGH: u32 = 3u;
const CROP_BEANS: u32 = 4u;
const CROP_KALE: u32 = 5u;
const CROP_FLAX: u32 = 6u;
const CROP_MUSTARD: u32 = 7u;
const CROP_FALLOW: u32 = 8u;
const CROP_STUBBLE: u32 = 9u;
const CROP_LAVENDER: u32 = 10u;
const CROP_POPPY: u32 = 11u;

struct FarmLook {
    mat: u32,    // 0: not in use yet, the ground is left as it is
    tone: f32,
    ao: f32,
    worked: bool, // it has a surface of its own, without the wild ground's marks
}

// A row spacing that spans at least two pixels: doubled as often as it takes.
fn row_gap(gap: f32, px: f32) -> f32 {
    return gap * exp2(max(0.0, ceil(log2(2.0 * px / gap))));
}

// Rows across `v`: 1 on the crop, -1 in the furrow, less as they get too fine to matter.
fn rows(v: f32, gap: f32, px: f32) -> f32 {
    let on = select(-1.0, 1.0, fract(v / row_gap(gap, px)) < 0.5);
    return on * smoothstep(3.6, 0.9, px);
}

// 0..1 for each flower head or leaf: cells of their own, a pixel or more, for what is scattered
// singly (`own` runs on from dab to dab and gathers into blots).
fn speck(xz: vec2<f32>, px: f32, salt: u32) -> f32 {
    let cs = row_gap(0.55, px * 0.6);
    let c = floor(xz / cs + vec2<f32>(0.0, 0.5 * fract(floor(xz.x / cs) * 0.5) * 2.0));
    return hash2(vec2<i32>(c), salt);
}

// What is in the ground at this time of year where `crop` is grown.
fn crop_now(crop: u32, r: f32) -> u32 {
    let corn = crop == CROP_WHEAT || crop == CROP_BARLEY || crop == CROP_POPPY;
    switch season() {
        case 1: {
            if corn {
                return select(CROP_PLOUGH, CROP_STUBBLE, r < 0.6);
            }
            return select(crop, CROP_PLOUGH, crop >= CROP_FLAX && crop != CROP_FALLOW);
        }
        case 2: {
            return select(select(CROP_PLOUGH, CROP_YOUNG, corn && r < 0.4), crop, crop == CROP_FALLOW || crop == CROP_KALE);
        }
        case 3: { return select(crop, CROP_YOUNG, corn); }
        default: { return crop; }
    }
}

// `p`: along and across the rows (m). `own`: 0..1, fixed to the dab. `r`: the field's own number.
fn crop_look(planted: u32, p: vec2<f32>, xz: vec2<f32>, r: f32, own: f32, px: f32) -> FarmLook {
    let crop = crop_now(planted, r);
    let near = 1.0 - smoothstep(0.5, 1.4, px);
    let grain = (own - 0.5) * mix(0.25, 0.7, near);
    // Every field its own shade, and slow drifts across it where the soil is better.
    let drift = (vnoise(xz / 21.0, 301u) - 0.5) * 0.9 + (r - 0.5) * 0.5;
    var o = FarmLook(MAT_SOIL, grain + drift, 0.0, true);
    switch crop {
        case CROP_WHEAT, CROP_BARLEY, CROP_POPPY: {
            // Wind and rain lay it over in long streaks.
            let lay = vnoise(vec2<f32>(p.x / 13.0, p.y / 4.5), 302u);
            o.mat = select(MAT_WHEAT, MAT_BARLEY, crop == CROP_BARLEY);
            o.tone += rows(p.y, 1.8, px) * 0.22 + (lay - 0.5) * 0.9;
            // Poppies: single heads, crowding together here and there.
            if crop == CROP_POPPY && speck(xz, px, 306u) < 0.3 * smoothstep(0.35, 0.85, vnoise(xz / 9.0, 303u)) {
                o.mat = MAT_MADDER;
                o.tone = 0.3 + grain;
            }
        }
        case CROP_YOUNG: {
            let row = rows(p.y, 1.8, px);
            o.mat = select(MAT_SPROUT, MAT_SOIL, row < -0.35 && own < 0.75);
            o.tone += row * 0.2;
        }
        case CROP_PLOUGH: {
            // Turned ridge by ridge: one side to the light, the other from it.
            o.tone = -0.5 + rows(p.y, 2.4, px) * 0.55 + grain + drift * 0.6;
        }
        case CROP_BEANS: {
            let row = rows(p.y, 2.6, px);
            o.mat = select(MAT_LUSH, MAT_SOIL, row < -0.35);
            o.tone += select(0.25, -0.35, row < -0.35);
        }
        case CROP_KALE: {
            // Heads in a square lattice, each with the earth round it.
            let gap = row_gap(2.4, px);
            let head = length(fract(p / gap) - 0.5) * gap;
            let shown = smoothstep(2.4, 0.9, px);
            let bare = head > gap * 0.36 && shown > own * 0.9;
            o.mat = select(MAT_KALE, MAT_SOIL, bare);
            o.tone += select(0.5 - head / gap * 1.6 * near, -0.55, bare);
        }
        case CROP_FLAX: {
            o.mat = select(MAT_WOAD, MAT_SPROUT, speck(xz, px, 307u) > 0.62 + 0.5 * (vnoise(xz / 6.0, 304u) - 0.5));
            o.tone += rows(p.y, 1.8, px) * 0.15 + select(0.9, 0.2, o.mat == MAT_SPROUT);
        }
        case CROP_MUSTARD: {
            o.mat = select(MAT_WELD, MAT_SPROUT, speck(xz, px, 308u) > 0.84);
            o.tone += rows(p.y, 1.8, px) * 0.2 + 0.2;
        }
        case CROP_LAVENDER: {
            // Round-backed rows, dark between.
            let gap = row_gap(3.2, px);
            let across = abs(fract(p.y / gap) - 0.5) * 2.0;
            let bare = across > 0.68 && px < 2.6;
            o.mat = select(MAT_LAVENDER, MAT_SOIL, bare);
            o.tone += select(0.55 - across * 0.9, -0.5, bare);
        }
        case CROP_STUBBLE: {
            let row = rows(p.y, 1.8, px);
            o.mat = select(MAT_BARLEY, MAT_SOIL, own > 0.84);
            o.tone += row * 0.3 - 0.35;
        }
        default: {
            // Resting: rough grass and whatever seeds itself.
            let rough = vnoise(xz / 6.5, 305u) + (own - 0.5) * 0.35;
            o.mat = select(select(MAT_GRASS, MAT_TURF, rough > 0.55), MAT_LUSH, rough < 0.3);
            o.tone = drift + 0.1;
            o.worked = false;
        }
    }
    return o;
}

// The rotation: corn, corn, roots or beans, fallow; now and then something for the dyer.
fn rotation(r: f32) -> u32 {
    if r < 0.24 { return CROP_WHEAT; }
    if r < 0.38 { return CROP_BARLEY; }
    if r < 0.52 { return CROP_YOUNG; }
    if r < 0.66 { return CROP_PLOUGH; }
    if r < 0.76 { return CROP_BEANS; }
    if r < 0.82 { return CROP_KALE; }
    if r < 0.87 { return CROP_FLAX; }
    if r < 0.91 { return CROP_POPPY; }
    return CROP_FALLOW;
}

fn garden_crop(r: f32) -> u32 {
    if r < 0.26 { return CROP_KALE; }
    if r < 0.46 { return CROP_BEANS; }
    if r < 0.62 { return CROP_YOUNG; }
    if r < 0.74 { return CROP_PLOUGH; }
    if r < 0.84 { return CROP_LAVENDER; }
    if r < 0.92 { return CROP_MUSTARD; }
    return CROP_POPPY;
}

// The planted spot nearest `q`: its number, and the way from it. The same lattice as
// `planted` in settlement.rs.
struct Spot {
    id: vec2<i32>,
    to: vec2<f32>,
}

fn planted_spot(q: vec2<f32>, half: vec2<f32>, gap: vec2<f32>) -> Spot {
    let n = max(floor((half - HEADLAND_M) * 2.0 / gap), vec2<f32>(0.0));
    let first = -0.5 * n * gap;
    let i = clamp(round((q - first) / gap), vec2<f32>(0.0), n);
    return Spot(vec2<i32>(i), q - first - i * gap);
}

// One field split into small ones: always across the longer side, somewhere near the middle,
// until they are small enough for one household. x: the field's own number, y: distance to
// its edge, zw: along and across its longer side.
fn close_at(q: vec2<f32>, half: vec2<f32>, seed: u32) -> vec4<f32> {
    var lo = -half;
    var hi = half;
    var id = 1;
    for (var k = 0; k < 5; k++) {
        let size = hi - lo;
        let r = hash2(vec2<i32>(id, 1), 310u + seed);
        let long = max(size.x, size.y);
        if long < 34.0 || (k > 1 && long < 62.0 && r < 0.3) {
            break;
        }
        let at = 0.36 + 0.28 * hash2(vec2<i32>(id, 2), 310u + seed);
        if size.x > size.y {
            // No two boundaries quite square to each other.
            let cut = lo.x + size.x * at;
            let lean = (r - 0.5) * 0.24 * clamp(q.y, lo.y, hi.y);
            let past = q.x > cut + lean;
            id = id * 2 + i32(past);
            if past { lo.x = cut + lean; } else { hi.x = cut + lean; }
        } else {
            let cut = lo.y + size.y * at;
            let lean = (r - 0.5) * 0.16 * clamp(q.x, lo.x, hi.x);
            let past = q.y > cut + lean;
            id = id * 2 + i32(past);
            if past { lo.y = cut + lean; } else { hi.y = cut + lean; }
        }
    }
    let to = min(q - lo, hi - q);
    let along = hash2(vec2<i32>(id, 3), 310u + seed) < 0.5;
    return vec4<f32>(hash2(vec2<i32>(id, 4), 310u + seed), min(to.x, to.y), select(q.yx, q, along));
}

// Flowers in a meadow come in drifts of one kind.
fn meadow_flower(xz: vec2<f32>, px: f32) -> u32 {
    if season() == 2 || speck(xz, px, 324u) > 0.34 * smoothstep(0.3, 0.8, vnoise(xz / 8.0, 320u)) {
        return 0u;
    }
    let kind = vnoise(xz / 31.0, 321u);
    return select(select(MAT_BLOOM, MAT_WELD, kind > 0.45), MAT_MADDER, kind > 0.62);
}

// Farmland at `straight` (plot-local, m; x along the rows), which its strayed outline and what
// is ploughed to it see as `bent`, `edge` metres inside, with its gate at `gate`, in a plot of `half` its size. `code`: kind
// (4 bits), random (8), how far it is reaped (4, sixteenths). `there`: how much of it is in use.
fn farm_look(straight: vec2<f32>, bent: vec2<f32>, edge: f32, gate: vec2<f32>, half: vec2<f32>, xz: vec2<f32>, code: u32, there: f32, px: f32, own: f32, fray: f32) -> FarmLook {
    let kind = code & 15u;
    // What is planted stands in true rows; what is ploughed follows the land.
    let q = select(bent, straight, kind == FARM_ORCHARD || kind == FARM_VINEYARD || kind == FARM_HOPS);
    let seed = (code >> 4u) & 255u;
    let reaped = f32((code >> 12u) & 15u) / 15.0;
    let salt = 330u + seed;
    var o = FarmLook(0u, 0.0, 0.0, false);

    // Taken into use band by band, each from one end to the other.
    let bend = STRIP_SWING * half.x * sin(q.x / half.x * 3.14159);
    let v = (q.y + half.y + select(0.0, bend, kind == FARM_STRIPS || kind == FARM_DYE)) / STRIP_M;
    let band = i32(floor(v));
    let furthest = clamp((there * 1.6 - hash2(vec2<i32>(band, 5), salt)) / 0.6, 0.0, 1.0);
    if q.x + fray > (furthest * 2.0 - 1.0) * (half.x + px * 3.0) {
        return o;
    }
    let line = max(0.9, px * 0.5);
    let sward = FarmLook(MAT_GRASS, -0.35, 0.0, false);
    // A bank of rough grass round whatever is ploughed or mown, darker at its foot.
    if edge + fray * 0.4 < max(1.6, px * 0.8) && kind != FARM_PASTURE && kind != FARM_GARDEN {
        return FarmLook(MAT_LUSH, -0.7, 0.08, false);
    }
    // How far past the reapers this is (m): under 0 it still stands.
    let front = mix(-half.x, half.x, reaped);
    let cut = front - q.x + (vnoise(vec2<f32>(q.y / 9.0, f32(seed)), 331u) - 0.5) * 9.0;

    switch kind {
        case FARM_STRIPS: {
            let from_balk = (0.5 - abs(fract(v) - 0.5)) * STRIP_M;
            if edge < 4.5 || from_balk + fray * 0.4 < line {
                return sward;
            }
            let r = hash2(vec2<i32>(band, 6), salt);
            o = crop_look(rotation(r), vec2<f32>(q.x, q.y + bend), xz, hash2(vec2<i32>(band, 7), salt), own, px);
        }
        case FARM_CLOSES: {
            let c = close_at(q, half, seed);
            if c.y + fray * 0.3 < line * 1.3 {
                // The hedge between, with its own shade at the foot.
                return FarmLook(MAT_OAK, (own - 0.5) * 1.1, 0.06, true);
            }
            o = crop_look(rotation(c.x), c.zw, xz, fract(c.x * 17.3), own, px);
            o.ao = select(0.0, 0.16, c.y < line * 1.3 + max(1.2, px));
        }
        case FARM_GRAIN: {
            if edge + fray * 0.4 < 3.0 {
                return sward;
            }
            let r = hash2(vec2<i32>(8, 8), salt);
            let corn = select(select(CROP_BARLEY, CROP_POPPY, r > 0.8), CROP_WHEAT, r < 0.55);
            o = crop_look(select(corn, CROP_STUBBLE, cut > 0.0), q, xz, r, own, px);
            // Standing corn throws a line of shade on the stubble.
            if cut > 0.0 && cut < max(1.6, px) {
                o.ao = 0.26;
            }
        }
        case FARM_MEADOW: {
            let drift = (vnoise(xz / 17.0, 322u) - 0.5) * 0.8;
            if cut > 0.0 {
                // Swathes, laid one way and back.
                let swathe = rows(q.y, 6.0, px);
                o = FarmLook(MAT_TURF, 0.35 + swathe * 0.3 + drift * 0.6 + (own - 0.5) * 0.3, 0.0, true);
                if swathe > 0.0 && fract(q.y / row_gap(6.0, px)) < 0.16 && px < 1.2 {
                    o.mat = MAT_BARLEY;
                }
            } else {
                o = FarmLook(select(MAT_LUSH, MAT_GRASS, vnoise(xz / 5.0, 323u) + (own - 0.5) * 0.5 > 0.45), 0.1 + drift + (own - 0.5) * 0.4, 0.0, true);
                let flower = meadow_flower(xz, px);
                if flower != 0u {
                    o.mat = flower;
                    o.tone = 0.5;
                }
            }
        }
        case FARM_ORCHARD: {
            let s = planted_spot(q, half, ORCHARD_M);
            let r = length(s.to);
            // Mown between the rows, long under the trees.
            let alley = abs(s.to.y) > ORCHARD_M.y * 0.3;
            o = FarmLook(select(MAT_LUSH, MAT_GRASS, alley), select(-0.15, 0.3, alley) + (own - 0.5) * 0.5, 0.0, true);
            let grows = hash2(s.id, salt) > 0.07;
            if grows && px > 2.4 && edge > 5.0 {
                // Too small to trace: a crown apiece, lit on one side.
                let lit = dot(s.to, u.sun.xz) / 4.0;
                if r < max(3.7, px * 0.8) {
                    o.mat = select(select(MAT_BEECH, MAT_OAK, own > 0.6), MAT_BARK, season() == 2);
                    o.tone = clamp(lit, -0.8, 0.6);
                } else if length(s.to + normalize(u.sun.xz) * 4.0) < 3.7 {
                    o.ao = 0.3;
                }
            } else if grows && r < 1.4 {
                o.mat = MAT_SOIL;
                o.ao = 0.15;
            } else if grows && season() == 3 && season_third() == 2 && r < 5.0 && own > 0.8 {
                o.mat = MAT_LINEN; // fallen petals
            }
        }
        case FARM_VINEYARD: {
            let s = planted_spot(q, half, VINE_M);
            let within = edge > 3.5;
            let stony = vnoise(xz / 5.0, 340u) + (own - 0.5) * 0.6;
            o = FarmLook(select(MAT_SOIL, MAT_RUBBLE, stony > 0.95), 0.25 + (vnoise(xz / 9.0, 341u) - 0.5) + (own - 0.5) * 0.4, 0.0, true);
            if !within {
                return sward;
            }
            if px > 0.8 {
                // The rows themselves, once a vine is under a pixel or two. Few enough pixels
                // to a row and every other one stands for both.
                let gap = row_gap(VINE_M.y, px);
                let across = fract((q.y + 0.25 * gap) / gap);
                if across < 0.6 {
                    // The vine's own colour (art/farm_plants.wgsl).
                    let red = (seed & 1u) == 0u;
                    o.mat = select(MAT_BIRCH, MAT_BROADLEAF, red);
                    if season() == 1 {
                        o.mat = select(MAT_AUTUMN, MAT_CRIMSON, red);
                    }
                    if season() == 2 {
                        o.mat = MAT_BARK;
                    }
                    o.tone = -0.25 + (own - 0.5) * 0.7;
                } else if across < 0.85 {
                    o.ao = 0.3; // their shade
                }
            } else if abs(s.to.y) < 0.9 {
                o.ao = 0.14;
            }
        }
        case FARM_PASTURE: {
            let rough = vnoise(xz / 7.0, 342u) + (own - 0.5) * 0.25;
            o = FarmLook(select(MAT_GRASS, MAT_LUSH, rough > 0.6), 0.25 + (vnoise(xz / 19.0, 343u) - 0.5) * 0.8, 0.0, false);
            if rough > 0.8 {
                o.mat = MAT_TURF;
            }
            // Trodden bare where they wait at the gate, and a path from it.
            let to = q - gate;
            let inward = -normalize(gate);
            let far = dot(to, inward);
            let path = abs(dot(to, vec2<f32>(-inward.y, inward.x)) - 4.0 * sin(far * 0.07));
            if length(to) + (own - 0.5) * 3.0 < 6.0 || (path < 0.9 && far < length(gate) * 1.3 && far > 0.0 && own < 0.8) {
                o.mat = MAT_SOIL;
                o.tone = 0.3;
            }
        }
        case FARM_GARDEN: {
            // Beds between two broad ways that cross, and trodden ones between the beds.
            let cross = min(abs(q.x), abs(q.y));
            let bed = vec2<f32>(15.0, 9.0);
            let b = abs(q) / bed;
            let in_bed = (0.5 - abs(fract(b) - 0.5)) * bed;
            if edge < 2.0 || cross < max(1.7, px * 0.5) || min(in_bed.x, in_bed.y) < max(0.75, px * 0.45) {
                return FarmLook(select(MAT_SOIL, MAT_SAND, own > 0.55), 0.55, 0.0, true);
            }
            let id = vec2<i32>(floor(b)) * 2 + vec2<i32>(q >= vec2<f32>(0.0));
            let r = hash2(id, salt);
            o = crop_look(garden_crop(r), q, xz, fract(r * 31.7), own, px);
        }
        case FARM_DYE: {
            // Broad ribbons; two or three colours to a farm, in a rhythm that repeats.
            let start = i32(seed & 3u);
            let n = 2 + i32((seed >> 2u) & 1u);
            let from_balk = (0.5 - abs(fract(v) - 0.5)) * STRIP_M;
            if edge < 3.5 || from_balk + fray * 0.3 < line * 0.8 {
                return sward;
            }
            var hues = array<u32, 4>(CROP_LAVENDER, CROP_FLAX, CROP_MUSTARD, CROP_LAVENDER);
            let crop = hues[(start + band % n) & 3];
            o = crop_look(crop, vec2<f32>(q.x, q.y + bend), xz, hash2(vec2<i32>(band, 7), salt), own, px);
        }
        default: {
            // Hops: earthed up along the rows, a mound to each pole.
            if edge < 3.0 {
                return sward;
            }
            let s = planted_spot(q, half, HOP_M);
            let ridge = 1.0 - abs(s.to.y) / (HOP_M.y * 0.5);
            o = FarmLook(select(MAT_SOIL, MAT_GRASS, ridge < 0.3 && own > 0.45), -0.35 + 0.6 * ridge + (own - 0.5) * 0.4, 0.0, true);
            if px > 1.0 && length(s.to) < max(1.7, px * 0.7) {
                o.mat = MAT_SPROUT;
                o.tone = -0.2 + own * 0.5;
            } else if length(s.to) < 1.6 {
                o.ao = 0.16;
            }
        }
    }
    return o;
}
