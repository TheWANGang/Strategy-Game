// Trees as part hierarchies (ADR 0028 §4): expansion pass.
// cover.wgsl, canopy.wgsl and forest_common.wgsl are prepended (mod.rs).
//
// A tree is a hierarchy of simple solids: a crown, which seen more finely is clumps, which
// seen more finely are smaller clumps; a conifer is a cone, which seen more finely is its
// whorled tiers; and a bole. This pass walks each tree in the forest map that the view or
// the sun can see and splits a part into its children only while the children span about
// a pixel or more. A child starts as an exact copy of its parent and moves out to its own
// place and size as it grows past a pixel, so detail emerges continuously and nothing
// pops. Every emitted part is a spheroid or a cone, which the draw pass (forest.wgsl) hits
// in one closed-form step per art pixel: no search along the ray.
//
// It reruns only when the view, the zoom or the forest changes (mod.rs `parts_key`).

@group(1) @binding(1) var forest_map_in: texture_2d<f32>;
@group(1) @binding(2) var<storage, read> tree_cells_in: array<u32>;

struct TreeCount {
    vertex_count: u32,
    instance_count: u32,
    first_vertex: u32,
    first_instance: u32,
}
@group(1) @binding(3) var<storage, read> tree_count: TreeCount;

struct PartArgs {
    vertex_count: u32,
    instance_count: atomic<u32>,
    first_vertex: u32,
    first_instance: u32,
}
@group(1) @binding(4) var<storage, read_write> part_args: PartArgs;
@group(1) @binding(5) var<storage, read_write> parts_out: array<Part>;

// What every part of one tree shares.
struct TreeCtx {
    foot: vec3<f32>,
    crown_c: vec3<f32>,
    slope_n: vec3<f32>,
    h: f32,
    detail: f32,
    tone: f32,
    seed: u32,
}

fn emit(t: TreeCtx, c: vec3<f32>, r: f32, ry: f32, kind: u32, mat: u32, tone: f32) {
    let i = atomicAdd(&part_args.instance_count, 1u);
    if i < MAX_PARTS {
        var p: Part;
        p.a = vec4<f32>(c, r);
        p.b = vec4<f32>(ry, f32(kind + 16u * mat), tone, t.detail);
        p.c = vec4<f32>(t.crown_c, t.foot.y);
        p.d = vec4<f32>(t.slope_n, t.h);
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

// How far a child has grown out of its parent, from its size in art pixels: 0 while it is
// under about a pixel and a half across (only the parent is drawn), 1 from 3 px.
fn emergence(diameter_m: f32, px: f32) -> f32 {
    return smoothstep(1.5, 3.0, diameter_m / px);
}

// A broadleaf crown (spheroid at `cc`, radii r, ry), refined to the pixel: up to seven
// clumps, each up to four smaller clumps.
fn broadleaf(t: TreeCtx, cc: vec3<f32>, r: f32, ry: f32, mat: u32, ang: f32, px: f32) {
    let rc = 0.55 * r;
    let rcy = 0.6 * ry;
    let t1 = emergence(2.0 * rc, px);
    if t1 <= 0.0 {
        emit(t, cc, r, ry, PART_SPHEROID, mat, t.tone);
        return;
    }
    let r2 = 0.6 * rc;
    let r2y = 0.6 * rcy;
    let t2 = emergence(2.0 * r2, px);
    for (var k = 0u; k < 7u; k++) {
        // Six round the crown, alternately high and low, and one on top.
        let jit = seed_rnd(t.seed, 20u + k);
        let a = ang + f32(k) * 1.0471976 + (jit - 0.5) * 0.6;
        var off = vec3<f32>(cos(a) * 0.5 * r, select(-0.22, 0.24, (k & 1u) == 0u) * ry, sin(a) * 0.5 * r);
        if k == 6u {
            off = vec3<f32>(0.0, 0.46 * ry, 0.0);
        }
        let c1 = cc + off * t1;
        let s1 = mix(r, rc, t1);
        let s1y = mix(ry, rcy, t1);
        // Clumps differ a little in shade, so they read once they show.
        let tone1 = t.tone + (jit - 0.5) * 0.5 * t1;
        if t2 <= 0.0 {
            emit(t, c1, s1, s1y, PART_SPHEROID, mat, tone1);
            continue;
        }
        for (var j = 0u; j < 4u; j++) {
            let jit2 = seed_rnd(t.seed, 40u + k * 4u + j);
            let a2 = a + f32(j) * 1.5707963 + (jit2 - 0.5) * 0.8;
            let off2 = vec3<f32>(cos(a2) * 0.45 * rc, select(-0.1, 0.3, (j & 1u) == 0u) * rcy, sin(a2) * 0.45 * rc);
            emit(t, c1 + off2 * t2, mix(s1, r2, t2), mix(s1y, r2y, t2), PART_SPHEROID, mat, tone1 + (jit2 - 0.5) * 0.4 * t2);
        }
    }
}

// A conifer: one cone from y0 to the top, refined to the pixel into whorled tiers, each a
// flatter cone widest at its foot. A cone part is stored by its middle, base radius and half
// height.
fn conifer(t: TreeCtx, y0: f32, rb: f32, nt: u32, mat: u32, px: f32) {
    let h = t.h;
    let th = (h - y0) / f32(nt);
    let tt = smoothstep(1.5, 4.0, th / px);
    if tt <= 0.0 {
        emit(t, t.foot + vec3<f32>(0.0, (y0 + h) * 0.5, 0.0), rb, (h - y0) * 0.5, PART_CONE, mat, t.tone);
        return;
    }
    for (var i = 0u; i < nt; i++) {
        let base = y0 + f32(i) * th;
        let apex = min(base + 1.9 * th, h);
        let rad = rb * (1.0 - f32(i) * th / (h - y0)) * 1.08;
        let b = mix(y0, base, tt);
        let a = mix(h, apex, tt);
        let rr = mix(rb, rad, tt);
        // Lower tiers sit in the shade of those above.
        let tone_i = t.tone - (1.0 - f32(i) / f32(nt)) * 0.3 * tt;
        emit(t, t.foot + vec3<f32>(0.0, (a + b) * 0.5, 0.0), rr, (a - b) * 0.5, PART_CONE, mat, tone_i);
    }
}

@compute @workgroup_size(64)
fn cs_tree_parts(@builtin(global_invocation_id) gid: vec3<u32>) {
    let ii = gid.x;
    if ii >= min(tree_count.instance_count, FOREST_CELLS) {
        return;
    }
    let side = u32(fu.map.w);
    let idx = tree_cells_in[ii];
    let cell = vec2<i32>(i32(idx % side), i32(idx / side));
    let m = textureLoad(forest_map_in, cell, 0);
    let seed = tree_seed(fu.cell0.xy + cell);
    if m.w < 0.5 || !cell_shows_tree(seed, fu.view.z) {
        return;
    }
    let early = m.w >= 25600.0; // AUTUMN_FLAG, forest_map.wgsl
    let code = select(m.w, m.w - 25600.0, early);
    let kk = floor(code / 100.0);
    let h = code - kk * 100.0;
    let form = u32(kk) / 32u;
    var mat = u32(kk) % 32u;
    let px = fu.view.y;

    let foot_xz = fu.map.xy + (vec2<f32>(cell) + 0.5) * fu.map.z + m.xz;
    let foot = vec3<f32>(foot_xz.x, m.y, foot_xz.y);
    let rmax = 0.62 * h;
    let lo = foot - vec3<f32>(rmax, 4.0, rmax);
    let hi = foot + vec3<f32>(rmax, 1.05 * h, rmax);
    if !box_seen(u.view_proj, lo, hi) && !box_seen(u.sun_view_proj, lo, hi) {
        return;
    }

    var t: TreeCtx;
    t.foot = foot;
    t.h = h;
    t.seed = seed;
    // A crown under a few pixels has no lit and shaded sides of its own to show: it takes the
    // ground's slope and the stand's mean shade (forest.wgsl blends by `detail`).
    t.detail = smoothstep(1.5, 4.0, h * 0.6 / px);
    let gw = foot_xz + u.origin.xz;
    let st = max(fu.map.z, 2.0 * px);
    let dx = ground_at(gw + vec2<f32>(st, 0.0)) - ground_at(gw - vec2<f32>(st, 0.0));
    let dz = ground_at(gw + vec2<f32>(0.0, st)) - ground_at(gw - vec2<f32>(0.0, st));
    t.slope_n = normalize(vec3<f32>(-dx, st, -dz));
    t.tone = (seed_rnd(seed, 8u) - 0.5) * mix(0.35, 0.7, t.detail) - 0.9;
    // Early autumn shows once the crown is big enough to read as a tree.
    if early && seed_rnd(seed, 9u) < smoothstep(2.5, 5.0, h * 0.6 / px) {
        mat = MAT_AUTUMN;
    }

    let r1 = seed_rnd(seed, 11u);
    let width = 0.88 + 0.24 * r1;
    let ang = seed_rnd(seed, 12u) * 6.2831853;
    var crown_low = 0.28 * h;
    var trunk_top = 0.55 * h;
    if form == FORM_CONIFER {
        let y0 = 0.12 * h;
        t.crown_c = foot + vec3<f32>(0.0, (y0 + h) * 0.5, 0.0);
        conifer(t, y0, 0.24 * h * width, 4u + u32(floor(r1 * 3.0)), mat, px);
        crown_low = y0;
        trunk_top = y0 + 0.25 * h;
    } else {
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
        broadleaf(t, t.crown_c, r, ry, mat, ang, px);
    }

    // The bole draws back up into the crown as the tree shrinks below about 8 px tall.
    let show = smoothstep(4.0, 8.0, h / px);
    if show > 0.0 {
        let yb = mix(crown_low, -2.0, show);
        let rt = max(0.03 * h, 0.5 * px);
        let bark = select(MAT_BARK, MAT_BIRCHBARK, form == FORM_NARROW);
        emit(t, foot + vec3<f32>(0.0, (yb + trunk_top) * 0.5, 0.0), rt, (trunk_top - yb) * 0.5, PART_TRUNK, bark, -0.3);
    }
}
