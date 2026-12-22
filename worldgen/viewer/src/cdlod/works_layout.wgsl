// How the works' index is laid out (works.rs), for those who read it (works.wgsl) and for those
// who write the crossings into it (crossings.wgsl).
//
// Words: bins across and down, where the stretches begin, how many; where the roads' begin and
// how many; where the crossings begin and how many; where the rivers' begin and how many. Then for each bin where its list begins
// (and the last one's end); the lists: layer in the top four bits, whether the ground must look
// at it (roads only), and the stretch's first word; the stretches; the crossings.
const WORKS_RAIL: u32 = 0u;
const WORKS_CANAL: u32 = 1u;
const WORKS_RIVER: u32 = 2u;
const WORKS_ROAD: u32 = 3u;
const WORKS_HEAD: u32 = 10u;
const WORKS_LIVE: u32 = 0x08000000u;
const WORKS_AT: u32 = 0x07ffffffu;
const WORKS_BIN_M: f32 = 128.0;
// A stretch of road: its ends; the lowest and the highest the ground may lie, at one end and at
// the other; which road, how far along at either end; half the opening it goes through a bank by;
// what goes on it.
const ROAD_WORDS: u32 = 13u;
const WAY_FOOT: f32 = 0.0;
const WAY_LANE: f32 = 1.0;
const WAY_CAR: f32 = 2.0;
// A stretch of river, only near something built: its ends, the water's level at either, half its
// width at either, its stone, 1 where people have walled it in.
const RIVER_WORDS: u32 = 10u;

// A canal's (`Canals::stretches`).
const CANAL_WORDS: u32 = 16u;
// A crossing: a `CanalF` (canal_fields.wgsl) in world metres; then its road, how far along that,
// and the layer and number of what it crosses.
const CROSS_WORDS: u32 = 28u;
const CROSS_MOST: u32 = 1024u;
// The road of a crossing that is no road's.
const NO_ROAD: u32 = 0xffffffffu;
const RAMP_GRADE: f32 = 0.12;
const RAMP_REACH_M: f32 = 34.0;

// A stream no further than this below a canal's water runs into it; a lower one goes under (m).
const JOIN_BELOW_M: f32 = 1.5;

// Stands for the level of a stream on the side of a canal where there is none.
const NO_MOUTH: f32 = 1e6;

// How far beyond a canal's bank the mouth of a culvert under it stands, for a stream whose water
// lies at `water`: where the bank's slope has come down to its headwall.
const CULVERT_HEAD_M: f32 = 2.6;
fn culvert_out(bank: f32, water: f32) -> f32 {
    let h = max(bank - water - CULVERT_HEAD_M, 0.0) / 0.5; // (CANAL_BANK_SLOPE)
    return 0.5 + 0.5 * (h + sqrt(h * h + 20.0 * h)); // `canal_ease`, turned round
}

// Half the roadway of a bridge, by what goes over it (m).
fn way_half(way: f32) -> f32 {
    return select(select(3.2, 4.4, way == WAY_CAR), 1.6, way == WAY_FOOT);
}
