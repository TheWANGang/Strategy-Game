// How the works' index is laid out (works.rs), for those who read it (works.wgsl) and for those
// who write the crossings into it (crossings.wgsl).
//
// Words: bins across and down, where the stretches begin, how many; where the roads' begin and
// how many; where the crossings begin and how many. Then for each bin where its list begins
// (and the last one's end); the lists: layer in the top four bits, whether the ground must look
// at it (roads only), and the stretch's first word; the stretches; the crossings.
const WORKS_RAIL: u32 = 0u;
const WORKS_CANAL: u32 = 1u;
const WORKS_ROAD: u32 = 2u;
const WORKS_LIVE: u32 = 0x08000000u;
const WORKS_AT: u32 = 0x07ffffffu;
const WORKS_BIN_M: f32 = 128.0;
// A stretch of road: its ends; the lowest and the highest the ground may lie, at one end and at
// the other; which road, how far along at either end; half the opening it goes through a bank by.
const ROAD_WORDS: u32 = 12u;
// A crossing: a `CanalF` (canal_fields.wgsl) in world metres; then its road, how far along that,
// and the layer and number of what it crosses.
const CROSS_WORDS: u32 = 28u;
const CROSS_MOST: u32 = 1024u;
const RAMP_GRADE: f32 = 0.12;
const RAMP_REACH_M: f32 = 34.0;
