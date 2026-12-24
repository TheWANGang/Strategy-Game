// Ground stage 4, SURFACE: which dab each pixel shows (a coarse mesh on the lattice, then the nearest dab on screen); reads the lit dab.
// Part of the TERRAIN module (shaders.rs): the files share one namespace.

// How wide lattice point `c`'s dab has grown between two spacings (below).
fn dab_grown(c: vec2<i32>, k: f32, grow: f32) -> f32 {
    // Points on the coarse lattice (both indices even) are full. New ones each grow in
    // over a short stretch of the zoom at their own (world-fixed, random) moment, so at
    // any zoom almost every dab is whole and only a few are growing.
    if ((c.x | c.y) & 1) == 0 {
        return 1.0;
    }
    let r = hash2(c, 131u + u32(k + 64.0)) * 0.8 + 0.1;
    return max(smoothstep(r - 0.1, r + 0.1, grow), 1e-3);
}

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
    // No dab further off than the nearest point's own can win, however wide it has grown.
    let near = abs(to_px * (vec2<f32>(base) * fine - xz));
    let bound = max(near.x, near.y) / dab_grown(base, k, grow);
    for (var j = 0; j < 9; j++) {
        let c = base + vec2<i32>(j % 3 - 1, j / 3 - 1);
        let cxz = vec2<f32>(c) * fine;
        let off = abs(to_px * (cxz - xz));
        let d = max(off.x, off.y);
        if d > bound || d >= best_d {
            continue;
        }
        let dd = d / dab_grown(c, k, grow);
        if dd < best_d {
            best_d = dd;
            best = cxz;
        }
    }
    return best;
}

// The coarse mesh's height at lattice point c: the stored ground averaged over the mesh's own
// spacing. The store holds detail down to the art pixel; read at every `m`-th point it
// aliased into spikes and sawtooth ridges (the detail lives in the dabs' light instead).
fn mesh_y(c: vec2<i32>, m: i32) -> f32 {
    let h = max(m / 2, 1);
    var y = surface_y(lat_pts[lat_slot(c)].f0) * 2.0;
    y += surface_y(lat_pts[lat_slot(lat_clamp(c + vec2<i32>(h, 0)))].f0);
    y += surface_y(lat_pts[lat_slot(lat_clamp(c - vec2<i32>(h, 0)))].f0);
    y += surface_y(lat_pts[lat_slot(lat_clamp(c + vec2<i32>(0, h)))].f0);
    y += surface_y(lat_pts[lat_slot(lat_clamp(c - vec2<i32>(0, h)))].f0);
    return y / 6.0;
}

// Mesh tile `ti`'s first lattice point: the window's rows of tiles, each shifted by its lean.
fn lat_tile(ti: u32, m: i32) -> vec2<i32> {
    let tiles = u32(lat.a.z / (8 * m));
    let c = lat.a.xy + vec2<i32>(i32(ti % tiles), i32(ti / tiles)) * 8 * m;
    let shift = lat_row_lo(c) - lat.a.xy;
    return c + shift;
}

struct GridOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_xz: vec2<f32>,
    @location(1) world_y: f32,
}

@vertex
fn vs_lattice(@builtin(vertex_index) vi: u32, @builtin(instance_index) ti: u32) -> GridOut {
    let m = i32(lat.b.w);
    let fine = lat.b.x;
    let t0 = lat_tile(ti, m);
    var o: GridOut;
    // A tile wholly off screen draws nothing (check all 4 corners + centre so steep mountain
    // tiles whose corners sit hundreds of metres above/below the centre are never culled early).
    let tc = lat_clamp(t0 + 4 * m);
    let c00 = lat_clamp(t0);
    let c10 = lat_clamp(t0 + vec2<i32>(8 * m, 0));
    let c01 = lat_clamp(t0 + vec2<i32>(0, 8 * m));
    let c11 = lat_clamp(t0 + vec2<i32>(8 * m, 8 * m));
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
    if any(cmax < vec2<f32>(-1.0 - pad)) || any(cmin > vec2<f32>(1.0 + pad)) || !in_strip(vec2<f32>(tc), STRIP_TILE_PAD) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    let c = lat_clamp(t0 + vec2<i32>(i32(vi % 9u), i32(vi / 9u)) * m);
    let xz = clamp(vec2<f32>(c) * fine, vec2<f32>(0.0), u.world.yz);
    let y = mesh_y(c, m);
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
    let art = max(u.eye.w, GROUND_PX_MIN_M);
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
    // Measure steepness from the smooth stored lattice neighbours (NEVER `dpdx(world_y)`, which
    // spikes along coarse 4x4 mesh triangle seams and draws 1-px white wires on flat rivers!).
    // Water is read over a metre each way: a small step in a stream is no waterfall.
    let raw_g = unpack4x8unorm(pt.pk.x);
    var mat_id = u32(round(raw_g.r * 255.0));
    let k = select(1, max(i32(round(1.0 / fine)), 1), mat_id == MAT_WATER);
    let hy_e = surface_y(lat_pts[lat_slot(c + vec2<i32>(k, 0))].f0);
    let hy_w = surface_y(lat_pts[lat_slot(c - vec2<i32>(k, 0))].f0);
    let hy_s = surface_y(lat_pts[lat_slot(c + vec2<i32>(0, k))].f0);
    let hy_n = surface_y(lat_pts[lat_slot(c - vec2<i32>(0, k))].f0);
    let slope_m = length(vec2<f32>(hy_e - hy_w, hy_s - hy_n)) / max(2.0 * f32(k) * fine, 0.25);

    if pt.pk.z == 0u && mat_id == 0u {
        mat_id = MAT_ROCK;
        albedo = vec4<f32>(lt_shade(MAT_ROCK, 2), 2.0 / 8.0);
    }

    if slope_m > 0.85 && mat_id > 0u {
        let y_cell = i32(floor(i.world_y / fine));
        // Only waterfalls need stepped vertical dabs. Snapping land-cliff dabs to world-height
        // rows made visible terraces across otherwise continuous coastal slopes.
        if slope_m > 1.20 && mat_id == MAT_WATER {
            dab_y = (f32(y_cell) + 0.5) * fine;
        }
        if mat_id == MAT_WATER {
            // Smooth spillway lip (`slope_m 0.85..1.35`) into sheer braided waterfall drop (`> 1.35`).
            let lip_k = smoothstep(0.85, 1.35, slope_m);
            let fall_k = clamp((slope_m - 1.10) * 0.65, 0.0, 1.0);
            let fall_spd = 4.2 + 4.2 * fall_k;
            let y_flow = i.world_y + u.focus.w * fall_spd;
            let sway = sin(f32(y_cell) * 0.42 + f32(c.x - c.y) * 0.18) * fine * 1.35;
            let braid_col = i32(floor((xz.x * 0.77 - xz.y * 0.64 + sway) / (fine * 1.8)));
            // Falling water hangs in strands: noise a couple of dabs wide, drawn out down the
            // fall and carried with it. (A random shade per dab was confetti on small steps.)
            let across = (floor((xz.x * 0.77 - xz.y * 0.64) / fine) * fine + sway) / fine;
            let h_jet = clamp((vnoise(vec2<f32>(across / 2.6, y_flow / (fine * 11.0)), 503u) - 0.5) * 1.5 + 0.5, 0.0, 1.0);
            let h_drop = vnoise(vec2<f32>(across / 1.3, y_flow / (fine * 5.0)), 509u);
            let h_rock = hash2(vec2<i32>(braid_col, i32(floor(i.world_y / (fine * 2.2)))), 517u);
            let bank_d = pt.f0.z;
            if fall_k > 0.48 && bank_d > -0.4 && h_rock < 0.25 {
                albedo = vec4<f32>(lt_shade(MAT_ROCK, select(1, 2, h_rock > 0.12)), 2.0 / 8.0);
            } else {
                let brink_boost = lip_k * (1.0 - fall_k * 0.55) * 0.42;
                let energy = fall_k * 0.58 + brink_boost + h_jet * 0.46 + (h_drop - 0.5) * 0.26 + pt.f1.w * 0.32;
                var w_band = 3;
                if energy > 0.86 {
                    w_band = 5;
                } else if energy > 0.52 {
                    w_band = 4;
                } else if energy < 0.30 {
                    w_band = 2;
                }
                let base_band = i32(round(albedo.a * 8.0));
                let final_band = select(max(base_band, w_band), w_band, fall_k > 0.22);
                albedo = vec4<f32>(lt_shade(MAT_WATER, clamp(final_band, 1, 5)), f32(final_band) / 8.0);
            }
        } else if slope_m > 1.45 {
            // Weathered, irregular cliff facets. A fixed world-height strata period made
            // horizontal zebra bands on every steep face, regardless of the underlying rock.
            let cliff_k = clamp((slope_m - 1.45) * 0.50, 0.0, 1.0);
            let h_facet = vnoise(
                vec2<f32>(
                    i.world_xz.x / 95.0 + i.world_xz.y / 230.0,
                    i.world_y / 46.0 + i.world_xz.y / 190.0,
                ),
                523u,
            );
            let h_block = hash2(vec2<i32>(c.x * 3 + c.y * 5, y_cell), 529u);
            let base_lvl = albedo.a * 8.0;
            let delta = ((h_facet - 0.5) * 0.60 + (h_block - 0.5) * 0.45) * cliff_k;
            let idx = clamp(i32(floor(base_lvl + delta + 0.5)), 0, 5);
            albedo = vec4<f32>(lt_shade(mat_id, idx), clamp((base_lvl + delta) / 8.0, 0.0, 1.0));
        }
    }

    // Ground dabs arrive lit (w = 3): albedo holds the colour, a the light level / 8.
    var o: GOut;
    o.albedo = albedo;
    o.normal = normal;
    o.dab = dab_pack(vec3<f32>(xz.x - u.origin.x, dab_y, xz.y - u.origin.z), 3.0, i.clip.xy, i.clip.z);
    return o;
}

// The ground in the shadow map: the same coarse lattice mesh, projected from the sun. A tile
// whose centre lies far outside the sun's window draws nothing.
@vertex
fn vs_lattice_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ti: u32) -> @builtin(position) vec4<f32> {
    let m = i32(lat.b.w);
    let fine = lat.b.x;
    let t0 = lat_tile(ti, m);
    let tc = lat_clamp(t0 + 4 * m);
    let tcx = vec2<f32>(tc) * fine;
    let tclip = u.sun_view_proj * vec4<f32>(tcx.x - u.origin.x, surface_y(lat_pts[lat_slot(tc)].f0), tcx.y - u.origin.z, 1.0);
    if any(abs(tclip.xy) > vec2<f32>(1.25)) || !in_strip(vec2<f32>(tc), STRIP_TILE_PAD) {
        return vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    let c = lat_clamp(t0 + vec2<i32>(i32(vi % 9u), i32(vi / 9u)) * m);
    let xz = clamp(vec2<f32>(c) * fine, vec2<f32>(0.0), u.world.yz);
    let y = mesh_y(c, m);
    return u.sun_view_proj * vec4<f32>(xz.x - u.origin.x, y, xz.y - u.origin.z, 1.0);
}
