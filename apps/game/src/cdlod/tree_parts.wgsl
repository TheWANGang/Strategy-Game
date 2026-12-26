// Trees as part hierarchies (ADR 0028 §4): expansion pass.
// cover.wgsl, canopy.wgsl and forest_common.wgsl are prepended (mod.rs).
//
// A tree is a hierarchy of simple solids: a crown, which seen more finely is clumps, which
// seen more finely are smaller clumps; a conifer is a cone, which seen more finely is its
// whorls of boughs; and a bole. This pass walks each tree site (forest_map.wgsl `tree_at`) round
// the view that the view or the sun can see and splits a part into its children only while the children span about
// a pixel or more. A child starts as an exact copy of its parent and moves out to its own
// place and size as it grows past a pixel, so detail emerges continuously and nothing
// pops. Wood is hit in one closed-form step per dab (forest.wgsl); foliage is one part per
// tree, walked cell by cell.
//
// It reruns only when the view, the zoom or the forest changes (mod.rs `parts_key`).

struct PartArgs {
    vertex_count: u32,
    instance_count: atomic<u32>,
    first_vertex: u32,
    first_instance: u32,
}
@group(1) @binding(4) var<storage, read_write> part_args: PartArgs;
@group(1) @binding(5) var<storage, read_write> parts_out: array<Part>;

// What stands on each cell of the tree lattice (`tree_at`), kept in a world-anchored ring as
// the ground's points are: cell c lives in slot c mod RING, and holds while its cell and
// `fu.cell0.w` (goes up when anything a tree's place depends on changes: forest.rs) agree.
struct TreeSite {
    m: vec4<f32>,
    key: vec4<i32>, // cell xz, fu.cell0.w
}
const RING: i32 = 512; // the tree window's largest side (TREE_WINDOW_MAX)
@group(1) @binding(6) var<storage, read_write> sites: array<TreeSite>;

// Two lists of cells for the next passes, each with its count of workgroups: [0] sites to work
// out (`cs_tree_make`), [1] trees to split into parts (`cs_tree_parts`).
struct WorkList {
    groups0: atomic<u32>, g0y: u32, g0z: u32, count0: atomic<u32>,
    groups1: atomic<u32>, g1y: u32, g1z: u32, count1: atomic<u32>,
    cells: array<u32>, // the first list, then the second, RING * RING each
}
@group(1) @binding(7) var<storage, read_write> work: WorkList;

fn site_slot(cell: vec2<i32>) -> u32 {
    let c = fu.cell0.xy + cell;
    return u32((c.y & (RING - 1)) * RING + (c.x & (RING - 1)));
}

fn queue_make(ii: u32) {
    let i = atomicAdd(&work.count0, 1u);
    if i % 64u == 0u {
        atomicAdd(&work.groups0, 1u);
    }
    work.cells[i] = ii;
}

fn queue_parts(ii: u32) {
    let i = atomicAdd(&work.count1, 1u);
    if i % 64u == 0u {
        atomicAdd(&work.groups1, 1u);
    }
    work.cells[u32(RING * RING) + i] = ii;
}

// What every part of one tree shares.
struct TreeCtx {
    foot: vec3<f32>,
    crown_c: vec3<f32>,
    slope_n: vec3<f32>,
    h: f32,
    detail: f32,
    tone: f32,
    seed: u32,
    // Leaf amount, 0 (bare) to 1 (full): the season, per tree.
    leaf: f32,
    // Where the trunk forks into limbs, the trunk's radius and the bark.
    fork: vec3<f32>,
    // The bole's lowest drawn point (it draws back into the crown as the tree shrinks).
    bole0: vec3<f32>,
    limb_r: f32,
    bark: u32,
}

fn emit(t: TreeCtx, c: vec3<f32>, r: f32, ry: f32, kind: u32, mat: u32, tone: f32) {
    let i = atomicAdd(&part_args.instance_count, 1u);
    if i < MAX_PARTS {
        var p: Part;
        p.a = vec4<f32>(c, r);
        p.b = vec4<f32>(ry, f32(part_code(kind, mat, t.leaf)), tone, t.detail);
        p.c = vec4<f32>(t.crown_c, t.foot.y);
        p.d = vec4<f32>(t.slope_n, t.h);
        parts_out[i] = p;
    }
}

// A conifer's needles; the part carries the seed its boughs grow from.
fn emit_needles(t: TreeCtx, c: vec3<f32>, r: f32, ry: f32, mat: u32) {
    let i = atomicAdd(&part_args.instance_count, 1u);
    if i < MAX_PARTS {
        var p: Part;
        p.a = vec4<f32>(c, r);
        p.b = vec4<f32>(ry, f32(part_code(PART_NEEDLES, mat, t.leaf) + 16384u * (t.seed % 512u)), t.tone, t.detail);
        p.c = vec4<f32>(t.crown_c, t.foot.y);
        p.d = vec4<f32>(t.slope_n, t.h);
        parts_out[i] = p;
    }
}

// A branch: a capsule from `p0` to `p1` of radius `r`, stored by its middle, radius, half
// length and axis (in place of the slope normal, which a branch does not use).
fn emit_limb(t: TreeCtx, p0: vec3<f32>, p1: vec3<f32>, r: f32, tone: f32) {
    let i = atomicAdd(&part_args.instance_count, 1u);
    let len = length(p1 - p0);
    if i < MAX_PARTS && len > 1e-3 {
        var p: Part;
        p.a = vec4<f32>((p0 + p1) * 0.5, max(r, 0.55 * fu.view.y));
        p.b = vec4<f32>(0.5 * len, f32(part_code(PART_LIMB, t.bark, t.leaf)), tone, 1.0);
        p.c = vec4<f32>(t.crown_c, t.foot.y);
        p.d = vec4<f32>((p1 - p0) / len, t.h);
        parts_out[i] = p;
    }
}

// Whether the world box lo..hi lands on screen under `vp`.
fn box_seen(vp: mat4x4<f32>, lo: vec3<f32>, hi: vec3<f32>) -> bool {
    var mn = vec3<f32>(1e9);
    var mx = vec3<f32>(-1e9);
    for (var i = 0u; i < 8u; i++) {
        let p = vec3<f32>(
            select(lo.x, hi.x, (i & 1u) != 0u),
            select(lo.y, hi.y, (i & 2u) != 0u),
            select(lo.z, hi.z, (i & 4u) != 0u),
        );
        let c = vp * vec4<f32>(p, 1.0);
        let n = c.xyz / c.w;
        mn = min(mn, n);
        mx = max(mx, n);
    }
    return all(mx.xy >= vec2<f32>(-1.0)) && all(mn.xy <= vec2<f32>(1.0)) && mx.z >= 0.0 && mn.z <= 1.0;
}

fn work_cell(ii: u32) -> vec2<i32> {
    let side = u32(fu.map.w);
    return vec2<i32>(i32(ii % side), i32(ii / side));
}

// Whether the tree `m` (`tree_at`) on `cell`, or its shadow, can show.
fn tree_seen(cell: vec2<i32>, m: vec4<f32>) -> bool {
    let code = select(m.w, m.w - AUTUMN_FLAG, m.w >= AUTUMN_FLAG);
    let h = code - floor(code / 100.0) * 100.0;
    let foot_xz = fu.map.xy + (vec2<f32>(cell) + 0.5) * fu.map.z + m.xz;
    let foot = vec3<f32>(foot_xz.x, m.y, foot_xz.y);
    let rmax = 0.62 * h;
    let shade = vec3<f32>(1.5 * h, 0.0, 1.5 * h);
    return box_seen(fu.cull_vp, foot - vec3<f32>(rmax, 4.0, rmax) - shade, foot + vec3<f32>(rmax, 1.05 * h, rmax) + shade);
}

// Pass 1, every cell of the window: known trees that can show go on to be drawn; cells not
// worked out yet, that can show and may grow a tree, go on to be worked out.
@compute @workgroup_size(64)
fn cs_tree_sites(@builtin(global_invocation_id) gid: vec3<u32>) {
    let side = u32(fu.map.w);
    let ii = gid.x;
    if ii >= side * side {
        return;
    }
    let cell = work_cell(ii);
    let seed = tree_seed(fu.cell0.xy + cell);
    if !cell_shows_tree(seed, fu.view.z) {
        return;
    }
    let slot = site_slot(cell);
    let key = vec4<i32>(fu.cell0.xy + cell, fu.cell0.w, 0);
    if all(sites[slot].key == key) {
        let m = sites[slot].m;
        if m.w >= 0.5 && tree_seen(cell, m) {
            queue_parts(ii);
        }
        return;
    }
    // A cheap look first: the cell's box on the broad (macro) ground, with room for the finer
    // ground and the tallest tree. The window is square round the view; most of it is off screen.
    let cc = fu.map.xy + (vec2<f32>(cell) + 0.5) * fu.map.z;
    let gh = sample_macro(cc + u.origin.xz).r * p.misc.x;
    // Reach: the cell, its tree's crown and the shadow it casts.
    let reach = vec3<f32>(fu.map.z + 120.0, 0.0, fu.map.z + 120.0);
    let clo = vec3<f32>(cc.x, gh - 80.0, cc.y) - reach;
    let chi = vec3<f32>(cc.x, gh + 140.0, cc.y) + reach;
    if !box_seen(fu.cull_vp, clo, chi) {
        return;
    }
    if may_grow(cell) {
        queue_make(ii);
    } else {
        sites[slot] = TreeSite(vec4<f32>(0.0), key);
    }
}

// Pass 2: what stands on each cell that needs working out.
@compute @workgroup_size(64)
fn cs_tree_make(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= atomicLoad(&work.count0) {
        return;
    }
    let ii = work.cells[gid.x];
    let cell = work_cell(ii);
    let m = tree_at(cell);
    sites[site_slot(cell)] = TreeSite(m, vec4<i32>(fu.cell0.xy + cell, fu.cell0.w, 0));
    if m.w >= 0.5 && tree_seen(cell, m) {
        queue_parts(ii);
    }
}

// Pass 3: each tree that can show, into parts.
@compute @workgroup_size(64)
fn cs_tree_parts(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= atomicLoad(&work.count1) {
        return;
    }
    let cell = work_cell(work.cells[u32(RING * RING) + gid.x]);
    let seed = tree_seed(fu.cell0.xy + cell);
    let m = sites[site_slot(cell)].m;
    let early = m.w >= AUTUMN_FLAG;
    let code = select(m.w, m.w - 25600.0, early);
    let kk = floor(code / 100.0);
    let h = code - kk * 100.0;
    let form = u32(kk) / 32u;
    var mat = u32(kk) % 32u;
    let px = fu.view.y;

    let foot_xz = fu.map.xy + (vec2<f32>(cell) + 0.5) * fu.map.z + m.xz;
    let foot = vec3<f32>(foot_xz.x, m.y, foot_xz.y);

    var t: TreeCtx;
    t.foot = foot;
    t.h = h;
    t.seed = seed;
    // A crown under a few pixels has no lit and shaded sides of its own to show: it takes the
    // ground's slope and the stand's mean shade (forest.wgsl blends by `detail`).
    t.detail = smoothstep(1.5, 4.0, h * 0.6 / px);
    // Only those small crowns read the slope, so only they evaluate the ground.
    t.slope_n = vec3<f32>(0.0, 1.0, 0.0);
    if t.detail < 1.0 {
        let gw = foot_xz + u.origin.xz;
        let st = max(fu.map.z, 2.0 * px);
        // The broad slope from the world's macro height: a crown this small shows no finer one.
        let dx = (sample_macro(gw + vec2<f32>(st, 0.0)).r - sample_macro(gw - vec2<f32>(st, 0.0)).r) * p.misc.x;
        let dz = (sample_macro(gw + vec2<f32>(0.0, st)).r - sample_macro(gw - vec2<f32>(0.0, st)).r) * p.misc.x;
        t.slope_n = normalize(vec3<f32>(-dx, st, -dz));
    }
    t.tone = (seed_rnd(seed, 8u) - 0.5) * mix(0.35, 0.7, t.detail) - 0.9;
    // Crowns a couple of pixels wide take on the colour of their wood one by one, as the far
    // canopy that follows them does, so a mixed stand settles instead of turning to confetti.
    let settled = 0.85 * (1.0 - smoothstep(1.8, 4.5, h * 0.6 / px));
    if seed_rnd(seed, 14u) < settled {
        mat = wood_mat(habitat_at(foot_xz + u.origin.xz, px), mat);
    }
    // Early autumn shows once the crown is big enough to read as a tree.
    if early && seed_rnd(seed, 9u) < smoothstep(2.5, 5.0, h * 0.6 / px) {
        mat = MAT_AUTUMN;
    }

    // The season: deciduous crowns (broadleaf, narrow, willow) thin out and turn; evergreens
    // keep their leaves.
    t.leaf = 1.0;
    if form != FORM_CONIFER && form != FORM_HIGH {
        t.leaf = leaf_amount(seed_rnd(seed, 10u) - 0.5);
        if has_turned(seed_rnd(seed, 15u)) {
            mat = MAT_AUTUMN;
        } else if is_fresh(seed_rnd(seed, 15u)) {
            mat = MAT_BIRCH;
        }
    }
    t.bark = select(MAT_BARK, MAT_BIRCHBARK, form == FORM_NARROW && u.eye.w < 3.0 + 4.0 * seed_rnd(t.seed, 77u));
    t.limb_r = max(0.03 * h, 0.5 * px);

    let r1 = seed_rnd(seed, 11u);
    let width = 0.88 + 0.24 * r1;
    let ang = seed_rnd(seed, 12u) * 6.2831853;
    var crown_low = 0.28 * h;
    var trunk_top = 0.55 * h;
    if form == FORM_CONIFER {
        let y0 = (0.07 + 0.1 * seed_rnd(seed, 13u)) * h;
        crown_low = y0;
        t.crown_c = foot + vec3<f32>(0.0, (y0 + h) * 0.5, 0.0);
        let show_c = smoothstep(4.0, 8.0, h / px);
        t.bole0 = foot + vec3<f32>(0.0, mix(crown_low, -2.0, show_c), 0.0);
        conifer(t, y0, 0.26 * h * width, mat, px);
        return;
    }
    var cy = 0.6 * h;
    var r = 0.32 * h * width;
    var ry = 0.34 * h;
    switch form {
        case 2u: { // FORM_HIGH: a flat high crown on a bare bole
            cy = 0.8 * h;
            r = 0.28 * h * width;
            ry = 0.16 * h;
            crown_low = 0.66 * h;
            trunk_top = 0.8 * h;
        }
        case 3u: { // FORM_NARROW
            r = 0.18 * h * width;
            ry = 0.36 * h;
            crown_low = 0.26 * h;
            trunk_top = 0.7 * h;
        }
        case 4u: { // FORM_WILLOW: broad, low and rounded
            cy = 0.5 * h;
            r = 0.4 * h * width;
            ry = 0.3 * h;
            crown_low = 0.2 * h;
            trunk_top = 0.5 * h;
        }
        default: {}
    }
    t.crown_c = foot + vec3<f32>(0.0, cy, 0.0);
    t.fork = foot + vec3<f32>(0.0, min(trunk_top, cy), 0.0);
    let show_b = smoothstep(4.0, 8.0, h / px);
    t.bole0 = foot + vec3<f32>(0.0, mix(crown_low, -2.0, show_b), 0.0);
    broadleaf(t, t.crown_c, r, ry, mat, ang, px, show_b > 0.0);
}
