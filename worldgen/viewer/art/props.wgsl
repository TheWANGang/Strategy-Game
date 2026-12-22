// ART DIRECTION: props (see art/README.md). Prepended to the forest shader.
//
// What grows and lies about in each habitat, and what each plant, stone and log is made of: a
// few simple solids each. The engine (prop_fields.wgsl) measures the sites, draws boxes and
// hits the solids. `Site`, `PART_*` and `u` come from the engine.

const PROP_REEDS: u32 = 0u;
const PROP_SHRUB: u32 = 1u;
const PROP_HEARTH: u32 = 2u;
const PROP_CUSHION: u32 = 3u; // heather, moss, thrift: a low dome
const PROP_TUSSOCK: u32 = 4u; // a tuft of arching grass
const PROP_FERN: u32 = 5u;    // a ring of drooping fronds
const PROP_BOULDER: u32 = 6u;
const PROP_LOG: u32 = 7u;     // a fallen trunk; driftwood on a beach
const PROP_GORSE: u32 = 8u;   // a dark bush in flower
const PROP_SEAT: u32 = 9u;    // a log to sit on by the fire
const PROP_NONE: u32 = 99u;

// What the engine measured at a site.
struct PlantSite {
    habitat: u32,
    clump: f32,     // 0..1, patches of 7 to 19 m: plants keep company
    wet: bool,
    depth: f32,     // water depth (m)
    bank: f32,      // distance to a river bank (m), < 0 in the channel
    moist: f32,     // 0..1
    slope: f32,     // rise over run
    above_sea: f32, // m
}

struct Plant {
    kind: u32,
    mat: u32,
    size: f32, // width (m), before the size exaggeration
}

// The three things that grow or lie in a habitat, and the share of sites each takes.
struct Flora {
    a: Plant,
    a_share: f32,
    b: Plant,
    b_share: f32,
    c: Plant,
    c_share: f32,
}

// No habitat fills more of its sites than this, thickest clump included.
const PLANT_MOST: f32 = 0.9;

fn flora(h: u32) -> Flora {
    let none = Plant(PROP_NONE, 0u, 0.0);
    switch h {
        case 5u: { return Flora(Plant(PROP_TUSSOCK, MAT_TURF, 1.0), 0.12, Plant(PROP_BOULDER, MAT_ROCK, 1.1), 0.05, Plant(PROP_CUSHION, MAT_BLOOM, 0.6), 0.04); } // sea cliff top
        case 6u: { return Flora(Plant(PROP_BOULDER, MAT_ROCK, 1.3), 0.16, Plant(PROP_BOULDER, MAT_WRACK, 0.9), 0.1, Plant(PROP_TUSSOCK, MAT_MARRAM, 0.9), 0.03); } // rocky shore
        case 7u: { return Flora(Plant(PROP_TUSSOCK, MAT_MARRAM, 1.0), 0.04, Plant(PROP_BOULDER, MAT_RUBBLE, 0.6), 0.02, Plant(PROP_NONE, MAT_SAND, 0.0), 0.0); } // beach
        case 8u: { return Flora(Plant(PROP_TUSSOCK, MAT_MARRAM, 1.3), 0.42, Plant(PROP_SHRUB, MAT_WILLOW, 1.0), 0.03, Plant(PROP_NONE, MAT_SAND, 0.0), 0.0); } // dunes
        case 9u: { return Flora(Plant(PROP_TUSSOCK, MAT_MARSH, 1.0), 0.3, Plant(PROP_CUSHION, MAT_LING, 0.7), 0.08, Plant(PROP_REEDS, MAT_REED, 1.4), 0.05); } // salt marsh
        case 10u: { return Flora(Plant(PROP_REEDS, MAT_LUSH, 1.5), 0.2, Plant(PROP_SHRUB, MAT_HOLM, 1.5), 0.2, Plant(PROP_NONE, MAT_SAND, 0.0), 0.0); } // mangrove
        case 11u: { return Flora(Plant(PROP_REEDS, MAT_REED, 1.9), 0.68, Plant(PROP_REEDS, MAT_MARSH, 1.6), 0.12, Plant(PROP_SHRUB, MAT_WILLOW, 1.5), 0.02); } // reedbed
        case 12u: { return Flora(Plant(PROP_REEDS, MAT_REED, 1.6), 0.16, Plant(PROP_TUSSOCK, MAT_MARSH, 1.1), 0.26, Plant(PROP_SHRUB, MAT_WILLOW, 1.5), 0.05); } // fen
        case 13u: { return Flora(Plant(PROP_TUSSOCK, MAT_MOOR, 1.0), 0.2, Plant(PROP_CUSHION, MAT_MOSS, 0.9), 0.14, Plant(PROP_CUSHION, MAT_LING, 0.8), 0.08); } // bog
        case 14u: { return Flora(Plant(PROP_FERN, MAT_BRACKEN, 1.2), 0.12, Plant(PROP_REEDS, MAT_MARSH, 1.4), 0.12, Plant(PROP_LOG, MAT_BARK, 1.7), 0.05); } // swamp wood
        case 15u: { return Flora(Plant(PROP_FERN, MAT_LUSH, 1.1), 0.1, Plant(PROP_SHRUB, MAT_WILLOW, 1.4), 0.08, Plant(PROP_LOG, MAT_BARK, 1.7), 0.03); } // riverside wood
        case 16u: { return Flora(Plant(PROP_SHRUB, MAT_OAK, 1.3), 0.1, Plant(PROP_FERN, MAT_LUSH, 1.0), 0.08, Plant(PROP_LOG, MAT_BARK, 1.7), 0.03); } // mixed broadleaf
        case 17u: { return Flora(Plant(PROP_LOG, MAT_BARK, 1.8), 0.03, Plant(PROP_SHRUB, MAT_HOLM, 1.1), 0.03, Plant(PROP_FERN, MAT_LUSH, 0.9), 0.03); } // beech wood
        case 18u: { return Flora(Plant(PROP_FERN, MAT_BRACKEN, 1.3), 0.26, Plant(PROP_SHRUB, MAT_OAK, 1.1), 0.05, Plant(PROP_LOG, MAT_BIRCHBARK, 1.6), 0.03); } // oak and birch
        case 19u: { return Flora(Plant(PROP_CUSHION, MAT_LING, 0.9), 0.14, Plant(PROP_FERN, MAT_BRACKEN, 1.1), 0.08, Plant(PROP_LOG, MAT_BARK, 1.6), 0.03); } // pine wood
        case 20u: { return Flora(Plant(PROP_FERN, MAT_LUSH, 1.3), 0.3, Plant(PROP_BOULDER, MAT_MOSS, 1.2), 0.08, Plant(PROP_LOG, MAT_MOSS, 1.9), 0.05); } // temperate rainforest
        case 21u: { return Flora(Plant(PROP_BOULDER, MAT_ROCK, 1.2), 0.05, Plant(PROP_FERN, MAT_LUSH, 0.9), 0.06, Plant(PROP_LOG, MAT_BARK, 1.7), 0.03); } // mountain conifers
        case 22u: { return Flora(Plant(PROP_SHRUB, MAT_PINE, 1.4), 0.26, Plant(PROP_BOULDER, MAT_RUBBLE, 1.2), 0.06, Plant(PROP_TUSSOCK, MAT_TURF, 0.8), 0.08); } // dwarf scrub
        case 23u: { return Flora(Plant(PROP_CUSHION, MAT_LICHEN, 0.8), 0.12, Plant(PROP_SHRUB, MAT_PINE, 1.0), 0.06, Plant(PROP_LOG, MAT_BARK, 1.5), 0.03); } // taiga
        case 24u: { return Flora(Plant(PROP_SHRUB, MAT_HOLM, 1.4), 0.16, Plant(PROP_TUSSOCK, MAT_STEPPE, 0.9), 0.1, Plant(PROP_NONE, MAT_SAND, 0.0), 0.0); } // evergreen oak
        case 25u: { return Flora(Plant(PROP_SHRUB, MAT_HOLM, 1.6), 0.34, Plant(PROP_CUSHION, MAT_BLOOM, 0.8), 0.08, Plant(PROP_BOULDER, MAT_RUBBLE, 1.0), 0.04); } // maquis
        case 26u: { return Flora(Plant(PROP_CUSHION, MAT_WILLOW, 0.8), 0.22, Plant(PROP_BOULDER, MAT_RUBBLE, 1.0), 0.1, Plant(PROP_SHRUB, MAT_HOLM, 1.0), 0.05); } // garrigue
        case 27u: { return Flora(Plant(PROP_TUSSOCK, MAT_STEPPE, 1.1), 0.22, Plant(PROP_SHRUB, MAT_HOLM, 1.2), 0.06, Plant(PROP_LOG, MAT_BARK, 1.5), 0.02); } // dry woodland
        case 28u: { return Flora(Plant(PROP_FERN, MAT_LUSH, 1.4), 0.24, Plant(PROP_SHRUB, MAT_HOLM, 1.5), 0.1, Plant(PROP_LOG, MAT_MOSS, 1.7), 0.04); } // subtropical forest
        case 29u: { return Flora(Plant(PROP_CUSHION, MAT_BLOOM, 0.6), 0.06, Plant(PROP_SHRUB, MAT_PINE, 1.0), 0.03, Plant(PROP_TUSSOCK, MAT_TURF, 0.8), 0.05); } // chalk grassland
        case 30u: { return Flora(Plant(PROP_TUSSOCK, MAT_MOOR, 1.1), 0.2, Plant(PROP_FERN, MAT_BRACKEN, 1.2), 0.1, Plant(PROP_BOULDER, MAT_ROCK, 1.1), 0.03); } // acid grassland
        case 31u: { return Flora(Plant(PROP_CUSHION, MAT_LING, 1.1), 0.3, Plant(PROP_GORSE, MAT_BLOOM, 1.4), 0.08, Plant(PROP_TUSSOCK, MAT_MOOR, 1.0), 0.05); } // heathland
        case 32u: { return Flora(Plant(PROP_TUSSOCK, MAT_MOOR, 1.2), 0.32, Plant(PROP_CUSHION, MAT_LING, 1.0), 0.12, Plant(PROP_BOULDER, MAT_ROCK, 1.3), 0.03); } // moorland
        case 33u: { return Flora(Plant(PROP_TUSSOCK, MAT_STEPPE, 1.1), 0.24, Plant(PROP_TUSSOCK, MAT_MOOR, 1.2), 0.08, Plant(PROP_NONE, MAT_SAND, 0.0), 0.0); } // steppe
        case 34u: { return Flora(Plant(PROP_CUSHION, MAT_WILLOW, 0.8), 0.08, Plant(PROP_TUSSOCK, MAT_STEPPE, 0.9), 0.06, Plant(PROP_BOULDER, MAT_RUBBLE, 1.0), 0.04); } // semi-desert
        case 36u: { return Flora(Plant(PROP_BOULDER, MAT_RUBBLE, 1.2), 0.06, Plant(PROP_TUSSOCK, MAT_STEPPE, 0.8), 0.05, Plant(PROP_NONE, MAT_SAND, 0.0), 0.0); } // badlands
        case 37u: { return Flora(Plant(PROP_TUSSOCK, MAT_TURF, 0.8), 0.1, Plant(PROP_CUSHION, MAT_BLOOM, 0.6), 0.08, Plant(PROP_BOULDER, MAT_RUBBLE, 1.3), 0.03); } // alpine meadow
        case 38u: { return Flora(Plant(PROP_CUSHION, MAT_HEATHER, 0.9), 0.2, Plant(PROP_BOULDER, MAT_RUBBLE, 1.2), 0.07, Plant(PROP_TUSSOCK, MAT_MOOR, 0.8), 0.06); } // alpine heath
        case 39u: { return Flora(Plant(PROP_BOULDER, MAT_RUBBLE, 1.3), 0.16, Plant(PROP_CUSHION, MAT_MOSS, 0.6), 0.06, Plant(PROP_TUSSOCK, MAT_TURF, 0.7), 0.04); } // fell field
        case 40u: { return Flora(Plant(PROP_BOULDER, MAT_RUBBLE, 1.6), 0.22, Plant(PROP_BOULDER, MAT_ROCK, 1.2), 0.1, Plant(PROP_NONE, MAT_SAND, 0.0), 0.0); } // scree
        case 41u: { return Flora(Plant(PROP_BOULDER, MAT_ROCK, 1.5), 0.08, Plant(PROP_TUSSOCK, MAT_TURF, 0.8), 0.03, Plant(PROP_NONE, MAT_SAND, 0.0), 0.0); } // cliff
        case 42u: { return Flora(Plant(PROP_BOULDER, MAT_RUBBLE, 1.2), 0.08, Plant(PROP_FERN, MAT_LUSH, 0.7), 0.08, Plant(PROP_SHRUB, MAT_HOLM, 1.0), 0.03); } // limestone pavement
        case 44u: { return Flora(Plant(PROP_CUSHION, MAT_LICHEN, 0.9), 0.12, Plant(PROP_TUSSOCK, MAT_MOOR, 0.9), 0.14, Plant(PROP_BOULDER, MAT_RUBBLE, 1.0), 0.04); } // tundra
        default: { return Flora(none, 0.0, none, 0.0, none, 0.0); }
    }
}

// What stands at a site: `roll` picks it, `r` sizes it.
fn plant_at(g: PlantSite, roll: f32, r: f32) -> Plant {
    let none = Plant(PROP_NONE, 0u, 0.0);
    let vary = 0.75 + r * 0.55;
    // Water's edge: reeds where it runs slack, stones where it falls.
    if g.bank > -3.5 && g.bank < 12.0 {
        if g.wet && (g.bank < 8.0 || g.depth > 0.7) {
            return none;
        }
        if g.slope > 0.16 {
            return Plant(select(PROP_NONE, PROP_BOULDER, roll < 0.10 && g.bank > 1.0), MAT_ROCK, 1.6 * vary);
        }
        return Plant(select(PROP_NONE, PROP_REEDS, roll < 0.24), MAT_MARSH, 1.4 * vary);
    }
    if g.wet {
        return none;
    }
    // The tide line: driftwood and stones, nothing rooted.
    if habitat_is_shore(g.habitat) && g.above_sea < 3.0 {
        if g.above_sea > 0.7 && roll < 0.035 && g.slope < 0.2 {
            return Plant(PROP_LOG, MAT_BIRCHBARK, 3.2 * vary);
        }
        return Plant(select(PROP_NONE, PROP_BOULDER, roll > 0.88 || (g.habitat == 6u && roll > 0.7)), MAT_ROCK, 1.4 * vary);
    }
    let f = flora(g.habitat);
    // Thick in some patches, thin between them.
    let thick = clamp((g.clump - 0.28) * 2.6, 0.12, 1.5);
    let q = roll / thick;
    var p = none;
    if q < f.a_share {
        p = f.a;
    } else if q < f.a_share + f.b_share {
        p = f.b;
    } else if q < f.a_share + f.b_share + f.c_share {
        p = f.c;
    }
    // Bare rock faces hold nothing, and a log would roll.
    if g.slope > 0.62 || (p.kind == PROP_LOG && g.slope > 0.3) {
        return none;
    }
    p.size *= vary * plant_scale(p.kind);
    return p;
}

// Low things need more size than trees and houses to read beside them.
fn plant_scale(kind: u32) -> f32 {
    switch kind {
        case PROP_CUSHION: { return 1.7; }
        case PROP_TUSSOCK, PROP_FERN: { return 1.8; }
        case PROP_BOULDER: { return 1.6; }
        case PROP_LOG: { return 2.2; }
        case PROP_REEDS: { return 1.1; }
        default: { return 1.5; }
    }
}

fn habitat_is_shore(h: u32) -> bool {
    return h <= 1u || h == 6u || h == 7u;
}

// A leaf spray of a low bush or a heather cushion (m), never finer than a pixel.
const SPRAY_CELL_M: f32 = 0.42;

// The surface of a solid where a dab meets it.
struct PropSkin {
    n: vec3<f32>,
    mat: u32,
    tone: f32,
    gap: bool, // sky or ground shows through here
}

// Bushes and cushions are leaves, not balls: world-fixed sprays each face their own way and
// fray the outline, as a tree's leaf cells do. Stone breaks into flat faces.
fn prop_skin(s: Site, prim: Prim, n: vec3<f32>, p: vec3<f32>, facing: f32, px: f32) -> PropSkin {
    var o = PropSkin(n, prim.mat, prim.tone, false);
    if s.kind == PROP_BOULDER {
        let a = s.seed * 6.28;
        let q = vec3<f32>(n.x * cos(a) - n.z * sin(a), n.y, n.x * sin(a) + n.z * cos(a));
        // Its faces, and corners knocked off it, are a good part of its size.
        let b = vec3<i32>(floor((p - s.base) / max(s.size * 0.17, px * 2.0)));
        let bid = vec2<i32>(b.x + b.y * 57, b.z - b.y * 31) + vec2<i32>(i32(s.seed * 4096.0));
        o.gap = facing < 0.55 * hash2(bid, 805u);
        o.tone += (hash2(bid, 806u) - 0.5) * 1.4;
        let f = normalize(round(q * 1.3) + q * 0.15);
        o.n = vec3<f32>(f.x * cos(a) + f.z * sin(a), f.y, -f.x * sin(a) + f.z * cos(a));
        return o;
    }
    if s.kind != PROP_SHRUB && s.kind != PROP_CUSHION && s.kind != PROP_GORSE {
        return o;
    }
    let c = vec3<i32>(floor((p - s.base) / max(SPRAY_CELL_M, px)));
    let id = vec2<i32>(c.x + c.y * 57, c.z - c.y * 31) + vec2<i32>(i32(s.seed * 4096.0));
    let h = vec3<f32>(hash2(id, 801u), hash2(id, 802u), hash2(id, 803u));
    o.gap = facing < 0.62 * h.x;
    o.n = normalize(n + (h - 0.5) * vec3<f32>(1.5, 0.9, 1.5));
    o.tone += round((h.y - 0.5) * 2.4) * 0.6;
    if s.kind == PROP_GORSE && h.z < 0.42 && n.y > -0.1 {
        o.mat = MAT_BLOOM;
        o.tone += 0.8;
    }
    return o;
}

// One solid of a prop: centre (local m), radius across, half-height, part kind (PART_*),
// material and tone. A PART_LIMB lies along `axis`. r = 0: no solid.
struct Prim {
    c: vec3<f32>,
    r: f32,
    ry: f32,
    kind: u32,
    mat: u32,
    tone: f32,
    axis: vec3<f32>,
}

fn prop_prim(s: Site, k: u32) -> Prim {
    var p: Prim;
    p.r = 0.0;
    p.kind = PART_SPHEROID;
    p.axis = vec3<f32>(0.0, 1.0, 0.0);
    p.mat = s.mat;
    let w = s.size;
    // Seeded offsets round the base, the same every frame.
    let a = (f32(k) + s.seed * 6.0) * 2.39996; // golden angle
    let j = fract(s.seed * 7.31 + f32(k) * 0.618);
    let ring = vec3<f32>(cos(a), 0.0, sin(a));
    switch s.kind {
        case 0u: { // reeds: a clump of upright blades
            if k < 5u {
                let hgt = w * (0.9 + j * 0.6);
                p.kind = PART_CONE;
                p.r = max(w * 0.12, u.eye.w * 0.35);
                p.ry = hgt * 0.5;
                p.c = s.base + ring * w * 0.38 * (0.3 + j) + vec3<f32>(0.0, hgt * 0.5, 0.0);
                p.tone = (j - 0.5) * 0.8;
            }
        }
        case 1u: { // shrub: three clumps, the middle one highest
            if k < 3u {
                let r = w * select(0.3, 0.38, k == 0u);
                p.c = s.base + select(ring * w * 0.3, vec3<f32>(0.0), k == 0u) + vec3<f32>(0.0, r * select(0.8, 1.1, k == 0u), 0.0);
                p.r = r;
                p.ry = r * 0.85;
                p.tone = (s.seed - 0.5) + select(-0.3, 0.2, k == 0u);
            }
        }
        case 3u: { // cushion: low domes grown into one another
            if k < 3u {
                let r = w * select(0.26, 0.4, k == 0u);
                p.c = s.base + select(ring * w * 0.32, vec3<f32>(0.0), k == 0u);
                p.r = r;
                p.ry = r * (0.6 + j * 0.25);
                p.tone = (j - 0.5) * 0.9 + 0.8;
            }
        }
        case 4u: { // tussock: blades leaning out of one foot
            if k < 6u {
                let lean = select(0.75, 0.1, k == 0u) * (0.7 + j * 0.5);
                p.axis = normalize(ring * lean + vec3<f32>(0.0, 1.0, 0.0));
                p.kind = PART_LIMB;
                p.r = max(w * 0.075, u.eye.w * 0.3);
                p.ry = w * (0.22 + j * 0.12);
                p.c = s.base + p.axis * p.ry;
                p.tone = (j - 0.5) * 1.2 + 1.0;
            }
        }
        case 5u: { // fern: fronds rising and falling away all round
            if k < 6u {
                let turn = (f32(k) + s.seed * 3.0) * 1.0472;
                let out = vec3<f32>(cos(turn), 0.0, sin(turn));
                p.axis = normalize(out + vec3<f32>(0.0, 0.35 + j * 0.45, 0.0));
                p.kind = PART_LIMB;
                p.r = max(w * 0.085, u.eye.w * 0.35);
                p.ry = w * 0.24;
                p.c = s.base + vec3<f32>(0.0, w * 0.1, 0.0) + p.axis * p.ry;
                p.tone = (j - 0.5) * 1.1 + 0.8;
            }
        }
        case 6u: { // boulder: one big stone, and pieces of it
            if k < 3u {
                let r = w * select(0.14 + j * 0.08, 0.36, k == 0u);
                p.c = s.base + select(ring * w * 0.46, vec3<f32>(0.0, r * 0.2, 0.0), k == 0u);
                p.r = r;
                p.ry = r * (0.65 + j * 0.3);
                p.tone = (j - 0.5) * 0.6;
            }
        }
        case 7u: { // log: a trunk lying down, the stub of a bough or two
            if k < 3u {
                let lie = s.seed * 37.0;
                let along = vec3<f32>(cos(lie), 0.0, sin(lie));
                p.kind = PART_LIMB;
                let r = max(w * 0.1, u.eye.w * 0.45);
                p.axis = along;
                p.r = r;
                p.ry = w * 0.52;
                p.c = s.base + vec3<f32>(0.0, r * 0.7, 0.0);
                if k > 0u {
                    let side = select(-1.0, 1.0, k == 1u);
                    p.axis = normalize(along * 0.6 * side + vec3<f32>(-along.z * side, 0.7, along.x * side));
                    p.r = r * 0.5;
                    p.ry = w * 0.12;
                    p.c += along * w * 0.25 * side + p.axis * p.ry;
                }
            }
        }
        case 8u: { // gorse: a dark bush, its flowers scattered over it (prop_skin)
            if k < 4u {
                let r = w * select(0.27, 0.36, k == 0u);
                p.c = s.base + select(ring * w * 0.28, vec3<f32>(0.0), k == 0u) + vec3<f32>(0.0, r * select(0.7, 1.0, k == 0u), 0.0);
                p.r = r;
                p.ry = r * 0.9;
                p.mat = MAT_HOLM;
                p.tone = (j - 0.5) * 0.6;
            }
        }
        case 9u: { // seat: a log lying across the way to the fire (`seed`: where it stands round it)
            if k < 1u {
                let round = s.seed * 6.2831853;
                p.kind = PART_LIMB;
                p.r = 0.36;
                p.ry = 1.15;
                p.axis = vec3<f32>(-sin(round), 0.0, cos(round));
                p.c = s.base + vec3<f32>(0.0, 0.36, 0.0);
                p.mat = MAT_BARK;
                p.tone = 0.7;
            }
        }
        default: { // hearth: a ring of stones round a stack of logs (its fire: art/fire.wgsl)
            if k < 9u {
                let ang = f32(k) * 0.698 + j * 0.25;
                let r = w * (0.075 + 0.035 * j);
                p.c = s.base + vec3<f32>(cos(ang), 0.0, sin(ang)) * w * 0.40 + vec3<f32>(0.0, r * 0.35, 0.0);
                p.r = r;
                p.ry = r * 0.8;
                p.mat = MAT_ROCK;
                p.tone = -0.2 - 1.2 * j; // sooted
            } else if k < 13u {
                // Leant together, charred towards the top.
                let ang = f32(k) * 1.65;
                let out = vec3<f32>(cos(ang), 0.0, sin(ang));
                p.kind = PART_LIMB;
                p.axis = normalize(vec3<f32>(0.0, 0.42, 0.0) - out * 0.85);
                p.r = w * 0.052;
                p.ry = w * 0.17;
                p.c = s.base + out * w * 0.11 + vec3<f32>(0.0, w * 0.10, 0.0);
                p.mat = MAT_BARK;
                p.tone = -1.6;
            } else if k == 13u {
                p.r = w * 0.27; // the bed of embers
                p.ry = w * 0.045;
                p.c = s.base;
                p.mat = MAT_EMBER;
                p.tone = -2.0;
            }
        }
    }
    return p;
}

