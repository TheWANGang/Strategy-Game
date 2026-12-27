// Ground stage 1, EXPAND: world -> physical fields per lattice point (no look).
// Part of the TERRAIN module (shaders.rs): the files share one namespace.

// ---------------------------------------------------------------------------------------
// The ground in three layers.
//   Expand (`cs_expand`): the world's synthesis at every point of a world-fixed square lattice
//     (spacing `fine`, nested by zoom as in `dab_at`), kept in a world-anchored ring: point c
//     lives in slot c mod the store's sides, keyed by c, the spacing and the zoom steps it was
//     synthesised for, so a frame synthesises only the points that newly came into the window
//     (a strip when panning or zooming out; everything after a zoom step). Work goes by blocks
//     of 8x8 points (`Block`): each pass is handed only the blocks that need it. The window leans
//     along the line of sight (`lat_shift`): on steep ground the view covers a long narrow
//     strip, which an upright square would mostly miss.
//   Look (`cs_look`): the points of each block that can show decide their look once.
//   Surface (`vs_lattice`/`fs_lattice`): a coarse grid on the same lattice (a vertex every
//     `m` points) gives each pixel its ground point; the pixel takes the dab nearest on screen
//     (`dab_at`) and reads that dab's look. No pixel shades the ground.
struct Lattice {
    a: vec4<i32>, // window's first lattice index x, z; its sides nx, nz (lattice points)
    b: vec4<f32>, // fine spacing (m), k, grow (0..1), mesh step m (lattice points)
    s: vec4<f32>, // target size (px); the window's lean (points across per point along); 1: rows run along x
    d: vec4<i32>, // the store's sides (lattice points, whole blocks); the looks' and the light's revision
    e: vec4<i32>, // the store's layout and spacing (`Block` key); the window in blocks, along and across; room of a work list
    f: vec4<i32>, // twice a count of frames, and 1 if the window is not the last frame's; how many frames a zoom step's synthesis, looks and water are spread over
    g: vec4<i32>, // where the spacing has just doubled (1) or halved (-1): which; the sides of the ring `kept`
    h: vec4<f32>, // the strip of ground wanted, which the window's box leans round: a point on its axis (m), its direction
    i: vec4<f32>, // the strip's first and last metre along it, half its width; side of a `moved` cell (m; 0: shadows moved nowhere)
    moved: array<vec4<u32>, 32>, // a bit for each of 64x64 cells of ground, over and over: a small shadow moved there
    j: vec4<f32>, // side of a `changed` cell (m); how often settlements have changed the ground, and how often by the last frame
    changed: array<vec4<u32>, 32>, // as `moved`: they changed its look there
}
@group(1) @binding(0) var<uniform> lat: Lattice;

struct LatPoint {
    f0: vec4<f32>,  // bed, water surface, signed bank distance, moisture
    f1: vec4<f32>,  // river flow xz, bank feature, whitewater/plume
    key: vec4<i32>, // lattice index xz, spacing (f32 bits), 1 when written
    // rgba8 each: x the dab's material (G-buffer albedo), y its normal + surface class,
    // z its lit colour (a: light level / 8), w unused.
    pk: vec4<u32>,
}
@group(1) @binding(1) var<storage, read> lat_pts: array<LatPoint>;
@group(1) @binding(2) var<storage, read_write> lat_out: array<LatPoint>;

fn lat_slot(c: vec2<i32>) -> u32 {
    let n = lat.d.xy;
    let s = ((c % n) + n) % n;
    return u32(s.y * n.x + s.x);
}

// The window's lean: how far its row at lattice index `l` along the long axis is shifted
// across. One shift per mesh tile, in whole mesh steps, so the mesh stays one sheet.
fn lat_shift(l: i32) -> i32 {
    let m = lat.b.w;
    let row = floor(f32(l) / (8.0 * m));
    return i32(m) * i32(round(lat.s.z * 8.0 * row));
}

// The first lattice point of the window's row through `c`.
fn lat_row_lo(c: vec2<i32>) -> vec2<i32> {
    let lo = lat.a.xy;
    if lat.s.w > 0.5 {
        return vec2<i32>(lo.x, lo.y + lat_shift(c.x - lo.x));
    }
    return vec2<i32>(lo.x + lat_shift(c.y - lo.y), lo.y);
}

// The nearest lattice point of the window, along its row.
fn lat_clamp(c: vec2<i32>) -> vec2<i32> {
    let lo = lat.a.xy;
    let hi = lo + lat.a.zw - 1;
    var q = c;
    if lat.s.w > 0.5 {
        q.x = clamp(c.x, lo.x, hi.x);
    } else {
        q.y = clamp(c.y, lo.y, hi.y);
    }
    let r = lat_row_lo(q);
    return clamp(q, r, r + lat.a.zw - 1);
}

// The window's point `i`, counted from its first.
fn lat_point_of(i: vec2<i32>) -> vec2<i32> {
    return lat_row_lo(lat.a.xy + i) + i;
}

// Whether lattice point `c` lies in the strip or within `pad` points of it. Up to half the
// window is corners outside: nothing there is synthesised or drawn.
const STRIP_TILE_PAD: f32 = 24.0; // half a mesh tile's diagonal, to its centre
const STRIP_BLOCK_PAD: f32 = 58.0; // from a block's centre: any that such a tile reads
fn in_strip(c: vec2<f32>, pad: f32) -> bool {
    let d = c * lat.b.x - lat.h.xy;
    let along = dot(d, lat.h.zw);
    let across = abs(d.y * lat.h.z - d.x * lat.h.w);
    let m = pad * lat.b.x;
    return along > lat.i.x - m && along < lat.i.y + m && across < lat.i.z + m;
}

// Whether block `b` touches a cell (`side` m) marked in `lat.moved`, or (`looks`) in `lat.changed`.
fn is_marked(b: vec2<i32>, side: f32, looks: bool) -> bool {
    if side <= 0.0 {
        return false;
    }
    let lo = vec2<i32>(floor(vec2<f32>(b * 8) * lat.b.x / side));
    let hi = vec2<i32>(floor(vec2<f32>(b * 8 + 7) * lat.b.x / side));
    var any_marked = false;
    for (var k = 0u; k < 4u; k++) {
        let c = vec2<u32>(select(lo, hi, vec2<bool>((k & 1u) != 0u, (k & 2u) != 0u))) & vec2<u32>(63u);
        let bit = c.y * 64u + c.x;
        let row = select(lat.moved[bit >> 7u], lat.changed[bit >> 7u], looks);
        any_marked = any_marked || ((row[(bit >> 5u) & 3u] >> (bit & 31u)) & 1u) == 1u;
    }
    return any_marked;
}

// Blocks: 8x8 lattice points, fixed to the lattice (block b holds points 8b to 8b + 7), kept
// in a ring of their own beside the points'. A dab's look and light belong to its place,
// whatever the camera's: they change only with the zoom, the turn, the season and the like,
// each of which raises a revision (ground.rs), so a block at the present one keeps them and a
// pan works out only the strip that comes into view. Water alone moves with time.
struct Block {
    key: vec4<i32>, // block xz; the zoom steps its points were synthesised for; `lat.e.x`
    y: vec2<f32>,   // its lowest and highest surface (m)
    rev: vec2<i32>, // the revisions its look and its light were worked out at (0: not yet; negative: short of ground the window cut off, good until it moves)
    water: u32,     // 1: holds water, whose look and light move
    seen: u32,      // the last frame it could show in (`this_frame`)
    whole: u32,     // 1: all the ground its look and light read is there (`block_whole`)
    changes: u32,   // `lat.j.y` as it last knew it: a block that has been out of the window may have missed some
}
@group(1) @binding(6) var<storage, read_write> blocks: array<Block>;

// The blocks each pass is handed: to synthesise, to look at, to light. 256 workgroups a row (a
// dispatch takes 65535 at most on a side).
struct BlockArgs {
    x: u32,
    y: atomic<u32>,
    z: u32,
    count: atomic<u32>,
}
struct BlockWork {
    args: array<BlockArgs, 3>,
    list: array<vec2<i32>>, // three lists, `lat.e.w` long each
}
@group(1) @binding(7) var<storage, read_write> work: BlockWork;
const TO_EXPAND: u32 = 0u;
const TO_LOOK: u32 = 1u;
const TO_LIGHT: u32 = 2u;

fn hand_on(to: u32, b: vec2<i32>) {
    let i = atomicAdd(&work.args[to].count, 1u);
    if i % 256u == 0u {
        atomicAdd(&work.args[to].y, 1u);
    }
    work.list[to * u32(lat.e.w) + i] = b;
}

// The place in its list of the block a workgroup is to do.
fn handed(to: u32, wid: vec3<u32>) -> u32 {
    return to * u32(lat.e.w) + wid.y * 256u + wid.x;
}
fn is_handed(to: u32, wid: vec3<u32>) -> bool {
    return wid.y * 256u + wid.x < atomicLoad(&work.args[to].count);
}

fn this_frame() -> u32 {
    return u32(lat.f.x >> 1u) + 1u;
}

fn block_slot(b: vec2<i32>) -> u32 {
    let n = lat.d.xy / 8;
    let s = ((b % n) + n) % n;
    return u32(s.y * n.x + s.x);
}

// All of the view that `synth_at` depends on; never 0, which marks an empty slot.
fn synth_steps() -> i32 {
    return (1000 + ground_band_step()) * 4096 + 1000 + river_zoom_step();
}

fn block_key(b: vec2<i32>) -> vec4<i32> {
    return vec4<i32>(b, synth_steps(), lat.e.x);
}

// The window's block `i` (along its rows, across them), and whether there is one: a row of
// blocks may take in two rows of mesh tiles, each with a shift of its own.
fn window_block(i: vec2<i32>) -> vec3<i32> {
    let along_x = lat.s.w > 0.5;
    let lo = select(lat.a.yx, lat.a.xy, along_x);
    let n = select(lat.a.wz, lat.a.zw, along_x);
    let bl = (lo.x >> 3u) + i.x;
    let s0 = lat_shift(max(bl * 8, lo.x) - lo.x);
    let s1 = lat_shift(min(bl * 8 + 7, lo.x + n.x - 1) - lo.x);
    let bc = ((lo.y + min(s0, s1)) >> 3u) + i.y;
    let inside = bl * 8 < lo.x + n.x && bc * 8 < lo.y + max(s0, s1) + n.y;
    let b = select(vec2<i32>(bc, bl), vec2<i32>(bl, bc), along_x);
    return vec3<i32>(b, select(0, 1, inside && in_strip(vec2<f32>(b * 8) + 3.5, STRIP_BLOCK_PAD)));
}

// Whether all the ground a block's look and light read is there: the window's edge can cut it
// off, and what is worked out short of it is kept only until the window moves. (The window is convex, so the blocks
// at the reach's ends speak for those between.)
fn block_whole(b: vec2<i32>) -> bool {
    var whole = true;
    for (var k = 0; k < 9; k++) {
        let q = b + 4 * vec2<i32>(k % 3 - 1, k / 3 - 1);
        whole = whole && block_usable(q);
    }
    return whole;
}

// Whether a block's points can be read: they are its own, at this spacing. Where synthesis is
// spread over frames they may still be the last zoom step's.
fn block_usable(b: vec2<i32>) -> bool {
    let have = blocks[block_slot(b)].key;
    let want = block_key(b);
    return all(have.xyw == want.xyw) && (have.z == want.z || (lat.f.y > 1 && have.z != 0));
}

// Whether it is a block's turn, for work spread over `n` frames (1: always).
fn block_turn(b: vec2<i32>, n: i32) -> bool {
    return n <= 1 || (i32(hash2(b, 977u) * 4096.0) + (lat.f.x >> 1u)) % n == 0;
}

fn block_of_group(gid: vec3<u32>) -> vec3<i32> {
    if any(vec2<i32>(gid.xy) >= lat.e.yz) {
        return vec3<i32>(0);
    }
    return window_block(vec2<i32>(gid.xy));
}

// Blocks that newly entered the window.
@compute @workgroup_size(8, 8)
fn cs_blocks_new(@builtin(global_invocation_id) gid: vec3<u32>) {
    let b = block_of_group(gid);
    if b.z == 1 && any(blocks[block_slot(b.xy)].key != block_key(b.xy))
        && (!block_usable(b.xy) || block_turn(b.xy, lat.f.y)) {
        hand_on(TO_EXPAND, b.xy);
    }
}

// Blocks that can show. A pixel shows the dab nearest its place on the mesh, whose height is
// smoothed over the points round it (ground_surface.wgsl `mesh_y`): the block is looked for at
// every height it and its neighbours have.
@compute @workgroup_size(8, 8)
fn cs_blocks_see(@builtin(global_invocation_id) gid: vec3<u32>) {
    let b = block_of_group(gid);
    if b.z == 0 {
        return;
    }
    let slot = block_slot(b.xy);
    if (lat.f.x & 1) == 1 {
        blocks[slot].rev = max(blocks[slot].rev, vec2<i32>(0));
    }
    var y = blocks[slot].y;
    for (var k = 0; k < 9; k++) {
        let q = b.xy + vec2<i32>(k % 3 - 1, k / 3 - 1);
        let qs = block_slot(q);
        if block_usable(q) {
            y = vec2<f32>(min(y.x, blocks[qs].y.x), max(y.y, blocks[qs].y.y));
        }
    }
    let lo = clamp(vec2<f32>(b.xy * 8 - 2) * lat.b.x, vec2<f32>(0.0), u.world.yz) - u.origin.xz;
    let hi = clamp(vec2<f32>(b.xy * 8 + 9) * lat.b.x, vec2<f32>(0.0), u.world.yz) - u.origin.xz;
    var mn = vec2<f32>(1e9);
    var mx = vec2<f32>(-1e9);
    for (var k = 0u; k < 8u; k++) {
        let at = vec3<f32>(select(lo.x, hi.x, (k & 1u) != 0u), select(y.x, y.y, (k & 2u) != 0u), select(lo.y, hi.y, (k & 4u) != 0u));
        let c = (u.view_proj * vec4<f32>(at, 1.0)).xy;
        mn = min(mn, c);
        mx = max(mx, c);
    }
    blocks[slot].whole = select(0u, 1u, block_whole(b.xy));
    let changes = u32(lat.j.y);
    if blocks[slot].changes != changes {
        if blocks[slot].changes != u32(lat.j.z) {
            blocks[slot].rev.x = 0;
        } else if is_marked(b.xy, lat.j.x, true) && blocks[slot].rev.x != 0 {
            // (Out of date, and renewed at its turn.)
            blocks[slot].rev.x = lat.d.z - 1;
        }
        blocks[slot].changes = changes;
    }
    // (Out of view nobody keeps track of the shadows that moved over it.)
    if lat.i.w > 0.0 && (blocks[slot].seen + 1u != this_frame() || is_marked(b.xy, lat.i.w, false)) {
        blocks[slot].rev.y = 0;
    }
    if all(mx >= vec2<f32>(-1.01)) && all(mn <= vec2<f32>(1.01)) {
        blocks[slot].seen = this_frame();
    }
}

// Hands blocks on to be looked at and lit. Light reads the looks round a dab, up to 15 art
// pixels (30 points, 4 blocks) away (ground_light.wgsl), so those are worked out too.
@compute @workgroup_size(8, 8)
fn cs_blocks_work(@builtin(global_invocation_id) gid: vec3<u32>) {
    let b = block_of_group(gid);
    if b.z == 0 {
        return;
    }
    let slot = block_slot(b.xy);
    let blk = blocks[slot];
    // Clouds, rain and lightning change the light on land even when the view is still.
    let weather_moves = max(u.weather.x, max(u.weather.y, u.weather.w)) * sky_share() > 0.0;
    // (Light is spread with the looks only while the shadow map stays: shadows moved on in some
    // blocks and not in others show as a chequer.)
    let turn = block_turn(b.xy, lat.f.z);
    let water = blk.water == 1u && block_turn(b.xy, lat.f.w);
    let stale = blk.rev.x == 0 || (turn && abs(blk.rev.x) != lat.d.z);
    let seen = blk.seen == this_frame();
    if stale {
        blocks[slot].rev.y = 0;
    }
    if seen && (stale || blk.rev.y == 0 || water || abs(blk.rev.y) != lat.d.w || weather_moves) {
        hand_on(TO_LIGHT, b.xy);
    }
    if !(stale || water) {
        return;
    }
    var near = seen;
    for (var k = 0; k < 81 && !near; k++) {
        let q = b.xy + vec2<i32>(k % 9 - 4, k / 9 - 4);
        let qs = block_slot(q);
        near = blocks[qs].seen == this_frame() && block_usable(q);
    }
    if near {
        hand_on(TO_LOOK, b.xy);
    }
}

// A point's weight in `dab_at` (coarse points 1; finer ones grow in over the zoom).
fn lat_weight(c: vec2<i32>) -> f32 {
    let coarse = (c.x & 1) == 0 && (c.y & 1) == 0;
    let r = hash2(c, 131u + u32(lat.b.y + 64.0)) * 0.8 + 0.1;
    return select(max(smoothstep(r - 0.1, r + 0.1, lat.b.z), 1e-3), 1.0, coarse);
}

fn surface_y(f0: vec4<f32>) -> f32 {
    return select(f0.x, max(f0.x, f0.y), f0.y > NO_WATER * 0.5);
}

var<workgroup> wg_y: array<f32, 64>;

fn wg_y_range() -> vec2<f32> {
    var y = vec2<f32>(wg_y[0]);
    for (var k = 1; k < 64; k++) {
        y = vec2<f32>(min(y.x, wg_y[k]), max(y.y, wg_y[k]));
    }
    return y;
}

@compute @workgroup_size(8, 8)
fn cs_expand(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let on = is_handed(TO_EXPAND, wid);
    let b = work.list[handed(TO_EXPAND, wid)];
    if on {
        let c = b * 8 + vec2<i32>(lid.xy);
        let xz = clamp(vec2<f32>(c) * lat.b.x, vec2<f32>(0.0), u.world.yz);
        let f = synth_at(xz, ground_band());
        lat_out[lat_slot(c)] =
            LatPoint(f[0], f[1], vec4<i32>(c, bitcast<i32>(lat.b.x), synth_steps()), vec4<u32>(0u, 0u, 0u, g_stream));
        wg_y[li] = surface_y(f[0]);
    }
    workgroupBarrier();
    if on && li == 0u {
        blocks[block_slot(b)] = Block(block_key(b), wg_y_range(), vec2<i32>(0), 0u, 0u, 0u, u32(lat.j.y));
    }
}

// When the spacing doubles or halves, every block is another block. The lattices nest (point c
// of the coarser is point 2c of the finer), so where synthesis is spread over frames the points
// are carried over, through a ring of the coarser lattice's since their slots all change. Going
// out, what was synthesised for the present zoom steps is as good as new; the rest stands in,
// as the last zoom step's points do, until its blocks' turn. Looks and light come along too, and
// are renewed at their blocks' turn, as within an octave.
struct Kept {
    f0a: vec2<f32>, // (vec2s, so it packs into 56 bytes)
    f0b: vec2<f32>,
    f1a: vec2<f32>,
    f1b: vec2<f32>,
    look: vec2<u32>, // `LatPoint` pk.x and pk.y; 0: not looked at
    lit: u32,        // pk.z; 0: its light no longer holds
    whose: u32,      // which of the points that would share its slot (`kept_by`); 0: none
    stream: u32,
}
@group(1) @binding(8) var<storage, read_write> kept: array<Kept>;

// The zoom steps of points between two others, and of the blocks that stand in: no real ones
// are so low.
const CARRIED: i32 = 1;

fn kept_slot(c: vec2<i32>) -> u32 {
    let n = lat.g.yz;
    let s = ((c % n) + n) % n;
    return u32(s.y * n.x + s.x);
}

// `Kept.whose` of a coarser point: laps round the ring, then 2 if it was synthesised for
// the present zoom steps, else 1.
fn kept_by(c: vec2<i32>, steps: i32) -> u32 {
    let lap = vec2<u32>(floor(vec2<f32>(c) / vec2<f32>(lat.g.yz)) + 1024.0) & vec2<u32>(2047u);
    return (lap.y << 13u) | (lap.x << 2u) | select(1u, 2u, steps == synth_steps());
}

// The zoom steps point `c` holds for; 0: it is not there.
fn kept_steps(c: vec2<i32>, whose: u32) -> i32 {
    if (whose & 3u) == 0u || (whose >> 2u) != (kept_by(c, 0) >> 2u) {
        return 0;
    }
    return select(CARRIED, synth_steps(), (whose & 3u) == 2u);
}

// One workgroup a block of the new window. A finer block lies between 5x5 of the coarser points
// (neighbours share their edges, and write the same there).
@compute @workgroup_size(8, 8)
fn cs_octave_keep(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let b = block_of_group(wid);
    let doubled = lat.g.x > 0;
    if b.z == 0 || (!doubled && any(lid.xy > vec2<u32>(4u))) {
        return;
    }
    let c = b.xy * select(4, 8, doubled) + vec2<i32>(lid.xy);
    let old = c * select(1, 2, doubled);
    let spacing = lat.b.x * select(2.0, 0.5, doubled);
    let p = lat_out[lat_slot(old)];
    if all(p.key.xyz == vec3<i32>(old, bitcast<i32>(spacing))) {
        // (What was cut short at the window's edge, or out of view, is not worth keeping.)
        let blk = blocks[block_slot(old >> vec2<u32>(3u))];
        let looked = blk.rev.x > 0 && blk.changes == u32(lat.j.z);
        let lit = looked && blk.rev.y == lat.d.w && blk.seen + 1u == this_frame();
        kept[kept_slot(c)] = Kept(p.f0.xy, p.f0.zw, p.f1.xy, p.f1.zw,
            select(vec2<u32>(0u), p.pk.xy, looked), select(0u, p.pk.z, lit), kept_by(c, p.key.w), p.pk.w);
    }
}

var<workgroup> wg_missing: atomic<u32>;
var<workgroup> wg_stale: atomic<u32>;
var<workgroup> wg_unlooked: atomic<u32>;
var<workgroup> wg_unlit: atomic<u32>;

// A block short of any point stays as it is, to be synthesised at once.
@compute @workgroup_size(8, 8)
fn cs_octave_carry(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let b = block_of_group(wid);
    let on = b.z == 1 && !block_usable(b.xy);
    if on {
        let c = b.xy * 8 + vec2<i32>(lid.xy);
        let doubled = lat.g.x > 0;
        let i = select(c >> vec2<u32>(1u), c, doubled);
        let odd = select(c & vec2<i32>(1), vec2<i32>(0), doubled);
        let k00 = kept[kept_slot(i)];
        let k10 = kept[kept_slot(i + vec2<i32>(odd.x, 0))];
        let k01 = kept[kept_slot(i + vec2<i32>(0, odd.y))];
        let k11 = kept[kept_slot(i + odd)];
        let own = kept_steps(i, k00.whose);
        if own == 0 || kept_steps(i + vec2<i32>(odd.x, 0), k10.whose) == 0
            || kept_steps(i + vec2<i32>(0, odd.y), k01.whose) == 0 || kept_steps(i + odd, k11.whose) == 0 {
            atomicStore(&wg_missing, 1u);
        }
        let steps = select(CARRIED, own, all(odd == vec2<i32>(0)));
        if steps != synth_steps() {
            atomicStore(&wg_stale, 1u);
        }
        // (Water's surface may be NO_WATER, and flow turns at the bank: those are the nearest's.)
        let bed = ((k00.f0a.x + k10.f0a.x) * 0.5 + (k01.f0a.x + k11.f0a.x) * 0.5) * 0.5;
        let bank_moist = ((k00.f0b + k10.f0b) * 0.5 + (k01.f0b + k11.f0b) * 0.5) * 0.5;
        let f0 = vec4<f32>(bed, k00.f0a.y, bank_moist);
        let f1 = vec4<f32>(k00.f1a, k00.f1b);
        // A point between two others has not grown in yet.
        var pk = vec4<u32>(0u, 0u, 0u, k00.stream);
        if all(odd == vec2<i32>(0)) {
            pk = vec4<u32>(k00.look, k00.lit, k00.stream);
            if k00.look.y == 0u {
                atomicStore(&wg_unlooked, 1u);
            }
            if k00.lit == 0u {
                atomicStore(&wg_unlit, 1u);
            }
            if is_water_dab(k00.look.x) {
                atomicStore(&wg_water, 1u);
            }
        }
        lat_out[lat_slot(c)] = LatPoint(f0, f1, vec4<i32>(c, bitcast<i32>(lat.b.x), steps), pk);
        wg_y[li] = surface_y(f0);
    }
    workgroupBarrier();
    if on && li == 0u && atomicLoad(&wg_missing) == 0u {
        let key = vec4<i32>(b.xy, select(CARRIED, synth_steps(), atomicLoad(&wg_stale) == 0u), lat.e.x);
        // The last revision's look, so that it waits its turn (0: none, so it is worked out at once).
        let look = select(0, lat.d.z - 1, atomicLoad(&wg_unlooked) == 0u);
        let lit = look != 0 && atomicLoad(&wg_unlit) == 0u;
        blocks[block_slot(b.xy)] = Block(key, wg_y_range(), vec2<i32>(look, select(0, lat.d.w, lit)),
            atomicLoad(&wg_water), select(0u, this_frame() - 1u, lit), 0u, u32(lat.j.z));
    }
}

// Bed and bank distance at a world point, bilinear over the stored lattice points.
fn lat_bed_bank(xz: vec2<f32>) -> vec2<f32> {
    let q = xz / lat.b.x;
    let i = vec2<i32>(floor(q));
    let t = q - vec2<f32>(i);
    let a = lat_out[lat_slot(i)].f0;
    let b = lat_out[lat_slot(i + vec2<i32>(1, 0))].f0;
    let c = lat_out[lat_slot(i + vec2<i32>(0, 1))].f0;
    let d = lat_out[lat_slot(i + vec2<i32>(1, 1))].f0;
    return mix(mix(a.xz, b.xz, t.x), mix(c.xz, d.xz, t.x), t.y);
}

// The look's fields at lattice point c (world xz), from the store: the point itself and its
// bed/bank one tile texel away (the scale the look's normal and concavity were tuned at).
fn fields_lat(c: vec2<i32>, xz: vec2<f32>) -> array<vec4<f32>, 4> {
    let texel = ground_band();
    let step_m = max(texel, 1.0);
    let s0 = lat_out[lat_slot(c)].f0;
    let r = lat_out[lat_slot(c)].f1;
    let e = lat_bed_bank(xz + vec2<f32>(step_m, 0.0));
    let w = lat_bed_bank(xz - vec2<f32>(step_m, 0.0));
    let nn = lat_bed_bank(xz + vec2<f32>(0.0, step_m));
    let s = lat_bed_bank(xz - vec2<f32>(0.0, step_m));
    var n = normalize(vec3<f32>(w.x - e.x, 2.0 * step_m, s.x - nn.x));
    // A boulder standing out of a stream (synth.wgsl river_rules) is smaller than the tile
    // texel: shade it from its own neighbouring lattice points, so its facets show.
    if r.z > 1.5 {
        let sp = lat.b.x;
        let he = lat_out[lat_slot(c + vec2<i32>(1, 0))].f0.x;
        let hw_ = lat_out[lat_slot(c - vec2<i32>(1, 0))].f0.x;
        let hn = lat_out[lat_slot(c + vec2<i32>(0, 1))].f0.x;
        let hs = lat_out[lat_slot(c - vec2<i32>(0, 1))].f0.x;
        n = normalize(vec3<f32>(hw_ - he, 2.0 * sp, hs - hn));
    }
    let lap = (e.x + w.x + nn.x + s.x - 4.0 * s0.x) / max(step_m * 0.35, 1.0);
    let grad = length(vec2<f32>(e.x - w.x, nn.x - s.x)) / (2.0 * step_m);
    let wet = select(-0.6, s0.y - s0.x, s0.y > NO_WATER * 0.5);
    // Fine cavity: the bend of the ground over the lattice points two dabs away, so the soil
    // relief's own bumps read at every zoom as clusters a few art pixels across, not as
    // one-dab speckle (curvature x spacing, scale-free).
    let h4 = lat_out[lat_slot(c + vec2<i32>(2, 0))].f0.x + lat_out[lat_slot(c - vec2<i32>(2, 0))].f0.x
        + lat_out[lat_slot(c + vec2<i32>(0, 2))].f0.x + lat_out[lat_slot(c - vec2<i32>(0, 2))].f0.x;
    let cav = (h4 - 4.0 * s0.x) / (2.0 * lat.b.x);
    return array<vec4<f32>, 4>(
        vec4<f32>(s0.x, s0.z, s0.w, wet),
        vec4<f32>(n.x, n.z, lap, grad),
        vec4<f32>(e.y - w.y, nn.y - s.y, cav, 0.0),
        r,
    );
}
