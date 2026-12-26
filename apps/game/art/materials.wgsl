// ART DIRECTION: materials and tree forms (see art/README.md).
// Prepended once to every shader that names a material (src/cdlod/shaders.rs).
//
// Every surface the renderer draws is one of these materials. A material is a row of the
// palette (art/palettes/materials.gpl, id = row + 1, in the order of `MATERIALS` in
// src/cdlod/palette.rs); the light pass picks one of its six shades. Adding a material means
// a new palette row, a new name in `MATERIALS` and a new id here.

const MAT_GRASS: u32 = 1u;
const MAT_STEPPE: u32 = 2u;
const MAT_SOIL: u32 = 3u;
const MAT_SAND: u32 = 4u;
const MAT_ROCK: u32 = 5u;
const MAT_SNOW: u32 = 6u;
const MAT_LUSH: u32 = 7u;
const MAT_MARSH: u32 = 8u;
const MAT_HEATHER: u32 = 9u;
const MAT_MUD: u32 = 10u;
const MAT_CONIFER: u32 = 11u;
const MAT_BROADLEAF: u32 = 12u;
const MAT_AUTUMN: u32 = 13u;
const MAT_BARK: u32 = 14u;
const MAT_WATER: u32 = 15u;
const MAT_THATCH: u32 = 16u;
const MAT_PLASTER: u32 = 17u;
const MAT_EMBER: u32 = 18u;
const MAT_SMOKE: u32 = 19u;
const MAT_FLOOR: u32 = 20u; // forest floor under canopy

// Depth over which water absorbs light (m): shallows show the bed, deeper goes dark.
const WATER_ABSORB_M: f32 = 2.5;

// Fine relief (art/ground.wgsl relief_look): shade steps per unit of cavity, and the cavity
// at which turf crests break to stones / damp hollows go lush.
// How far a ground facet tilts (art/ground.wgsl ground_facet), turf at full.
const GROUND_FACET_TILT: f32 = 0.9;
const RELIEF_TONE: f32 = 4.0;
const RELIEF_STONE_CAV: f32 = 0.35;
const RELIEF_LUSH_CAV: f32 = 0.3;
const MAT_PINE: u32 = 21u;
const MAT_BEECH: u32 = 22u;
const MAT_OAK: u32 = 23u;
const MAT_BIRCH: u32 = 24u;
const MAT_WILLOW: u32 = 25u;
const MAT_HOLM: u32 = 26u;
const MAT_LARCH: u32 = 27u;
const MAT_BIRCHBARK: u32 = 28u;
// Ground by habitat (art/ground.wgsl `habitat_mix`).
const MAT_LING: u32 = 29u;
const MAT_MOOR: u32 = 30u;
const MAT_BRACKEN: u32 = 31u;
const MAT_LITTER: u32 = 32u;
const MAT_NEEDLES: u32 = 33u;
const MAT_MOSS: u32 = 34u;
const MAT_PEAT: u32 = 35u;
const MAT_REED: u32 = 36u;
const MAT_MARRAM: u32 = 37u;
const MAT_TURF: u32 = 38u;
const MAT_LICHEN: u32 = 39u;
const MAT_RUBBLE: u32 = 40u;
const MAT_WRACK: u32 = 41u;
const MAT_BLOOM: u32 = 42u;
const MAT_TILE: u32 = 43u;
const MAT_IRON: u32 = 44u;
const MAT_STEEL: u32 = 45u;
const MAT_BALLAST: u32 = 46u;
const MAT_CRIMSON: u32 = 47u;
const MAT_ENGINE: u32 = 48u;
// People (art/citizens.wgsl): skin, then cloth by its dye.
const MAT_FAIR: u32 = 49u;
const MAT_OLIVE: u32 = 50u;
const MAT_UMBER: u32 = 51u;
const MAT_LINEN: u32 = 52u;
const MAT_MADDER: u32 = 53u;
const MAT_WOAD: u32 = 54u;
const MAT_WELD: u32 = 55u;
const MAT_RUSSET: u32 = 56u;
// Warships (art/ships.wgsl): haze grey, and the flight deck's dark non-skid.
const MAT_HAZE: u32 = 57u;
const MAT_DECK: u32 = 58u;
// Farms (art/farms.wgsl): ripe corn and its straw, young growth, blue-green leaves, lavender.
const MAT_WHEAT: u32 = 59u;
const MAT_BARLEY: u32 = 60u;
const MAT_SPROUT: u32 = 61u;
const MAT_KALE: u32 = 62u;
const MAT_LAVENDER: u32 = 63u;
// Houses (art/houses.wgsl): walls limed yellow.
const MAT_OCHRE: u32 = 64u;
// Red cattle (cattle.wgsl).
const MAT_CHESTNUT: u32 = 65u;
// The sea over sand: its darkest shade is the water's mid one, where the shelf falls away.
const MAT_SHALLOWS: u32 = 66u;
const MAT_CLOUDBANK: u32 = 67u;

// Foliage lets light through and is the top of the forest: the light pass treats it more
// gently in shadow (art/light.wgsl).
fn is_foliage(id: u32) -> bool {
    return id == MAT_CONIFER || id == MAT_BROADLEAF || id == MAT_AUTUMN
        || (id >= MAT_PINE && id <= MAT_LARCH);
}

// Foliage ramp per species (species ids: SP_* in src/cdlod/cover.wgsl).
fn foliage_mat(sp: u32) -> u32 {
    switch sp {
        case 1u, 2u: { return MAT_CONIFER; }   // spruce, fir
        case 3u, 5u, 13u: { return MAT_PINE; } // Scots pine, mountain pine, umbrella
        case 8u: { return MAT_BEECH; }
        case 7u: { return MAT_OAK; }
        case 6u, 10u: { return MAT_BIRCH; }    // birch, aspen
        case 11u: { return MAT_WILLOW; }
        case 16u: { return MAT_HOLM; }         // holm oak
        case 4u: { return MAT_LARCH; }
        default: { return MAT_BROADLEAF; }     // lime, alder, palm, tropical
    }
}

// The colour a wood is known by from far away, by habitat (worldgen landscape.rs `Habitat`);
// `own` is the colour of the stand's own species, for ground that is no wood.
fn wood_mat(habitat: u32, own: u32) -> u32 {
    switch habitat {
        case 14u, 15u: { return MAT_WILLOW; }     // swamp and riverside wood
        case 16u: { return MAT_BROADLEAF; }       // mixed broadleaf
        case 17u: { return MAT_BEECH; }
        case 18u: { return MAT_OAK; }             // oak and birch
        case 19u: { return MAT_PINE; }
        case 20u: { return MAT_HOLM; }            // temperate rainforest: deep, dull green
        case 21u, 23u: { return MAT_CONIFER; }    // mountain conifers, taiga
        case 24u, 25u: { return MAT_HOLM; }       // evergreen oak, maquis
        default: { return own; }
    }
}

// Tree forms: the silhouette family a species grows into (art/trees.wgsl draws each).
const FORM_BROADLEAF: u32 = 0u;
const FORM_CONIFER: u32 = 1u;
const FORM_HIGH: u32 = 2u;   // high crown on a bare bole: pines, umbrella pine, palm
const FORM_NARROW: u32 = 3u; // birch, aspen
const FORM_WILLOW: u32 = 4u;

fn tree_form(sp: u32) -> u32 {
    switch sp {
        case 1u, 2u, 4u, 5u: { return FORM_CONIFER; }
        case 3u, 13u, 14u: { return FORM_HIGH; }
        case 6u, 10u: { return FORM_NARROW; }
        case 11u: { return FORM_WILLOW; }
        default: { return FORM_BROADLEAF; }
    }
}

// A leaf cell (m): the grain of a crown's foliage (forest.wgsl `crown_hit`), never finer
// than a pixel.
const LEAF_CELL_M: f32 = 0.9;
// Close by, the sprays that fill a leaf cell (m), and how far they have come out at this dab (m).
const LEAF_SPRAY_M: f32 = 0.16;
fn leaf_sprays(px: f32) -> f32 {
    return smoothstep(0.105, 0.075, px);
}
// The same for needles: a spray is finer than a leaf cluster.
const NEEDLE_CELL_M: f32 = 0.28;

// Houses, near (art/houses.wgsl) and far (art/ground.wgsl `far_roof`): the colour a wall is
// limed, and what covers a roof (`ROOF_*`) in each of its four shades.
fn wash_mat(wash: u32) -> u32 {
    return select(MAT_PLASTER, MAT_OCHRE, wash == 1u);
}

struct RoofCover {
    mat: u32,
    tone: f32,
}

fn roof_cover(roof: u32, shade: u32) -> RoofCover {
    let step = f32(shade) - 1.5;
    switch roof {
        case 0u: { return RoofCover(MAT_THATCH, step * 0.22); }
        // Tiles run from orange to brown, as the clay was.
        case 1u: { return RoofCover(select(MAT_TILE, MAT_RUSSET, shade == 3u), select(step * 0.45, -0.1, shade == 3u)); }
        default: { return RoofCover(MAT_ROCK, step * 0.35); }
    }
}
