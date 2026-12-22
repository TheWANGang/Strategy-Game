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
const ROOF_THATCH: u32 = 0u;
const ROOF_TILE: u32 = 1u;
const WALL_TIMBER: u32 = 0u;
const WALL_STONE: u32 = 1u;

// Cells (m, as drawn): a bundle of thatch across and down the slope, a tile, a stone.
const THATCH_CELL_M: vec2<f32> = vec2<f32>(0.62, 1.15);
const TILE_CELL_M: vec2<f32> = vec2<f32>(0.5, 0.6);
const STONE_CELL_M: vec2<f32> = vec2<f32>(1.1, 0.6);
const HEDGE_CELL_M: f32 = 0.55;
// Bridges: how far piers reach below the banks, the bank at either end, a parapet's height.
const BRIDGE_DEEP_M: f32 = 9.0;
const BRIDGE_BANK_M: f32 = 9.0;
const PARAPET_M: f32 = 1.4;

const PART_WALL: u32 = 0u;
const PART_ROOF: u32 = 1u;
const PART_CHIMNEY: u32 = 2u;
const PART_COUNTER: u32 = 3u;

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
    return o;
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
    let rail = max(max(abs(abs(q.z) - hw + thick) - thick, q.y - top - PARAPET_M), max(top - 0.6 - q.y, ends));
    if st.wall == WALL_STONE {
        let body = max(max(abs(q.z) - hw, q.y - top), max(-BRIDGE_DEEP_M - q.y, ends));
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
    let deck = max(max(abs(q.z) - hw, abs(q.y - top + 0.35) - 0.35), ends);
    let gap = max(water * 2.0 / max(round(water * 2.0 / 6.0), 1.0), 1.0);
    let post_x = abs(fract(q.x / gap) - 0.5) * gap;
    let post = max(max(gap * 0.5 - 0.35 - post_x, abs(abs(q.z) - hw + 0.4) - 0.35), max(q.y - top, -BRIDGE_DEEP_M - q.y));
    let bars = max(rail, 0.35 - abs(q.y - top - 0.55));
    return min(min(deck, max(post, abs(q.x) - water)), bars) * 0.8;
}

// A thin roof on posts: two slopes from a ridge along x, `half` its plan.
fn awning_sdf(q: vec3<f32>, half: vec2<f32>, eaves: f32, rise: f32, px: f32) -> f32 {
    let y = eaves + rise * (1.0 - abs(q.z) / half.y);
    let thick = max(0.16, px * 0.45);
    return max(abs(q.y - y) - thick, max(abs(q.x) - half.x, abs(q.z) - half.y)) * 0.8;
}

// A stall: the awning, four posts and a counter on the side it sells from.
fn stall_sdf(q: vec3<f32>, h: HouseF, px: f32) -> vec2<f32> {
    let half = vec2<f32>(h.pos_yaw.w, h.dims.x) * 0.5;
    let wall = h.dims.y;
    // Posts too thin for a pixel are left out: the awning alone carries the stall from afar.
    let post = select(max(0.15, px * 0.35), -1.0, px > 0.9);
    let corner = abs(q.xz) - half + 0.35;
    let posts = max(max(abs(corner.x), abs(corner.y)) - post, max(q.y - wall, -1.0 - q.y));
    let top = 0.45 * wall;
    let counter = sd_box(
        q - vec3<f32>(0.0, top * 0.5 - 0.5, h.dims.w * half.y * 0.4),
        vec3<f32>(half.x * 0.86, top * 0.5 + 0.5, half.y * 0.42),
    );
    var out = vec2<f32>(awning_sdf(q, half, wall, h.dims.z, px), f32(PART_ROOF));
    if posts < out.x {
        out = vec2<f32>(posts, f32(PART_WALL));
    }
    if counter < out.x {
        out = vec2<f32>(counter, f32(PART_COUNTER));
    }
    return out;
}

// A well: a stone ring under a small roof on two posts.
fn well_sdf(q: vec3<f32>, h: HouseF, px: f32) -> vec2<f32> {
    let half = vec2<f32>(h.pos_yaw.w, h.dims.x) * 0.5;
    let wall = h.dims.y;
    let r = half.y * 0.8;
    let from_mid = length(q.xz);
    let ring = max(max(from_mid - r, abs(q.y - 0.1) - 1.5), min(r * 0.66 - from_mid, q.y - 0.7));
    let posts = max(max(abs(abs(q.x) - r * 0.85), abs(q.z)) - max(0.18, px * 0.4), max(q.y - wall - h.dims.z * 0.5, -q.y));
    var out = vec2<f32>(awning_sdf(q, half, wall, h.dims.z, px), f32(PART_ROOF));
    if posts < out.x {
        out = vec2<f32>(posts, f32(PART_WALL));
    }
    if ring < out.x {
        out = vec2<f32>(ring, f32(PART_COUNTER));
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
    if st.kind == KIND_BRIDGE {
        return vec2<f32>(bridge_sdf(q, h, st, px), 0.0);
    }
    if st.kind == KIND_QUAY {
        let half = vec3<f32>(len * 0.5, (wall + 2.0) * 0.5, max(wid, px) * 0.5);
        return vec2<f32>(sd_box(q - vec3<f32>(0.0, (wall - 2.0) * 0.5, 0.0), half), 0.0);
    }
    if st.kind == KIND_STALL {
        return stall_sdf(q, h, px);
    }
    if st.kind == KIND_WELL {
        return well_sdf(q, h, px);
    }
    // Walls, with a footing running a little below the floor.
    let foot = 2.0;
    var walls = sd_box(q - vec3<f32>(0.0, (wall - foot) * 0.5, 0.0), vec3<f32>(len * 0.5, (wall + foot) * 0.5, wid * 0.5));

    if st.kind == KIND_ARCADE {
        // The storey above, on posts at every bay.
        let open = wall * ARCADE_OPEN;
        let thick = max(0.34, px * 0.45);
        let bay = (len - 2.0 * thick) / max(round(len / 4.6), 1.0);
        let to_post = abs(fract((q.x + len * 0.5 - thick) / bay + 0.5) - 0.5) * bay;
        let posts = max(max(to_post, abs(abs(q.z) - wid * 0.5 + thick)) - thick, max(q.y - open, -foot - q.y));
        let upper = sd_box(q - vec3<f32>(0.0, (wall + open) * 0.5, 0.0), vec3<f32>(len, wall - open, wid) * 0.5);
        walls = min(upper, max(posts, abs(q.x) - len * 0.5));
    }

    // Roof: two slopes from a ridge that sags with age, over the walls by the eaves.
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
    let roof_d = max(max(slopes, hips), max(base_y - q.y, abs(q.x) - half_x));

    var out = vec2<f32>(walls, f32(PART_WALL));
    if roof_d < out.x {
        out = vec2<f32>(roof_d, f32(PART_ROOF));
    }
    // A squat stack at one end of the ridge; it sinks into the roof as it nears two pixels.
    if st.chimney {
        let cw = 0.055 * wid;
        let show = smoothstep(1.0, 2.0, 2.0 * cw / px);
        let top = wall + roof * mix(0.7, 1.16, show);
        let stack = sd_box(
            q - vec3<f32>(chimney_x(h), (wall + top) * 0.5, 0.0),
            vec3<f32>(cw * 1.25, (top - wall) * 0.5, cw),
        );
        if show > 0.0 && stack < out.x {
            out = vec2<f32>(stack, f32(PART_CHIMNEY));
        }
    }
    return out;
}

// Where along the ridge the chimney stands (the smoke starts there too).
fn chimney_x(h: HouseF) -> f32 {
    return select(-0.24, 0.24, house_rnd(h, 2u) < 0.5) * h.pos_yaw.w;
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
        o.mat = MAT_THATCH;
        // Fresh straw is pale; old thatch greys and darkens, unevenly.
        o.tone = 0.35 - 0.9 * st.age + own * 0.4 + (c.x - 0.5) * mix(0.7, 1.5, grain);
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
        if moss > 1.32 - 0.5 * st.age {
            o.mat = MAT_MARSH;
            o.tone = (c.x - 0.5) * 0.9;
        }
        return o;
    }
    let tile = st.roof == ROOF_TILE;
    let c = laid(p, TILE_CELL_M, 0.0, px, salt);
    let grain = smoothstep(0.9, 1.6, c.z);
    o.mat = select(MAT_ROCK, MAT_TILE, tile);
    o.tone = own * 0.5 - 0.3 * st.age + (c.x - 0.5) * mix(0.5, 1.1, grain);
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
    o.ao = 0.2 * under_eave + 0.1 * (1.0 - smoothstep(0.0, 0.14 * wall, q.y));

    let stones = laid(vec2<f32>(x, -q.y), STONE_CELL_M, 0.0, px, salt + face);
    if q.y < 0.14 * h.dims.x * 0.5 || st.wall == WALL_STONE {
        // Stone: the whole wall, or the plinth that keeps a timber house off the wet.
        o.mat = select(MAT_ROCK, MAT_PLASTER, st.wall == WALL_STONE && stones.x > 0.35);
        o.tone = select((stones.x - 0.3) * 1.2 + 0.3, (stones.x - 1.1) * 1.2, o.mat == MAT_PLASTER);
    } else if st.wall == WALL_TIMBER {
        // Lime plaster, patched and weathered, between timbers.
        let patch_c = laid(vec2<f32>(x, -q.y), vec2<f32>(0.9, 0.9), 0.0, px, salt + face);
        o.mat = MAT_PLASTER;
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
    if st.wall == WALL_TIMBER && shown {
        let post = bay_w * 0.5 - abs(in_bay) < beam * 0.5 || half - abs(x) < beam;
        // Gables carry a tie beam and a king post up to the ridge.
        let storey = select(wall, wall * 0.5, wall > 7.0);
        let rail = abs(q.y - storey) < beam * 0.5 || (wall - q.y < beam * 0.8 && q.y < wall);
        let king = !long_wall && q.y > wall && abs(x) < beam * 0.5;
        // A brace in each corner bay.
        let corner = bay == 0.0 || bay == bays - 1.0;
        let brace_y = 0.14 * wall + (0.5 + sign(x) * in_bay / bay_w) * wall * 0.62;
        let brace = corner && bays > 1.0 && bay_w > px * 9.0 && abs(q.y - brace_y) < beam * 0.7 && q.y < storey;
        if (post && q.y < wall) || rail || king || brace {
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
    let glazed = st.wall != 2u && hash2(vec2<i32>(i32(bay + level * 16.0), i32(face)), salt + 9u) < select(0.35, 0.62, long_wall);
    if glazed && q.y < wall && shown && abs(in_bay) < 0.62 && sy > 0.4 && sy < 0.76 {
        // Shutters stand open either side; the opening itself is dark.
        o.mat = MAT_ROCK;
        o.tone = -1.0;
        o.ao = 0.36;
    } else if glazed && q.y < wall && shown && abs(in_bay) < 1.05 && sy > 0.38 && sy < 0.78 && px < 0.45 {
        o.mat = select(MAT_BARK, MAT_PINE, house_rnd(h, 5u) < 0.4);
        o.tone = 0.8;
    }
    return o;
}

fn hedge_paint(q: vec3<f32>, h: HouseF, px: f32) -> Paint {
    var o: Paint;
    let cs = max(HEDGE_CELL_M, px);
    let c = vec3<i32>(floor(q / cs));
    let rnd = hash2(vec2<i32>(c.x ^ (c.z * 7919), c.y), 240u);
    o.mat = select(MAT_OAK, MAT_BEECH, house_rnd(h, 6u) < 0.18);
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

fn house_paint(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, px: f32) -> Paint {
    let st = house_style(h);
    if st.kind == KIND_HEDGE {
        return hedge_paint(q, h, px);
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
    if part == PART_ROOF {
        return roof_paint(q, n, h, st, px);
    }
    if part == PART_CHIMNEY {
        let c = laid(vec2<f32>(q.x + q.z, -q.y), vec2<f32>(0.6, 0.45), 0.0, px, 250u);
        return Paint(MAT_ROCK, 0.4 + (c.x - 0.5) * 1.2, 0.0);
    }
    return wall_paint(q, n, h, st, px);
}
