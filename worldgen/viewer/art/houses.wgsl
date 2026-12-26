// ART DIRECTION: buildings and hedges (see art/README.md). Prepended to the forest shader
// (src/cdlod/shaders.rs).
//
// A building is one or more gabled volumes, each a signed distance field in its own frame
// (x along its length, y up from the floor, z across). It is made the way a tree's crown is:
// its surface is laid in cells fixed to the building (bundles of thatch, tiles, stones,
// boards) that are never finer than an art pixel, each with a shade of its own, so a roof
// has the same grain as the leaves beside it. Every level stands in for the next: from afar a
// roof is its lit and shaded slopes, then courses, then bundles with ragged ends; a wall is
// one pale shade, then its frame, then its door and windows.
//
// Shade that is form (under the eaves, below a course, at the wall's foot) goes to contact
// shade; tone only carries the grain, within the texture budget (art/light.wgsl).
//
// The engine (house_fields.wgsl) places the volumes, draws their boxes and traces this
// field. `sd_box` and `HouseF` come from the engine.

// Keep in step with settlement.rs.
const KIND_BUILDING: u32 = 0u;
const KIND_HEDGE: u32 = 1u;
const KIND_BRIDGE: u32 = 2u;
const KIND_QUAY: u32 = 3u;
const KIND_STALL: u32 = 4u;
const KIND_ARCADE: u32 = 5u;
const KIND_WELL: u32 = 6u;
const KIND_GROWN: u32 = 7u; // art/farm_plants.wgsl
const ROOF_THATCH: u32 = 0u;
const ROOF_TILE: u32 = 1u;
const WALL_TIMBER: u32 = 0u;
const WALL_STONE: u32 = 1u;
const WALL_BOARDS: u32 = 2u;
const FRAME_CLOSE: u32 = 1u;
const FRAME_CROSSED: u32 = 2u;
const FRAME_COB: u32 = 3u;

// Cells (m, as drawn): a bundle of thatch across and down the slope, a tile, a stone.
const THATCH_CELL_M: vec2<f32> = vec2<f32>(0.62, 1.15);
const TILE_CELL_M: vec2<f32> = vec2<f32>(0.5, 0.6);
const STONE_CELL_M: vec2<f32> = vec2<f32>(1.1, 0.6);
// How far an upper storey stands out over the lower (m).
const JETTY_M: f32 = 0.65;
const HEDGE_CELL_M: f32 = 0.55;
// Bridges: how far piers reach below the banks, the bank at either end, a parapet's height.
const BRIDGE_DEEP_M: f32 = 9.0;
const BRIDGE_BANK_M: f32 = 9.0;
const PARAPET_M: f32 = 1.4;

const PART_WALL: u32 = 0u;
const PART_ROOF: u32 = 1u;
const PART_CHIMNEY: u32 = 2u;
const PART_COUNTER: u32 = 3u;
const PART_FRAME: u32 = 4u;  // bare timbers, scaffolding, a stack of beams
const PART_RUBBLE: u32 = 5u; // what has fallen in
const PART_DORMER: u32 = 6u;
const PART_PORCH: u32 = 7u;  // its little roof

// The share of its height that an arcade stands open below.
const ARCADE_OPEN: f32 = 0.44;

struct HouseStyle {
    kind: u32,
    roof: u32,
    wall: u32,
    chimney: bool,
    door: bool,
    hip: f32,
    age: f32,
    undone: f32, // how far it still is from finished: 1 pegged out, 0 finished
    ruin: f32,   // 0 sound, 1 footings under grass
}

// Unpacks `House::style` (settlement.rs).
fn house_style(h: HouseF) -> HouseStyle {
    let s = h.seed.z;
    var o: HouseStyle;
    o.kind = s & 7u;
    o.roof = (s >> 3u) & 3u;
    o.wall = (s >> 5u) & 3u;
    o.chimney = ((s >> 7u) & 1u) == 1u;
    o.door = ((s >> 8u) & 1u) == 1u;
    o.hip = f32((s >> 9u) & 15u) / 15.0;
    o.age = f32((s >> 13u) & 15u) / 15.0;
    o.undone = f32((s >> 17u) & 127u) / 127.0;
    o.ruin = f32((s >> 24u) & 127u) / 127.0;
    return o;
}

struct HouseTrim {
    wash: u32,
    frame: u32,
    shade: u32,
    shutters: u32,
    dormers: u32,
    stack: u32, // chimney: 0 through the ridge, 1 up one end, 2 up both
    porch: bool,
    jetty: bool,
    outshot: bool,
}

// Unpacks `Trim::packed` (settlement.rs).
fn house_trim(h: HouseF) -> HouseTrim {
    let s = h.seed.y;
    return HouseTrim(s & 3u, (s >> 2u) & 3u, (s >> 4u) & 3u, (s >> 6u) & 3u, (s >> 8u) & 3u, (s >> 10u) & 3u,
        ((s >> 12u) & 1u) == 1u, ((s >> 13u) & 1u) == 1u, ((s >> 14u) & 1u) == 1u);
}

// Where along the street side the door is (`doorstep` in citizens_village.rs).
fn door_x(h: HouseF) -> f32 {
    let len = h.pos_yaw.w;
    let bays = max(round(len / 3.6), 1.0);
    return (floor(bays * 0.5) + 0.5) * len / bays - len * 0.5;
}

// A random value in 0..1 that belongs to the building.
fn house_rnd(h: HouseF, k: u32) -> f32 {
    return hash2(vec2<i32>(i32(h.seed.x & 0xffffu), i32(k)), 201u);
}

// Eave overhang (m), drawn back to the wall's line once it is under two pixels.
fn house_eave(h: HouseF, px: f32) -> f32 {
    let eave_m = 0.1 * h.dims.x;
    return eave_m * smoothstep(1.0, 2.0, eave_m / px);
}

// Height of a bridge's roadway above its ends: a stone one humps over its arches.
fn bridge_top(x: f32, h: HouseF) -> f32 {
    let t = x / (h.pos_yaw.w * 0.5);
    return 0.15 + h.dims.y * (1.0 - t * t);
}

fn bridge_sdf(q: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> f32 {
    let hl = h.pos_yaw.w * 0.5;
    let hw = h.dims.x * 0.5;
    let top = bridge_top(q.x, h);
    let ends = abs(q.x) - hl;
    let water = hl - BRIDGE_BANK_M; // half the span over water
    // The parapet or rail, thick enough to hold a pixel.
    let thick = max(0.32, px * 0.45);
    // Going up: what stands in the water first, then the roadway, from the near bank to the far.
    let up = 1.0 - st.undone;
    let stone = st.wall == WALL_STONE;
    let laid_to = q.x + hl - 2.0 * hl * turn(up, 0.3, 0.8);
    let railed_to = q.x + hl - 2.0 * hl * turn(up, select(0.5, 0.85, stone), 1.0);
    var rail = max(max(abs(abs(q.z) - hw + thick) - thick, q.y - top - PARAPET_M), max(top - 0.6 - q.y, ends));
    rail = max(rail, select(-1.0, railed_to, st.undone > 0.0));
    if stone {
        // Course on course.
        let high = select(top, min(top, floor(turn(up, 0.0, 0.85) * (top + BRIDGE_DEEP_M) / 0.7) * 0.7 - BRIDGE_DEEP_M), st.undone > 0.0);
        let body = max(max(abs(q.z) - hw, q.y - high), max(-BRIDGE_DEEP_M - q.y, ends));
        // Round arches between piers, as many as the span needs.
        let n = max(round(water * 2.0 / 11.0), 1.0);
        let bay = water * 2.0 / n;
        let k = clamp(floor((q.x + water) / bay), 0.0, n - 1.0);
        let ax = q.x + water - (k + 0.5) * bay;
        let r = bay * 0.5 - 0.7;
        let crown = bridge_top((k + 0.5) * bay - water, h) - 1.1;
        let arch = select(abs(ax), length(vec2<f32>(ax, q.y - crown + r)), q.y > crown - r) - r;
        return min(max(body, -arch), rail) * 0.8;
    }
    // Timber: a deck on pairs of posts, with an open rail.
    var deck = max(max(abs(q.z) - hw, abs(q.y - top + 0.35) - 0.35), ends);
    deck = max(deck, select(-1.0, laid_to, st.undone > 0.0));
    let driven = mix(-BRIDGE_DEEP_M, top, turn(up, 0.0, 0.35));
    let gap = max(water * 2.0 / max(round(water * 2.0 / 6.0), 1.0), 1.0);
    let post_x = abs(fract(q.x / gap) - 0.5) * gap;
    let post = max(max(gap * 0.5 - 0.35 - post_x, abs(abs(q.z) - hw + 0.4) - 0.35), max(q.y - driven, -BRIDGE_DEEP_M - q.y));
    let bars = max(rail, 0.35 - abs(q.y - top - 0.55));
    return min(min(deck, max(post, abs(q.x) - water)), bars) * 0.8;
}

// A fishery's landing stage is a bridge with `WALL_TIMBER`: from the land at -x out over the water.
fn is_jetty(st: HouseStyle) -> bool {
    return st.kind == KIND_BRIDGE && st.wall == WALL_TIMBER;
}

// How far its deck stands over the ground and the water: a gangway up, then level.
fn jetty_top(x: f32, long: f32, high: f32) -> f32 {
    return 0.15 + high * smoothstep(0.0, 0.22, x / long + 0.5);
}

const JETTY_NET_M: vec2<f32> = vec2<f32>(-5.0, 0.5); // where along it nets hang to dry

fn jetty_sdf(q: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> vec2<f32> {
    let hl = h.pos_yaw.w * 0.5;
    let hw = h.dims.x * 0.5;
    let up = 1.0 - st.undone;
    let top = jetty_top(q.x, hl * 2.0, h.dims.y);
    let ends = abs(q.x) - hl;
    // Planks across two beams; given up, some of them fall in.
    let laid = q.x + hl - 2.0 * hl * turn(up, 0.3, 0.85);
    let c = i32(floor(q.x / 0.7));
    let lost = st.ruin > 0.0 && hash2(vec2<i32>(c, 7), 811u) < st.ruin * 0.8;
    var deck = max(max(abs(q.z) - hw, abs(q.y - top + 0.12) - max(0.12, px * 0.4)), ends);
    if lost {
        deck = max(deck, 0.35 - abs(fract(q.x / 0.7) - 0.5) * 0.7);
    }
    deck = max(deck, select(-1.0, laid, st.undone > 0.0));
    let beam = max(max(abs(abs(q.z) - hw + 0.5) - 0.18, abs(q.y - top + 0.42) - 0.2), max(ends, select(-1.0, laid, st.undone > 0.0)));
    var o = vec2<f32>(min(deck, beam), f32(PART_WALL));
    // Piles in pairs; every other one stands up past the deck to moor to.
    let gap = 2.0 * hl / 6.0;
    let k = clamp(round(q.x / gap), -2.0, 3.0);
    let x = q.x - min(k * gap, hl - 0.35);
    let tall = select(0.05, 1.25, (i32(k) & 1) == 1) + 0.12 * house_rnd(h, 20u + u32(k + 3.0));
    let head = mix(-BRIDGE_DEEP_M, jetty_top(k * gap, hl * 2.0, h.dims.y) + tall, turn(up, 0.0, 0.3));
    let pile = max(length(vec2<f32>(x, abs(q.z) - hw - 0.05)) - max(0.24, px * 0.45), max(q.y - head, -BRIDGE_DEEP_M - q.y));
    o = nearer(o, pile, PART_FRAME);
    if up < 1.0 || st.ruin > 0.3 {
        return vec2<f32>(o.x * 0.8, o.y);
    }
    // Nets over a rail on one side, sagging between its posts.
    let mid = (JETTY_NET_M.x + JETTY_NET_M.y) * 0.5;
    let half = (JETTY_NET_M.y - JETTY_NET_M.x) * 0.5;
    let r = vec3<f32>(q.x - mid, q.y - top, q.z - hw + 0.35);
    let post = max(length(vec2<f32>(abs(r.x) - half, r.z)) - max(0.1, px * 0.42), max(r.y - 2.3, -r.y));
    let rail = max(length(vec2<f32>(r.y - 2.15, r.z)) - max(0.08, px * 0.42), abs(r.x) - half - 0.25);
    o = nearer(o, min(post, rail), PART_FRAME);
    let hem = 0.55 + 0.3 * sin(r.x * 2.1 + house_rnd(h, 31u) * 6.0);
    let net = max(max(abs(r.z + 0.06 * sin(r.x * 5.0)) - max(0.05, px * 0.42), abs(r.x) - half + 0.15), max(r.y - 2.15, hem - r.y));
    o = nearer(o, net * 0.7, PART_ROOF);
    // Baskets of the catch and a barrel, by the far end.
    let b = vec3<f32>(q.x - hl + 2.6, q.y - top, q.z + hw - 0.9);
    let bx = b.x - clamp(round(b.x / 1.05), -1.0, 1.0) * 1.05;
    o = nearer(o, max(length(vec2<f32>(bx, b.z)) - 0.4 - 0.12 * b.y, abs(b.y - 0.32) - 0.32), PART_COUNTER);
    let cask = vec3<f32>(b.x + 2.7, b.y - 0.55, b.z);
    o = nearer(o, max(length(cask.xz) - 0.46 + 0.25 * cask.y * cask.y, abs(cask.y) - 0.55), PART_CHIMNEY);
    return vec2<f32>(o.x * 0.8, o.y);
}

// A thin roof on posts: two slopes from a ridge along x, `half` its plan.
fn awning_sdf(q: vec3<f32>, half: vec2<f32>, eaves: f32, rise: f32, px: f32) -> f32 {
    let y = eaves + rise * (1.0 - abs(q.z) / half.y);
    let thick = max(0.16, px * 0.45);
    return max(abs(q.y - y) - thick, max(abs(q.x) - half.x, abs(q.z) - half.y)) * 0.8;
}

// A stall: the awning, four posts and a counter on the side it sells from.
fn stall_sdf(q: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> vec2<f32> {
    let half = vec2<f32>(h.pos_yaw.w, h.dims.x) * 0.5;
    let up = 1.0 - st.undone;
    let wall = h.dims.y * mix(0.1, 1.0, turn(up, 0.0, 0.3));
    // Posts too thin for a pixel are left out: the awning alone carries the stall from afar.
    let post = select(max(0.15, px * 0.35), -1.0, px > 0.9);
    let corner = abs(q.xz) - half + 0.35;
    let posts = max(max(abs(corner.x), abs(corner.y)) - post, max(q.y - wall, -1.0 - q.y));
    let top = 0.45 * wall;
    let counter = sd_box(
        q - vec3<f32>(0.0, top * 0.5 - 0.5, h.dims.w * half.y * 0.4),
        vec3<f32>(half.x * 0.86, top * 0.5 + 0.5, half.y * 0.42),
    );
    // The awning goes up last; left out, it tears away strip by strip.
    let strip = house_rnd(h, 20u + u32(clamp(floor(q.x / 0.95 + 8.5), 0.0, 16.0)));
    let bare = (st.undone > 0.0 && strip > turn(up, 0.3, 0.98)) || (st.ruin > 0.0 && strip < st.ruin * 1.3);
    let awning = awning_sdf(q, half, wall, h.dims.z, px);
    // Where it is missing, no further than the next strip may be.
    var out = vec2<f32>(select(awning, max(awning, 0.4), bare), f32(PART_ROOF));
    if posts < out.x {
        out = vec2<f32>(posts, f32(PART_WALL));
    }
    if counter < out.x && st.ruin < 0.8 {
        out = vec2<f32>(counter, f32(PART_COUNTER));
    }
    return out;
}

// A well: a stone ring under a small roof on two posts.
fn well_sdf(q: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> vec2<f32> {
    let half = vec2<f32>(h.pos_yaw.w, h.dims.x) * 0.5;
    let wall = h.dims.y;
    let r = half.y * 0.8;
    let from_mid = length(q.xz);
    let up = 1.0 - st.undone;
    let sunk = q.y + 1.6 * (1.0 - turn(up, 0.0, 0.3));
    let ring = max(max(from_mid - r, abs(sunk - 0.1) - 1.5), min(r * 0.66 - from_mid, sunk - 0.7));
    let high = (wall + h.dims.z * 0.5) * turn(up, 0.3, 0.6);
    let posts = max(max(abs(abs(q.x) - r * 0.85), abs(q.z)) - max(0.18, px * 0.4), max(q.y - high, -q.y));
    // The ring is dug and laid first and lasts longest.
    let roofed = up > 0.6 && st.ruin < 0.45;
    let roof_half = half * max(turn(up, 0.6, 0.95), 0.05);
    var out = vec2<f32>(select(1e3, awning_sdf(q, roof_half, wall, h.dims.z, px), roofed), f32(PART_ROOF));
    if posts < out.x && up > 0.3 && st.ruin < 0.75 {
        out = vec2<f32>(posts, f32(PART_WALL));
    }
    if ring < out.x {
        out = vec2<f32>(ring, f32(PART_COUNTER));
    }
    return out;
}

// Roof: two slopes from a ridge that sags with age, over the walls by the eaves. The distances
// to its slopes (x), its hips (y) and its open edges (z), and how high up the slope (w, 0..1).
fn roof_planes(q: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> vec4<f32> {
    let len = h.pos_yaw.w;
    let wid = h.dims.x;
    let wall = h.dims.y;
    let roof = h.dims.z;
    let eave = house_eave(h, px);
    let half_z = wid * 0.5 + eave;
    let half_x = len * 0.5 + eave * 0.7;
    let rise = roof / (wid * 0.5);
    let along = clamp(q.x / half_x, -1.0, 1.0);
    let sag = select(0.0, 0.07 * st.age * roof, st.roof == ROOF_THATCH) * (1.0 - along * along);
    let apex_y = wall + roof - sag;
    var base_y = wall - eave * rise;
    if st.roof == ROOF_THATCH {
        // Thatch hangs over the eaves in uneven bundles.
        let cw = max(THATCH_CELL_M.x, px);
        base_y += (hash2(vec2<i32>(i32(floor(q.x / cw)), i32(sign(q.z))), 203u + (h.seed.x & 0xffffu)) - 0.5) * min(0.5, eave * 0.5);
    }
    let inv = 1.0 / sqrt(1.0 + rise * rise);
    let slopes = (q.y - (apex_y - abs(q.z) * rise)) * inv;
    // The ends lean in: `hip` 0 leaves the gable standing, 1 runs the slope down to the eaves.
    let hip_rise = rise * 1.25;
    let hip_y = base_y + (1.0 - st.hip) * (apex_y - base_y) + (half_x - abs(q.x)) * hip_rise;
    let hips = (q.y - hip_y) / sqrt(1.0 + hip_rise * hip_rise);
    return vec4<f32>(slopes, hips, max(base_y - q.y, abs(q.x) - half_x), (q.y - base_y) / (apex_y - base_y));
}

// --- A building that is going up or falling down ---
// Built from its parts, each of which comes and goes in its own turn. Up: footings and a stack
// of beams; the frame, bay by bay; the walls filled in between; the rafters; the covering, laid
// from the eaves to the ridge. Stone rises in courses behind a scaffold. Down: the covering goes
// in holes, then the rafters, then the walls crumble, with corners, gables and the chimney
// standing longest; what fell lies inside.

// How far a job is done that is worked on from `a` to `b`.
fn turn(at: f32, a: f32, b: f32) -> f32 {
    return clamp((at - a) / (b - a), 0.0, 1.0);
}

// The top of the wall over a point of its foot: `along` this face, `full` where it is finished.
fn wall_top(along: f32, half: f32, face: u32, full: f32, h: HouseF, st: HouseStyle, px: f32) -> f32 {
    let salt = 280u + (h.seed.x & 0xffffu) + face * 7u;
    let cs = max(STONE_CELL_M, vec2<f32>(px));
    let col = floor(along / cs.x);
    let up = 1.0 - st.undone;
    var top = full;
    if st.undone > 0.0 {
        var done = 0.0;
        if st.wall == WALL_STONE {
            // Course on course, never quite level.
            done = turn(up, 0.06, 0.62) * full + (hash2(vec2<i32>(i32(col), 1), salt) - 0.5) * 1.3;
        } else {
            // Bay after bay is filled in.
            let bay = floor((along + half) / 3.6);
            done = full * clamp(turn(up, 0.36, 0.68) * 1.9 - 0.9 * hash2(vec2<i32>(i32(bay), 2), salt), 0.0, 1.0);
        }
        let footing = 0.75 * turn(up, 0.0, 0.08);
        top = clamp(done, footing, full);
    }
    if st.ruin > 0.0 {
        let gone = smoothstep(0.38, 1.0, st.ruin);
        let worn = vnoise(vec2<f32>(col * cs.x / 3.4, f32(face) * 5.3), salt) * 0.8 + hash2(vec2<i32>(i32(col), 3), salt) * 0.2;
        // Corners hold each other up.
        let corner = smoothstep(0.55, 1.0, abs(along) / half) * 0.3;
        let left = clamp(1.0 - gone * (1.55 - worn - corner), 0.0, 1.0);
        top = min(top, max(full * left - 0.5 * gone, 0.3 + 0.7 * step(0.86, worn)));
    }
    // Whole courses, down to the footing.
    return min(max(round(top / cs.y) * cs.y, 0.3), full);
}

// Whether the roof's covering lies over a point of the slope, `u` of the way up it.
fn covered(q: vec3<f32>, u: f32, h: HouseF, st: HouseStyle, px: f32) -> bool {
    let salt = 290u + (h.seed.x & 0xffffu) + select(0u, 1u, q.z > 0.0);
    let cs = max(select(TILE_CELL_M, THATCH_CELL_M, st.roof == ROOF_THATCH), vec2<f32>(px));
    let c = floor(vec2<f32>(q.x, q.y) / cs);
    let own = hash2(vec2<i32>(c), salt);
    // (From below the lowest bundle's own share, or the eaves would hang there from the first day.)
    if st.undone > 0.0 && u + (own - 0.5) * 0.14 > turn(1.0 - st.undone, 0.62, 0.97) * 1.18 - 0.08 {
        return false;
    }
    if st.ruin > 0.0 {
        // It opens in a few places and the holes run together, the ridge soonest.
        let p = c * cs / (0.3 * h.dims.x);
        let hold = vnoise(p, salt + 3u) * 0.82 + own * 0.18 - 0.16 * u;
        return hold > turn(st.ruin, 0.06, 0.62) * 1.02 - 0.12;
    }
    return true;
}

fn works_add(a: vec2<f32>, d: f32, part: u32) -> vec2<f32> {
    return select(a, vec2<f32>(d, f32(part)), d < a.x);
}

fn works_sdf(q: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> vec2<f32> {
    let hl = h.pos_yaw.w * 0.5;
    let wid = h.dims.x;
    let hw = wid * 0.5;
    let wall = h.dims.y;
    let roof = h.dims.z;
    let up = 1.0 - st.undone;
    let foot = 2.0;
    let ax = abs(q.x);
    // (A lower storey set back under the upper one.)
    let az = abs(q.z) + select(0.0, JETTY_M, house_trim(h).jetty && q.y < wall * 0.5);
    let b = max(0.2, px * 0.45); // half a timber
    let planes = roof_planes(q, h, st, px);
    let over = max(planes.x, planes.y); // above the roof's surface
    let thick = max(select(0.35, 0.6, st.roof == ROOF_THATCH), px * 0.6);
    let storey = select(0.0, wall * ARCADE_OPEN, st.kind == KIND_ARCADE);

    // Walls: a shell, as high as each stretch of it stands.
    let out2 = max(ax - hl, az - hw);
    let shell_m = max(select(0.4, 0.75, st.wall == WALL_STONE), px * 0.6);
    let end = hl - ax < hw - az; // nearer an end wall than a long one
    let face = select(select(2u, 3u, q.z > 0.0), select(0u, 1u, q.x > 0.0), end);
    let gable = wall + roof * (1.0 - st.hip) * clamp(1.0 - az / hw, 0.0, 1.0);
    let top = wall_top(select(q.x, q.z, end), select(hl, hw, end), face, select(wall, gable, end), h, st, px);
    var w = max(max(out2, -out2 - shell_m), max(q.y - top, storey - foot - q.y));
    if storey > 0.0 {
        w = max(w, storey - q.y);
    }
    var out = vec2<f32>(w, f32(PART_WALL));

    // The frame: bents across the building at every bay, tied along its plates and ridge.
    let bays = max(round(2.0 * hl / 3.6), 1.0);
    let step_m = 2.0 * (hl - b) / bays;
    let k = clamp(round((q.x + hl - b) / step_m), 0.0, bays);
    let bent = abs(q.x + hl - b - k * step_m) - b;
    let own = house_rnd(h, 40u + u32(k));
    let posts_up = turn(up, 0.08, 0.36) * (bays + 1.0);
    let rafters_up = turn(up, 0.4, 0.62) * (bays + 1.0);
    let post_stands = k < posts_up && own > turn(st.ruin, 0.6, 0.95);
    let rafter_stands = k < rafters_up && own > turn(st.ruin, 0.4, 0.78);
    let beam_y = abs(q.y - wall + b) - b;
    if st.wall != WALL_STONE {
        if post_stands {
            let post = max(max(bent, abs(az - hw + b) - b), max(q.y - wall, -foot - q.y));
            out = works_add(out, min(post, max(max(bent, beam_y), az - hw)), PART_FRAME);
        }
        let plate = max(max(beam_y, abs(az - hw + b) - b), ax - hl);
        let reached = (q.x + hl) / step_m < posts_up - 1.0 && st.ruin < 0.72;
        if reached {
            out = works_add(out, plate, PART_FRAME);
        }
    }
    let under = abs(over + thick * 0.7 + b) - b;
    let above = max(wall - 2.0 * b - q.y, planes.z);
    if rafter_stands {
        out = works_add(out, max(max(bent, under), above), PART_FRAME);
    }
    if (q.x + hl) / step_m < rafters_up - 1.0 && st.ruin < 0.5 + 0.2 * own {
        let purlin = min(abs(planes.w - 0.52) * (roof + 0.1), abs(planes.w - 0.93) * (roof + 0.1)) - b;
        out = works_add(out, max(max(purlin, under), above), PART_FRAME);
    }

    // The covering: a thin skin, wherever it is laid and has not fallen in.
    let skin = max(max(over, -over - thick), planes.z);
    if covered(q, planes.w, h, st, px) {
        out = works_add(out, skin, PART_ROOF);
    } else {
        out.x = min(out.x, max(skin, 0.3)); // no further than the next bundle may be
    }

    if st.chimney {
        let cw = 0.055 * wid;
        let full = wall + roof * 1.16;
        let high = full * turn(up, 0.3, 0.7) * (1.0 - 0.8 * smoothstep(0.72, 1.0, st.ruin));
        if high > 0.5 && 2.0 * cw > px {
            let stack = sd_box(to_stack(q, h) - vec3<f32>(0.0, high * 0.5 - 0.5, 0.0), vec3<f32>(cw * 1.25, high * 0.5 + 0.5, cw));
            out = works_add(out, stack, PART_CHIMNEY);
        }
    }

    // Beams stacked on the floor, used up as the frame rises.
    let stack_m = 0.75 * turn(up, 0.0, 0.06) * (1.0 - turn(up, 0.1, 0.55));
    if st.undone > 0.0 && stack_m > 0.05 {
        let p = q - vec3<f32>(hl * 0.3, stack_m, 0.0);
        out = works_add(out, sd_box(p, vec3<f32>(hl * 0.45, stack_m, hw * 0.34)), PART_FRAME);
    }
    // A scaffold round what is too high to reach from a ladder.
    if st.undone > 0.0 && st.ruin < 0.4 && (st.wall == WALL_STONE || wall > 7.5) && px < 0.9 {
        let pole = max(0.13, px * 0.4);
        let ring = max(ax - hl, az - hw) - 1.1;
        let along = select(q.x, q.z, ax - hl > az - hw);
        // Set wider as the pixels grow, so the wall still shows between.
        let gap = max(3.2, px * 8.0);
        let upright = abs(fract(along / gap) - 0.5) * gap - pole;
        let ledger = abs(fract(q.y / gap) - 0.5) * gap - pole;
        let high = (wall + roof * 0.5) * clamp(turn(up, 0.0, 0.6) * 1.1, 0.0, 1.0) * (1.0 - turn(up, 0.9, 1.0)) * (1.0 - turn(st.ruin, 0.1, 0.4));
        let poles = max(max(abs(ring) - pole, min(upright, ledger)), max(q.y - high, -foot - q.y));
        out = works_add(out, poles, PART_FRAME);
    }
    // What has fallen lies in heaps between the walls, and spills over the lowest of them.
    if st.ruin > 0.2 {
        let cs = max(0.7, px);
        let c = floor(q.xz / cs);
        let heap = vnoise(c * cs / 3.0, 300u + (h.seed.x & 0xffffu)) * 0.8 + hash2(vec2<i32>(c), 301u) * 0.35;
        // Earth covers them in the end, and they settle.
        let high = 0.16 * wid * smoothstep(0.2, 0.75, st.ruin) * (1.0 - 0.6 * smoothstep(0.75, 1.0, st.ruin)) * (heap - 0.25);
        out = works_add(out, max(q.y - high, max(out2 - 0.7, -foot - q.y)) * 0.7, PART_RUBBLE);
    }
    // Dormers, porch and back room come last and go first.
    let more = trim_sdf(q, h, turn(up, 0.7, 0.97) * (1.0 - turn(st.ruin, 0.05, 0.4)), px);
    out = works_add(out, more.x, u32(more.y));
    return vec2<f32>(out.x * 0.75, out.y);
}

// What is built on to the plain gabled shape, `there` of the way to its full size. Each part
// also shrinks away before it is too small for the pixels.
fn trim_sdf(q: vec3<f32>, h: HouseF, there: f32, px: f32) -> vec2<f32> {
    var out = vec2<f32>(1e3, f32(PART_WALL));
    let tr = house_trim(h);
    let k = there * (1.0 - smoothstep(0.7, 1.3, px));
    if (h.seed.y >> 8u) == 0u || k < 0.03 {
        return out;
    }
    let hl = h.pos_yaw.w * 0.5;
    let hw = h.dims.x * 0.5;
    let wall = h.dims.y;
    let roof = h.dims.z;
    // To the street.
    let z = q.z * sign(h.dims.w);
    if tr.outshot {
        // One long slope at the back, down over a low room.
        let deep = 0.24 * h.dims.x * k;
        let out_z = -z - hw;
        let top = (q.y - wall + 0.15 + out_z * 0.55) * 0.87;
        let body = max(max(abs(q.x) - hl * 0.86, max(out_z - deep, -out_z - 0.3)), max(top, -2.0 - q.y));
        out = vec2<f32>(body, f32(PART_WALL));
    }
    if tr.dormers > 0u {
        let x = abs(select(abs(q.x) - hl * 0.5, q.x, tr.dormers == 1u));
        let half = 1.2 * k;
        let front = hw * 0.76;
        let eaves = wall + roof * 0.24 + 1.45 * k;
        let gable = eaves + 1.15 * k * (1.0 - x / (half + 0.01));
        let d = max(max(x - half, max(z - front, -z)), max((q.y - gable) * 0.7, wall - q.y));
        out = works_add(out, d, PART_DORMER);
    }
    if tr.porch {
        let x = abs(q.x - door_x(h));
        let from_wall = z - hw + select(0.0, JETTY_M, tr.jetty);
        let deep = 2.4 * k;
        let half = 1.8 * k;
        let eaves = min(3.7, wall * 0.72);
        let y = eaves + 1.3 * k * (1.0 - x / half);
        let lid = max(abs(q.y - y) - max(0.17, px * 0.45), max(x - half, max(from_wall - deep, -from_wall - 0.2)));
        out = works_add(out, lid * 0.75, PART_PORCH);
        let post = max(0.15, px * 0.4);
        let posts = max(max(abs(x - half + 0.3), abs(from_wall - deep + 0.3)) - post, max(q.y - eaves - 0.2, -1.5 - q.y));
        out = works_add(out, posts, PART_FRAME);
    }
    return out;
}

// x: distance, y: part.
fn house_sdf(q: vec3<f32>, h: HouseF, px: f32) -> vec2<f32> {
    let st = house_style(h);
    let len = h.pos_yaw.w;
    let wid = h.dims.x;
    let wall = h.dims.y;
    let roof = h.dims.z;
    if st.kind == KIND_HEDGE {
        // A run of bushes: bulges along it, and leaves that stand out cell by cell.
        let half_w = max(wid * 0.5, px * 0.55);
        // The ends round off, so a row reads as bushes and not as a wall.
        let ph = house_rnd(h, 1u) * 6.3;
        let end = q.x / (len * 0.5);
        let bulge = wid * (0.2 * sin(q.x * 1.1 + ph) + 0.12 * sin(q.x * 2.9 + q.y * 1.3 + ph * 2.0) - 0.3 * pow(abs(end), 4.0));
        let cs = max(HEDGE_CELL_M, px);
        let c = vec3<i32>(floor(q / cs));
        let leaf = (hash2(vec2<i32>(c.x ^ (c.z * 7919), c.y), 202u) - 0.6) * 0.8;
        let b = vec3<f32>(len * 0.5, wall * 0.75, half_w * 0.72);
        let d = sd_box(q - vec3<f32>(0.0, wall * 0.1, 0.0), b) - half_w * 0.28 - bulge - leaf;
        return vec2<f32>(d * 0.7, 0.0);
    }
    if is_jetty(st) {
        return jetty_sdf(q, h, st, px);
    }
    if st.kind == KIND_BRIDGE {
        return vec2<f32>(bridge_sdf(q, h, st, px), 0.0);
    }
    if st.kind == KIND_QUAY {
        let half = vec3<f32>(len * 0.5, (wall + 2.0) * 0.5, max(wid, px) * 0.5);
        return vec2<f32>(sd_box(q - vec3<f32>(0.0, (wall - 2.0) * 0.5, 0.0), half), 0.0);
    }
    if st.kind == KIND_STALL {
        return stall_sdf(q, h, st, px);
    }
    if st.kind == KIND_WELL {
        return well_sdf(q, h, st, px);
    }
    if st.kind == KIND_GROWN {
        return grown_sdf(q, h, st, px);
    }
    if st.undone > 0.0 || st.ruin > 0.0 {
        return works_sdf(q, h, st, px);
    }
    // Walls, with a footing running a little below the floor.
    let foot = 2.0;
    // They end a little way up under the eaves, or their tops would show where a roof sags.
    let plate = wall - 0.5 * house_eave(h, px);
    var walls = sd_box(q - vec3<f32>(0.0, (plate - foot) * 0.5, 0.0), vec3<f32>(len * 0.5, (plate + foot) * 0.5, wid * 0.5));

    if st.kind == KIND_ARCADE {
        // The storey above, on posts at every bay.
        let open = wall * ARCADE_OPEN;
        let thick = max(0.34, px * 0.45);
        let bay = (len - 2.0 * thick) / max(round(len / 4.6), 1.0);
        let to_post = abs(fract((q.x + len * 0.5 - thick) / bay + 0.5) - 0.5) * bay;
        let posts = max(max(to_post, abs(abs(q.z) - wid * 0.5 + thick)) - thick, max(q.y - open, -foot - q.y));
        let upper = sd_box(q - vec3<f32>(0.0, (wall + open) * 0.5, 0.0), vec3<f32>(len, wall - open, wid) * 0.5);
        walls = min(upper, max(posts, abs(q.x) - len * 0.5));
    } else if house_trim(h).jetty {
        let low = wall * 0.5;
        let upper = sd_box(q - vec3<f32>(0.0, (plate + low) * 0.5, 0.0), vec3<f32>(len, plate - low, wid) * 0.5);
        walls = min(upper, sd_box(q - vec3<f32>(0.0, (low - foot) * 0.5, 0.0), vec3<f32>(len * 0.5, (low + foot) * 0.5, wid * 0.5 - JETTY_M)));
    }

    let planes = roof_planes(q, h, st, px);
    let roof_d = max(max(planes.x, planes.y), planes.z);

    var out = vec2<f32>(walls, f32(PART_WALL));
    if roof_d < out.x {
        out = vec2<f32>(roof_d, f32(PART_ROOF));
    }
    // A squat stack at one end of the ridge; it sinks into the roof as it nears two pixels.
    if st.chimney {
        let cw = 0.055 * wid;
        let show = smoothstep(1.0, 2.0, 2.0 * cw / px);
        let top = wall + roof * mix(0.7, 1.16, show);
        // Up an end wall it starts from the ground, broad enough for the hearth inside.
        let base = select(wall, -2.0, house_trim(h).stack > 0u);
        let at = to_stack(q, h);
        let hearth = select(1.0, 1.7, base < 0.0 && q.y < wall * 0.75);
        let stack = sd_box(at - vec3<f32>(0.0, (base + top) * 0.5, 0.0), vec3<f32>(cw * 1.25, (top - base) * 0.5, cw * hearth));
        if show > 0.0 && stack < out.x {
            out = vec2<f32>(stack, f32(PART_CHIMNEY));
        }
    }
    let more = trim_sdf(q, h, 1.0, px);
    return works_add(out, more.x, u32(more.y));
}

// Where along the ridge the chimney stands (the smoke starts there too).
fn chimney_x(h: HouseF) -> f32 {
    let at = select(0.24, 0.49, house_trim(h).stack > 0u);
    return select(-at, at, house_rnd(h, 2u) < 0.5) * h.pos_yaw.w;
}

// From the foot of the nearest chimney.
fn to_stack(q: vec3<f32>, h: HouseF) -> vec3<f32> {
    let x = chimney_x(h);
    return vec3<f32>(select(q.x - x, abs(q.x) - abs(x), house_trim(h).stack == 2u), q.y, q.z);
}

// What a surface point looks like.
struct Paint {
    mat: u32,
    tone: f32,
    ao: f32,
}

// Courses laid down a slope or along a wall: rows of cells, each row shifted against the one
// above. x: the cell's own random value, y: how far down its course (0..1), z: how far one
// course spans in pixels.
fn laid(p: vec2<f32>, cell_m: vec2<f32>, ragged: f32, px: f32, salt: u32) -> vec3<f32> {
    let cs = max(cell_m, vec2<f32>(px));
    // Each bundle ends at a height of its own, so a course's lower edge is uneven.
    let col = floor(p.x / cs.x);
    let v = p.y / cs.y + ragged * hash2(vec2<i32>(i32(col), 7), salt);
    let row = floor(v);
    let shift = hash2(vec2<i32>(i32(row), 3), salt);
    let c = vec2<i32>(i32(floor(p.x / cs.x + shift)), i32(row));
    return vec3<f32>(hash2(c, salt + 1u), v - row, cs.y / px);
}

fn roof_paint(q: vec3<f32>, n: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> Paint {
    var o: Paint;
    let wid = h.dims.x;
    let wall = h.dims.y;
    let roof = h.dims.z;
    let salt = 210u + (h.seed.x & 0xffffu);
    let on_hip = abs(n.x) > abs(n.z);
    // Down the slope from the ridge, and across it.
    let down = (wall + roof - q.y) * sqrt(1.0 + pow(0.5 * wid / roof, 2.0));
    let p = vec2<f32>(select(q.x, q.z, on_hip), down);
    let from_ridge = select(abs(q.z), 1e3, on_hip);
    let own = house_rnd(h, 3u) - 0.5;
    let cover = roof_cover(st.roof, house_trim(h).shade);
    if n.y < 0.05 && st.undone + st.ruin > 0.0 {
        return Paint(select(MAT_BARK, MAT_THATCH, st.roof == ROOF_THATCH), -1.0, 0.3); // seen from inside, or its cut edge
    }
    if n.y < 0.05 {
        // Under the slopes the gable wall shows, a little shaded by the edge that overhangs it.
        let below = roof * (1.0 - abs(q.z) / (0.5 * wid)) + wall - q.y;
        if on_hip && below > max(select(0.5, 1.0, st.roof == ROOF_THATCH), px * 0.9) {
            var g = wall_paint(q, n, h, st, px);
            g.ao = max(g.ao, 0.1);
            return g;
        }
        // The edge itself, and the underside of the eaves.
        o.mat = select(MAT_BARK, MAT_THATCH, st.roof == ROOF_THATCH);
        o.tone = -1.0;
        o.ao = 0.2;
        return o;
    }
    if st.roof == ROOF_THATCH {
        let c = laid(p, THATCH_CELL_M, 0.55, px, salt);
        let grain = smoothstep(0.9, 1.6, c.z);
        // Ripe straw among the grey: most of a new roof, a little of an old one.
        o.mat = select(MAT_THATCH, MAT_WHEAT, c.x > 0.35 + 0.5 * st.age);
        // Fresh straw is pale; old thatch greys and darkens, unevenly.
        o.tone = cover.tone + 0.55 - 0.75 * st.age + own * 0.4 + (c.x - 0.5) * mix(0.7, 1.5, grain);
        o.tone -= select(0.0, 0.3, o.mat == MAT_WHEAT);
        // Each course throws a thin shade on the one below.
        o.ao = 0.11 * grain * step(1.0 - 1.0 / max(c.z, 1.0), c.y) * step(0.3, c.x);
        // The ridge is capped by a thicker roll with a cut edge.
        let cap = 0.1 * wid;
        if from_ridge < cap && cap > px * 0.7 {
            o.tone += 0.45;
            o.ao = 0.0;
        } else if from_ridge < cap + px * 0.8 && cap > px * 1.5 {
            o.ao = 0.14;
        }
        // Moss takes hold low on an old roof, in patches of whole bundles.
        let moss = vnoise(p / 2.6 + f32(h.seed.x & 255u), 211u) + (c.x - 0.5) * 0.35 + down / (wid * 3.0);
        if moss > 1.42 - 0.45 * st.age {
            o.mat = MAT_MARSH;
            o.tone = (c.x - 0.5) * 0.9;
        }
        return o;
    }
    let c = laid(p, TILE_CELL_M, 0.0, px, salt);
    let grain = smoothstep(0.9, 1.6, c.z);
    o.mat = cover.mat;
    o.tone = cover.tone + own * 0.5 - 0.3 * st.age + (c.x - 0.5) * mix(0.5, 1.1, grain);
    o.ao = 0.07 * grain * step(1.0 - 1.0 / max(c.z, 1.0), c.y);
    if from_ridge < max(0.045 * wid, px * 0.6) {
        o.tone += 0.6;
        o.ao = 0.0;
    }
    return o;
}

fn wall_paint(q: vec3<f32>, n: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> Paint {
    var o: Paint;
    let len = h.pos_yaw.w;
    let wid = h.dims.x;
    let wall = h.dims.y;
    let salt = 230u + (h.seed.x & 0xffffu);
    let long_wall = abs(n.z) > 0.7;
    if st.kind == KIND_ARCADE && (q.y < wall * ARCADE_OPEN || n.y < -0.5) {
        return Paint(MAT_BARK, 0.5, select(0.0, 0.3, n.y < -0.5));
    }
    // Along this face from its middle, and half its length.
    let x = select(q.z, q.x, long_wall);
    let half = select(wid, len, long_wall) * 0.5;
    let face = u32(select(select(0.0, 1.0, n.x > 0.0), select(2.0, 3.0, n.z > 0.0), long_wall));
    // Shade: under the eaves, and where the wall meets the ground.
    let under_eave = select(0.0, 1.0 - smoothstep(0.0, 0.3 * wall, wall - q.y), long_wall && q.y < wall);
    let tr = house_trim(h);
    o.ao = 0.2 * under_eave + 0.1 * (1.0 - smoothstep(0.0, 0.14 * wall, q.y));

    if tr.jetty && q.y < wall * 0.5 {
        o.ao += 0.2 * smoothstep(0.3 * wall, 0.5 * wall, q.y);
        if n.y < -0.5 {
            return Paint(MAT_BARK, -0.8, 0.35);
        }
    }

    let stones = laid(vec2<f32>(x, -q.y), STONE_CELL_M, 0.0, px, salt + face);
    if q.y < 0.14 * h.dims.x * 0.5 || st.wall == WALL_STONE {
        // Stone: the whole wall, or the plinth that keeps a timber house off the wet.
        o.mat = select(MAT_ROCK, MAT_PLASTER, st.wall == WALL_STONE && stones.x > 0.35);
        o.tone = select((stones.x - 0.3) * 1.2 + 0.3, (stones.x - 1.1) * 1.2, o.mat == MAT_PLASTER);
    } else if st.wall == WALL_TIMBER {
        // Lime plaster, patched and weathered, between timbers.
        let patch_c = laid(vec2<f32>(x, -q.y), vec2<f32>(0.9, 0.9), 0.0, px, salt + face);
        o.mat = wash_mat(tr.wash);
        o.tone = -0.35 - 0.5 * st.age + (house_rnd(h, 4u) - 0.5) * 0.6 + (patch_c.x - 0.5) * 0.55;
    } else {
        // Upright boards, each its own grey-brown.
        let bw = max(0.42, px);
        let b = floor(x / bw);
        o.mat = MAT_BARK;
        o.tone = 0.5 + (hash2(vec2<i32>(i32(b), i32(face)), salt) - 0.5) * 1.3;
    }

    // Bays: posts, a rail, and an opening in some of them, each only once it spans pixels.
    let bays = max(round(2.0 * half / 3.6), 1.0);
    let bay_w = 2.0 * half / bays;
    let bay = clamp(floor((x + half) / bay_w), 0.0, bays - 1.0);
    let in_bay = x + half - (bay + 0.5) * bay_w; // from the bay's middle
    let shown = bay_w > px * 5.0;
    let beam = max(0.3, px * 0.9);
    if st.wall == WALL_TIMBER && tr.frame != FRAME_COB && shown {
        let post = bay_w * 0.5 - abs(in_bay) < beam * 0.5 || half - abs(x) < beam;
        // Gables carry a tie beam and a king post up to the ridge.
        let storey = select(wall, wall * 0.5, wall > 7.0);
        let rail = abs(q.y - storey) < beam * 0.5 || (wall - q.y < beam * 0.8 && q.y < wall);
        let king = !long_wall && q.y > wall && abs(x) < beam * 0.5;
        // A brace in each corner bay.
        let corner = bay == 0.0 || bay == bays - 1.0;
        let brace_y = 0.14 * wall + (0.5 + sign(x) * in_bay / bay_w) * wall * 0.62;
        let studs = tr.frame == FRAME_CLOSE && px < 0.32 && q.y < wall && abs(fract((x + half) / bay_w * 3.0 + 0.5) - 0.5) * bay_w / 3.0 < beam * 0.4;
        // A cross fills the panel over the rail of a tall wall, or the whole of a low one.
        let foot_y = select(0.14 * wall, storey, wall > 7.0);
        let cross_y = (q.y - foot_y) / (wall - foot_y) - 0.5;
        let crossed = tr.frame == FRAME_CROSSED && (u32(bay) & 1u) == 0u && bay_w > px * 7.0 && abs(cross_y) < 0.5
            && abs(abs(cross_y) - abs(in_bay) / bay_w) * bay_w < beam * 0.6;
        let brace = tr.frame == 0u && corner && bays > 1.0 && bay_w > px * 9.0 && abs(q.y - brace_y) < beam * 0.7 && q.y < storey;
        if (post && q.y < wall) || rail || king || brace || studs || crossed {
            o.mat = MAT_BARK;
            o.tone = 0.6;
        }
    }
    // The door stands in the middle bay of the street side; windows in some of the others.
    let street = long_wall && sign(q.z) == sign(h.dims.w);
    let door_bay = floor(bays * 0.5);
    if street && st.door && bay == door_bay && abs(in_bay) < 0.95 && q.y < min(4.2, wall * 0.86) {
        let jamb = abs(in_bay) > 0.95 - px * 0.7 && px < 0.5;
        o.mat = MAT_BARK;
        o.tone = select(-0.6, 0.9, jamb);
        o.ao = select(0.25, 0.05, jamb);
        return o;
    }
    let storeys = select(1.0, 2.0, wall > 7.0);
    let sy = fract(clamp(q.y / wall, 0.0, 0.999) * storeys);
    let level = floor(clamp(q.y / wall, 0.0, 0.999) * storeys);
    let glazed = st.wall != WALL_BOARDS && hash2(vec2<i32>(i32(bay + level * 16.0), i32(face)), salt + 9u) < select(0.35, 0.62, long_wall);
    if glazed && q.y < wall && shown && abs(in_bay) < 0.62 && sy > 0.4 && sy < 0.76 {
        // Shutters stand open either side; the opening itself is dark.
        o.mat = MAT_ROCK;
        o.tone = -1.0;
        o.ao = 0.36;
    } else if glazed && q.y < wall && shown && abs(in_bay) < 1.05 && sy > 0.38 && sy < 0.78 && px < 0.45 {
        o.mat = select(select(select(MAT_WOAD, MAT_MADDER, tr.shutters == 2u), MAT_PINE, tr.shutters == 1u), MAT_BARK, tr.shutters == 0u);
        o.tone = select(0.0, 0.8, tr.shutters < 2u);
    }
    return o;
}

fn hedge_paint(q: vec3<f32>, h: HouseF, px: f32) -> Paint {
    var o: Paint;
    let cs = max(HEDGE_CELL_M, px);
    let c = vec3<i32>(floor(q / cs));
    let rnd = hash2(vec2<i32>(c.x ^ (c.z * 7919), c.y), 240u);
    o.mat = select(MAT_OAK, MAT_BEECH, house_rnd(h, 6u) < 0.18);
    // Twigs in winter, but for the holly in it. The first leaves are light.
    if season() == 2 && rnd > 0.25 {
        o.mat = MAT_BARK;
    } else if season() == 3 && rnd > 0.4 {
        o.mat = MAT_BIRCH;
    }
    o.tone = (rnd - 0.5) * 1.5 + (house_rnd(h, 7u) - 0.5) * 0.8;
    // Dark at the foot, where no light gets in.
    o.ao = 0.26 * (1.0 - smoothstep(0.0, 0.7, q.y / max(h.dims.y, 0.1)));
    return o;
}

// Dressed stone, as the hall's walls: pale blocks with darker ones among them.
fn masonry(p: vec2<f32>, h: HouseF, px: f32) -> Paint {
    let c = laid(p, STONE_CELL_M, 0.0, px, 260u + (h.seed.x & 0xffffu));
    if c.x > 0.45 {
        return Paint(MAT_PLASTER, (c.x - 1.2) * 1.2, 0.0);
    }
    return Paint(MAT_ROCK, c.x * 1.6 + 0.1, 0.0);
}

fn bridge_paint(q: vec3<f32>, n: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> Paint {
    let stone = st.wall == WALL_STONE;
    let over = q.y - bridge_top(q.x, h);
    if n.y > 0.6 && over < 0.4 {
        // The roadway: trodden like the street it carries, or planks laid across.
        let c = laid(q.xz, vec2<f32>(0.9, 0.9), 0.0, px, 262u);
        if stone {
            return Paint(MAT_SOIL, 0.75 + (c.x - 0.5) * 0.7, 0.0);
        }
        let plank = hash2(vec2<i32>(i32(floor(q.x / max(0.6, px))), 5), 263u);
        return Paint(MAT_BARK, 0.7 + (plank - 0.5) * 1.1, 0.0);
    }
    if !stone {
        return Paint(MAT_BARK, 0.2, select(0.0, 0.2, over < -0.7));
    }
    var o = masonry(vec2<f32>(q.x + q.z, -q.y), h, px);
    if n.y > 0.6 {
        o.tone += 0.5; // the coping catches the light
    }
    o.ao = 0.3 * smoothstep(-1.0, -5.0, over);
    return o;
}

fn jetty_paint(q: vec3<f32>, n: vec3<f32>, part: u32, px: f32) -> Paint {
    switch part {
        case PART_FRAME: {
            // Bleached above, dark with weed where the water comes.
            return Paint(MAT_BARK, select(0.9, -0.9, q.y < 0.5), 0.0);
        }
        case PART_ROOF: {
            // Meshes, with corks along the hem.
            let c = fract(vec2<f32>(q.x + q.y, q.x - q.y) / 0.5);
            let mesh = px < 0.16 && min(c.x, c.y) > 0.3;
            return Paint(MAT_RUSSET, select(0.7, -0.7, mesh), 0.0);
        }
        case PART_COUNTER: {
            if n.y > 0.6 {
                let c = vec2<i32>(floor(q.xz / max(0.18, px)));
                return Paint(MAT_STEEL, select(0.5, 1.7, hash2(c, 812u) > 0.45), 0.0);
            }
            return Paint(MAT_THATCH, select(-0.6, 0.2, px > 0.12 || fract(q.y / 0.2) < 0.5), 0.0);
        }
        case PART_CHIMNEY: { return Paint(MAT_BARK, select(0.6, 0.0, n.y < 0.6), 0.0); }
        default: {}
    }
    if n.y > 0.6 {
        // Planks across, silvered by the weather, no two alike.
        let wide = max(0.7, px * 1.5);
        let plank = hash2(vec2<i32>(i32(floor(q.x / wide)), 5), 813u);
        let gap = px < 0.14 && fract(q.x / wide) < 0.14;
        return Paint(MAT_BARK, select(0.7 + (plank - 0.5) * 2.2, -0.9, gap), 0.0);
    }
    return Paint(MAT_BARK, 0.1, 0.1);
}

// Awnings striped in the dyes a village has, and goods heaped on the counter.
fn stall_paint(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, px: f32) -> Paint {
    if part == PART_ROOF {
        if n.y < 0.0 {
            return Paint(MAT_BARK, -0.6, 0.3);
        }
        let stripe = max(0.95, px * 1.05);
        if (i32(floor(q.x / stripe + 0.5)) & 1) == 0 {
            return Paint(MAT_PLASTER, -0.15, 0.0);
        }
        let dye = house_rnd(h, 12u);
        let mat = select(select(select(MAT_THATCH, MAT_HEATHER, dye < 0.75), MAT_PINE, dye < 0.6), MAT_TILE, dye < 0.4);
        return Paint(mat, 0.3, 0.0);
    }
    if part == PART_COUNTER && n.y > 0.6 {
        let c = vec2<i32>(floor(q.xz / max(0.6, px)));
        let r = hash2(c, 270u + (h.seed.x & 0xffffu));
        let mat = select(select(select(MAT_SOIL, MAT_THATCH, r < 0.8), MAT_LUSH, r < 0.55), MAT_TILE, r < 0.28);
        return Paint(mat, 0.5, 0.05);
    }
    return Paint(MAT_BARK, 0.6, 0.1 * (1.0 - smoothstep(0.0, 1.0, q.y)));
}

fn well_paint(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, px: f32) -> Paint {
    if part == PART_COUNTER {
        if length(q.xz) < h.dims.x * 0.28 {
            return Paint(MAT_ROCK, -1.4, 0.4); // down the shaft
        }
        return masonry(vec2<f32>(atan2(q.z, q.x) * h.dims.x * 0.4, -q.y), h, px);
    }
    if part == PART_ROOF && n.y > 0.0 {
        let c = laid(q.xz, TILE_CELL_M, 0.0, px, 272u);
        return Paint(MAT_TILE, (c.x - 0.5) * 0.9, 0.0);
    }
    return Paint(MAT_BARK, 0.2, 0.0);
}

// A building going up or falling down (`works_sdf`).
fn works_paint(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, st: HouseStyle, px: f32) -> Paint {
    let salt = 310u + (h.seed.x & 0xffffu);
    let c = vec3<i32>(floor(q / max(0.7, px)));
    let own = hash2(vec2<i32>(c.x ^ (c.z * 7919), c.y), salt);
    // Green takes hold from the ground up, and on whatever lies flat.
    let flat_top = smoothstep(0.4, 0.8, n.y);
    let green = st.ruin * (0.75 + 0.5 * flat_top) - 0.25 * q.y / h.dims.y + (own - 0.5) * 0.5;
    if part == PART_FRAME {
        // New-hewn timber is pale; it greys as it stands open to the rain.
        let new_cut = Paint(MAT_THATCH, 0.25 + (own - 0.5) * 0.5, 0.0);
        return select_paint(new_cut, Paint(MAT_BARK, 0.7 + (own - 0.5) * 0.6, 0.0), st.ruin > 0.0);
    }
    if part == PART_DORMER || part == PART_PORCH {
        return trim_paint(q, n, part, h, st, px);
    }
    if part == PART_RUBBLE {
        if green > 0.62 {
            return Paint(select(MAT_GRASS, MAT_LUSH, own > 0.6), 0.2 + (own - 0.5) * 1.2, 0.0);
        }
        let straw = st.roof == ROOF_THATCH && own < 0.5;
        let mat = select(select(MAT_RUBBLE, MAT_TILE, st.roof == ROOF_TILE && own < 0.4), MAT_LITTER, straw);
        return Paint(mat, (own - 0.6) * 1.2, 0.16);
    }
    if part == PART_ROOF {
        var o = roof_paint(q, n, h, st, px);
        if n.y > 0.05 {
            o.tone += 0.35 * st.undone - 0.7 * st.ruin; // fresh straw, or rotten
            if green + 0.1 * own > 0.55 {
                o = Paint(MAT_MOSS, (own - 0.5) * 1.1, o.ao);
            }
        }
        return o;
    }
    // Walls.
    let inside = max(abs(q.x) - h.pos_yaw.w * 0.5, abs(q.z) - h.dims.x * 0.5) < -0.25;
    if green > 0.72 {
        return Paint(select(MAT_MOSS, MAT_MARSH, own > 0.6), (own - 0.5) * 1.1, select(0.0, 0.15, inside));
    }
    if n.y > 0.6 || inside {
        // The broken or unfinished top of the wall, and its inner face.
        let mat = select(MAT_SOIL, MAT_ROCK, st.wall == WALL_STONE);
        return Paint(mat, 0.4 + (own - 0.5) * 0.9, select(0.0, 0.22, inside && n.y < 0.6));
    }
    var o = wall_paint(q, n, h, st, px);
    if o.mat == wash_mat(house_trim(h).wash) && st.wall == WALL_TIMBER {
        // Daub is brown until it is limed, and shows again where the lime has come off.
        let coat = vnoise(vec2<f32>(q.x + q.z, q.y) / 2.2, salt) * 0.8 + own * 0.2;
        if coat > min(turn(1.0 - st.undone, 0.7, 0.92) * 1.1, 1.05 - 1.1 * st.ruin) {
            o.mat = MAT_SOIL;
            o.tone = 0.55 + (own - 0.5) * 0.7;
        }
    }
    o.tone -= 0.3 * st.ruin;
    return o;
}

// A dormer or the roof of a porch.
fn trim_paint(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, st: HouseStyle, px: f32) -> Paint {
    let cover = roof_cover(st.roof, house_trim(h).shade);
    let c = laid(vec2<f32>(q.z, q.x), select(TILE_CELL_M, THATCH_CELL_M * 0.7, st.roof == ROOF_THATCH), 0.0, px, 330u + (h.seed.x & 0xffffu));
    if n.y > 0.25 {
        let aged = select(-0.3, -0.6, st.roof == ROOF_THATCH) * st.age;
        return Paint(cover.mat, cover.tone + 0.25 + aged + (c.x - 0.5) * 0.9, 0.0);
    }
    if part == PART_PORCH {
        return Paint(MAT_BARK, 0.3, select(0.0, 0.2, n.y < -0.3));
    }
    // The dormer's face: a dark window in a limed gable; its cheeks are boarded.
    if abs(n.z) < 0.6 {
        return Paint(MAT_BARK, 0.2 + (c.x - 0.5) * 0.6, 0.1);
    }
    let x = abs(select(abs(q.x) - h.pos_yaw.w * 0.25, q.x, house_trim(h).dormers == 1u));
    let up = q.y - h.dims.y - h.dims.z * 0.24;
    if x < 0.62 && up > 0.3 && up < 1.5 {
        return Paint(MAT_ROCK, -1.0, 0.3);
    }
    return Paint(select(wash_mat(house_trim(h).wash), MAT_BARK, st.wall == WALL_BOARDS), -0.3, 0.05);
}

fn select_paint(a: Paint, b: Paint, second: bool) -> Paint {
    if second {
        return b;
    }
    return a;
}

fn house_paint(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, px: f32) -> Paint {
    let st = house_style(h);
    if st.kind == KIND_HEDGE {
        return hedge_paint(q, h, px);
    }
    if is_jetty(st) {
        return jetty_paint(q, n, part, px);
    }
    if st.kind == KIND_BRIDGE {
        return bridge_paint(q, n, h, st, px);
    }
    if st.kind == KIND_QUAY {
        return masonry(vec2<f32>(q.x, select(-q.y, q.z, n.y > 0.6)), h, px);
    }
    if st.kind == KIND_STALL {
        return stall_paint(q, n, part, h, px);
    }
    if st.kind == KIND_WELL {
        return well_paint(q, n, part, h, px);
    }
    if st.kind == KIND_GROWN {
        return grown_paint(q, n, part, h, st, px);
    }
    if part != PART_CHIMNEY && st.undone + st.ruin > 0.0 {
        return works_paint(q, n, part, h, st, px);
    }
    if part == PART_ROOF {
        return roof_paint(q, n, h, st, px);
    }
    if part == PART_CHIMNEY {
        let c = laid(vec2<f32>(q.x + q.z, -q.y), vec2<f32>(0.6, 0.45), 0.0, px, 250u);
        // Brick on tiled houses, stone on the rest.
        if st.roof == ROOF_TILE {
            return Paint(MAT_TILE, -0.7 + (c.x - 0.5) * 0.9, 0.0);
        }
        return Paint(MAT_ROCK, 0.4 + (c.x - 0.5) * 1.2, 0.0);
    }
    if part == PART_FRAME {
        return Paint(MAT_BARK, 0.7, 0.0);
    }
    if part == PART_DORMER || part == PART_PORCH {
        return trim_paint(q, n, part, h, st, px);
    }
    let out_z = -q.z * sign(h.dims.w) - h.dims.x * 0.5;
    if house_trim(h).outshot && out_z > -0.1 {
        // The roof runs on over the back room; its edge, and the crease where the two meet.
        if n.y > 0.3 {
            return roof_paint(q, n, h, st, px);
        }
        if q.y > h.dims.y - 0.65 - out_z * 0.55 {
            let cover = roof_cover(st.roof, house_trim(h).shade);
            return Paint(cover.mat, cover.tone - 0.5, 0.15);
        }
    }
    return wall_paint(q, n, h, st, px);
}
