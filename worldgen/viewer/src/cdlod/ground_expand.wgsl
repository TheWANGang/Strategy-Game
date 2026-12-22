// Ground stage 1, EXPAND: world -> physical fields per lattice point (no look).
// Part of the TERRAIN module (shaders.rs): the files share one namespace.

// ---------------------------------------------------------------------------------------
// The ground in three layers.
//   Expand (`cs_expand`): the world's synthesis at every point of a world-fixed square lattice
//     (spacing `fine`, nested by zoom as in `dab_at`), kept in a world-anchored ring: point c
//     lives in slot c mod the store's sides, keyed by c, the spacing and the zoom steps it was
//     synthesised for, so a frame synthesises only the points that newly came into the window
//     (a strip when panning or zooming out; everything after a zoom step). The window leans
//     along the line of sight (`lat_shift`): on steep ground the view covers a long narrow
//     strip, which an upright square would mostly miss.
//   Look (`cs_look`): each lattice point that can show this frame decides its look once.
//   Surface (`vs_lattice`/`fs_lattice`): a coarse grid on the same lattice (a vertex every
//     `m` points) gives each pixel its ground point; the pixel takes the dab nearest on screen
//     (`dab_at`) and reads that dab's look. No pixel shades the ground.
struct Lattice {
    a: vec4<i32>, // window's first lattice index x, z; its sides nx, nz (lattice points)
    b: vec4<f32>, // fine spacing (m), k, grow (0..1), mesh step m (lattice points)
    s: vec4<f32>, // target size (px); the window's lean (points across per point along); 1: rows run along x
    d: vec4<i32>, // the store's sides (lattice points, at least the window's); 1: looks hold; 1: light holds
    was: mat4x4<f32>,     // the last frame's view_proj
    was_origin: vec4<f32>, // and its origin (world m)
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

// The part of the view, and of a margin round it, whose dabs are worked out (clip space).
// Taller than wide: a point's height moves it up or down the screen, never sideways.
const LAT_SEEN: vec2<f32> = vec2<f32>(1.18, 1.85);

// A dab's look and light belong to its place, whatever the camera's: they change only with the
// zoom, the turn, the season and the like (`lat.d`), so a dab that had them in the last frame
// keeps them, and a pan works out only the strip that comes into view. Water alone moves with
// time (ground_material.wgsl). A point synthesised since has neither yet (`cs_expand`).
fn lat_held(c: vec2<i32>, idx: u32, inside: vec2<f32>) -> bool {
    if u32(round(unpack4x8unorm(lat_out[idx].pk.x).r * 255.0)) == MAT_WATER {
        return false;
    }
    let xz = clamp(vec2<f32>(c) * lat.b.x, vec2<f32>(0.0), u.world.yz) - lat.was_origin.xz;
    let clip = lat.was * vec4<f32>(xz.x, surface_y(lat_out[idx].f0), xz.y, 1.0);
    return all(abs(clip.xy) <= inside);
}

fn look_holds(c: vec2<i32>, idx: u32) -> bool {
    return lat.d.z == 1 && lat_out[idx].pk.y != 0u && lat_held(c, idx, LAT_SEEN);
}

// Light also reads the looks round a dab (up to 15 art pixels away, ground_light.wgsl), so it
// holds only where those had been worked out too.
fn light_holds(c: vec2<i32>, idx: u32) -> bool {
    let r = 15.0 * u.eye.w / u.sun.w;
    return lat.d.w == 1 && lat_out[idx].pk.z != 0u
        && lat_held(c, idx, LAT_SEEN - vec2<f32>(r, r * lat.s.x / lat.s.y + 0.2));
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

@compute @workgroup_size(8, 8)
fn cs_expand(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = lat.a.zw;
    if any(vec2<i32>(gid.xy) >= n) {
        return;
    }
    let c = lat_point_of(vec2<i32>(gid.xy));
    let idx = lat_slot(c);
    // All of the view that `synth_at` depends on; never 0, which marks an empty slot.
    let steps = (1000 + ground_band_step()) * 4096 + 1000 + river_zoom_step();
    let key = vec4<i32>(c, bitcast<i32>(lat.b.x), steps);
    if all(lat_out[idx].key == key) {
        return;
    }
    let xz = clamp(vec2<f32>(c) * lat.b.x, vec2<f32>(0.0), u.world.yz);
    let texel = ground_band();
    let f = synth_at(xz, texel);
    lat_out[idx] = LatPoint(f[0], f[1], key, vec4<u32>(0u, 0u, 0u, g_stream));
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
