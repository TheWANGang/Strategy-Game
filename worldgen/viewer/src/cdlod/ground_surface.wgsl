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

// Screen pixels per art pixel: the side of a dab (ART_SCALE in mod.rs).
const DAB_SIDE_PX: f32 = 3.0;

// The coarse mesh's height at lattice point c: the stored ground averaged over the mesh's own
// spacing. The store holds detail down to the art pixel; read at every `m`-th point it
// aliased into spikes and sawtooth ridges (the detail lives in the dabs' light instead).
fn mesh_y(c: vec2<i32>, m: i32, lo: vec2<i32>, hi: vec2<i32>) -> f32 {
    let h = max(m / 2, 1);
    var y = surface_y(lat_pts[lat_slot(c)].f0) * 2.0;
    y += surface_y(lat_pts[lat_slot(clamp(c + vec2<i32>(h, 0), lo, hi))].f0);
    y += surface_y(lat_pts[lat_slot(clamp(c - vec2<i32>(h, 0), lo, hi))].f0);
    y += surface_y(lat_pts[lat_slot(clamp(c + vec2<i32>(0, h), lo, hi))].f0);
    y += surface_y(lat_pts[lat_slot(clamp(c - vec2<i32>(0, h), lo, hi))].f0);
    return y / 6.0;
}

struct GridOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_xz: vec2<f32>,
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
    let y = mesh_y(c, m, lo, hi);
    o.clip = u.view_proj * vec4<f32>(xz.x - u.origin.x, y, xz.y - u.origin.z, 1.0);
    o.world_xz = xz;
    return o;
}

@fragment
fn fs_lattice(i: GridOut) -> GOut {
    let jx = dpdx(i.world_xz);
    let jy = dpdy(i.world_xz);
    let det = jx.x * jy.y - jy.x * jx.y;
    let to_px = mat2x2<f32>(vec2<f32>(jy.y, -jx.y), vec2<f32>(-jy.x, jx.x)) * (1.0 / select(det, 1e-6, abs(det) < 1e-9));
    let xz = dab_at(i.world_xz, to_px, max(u.eye.w, 0.25));
    let c = vec2<i32>(round(xz / lat.b.x));
    let pt = lat_pts[lat_slot(c)];
    // Ground dabs arrive lit (w = 3): albedo holds the colour, a the light level / 8.
    var o: GOut;
    o.albedo = unpack4x8unorm(pt.pk.z);
    // On a steep face the lattice's points lie far apart on screen, and one dab stretched
    // over the gap read as fins and zebra stripes. A pixel more than half an art pixel from
    // its dab's centre takes a sub-dab instead: an art-pixel square counted from that centre,
    // a palette step of its own around the dab's light (in pairs, so steps cluster), and the
    // face reads as rock-sized squares like everywhere else.
    let s = vec2<i32>(round(to_px * (i.world_xz - xz) / DAB_SIDE_PX));
    if any(s != vec2<i32>(0)) {
        let g = unpack4x8unorm(pt.pk.x);
        let id = i32(round(g.r * 255.0));
        if id > 0 && u32(id) != MAT_WATER && g.b <= 0.5 {
            let lvl = o.albedo.a * 8.0 + (hash2(c * 64 + (s >> vec2<u32>(1u)), 151u) - 0.5) * 1.1;
            let k = clamp(i32(floor(lvl + 0.5)), 0, 5);
            o.albedo = vec4<f32>(textureLoad(lt_palette, vec2<i32>(k, id - 1), 0).rgb, f32(k) / 8.0);
        }
    }
    o.normal = unpack4x8unorm(pt.pk.y);
    o.dab = vec4<f32>(xz.x - u.origin.x, surface_y(pt.f0), xz.y - u.origin.z, 3.0);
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
    let y = mesh_y(c, m, lo, hi);
    return u.sun_view_proj * vec4<f32>(xz.x - u.origin.x, y, xz.y - u.origin.z, 1.0);
}
