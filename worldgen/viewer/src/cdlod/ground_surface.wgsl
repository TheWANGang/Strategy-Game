// Ground stage 4, SURFACE: which dab each pixel shows (a coarse mesh on the lattice, then the nearest dab on screen); reads the lit dab.
// Part of the TERRAIN module (shaders.rs): the files share one namespace.

// Dabs: the ground is drawn as art pixels that belong to the world. It is a lattice of
// world-fixed points, about one art pixel apart, and each point is a dab: a crisp square that
// faces the camera, placed at screen-pixel precision. A pixel shows the ground as it is at
// the centre of its dab (the lattice point whose screen position is nearest, square
// metric), so turning and zooming move dabs with the world instead of deciding every pixel
// again.
//
// Zoom: the lattice spacing is a power of two (so lattices nest: every point stays when the
// spacing halves). Between two powers, the points of the finer lattice that are new grow in
// one by one, each over a short stretch of the zoom with its cell widening from nothing, so
// density changes without a pop.
//
// `to_px` maps a ground offset (m) to a screen offset (pixels) on the fragment's tangent
// plane: the inverse of the screen-space derivative of the ground position.
fn dab_at(xz: vec2<f32>, to_px: mat2x2<f32>, art_px_m: f32) -> vec2<f32> {
    let f = log2(max(art_px_m, 0.05));
    let k = ceil(f);
    let fine = exp2(k - 1.0);
    let grow = k - f; // 0: only the coarse lattice; 1: the whole fine lattice
    let base = vec2<i32>(round(xz / fine));
    var best = xz;
    var best_d = 1e9;
    for (var j = 0; j < 9; j++) {
        let c = base + vec2<i32>(j % 3 - 1, j / 3 - 1);
        let cxz = vec2<f32>(c) * fine;
        let off = abs(to_px * (cxz - xz));
        // Points on the coarse lattice (both indices even) are full. New ones each grow in
        // over a short stretch of the zoom at their own (world-fixed, random) moment, so at
        // any zoom almost every dab is whole and only a few are growing.
        let coarse = (c.x & 1) == 0 && (c.y & 1) == 0;
        let r = hash2(c, 131u + u32(k + 64.0)) * 0.8 + 0.1;
        let w = select(max(smoothstep(r - 0.1, r + 0.1, grow), 1e-3), 1.0, coarse);
        let dd = max(off.x, off.y) / w;
        if dd < best_d {
            best_d = dd;
            best = cxz;
        }
    }
    return best;
}

struct GridOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_xz: vec2<f32>,
    @location(1) world_y: f32,
}

@vertex
fn vs_lattice(@builtin(vertex_index) vi: u32, @builtin(instance_index) ti: u32) -> GridOut {
    let tpr = u32(lat.a.z);
    let m = i32(lat.b.w);
    let fine = lat.b.x;
    let lo = lat.a.xy;
    let hi = lo + lat.a.w - 1;
    let t0 = lo + vec2<i32>(i32((ti % tpr) * 8u), i32((ti / tpr) * 8u)) * m;
    var o: GridOut;
    // A tile wholly off screen draws nothing (check all 4 corners + centre so steep mountain
    // tiles whose corners sit hundreds of metres above/below the centre are never culled early).
    let tc = clamp(t0 + 4 * m, lo, hi);
    let c00 = clamp(t0, lo, hi);
    let c10 = clamp(t0 + vec2<i32>(8 * m, 0), lo, hi);
    let c01 = clamp(t0 + vec2<i32>(0, 8 * m), lo, hi);
    let c11 = clamp(t0 + vec2<i32>(8 * m, 8 * m), lo, hi);
    var cmin = vec2<f32>(1e9);
    var cmax = vec2<f32>(-1e9);
    for (var k = 0; k < 5; k++) {
        let p_c = select(select(select(select(tc, c00, k == 1), c10, k == 2), c01, k == 3), c11, k == 4);
        let pxz = clamp(vec2<f32>(p_c) * fine, vec2<f32>(0.0), u.world.yz);
        let pclip = (u.view_proj * vec4<f32>(pxz.x - u.origin.x, surface_y(lat_pts[lat_slot(p_c)].f0), pxz.y - u.origin.z, 1.0)).xy;
        cmin = min(cmin, pclip);
        cmax = max(cmax, pclip);
    }
    let pad = (4.0 * f32(m) * fine + 48.0) / max(u.sun.w, 1.0);
    if any(cmax < vec2<f32>(-1.0 - pad)) || any(cmin > vec2<f32>(1.0 + pad)) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    let c = clamp(t0 + vec2<i32>(i32(vi % 9u), i32(vi / 9u)) * m, lo, hi);
    let xz = clamp(vec2<f32>(c) * fine, vec2<f32>(0.0), u.world.yz);
    let y = surface_y(lat_pts[lat_slot(c)].f0);
    o.clip = u.view_proj * vec4<f32>(xz.x - u.origin.x, y, xz.y - u.origin.z, 1.0);
    o.world_xz = xz;
    o.world_y = y;
    return o;
}

@fragment
fn fs_lattice(i: GridOut) -> GOut {
    let jx = dpdx(i.world_xz);
    let jy = dpdy(i.world_xz);
    let det = jx.x * jy.y - jy.x * jx.y;
    let to_px = mat2x2<f32>(vec2<f32>(jy.y, -jx.y), vec2<f32>(-jy.x, jx.x)) * (1.0 / select(det, 1e-6, abs(det) < 1e-9));
    let art = max(u.eye.w, 0.25);
    let xz = dab_at(i.world_xz, to_px, art);
    let fine = lat.b.x;
    let c = vec2<i32>(round(xz / fine));
    var pt = lat_pts[lat_slot(c)];
    if pt.pk.z == 0u {
        // Fallback to nearest coarse even lattice point so extreme cliff edges never flash black.
        pt = lat_pts[lat_slot(vec2<i32>(c.x & ~1, c.y & ~1))];
    }

    var albedo = unpack4x8unorm(pt.pk.z);
    let normal = unpack4x8unorm(pt.pk.y);
    var dab_y = surface_y(pt.f0);

    // 3D world-anchored vertical dab subdivision on sheer cliffs & waterfalls:
    // Whenever a horizontal (X, Z) lattice step stretches across multiple art pixels vertically on
    // screen (`dy_art > art * 1.25`), subdivide along world Y at `fine` spacing so cliffs show
    // square-pixel rock strata and waterfalls stream downward in crisp square art pixels instead
    // of 40-px-tall vertical "barcode icicles".
    let dy_art = (abs(dpdx(i.world_y)) + abs(dpdy(i.world_y))) * 3.0;
    let raw_g = unpack4x8unorm(pt.pk.x);
    var mat_id = u32(round(raw_g.r * 255.0));
    if pt.pk.z == 0u && mat_id == 0u {
        mat_id = MAT_ROCK;
        albedo = vec4<f32>(lt_shade(MAT_ROCK, 2), 2.0 / 8.0);
    }

    if dy_art > art * 1.25 && mat_id > 0u {
        let y_cell = i32(floor(i.world_y / fine));
        dab_y = (f32(y_cell) + 0.5) * fine;
        if mat_id == MAT_WATER {
            let fall_k = clamp((dy_art / art - 1.15) * 0.70, 0.0, 1.0);
            // Downward-streaming 3D waterfall dabs (world-pinned laterally, advecting down `-Y`).
            let fall_spd = 4.5 + 4.0 * fall_k;
            let y_flow = i.world_y + u.focus.w * fall_spd;
            let yc_fine = i32(floor(y_flow / fine));
            let yc_jet = i32(floor(y_flow / (fine * 3.0)));
            let col_seed = c.x * 7 + c.y * 13;
            let h_jet = hash2(vec2<i32>(col_seed, yc_jet), 503u);
            let h_drop = hash2(vec2<i32>(c.x * 11 - c.y * 5, yc_fine), 509u);
            let h_rock = hash2(vec2<i32>(col_seed, i32(floor(i.world_y / (fine * 2.0)))), 517u);
            let bank_d = pt.f0.z;
            if fall_k > 0.45 && bank_d > -2.6 && h_rock < 0.28 {
                // Wet dark rock ledges peeking through the outer spray of a sheer waterfall.
                albedo = vec4<f32>(lt_shade(MAT_ROCK, select(1, 2, h_rock > 0.14)), 2.0 / 8.0);
            } else {
                let energy = fall_k * 0.62 + h_jet * 0.48 + (h_drop - 0.5) * 0.28 + pt.f1.w * 0.35;
                var w_band = 3;
                if energy > 0.92 {
                    w_band = 5;
                } else if energy > 0.58 {
                    w_band = 4;
                } else if energy < 0.32 {
                    w_band = 2;
                }
                albedo = vec4<f32>(lt_shade(MAT_WATER, w_band), f32(w_band) / 8.0);
            }
        } else if dy_art > art * 1.45 {
            // Crisp horizontal rock strata & blocky cliff facets on steep mountain walls.
            let cliff_k = clamp((dy_art / art - 1.45) * 0.55, 0.0, 1.0);
            let strata_y = i32(floor((i.world_y + (hash2(c, 521u) - 0.5) * fine * 1.6) / (fine * 2.0)));
            let h_strata = hash2(vec2<i32>(strata_y, (c.x + c.y) / 4), 523u);
            let h_block = hash2(vec2<i32>(c.x * 3 + c.y * 5, y_cell), 529u);
            let base_lvl = albedo.a * 8.0;
            let delta = ((h_strata - 0.5) * 1.1 + (h_block - 0.5) * 0.65) * cliff_k;
            let idx = clamp(i32(floor(base_lvl + delta + 0.5)), 0, 5);
            albedo = vec4<f32>(lt_shade(mat_id, idx), clamp((base_lvl + delta) / 8.0, 0.0, 1.0));
        }
    }

    // Ground dabs arrive lit (w = 3): albedo holds the colour, a the light level / 8.
    var o: GOut;
    o.albedo = albedo;
    o.normal = normal;
    o.dab = vec4<f32>(xz.x - u.origin.x, dab_y, xz.y - u.origin.z, 3.0);
    return o;
}

// The ground in the shadow map: the same coarse lattice mesh, projected from the sun. A tile
// whose centre lies far outside the sun's window draws nothing.
@vertex
fn vs_lattice_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ti: u32) -> @builtin(position) vec4<f32> {
    let tpr = u32(lat.a.z);
    let m = i32(lat.b.w);
    let fine = lat.b.x;
    let lo = lat.a.xy;
    let hi = lo + lat.a.w - 1;
    let t0 = lo + vec2<i32>(i32((ti % tpr) * 8u), i32((ti / tpr) * 8u)) * m;
    let tc = clamp(t0 + 4 * m, lo, hi);
    let tcx = vec2<f32>(tc) * fine;
    let tclip = u.sun_view_proj * vec4<f32>(tcx.x - u.origin.x, surface_y(lat_pts[lat_slot(tc)].f0), tcx.y - u.origin.z, 1.0);
    if any(abs(tclip.xy) > vec2<f32>(1.25)) {
        return vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    let c = clamp(t0 + vec2<i32>(i32(vi % 9u), i32(vi / 9u)) * m, lo, hi);
    let xz = clamp(vec2<f32>(c) * fine, vec2<f32>(0.0), u.world.yz);
    let y = surface_y(lat_pts[lat_slot(c)].f0);
    return u.sun_view_proj * vec4<f32>(xz.x - u.origin.x, y, xz.y - u.origin.z, 1.0);
}
