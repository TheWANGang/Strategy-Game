// Ground stage 5, PLANTS: grass and flowers standing on the dabs just drawn.
// Part of the TERRAIN module (shaders.rs): the files share one namespace.
//
// The ground decides, the plants stand. A tuft reads the stored dab at its root: the material
// there says whether anything grows (so paths, paving, floors and water are bare to the dab,
// with no second set of rules to keep in step), its height is where the tuft stands, and its
// light level is what the blades are shaded from, so they are never another layer's colour or
// out of the ground's shadow. Nothing here samples the world again.
//
// A thing belongs here, and not in the ground's look, once it rises more than a couple of
// dabs off the ground: then it hides what is behind it and overlaps feet and walls, which no
// flat pattern can do. Under that size its share of the ground's colour stands for it.

const TUFT_M: f32 = 0.55; // TUFT_M in ground.rs
const TUFT_SIDE_MAX: f32 = 360.0;
const TUFT_BLADES: i32 = 5;

struct TuftV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) root: vec4<f32>, // local m, w: height (dabs)
    @location(1) @interpolate(flat) look: vec3<f32>, // material, light level, flower's material
    @location(2) @interpolate(flat) at: vec2<f32>,   // the root on screen (whole pixels)
    @location(3) @interpolate(flat) b0: vec4<f32>,   // its blades (`tuft_blade`)
    @location(4) @interpolate(flat) b1: vec4<f32>,
    @location(5) @interpolate(flat) b2: vec4<f32>,
    @location(6) @interpolate(flat) b3: vec4<f32>,
    @location(7) @interpolate(flat) b4: vec4<f32>,
}

// How tall (m, before the zoom) grass of a material grows, and what share of sites it takes.
fn tuft_kind(mat: u32) -> vec2<f32> {
    switch mat {
        case 1u: { return vec2<f32>(0.62, 0.62); }        // grass
        case 7u: { return vec2<f32>(0.80, 0.75); }        // lush
        case 38u: { return vec2<f32>(0.42, 0.5); }        // turf
        case 2u, 30u: { return vec2<f32>(0.75, 0.5); }    // steppe, moor
        case 8u: { return vec2<f32>(0.95, 0.55); }        // marsh
        case 37u: { return vec2<f32>(1.0, 0.45); }        // marram
        case 34u: { return vec2<f32>(0.26, 0.35); }       // moss: a sprig in a joint
        default: { return vec2<f32>(0.0); }
    }
}

// The tufts that grow in view: found once a frame, before the G-buffer (each site used to be
// judged at all six of its card's corners, in view or not).
struct Tuft {
    root: vec4<f32>,
    look: vec4<f32>,
}
struct TuftArgs {
    vertices: u32,
    tufts: atomic<u32>,
    first_vertex: u32,
    first_tuft: u32,
}
@group(1) @binding(9) var<storage, read_write> tufts: array<Tuft>;
@group(1) @binding(10) var<storage, read_write> tuft_args: TuftArgs;

@compute @workgroup_size(8, 8)
fn cs_tufts(@builtin(global_invocation_id) id: vec3<u32>) {
    let side = i32(clamp(ceil(u.sun.w * 3.2 / TUFT_M), 8.0, TUFT_SIDE_MAX));
    if any(vec2<i32>(id.xy) >= vec2<i32>(side)) {
        return;
    }
    let cell = vec2<i32>(floor((u.origin.xz + u.focus.xz) / TUFT_M)) + vec2<i32>(id.xy) - side / 2;
    let xz = (vec2<f32>(cell) + vec2<f32>(hash2(cell, 201u), hash2(cell, 202u))) * TUFT_M;
    // The nearest dab that is there at every zoom step (the coarse lattice).
    let c = vec2<i32>(round(xz / (lat.b.x * 2.0))) * 2;
    if any(lat_clamp(c) != c) || any(xz <= vec2<f32>(0.0)) || any(xz >= u.world.yz) {
        return;
    }
    let pt = lat_pts[lat_slot(c)];
    if any(pt.key.xy != c) || pt.pk.z == 0u || u.weather_ground.y > 0.35 {
        return;
    }
    let mat = u32(round(unpack4x8unorm(pt.pk.x).r * 255.0));
    let kind = tuft_kind(mat);
    // Grass grows in company: thick here, thin there.
    let company = 0.45 + 1.1 * smoothstep(0.25, 0.75, vnoise(xz / 3.4, 203u));
    if hash2(cell, 204u) > kind.y * company || unpack4x8unorm(pt.pk.y).w > 0.6 {
        return;
    }
    let px = u.eye.w;
    let seed = hash2(cell, 205u);
    var tall = kind.x * (0.55 + 0.75 * seed) / px;
    // Each comes up out of the ground at its own moment as the view closes in.
    tall *= smoothstep(2.2, 4.0, tall) * (1.0 - smoothstep(0.24, 0.3, px));
    if tall < 1.6 {
        return;
    }
    // Flowers come in drifts of one kind.
    var flower = 0.0;
    let drift = vnoise(xz / 9.0, 206u);
    if mat != MAT_MOSS && season() != 2 && hash2(cell, 207u) < 0.34 * smoothstep(0.52, 0.74, drift) {
        let which = vnoise(xz / 21.0, 208u) + (hash2(cell, 209u) - 0.5) * 0.3;
        flower = f32(select(select(MAT_WOAD, MAT_BLOOM, which > 0.4), MAT_LINEN, which > 0.56));
    }
    if lt_winter(xz) > 0.35 {
        return; // under the snow
    }
    let root = vec3<f32>(xz.x - u.origin.x, surface_y(pt.f0), xz.y - u.origin.z);
    let at = (u.view_proj * vec4<f32>(root, 1.0)).xy;
    let pad = 1.5 * (tall + 4.0) * px / u.sun.w * vec2<f32>(1.0, lat.s.x / lat.s.y);
    if any(abs(at) > 1.0 + pad) {
        return;
    }
    tufts[atomicAdd(&tuft_args.tufts, 1u)] =
        Tuft(vec4<f32>(root, tall), vec4<f32>(f32(mat), unpack4x8unorm(pt.pk.z).w * 8.0, flower, seed));
}

// Blade `k` of a tuft: how far out it stands and how far its tip leans from there (dabs), its
// height (dabs), its own shade.
fn tuft_blade(k: i32, tall: f32, seed: vec2<i32>, sway: f32) -> vec4<f32> {
    let r = hash2(seed + vec2<i32>(0, k), 211u);
    let r2 = hash2(seed + vec2<i32>(0, k), 212u);
    let bh = tall * (0.5 + 0.5 * r);
    let out = (f32(k) - 2.0) * 0.5;
    let lean = out * 0.42 + (r2 - 0.5) * 0.35 + sway;
    return vec4<f32>(out * tall * 0.16, lean * bh, bh, (r2 - 0.5) * 0.8);
}

@vertex
fn vs_tuft(@builtin(vertex_index) vi: u32, @location(0) at: vec4<f32>, @location(1) look: vec4<f32>) -> TuftV {
    var o: TuftV;
    let root = at.xyz;
    let tall = at.w;
    let px = u.eye.w;
    // Gusts cross the ground, so a whole patch bends after its neighbour.
    let world = root.xz + u.origin.xz;
    let gust = sin(u.focus.w * 1.9 - dot(world, vec2<f32>(0.57, -0.82)) * 0.55 + look.w * 1.5);
    let sway = (0.10 + 0.012 * u.weather_ground.z) * (0.5 + gust) * dot(vec2<f32>(0.57, -0.82), u.cam_right.xz);
    let seed = vec2<i32>(i32(look.w * 65536.0), 0);
    var blades: array<vec4<f32>, TUFT_BLADES>;
    // The card is cut close round the blades, narrow at the root: most of what it costs goes on
    // pixels where nothing grows. Blades bend outwards, so a straight edge from the outermost
    // root past every tip holds them all.
    let foot = tall * 0.16;
    var spread = vec2<f32>(0.0); // the edges' run per dab of height, left and right
    var top = 0.0;
    for (var k = 0; k < TUFT_BLADES; k++) {
        let b = tuft_blade(k, tall, seed, sway);
        blades[k] = b;
        spread = max(spread, vec2<f32>(-(b.x + b.y) - foot, b.x + b.y - foot) / b.z);
        top = max(top, b.z);
    }
    // Room for a blade's or a petal's own width, and for the dab grid's rounding.
    let room = max(0.6, tall * 0.075) + 1.5;
    let k = vi % 6u;
    let y = select(-1.0, top + room, k == 2u || k == 4u || k == 5u);
    let reach = foot + room + spread * max(y, 0.0);
    let x = select(-reach.x, reach.y, k == 1u || k == 2u || k == 4u);
    let rise = max(u.cam_up.y, 0.3); // screen dabs per dab of height
    // An upright card, a little proud of the ground's own dabs.
    let p = root + u.cam_right.xyz * x * px + vec3<f32>(0.0, 1.0, 0.0) * y * px / rise + u.eye.xyz * 1.5 * px;
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    // The dab on the root's own grid, as `dab_centre` (forest.wgsl).
    let c = u.view_proj * vec4<f32>(root, 1.0);
    o.at = round(vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5) * lat.s.xy);
    o.root = at;
    o.look = look.xyz;
    o.b0 = blades[0];
    o.b1 = blades[1];
    o.b2 = blades[2];
    o.b3 = blades[3];
    o.b4 = blades[4];
    return o;
}

@fragment
fn fs_tuft(i: TuftV) -> GOut {
    let d = floor((i.clip.xy - i.at) / dab_px()) + 0.5;
    let q = vec2<f32>(d.x, -d.y);
    let tall = i.root.w;
    let blades = array<vec4<f32>, TUFT_BLADES>(i.b0, i.b1, i.b2, i.b3, i.b4);
    var hit = -1.0; // how far up its blade
    var shade_by = 0.0;
    var petal = false;
    for (var k = 0; k < TUFT_BLADES; k++) {
        let b = blades[k];
        let t = q.y / b.z;
        let x = b.x + b.y * t * t;
        if t >= 0.0 && t <= 1.0 && abs(q.x - x) < max(0.5, tall * 0.055 * (1.0 - t)) && t > hit {
            hit = t;
            shade_by = b.w;
        }
        if i.look.z > 0.0 && k % 2 == 1 && abs(q.x - (b.x + b.y)) < max(0.6, tall * 0.075) && abs(q.y - b.z) < max(0.6, tall * 0.07) {
            petal = true;
        }
    }
    if hit < 0.0 && !petal {
        discard;
    }
    // Dark at the root, where blades shade each other, a step up at the tip. All from the
    // level the ground under it was lit to.
    var level = i.look.y - 0.9 + 1.7 * max(hit, 0.0) + shade_by;
    var mat = u32(i.look.x);
    if petal {
        mat = u32(i.look.z);
        level = i.look.y + 0.8;
    }
    var o: GOut;
    o.albedo = vec4<f32>(lt_shade(mat, i32(floor(clamp(level, 0.0, 5.0) + 0.5))), clamp(level / 8.0, 0.0, 1.0));
    o.normal = vec4<f32>(0.5, 1.0, 0.5, 0.92);
    let up = max(q.y, 0.0) * u.eye.w / max(u.cam_up.y, 0.3);
    o.dab = dab_pack(vec3<f32>(i.root.x, i.root.y + up, i.root.z), 4.0, i.clip.xy, i.clip.z); // lit already
    return o;
}
