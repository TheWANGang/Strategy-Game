// Ground stage 2, MATERIAL: physical fields -> material, tone, normal per dab (no light).
// Part of the TERRAIN module (shaders.rs): the files share one namespace.

struct MicroSample {
    h: f32,
    grad: vec2<f32>,
    cell_seed: f32,
    cell_tone: f32,
    is_stone: bool,
}

// Analytical 2.5D overlapping volumetric clump & cobble field anchored in canonical world metres.
// Evaluates a 2x2 cellular dome neighborhood so rounded grass cushions, sedge tussocks, and
// river/crag stones physically overlap each other along the oblique view ray (ADR 0028 §7).
fn eval_micro_clumps(xz: vec2<f32>, cell_m: f32, stone_prob: f32) -> MicroSample {
    let q = xz / cell_m;
    let base = vec2<i32>(floor(q));
    var best_h = 0.0;
    var best_g = vec2<f32>(0.0);
    var best_seed = 0.5;
    var best_tone = 0.5;
    var best_stone = false;

    for (var dz = 0; dz <= 1; dz++) {
        for (var dx = 0; dx <= 1; dx++) {
            let c = base + vec2<i32>(dx, dz);
            let jx = hash2(c, 13u);
            let jz = hash2(c, 29u);
            let seed = hash2(c, 47u);
            let tone = hash2(c, 67u);
            let centre = (vec2<f32>(c) + vec2<f32>(0.18 + jx * 0.64, 0.18 + jz * 0.64)) * cell_m;
            let diff = xz - centre;
            let is_st = seed < stone_prob;
            let rad = cell_m * select(0.58 + tone * 0.24, 0.44 + tone * 0.22, is_st);
            let r2 = dot(diff, diff) / max(rad * rad, 1e-3);
            if r2 < 1.0 {
                // Rounded cushion dome for vegetation tufts; firmer faceted dome for stones/cobbles.
                let profile = select(sqrt(1.0 - r2), (1.0 - r2) * 1.12, is_st);
                let peak = select(0.55 + tone * 0.45, 0.62 + tone * 0.50, is_st);
                let h = profile * peak;
                if h > best_h {
                    best_h = h;
                    best_g = -diff / max(rad * rad * max(profile, 0.22), 1e-3) * peak;
                    best_seed = seed;
                    best_tone = tone;
                    best_stone = is_st;
                }
            }
        }
    }
    return MicroSample(best_h, best_g, best_seed, best_tone, best_stone);
}

// The ground at a dab centre (`xz`, world m) from its smooth fields, so a dab is one decision.
fn ground_from(xz: vec2<f32>, f0: vec4<f32>, f1: vec4<f32>, f2: vec4<f32>, f3: vec4<f32>) -> GOut {
    let bank_dist = f0.y;
    var n = normalize(vec3<f32>(f1.x, sqrt(max(1.0 - f1.x * f1.x - f1.y * f1.y, 0.01)), f1.y));

    // What the ground is at this dab, in physical terms; art/ground.wgsl decides its look.
    var g: GroundSite;
    g.xz = xz;
    g.bed = f0.x;
    g.bank_dist = bank_dist;
    g.moist = f0.z;
    g.slope = 1.0 - n.y;
    g.concav = clamp(f1.z, -1.0, 1.0);
    g.cavity = f2.z;
    // Annual solar insolation aspect (south-west sunny slopes warmer/drier; north-east cooler/mossy).
    g.insolation = dot(n.xz, normalize(vec2<f32>(-0.55, 0.83)));
    g.wet_depth = f0.w;
    g.bed_grad_m = f1.w;
    g.bank_grad = f2.xy;
    g.flow = f3.xy;
    g.bank_feat = f3.z;
    g.white_plume = f3.w;
    g.art_px_m = max(u.eye.w, 0.25);
    g.sea = u.world.w;
    g.time_s = u.focus.w; // for `water_look` only: land is kept while the view is still (lat_holds)
    g.stream = lat_out[lat_slot(vec2<i32>(round(xz / lat.b.x)))].pk.w;

    // Physical depth (`wet_depth > 0`) is the single source of truth for water; `bank_dist < 0`
    // only keeps sub-texel inland rills continuous when zoomed out.
    let is_water = g.wet_depth > 0.0 || (bank_dist < 0.0 && g.bed > u.world.w + 0.5);
    if is_water {
        var w = water_look(g);
        return w;
    }

    // --- 6-step orthographic view-ray micro-relief march (close views) ---
    let land = land_site(g);
    var micro = MicroSample(0.0, vec2<f32>(0.0), hash2(vec2<i32>(floor(xz / land.clump_cell_m)), 47u), 0.5, false);
    let micro_amp = micro_amp_at(g, land);
    if micro_vis_at(g.art_px_m) > 0.01 && !land.is_cliff {
        let ray_span_xz = (u.eye.xz / max(u.eye.y, 0.35)) * micro_amp;
        var hit_t = 0.0;
        for (var st = 0; st < 6; st++) {
            let h_test = 1.0 - f32(st) / 5.0;
            let p_xz = xz + ray_span_xz * h_test;
            let ms = eval_micro_clumps(p_xz, land.clump_cell_m, land.stone_prob);
            if ms.h >= h_test {
                micro = ms;
                hit_t = h_test;
                break;
            }
        }
        if hit_t == 0.0 {
            micro = eval_micro_clumps(xz, land.clump_cell_m, land.stone_prob);
        }
        n = normalize(vec3<f32>(
            n.x - micro.grad.x * micro_amp * MICRO_NORMAL_TILT,
            n.y,
            n.z - micro.grad.y * micro_amp * MICRO_NORMAL_TILT,
        ));
    }

    var look = ground_material(g, land, micro);

    // Far trees: where the tree lattice spans under 2 px, each cell hands its tree over to a
    // patch of canopy drawn here on the ground (canopy.wgsl), so the far forest costs nothing
    // beyond the ground it covers. Close up the trees stand over the floor as solids
    // (forest.wgsl).
    var on_canopy = false;
    if look.canopy > 0.02 {
        let art_px_m = g.art_px_m;
        let share = tree_share_at(art_px_m);
        let cell_seed_t = tree_seed(vec2<i32>(floor(xz / TREE_SPACING_M)));
        if !cell_shows_tree(cell_seed_t, share) {
            let local = xz - u.origin.xz;
            let ok = bank_dist > 14.0 && !felled(xz, seed_rnd(cell_seed_t, 8u));
            let cg = canopy_at_px(xz, local, art_px_m, ok);
            if cg.occ > 0.0 {
                let e = max(art_px_m, 3.0);
                let hx = canopy_at_px(xz + vec2<f32>(e, 0.0), local + vec2<f32>(e, 0.0), art_px_m, ok).top;
                let hz = canopy_at_px(xz + vec2<f32>(0.0, e), local + vec2<f32>(0.0, e), art_px_m, ok).top;
                let ny = max(n.y, 0.2);
                n = normalize(vec3<f32>(n.x / ny - CANOPY_RELIEF * (hx - cg.top) / e, 1.0, n.z / ny - CANOPY_RELIEF * (hz - cg.top) / e));
                look.mat = cg.mat;
                look.tone = cg.tone;
                look.surf_class = 0.92;
                on_canopy = true;
            }
        }
    }

    var out = ground_finish(g, look, n, on_canopy);
    return out;
}

// Each lattice point that can show this frame (on screen, grown in) decides its look once.
@compute @workgroup_size(8, 8)
fn cs_look(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = lat.a.zw;
    if any(vec2<i32>(gid.xy) >= n) {
        return;
    }
    let c = lat_point_of(vec2<i32>(gid.xy));
    let idx = lat_slot(c);
    if lat_holds(idx) || lat_weight(c) <= 0.01 {
        return;
    }
    let xz = clamp(vec2<f32>(c) * lat.b.x, vec2<f32>(0.0), u.world.yz);
    let f0 = lat_out[idx].f0;
    let clip = u.view_proj * vec4<f32>(xz.x - u.origin.x, surface_y(f0), xz.y - u.origin.z, 1.0);
    // Taller than wide: a point's height moves it up or down the screen, never sideways.
    if any(abs(clip.xy) > vec2<f32>(1.18, 1.85)) {
        return;
    }
    let f = fields_lat(c, xz);
    let g = ground_from(xz, f[0], f[1], f[2], f[3]);
    lat_out[idx].pk.x = pack4x8unorm(g.albedo);
    lat_out[idx].pk.y = pack4x8unorm(g.normal);
}
