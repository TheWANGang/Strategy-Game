// How the atlas of standing things (things.rs) lies: shared by what draws from it (things.wgsl)
// and what lights it (cdlod_light.wgsl).
//
// Its tiles are rings. While the view pans, a dab keeps its texel, and what comes into view takes
// the place of what has left. A scrolled pixel is one of the screen plus `scroll`.
struct Tiles {
    side: vec2<u32>, // of a tile (dabs)
    dab: u32,        // pixels per dab
    pad0: u32,
    scroll: vec2<u32>, // under a tile's sides in pixels
    lift: f32,       // what the depths kept are over the true ones
    pad1: u32,
}

// A kept depth from here on is no thing's.
const NO_THING: f32 = 2.0;

fn scrolled(t: Tiles, px: vec2<u32>) -> vec2<u32> {
    let v = px + t.scroll;
    let round = t.side * t.dab;
    return select(v, v - round, v >= round);
}

// The dab over a scrolled pixel on the grid of tile `grid`: up to `side`, which is dab 0.
fn dab_over(t: Tiles, v: vec2<u32>, grid: vec2<u32>) -> vec2<u32> {
    return (v + t.dab - grid) / t.dab;
}

fn dab_texel(t: Tiles, k: vec2<u32>, grid: vec2<u32>) -> vec2<u32> {
    return grid * t.side + select(k, k - t.side, k >= t.side);
}
