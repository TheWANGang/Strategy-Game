// Props as solids: reed beds, shrubs, the hearth and chimney smoke
// (ADR 0028 §4). Prepended to forest.wgsl after house_fields.wgsl (mod.rs).
//
// Each prop is a few simple solids standing in the world (spheroids sunk into the ground,
// upright cones), not a picture held up to the camera: it turns with the world, sits in the
// ground and casts a shadow. Like the tree parts it is drawn as dabs in one screen box and
// each dab is hit in closed form (`hit_part`, forest.wgsl).
//
// Sites lie on a world-fixed 12 m lattice round the focus. What grows at a site follows the
// ground there (water, banks, moist meadow); the layer hands over to bare ground as the view
// widens, per prop at its own moment. Loose stones are not props: the ground draws its own
// (synth.wgsl), where the rock and the current put them.

// Sites per side of the lattice round the focus (PROP_SIDE in mod.rs) and their spacing (m).
const PROP_SIDE: u32 = 192u;
const PROP_SPACING_M: f32 = 12.0;
// Props share the size exaggeration of houses and trees (SIZE_EXAGGERATION in mod.rs).
const PROP_SCALE: f32 = 2.0;
// Most solids in one prop.
const PROP_PRIMS: u32 = 6u;

const PROP_REEDS: u32 = 0u;
const PROP_SHRUB: u32 = 1u;
const PROP_HEARTH: u32 = 2u;

struct Site {
    ok: bool,
    kind: u32,
    base: vec3<f32>, // local m, on the ground
    size: f32,       // width (m)
    seed: f32,
}

fn prop_hash(gx: i32, gz: i32, salt: u32) -> f32 {
    var h = (bitcast<u32>(gx) * 0x9E3779B1u) ^ (bitcast<u32>(gz) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

// Instance 0 is the settlement hearth; the rest are lattice sites.
fn prop_site(ii: u32) -> Site {
    var s: Site;
    s.ok = false;
    if ii == 0u {
        if u.hearth.w < 0.5 || u.sun.w > 2600.0 {
            return s;
        }
        let g = ground_at(u.hearth.xz + u.origin.xz);
        s.ok = true;
        s.kind = PROP_HEARTH;
        s.base = vec3<f32>(u.hearth.x, g, u.hearth.z);
        s.size = 1.6 * PROP_SCALE;
        s.seed = 0.5;
        return s;
    }
    let ix = i32((ii - 1u) % PROP_SIDE) - i32(PROP_SIDE / 2u);
    let iz = i32((ii - 1u) / PROP_SIDE) - i32(PROP_SIDE / 2u);
    let focus_world = u.origin.xz + u.focus.xz;
    let anchor = vec2<i32>(floor(focus_world / PROP_SPACING_M));
    let gx = anchor.x + ix;
    let gz = anchor.y + iz;
    let r0 = prop_hash(gx, gz, 11u);
    let r1 = prop_hash(gx, gz, 23u);
    let r2 = prop_hash(gx, gz, 37u);
    let r3 = prop_hash(gx, gz, 53u);
    // The layer hands over to bare ground as the view widens, each prop at its own moment,
    // before the lattice's edge (1.15 km from the focus) can come into view.
    let share = 1.0 - smoothstep(450.0, 700.0, u.sun.w);
    if r0 * 0.999 >= share {
        return s;
    }
    let world_xz = (vec2<f32>(f32(gx), f32(gz)) + 0.5 + (vec2<f32>(r0, r1) - 0.5) * 0.82) * PROP_SPACING_M;
    // Every kind needs r2 above 0.58: most sites end here, before the ground is evaluated.
    if !in_tile(world_xz) || r2 <= 0.58 {
        return s;
    }
    let t = sample_tile(world_xz);
    let bed = t.r;
    let water = t.g;
    let bank = t.b;
    let moist = t.a;
    let wet = water > NO_WATER * 0.5 && water >= bed - 0.1;
    let depth = max(water - bed, 0.0);
    let step_m = max(ground_band(), 1.0);
    // Curvature only decides shrubs (r2 > 0.82 on dry ground).
    var concav = 0.0;
    if !wet && r2 > 0.82 {
        concav = clamp((ground_at(world_xz + vec2<f32>(step_m, 0.0)) + ground_at(world_xz - vec2<f32>(step_m, 0.0))
        + ground_at(world_xz + vec2<f32>(0.0, step_m)) + ground_at(world_xz - vec2<f32>(0.0, step_m))
        - 4.0 * bed) / max(step_m * 0.35, 1.0), -1.0, 1.0);
    }

    var kind = 99u;
    var size = 0.0;
    // Reeds line the margins; the open water of a shallow ford stays clear.
    if bank > -3.5 && bank < 15.0 && (!wet || (bank >= 8.0 && depth < 0.7)) {
        kind = PROP_REEDS;
        size = 1.4 + r3 * 0.8;
    } else if !wet && bank >= 26.0 && bed >= 18.0 && bed < 1450.0 && moist > 0.40 && concav >= -0.10 && r2 > 0.82 {
        kind = PROP_SHRUB; // meadow and glade scrub, off the banks and exposed crests
        size = 1.3 + r3 * 1.0;
    }
    size *= PROP_SCALE;
    // Under half a dab a prop would only flicker.
    if kind == 99u || size < u.eye.w * 0.5 {
        return s;
    }
    // Nor does anything grow wild on paving, under a bridge, in a plot or on a path.
    let local = world_xz - u.origin.xz;
    if cleared(local, 1.0, 4.5) {
        return s;
    }
    s.ok = true;
    s.kind = kind;
    s.base = vec3<f32>(local.x, select(bed, max(bed, water), wet), local.y);
    s.size = size;
    s.seed = r3;
    return s;
}

// Sites are found once a frame by `cs_prop_sites` (two vec4 each: base + size, kind + seed;
// kind < 0 for none), so the six corners of a prop's box and its shadow box read them.
@group(1) @binding(3) var<storage, read> prop_sites: array<vec4<f32>>;
@group(1) @binding(4) var<storage, read_write> prop_sites_out: array<vec4<f32>>;

@compute @workgroup_size(64)
fn cs_prop_sites(@builtin(global_invocation_id) gid: vec3<u32>) {
    let ii = gid.x;
    if ii >= 1u + PROP_SIDE * PROP_SIDE {
        return;
    }
    let s = prop_site(ii);
    prop_sites_out[ii * 2u] = vec4<f32>(s.base, s.size);
    prop_sites_out[ii * 2u + 1u] = vec4<f32>(select(-1.0, f32(s.kind), s.ok), s.seed, 0.0, 0.0);
}

fn stored_site(ii: u32) -> Site {
    let a = prop_sites[ii * 2u];
    let b = prop_sites[ii * 2u + 1u];
    var s: Site;
    s.ok = b.x >= 0.0;
    s.kind = u32(max(b.x, 0.0));
    s.base = a.xyz;
    s.size = a.w;
    s.seed = b.y;
    return s;
}

// The site rides to the fragment, so the ground is evaluated once per prop corner.
struct PropV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) base_size: vec4<f32>,
    @location(1) @interpolate(flat) kind_seed: vec2<f32>,
}

fn site_of(i: PropV) -> Site {
    var s: Site;
    s.ok = true;
    s.base = i.base_size.xyz;
    s.size = i.base_size.w;
    s.kind = u32(i.kind_seed.x);
    s.seed = i.kind_seed.y;
    return s;
}

fn prop_vertex(vi: u32, ii: u32, vp: mat4x4<f32>, size: vec2<f32>) -> PropV {
    var o: PropV;
    let s = stored_site(ii);
    if !s.ok {
        o.clip = NO_CLIP;
        return o;
    }
    o.base_size = vec4<f32>(s.base, s.size);
    o.kind_seed = vec2<f32>(f32(s.kind), s.seed);
    let e = s.size * 0.75;
    o.clip = screen_box(vp, s.base - vec3<f32>(e, s.size * 0.3, e), s.base + vec3<f32>(e, s.size * 1.6, e), vi % 6u, size);
    return o;
}

@vertex
fn vs_prop(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PropV {
    return prop_vertex(vi, ii, u.view_proj, fu.size.xy);
}

@vertex
fn vs_prop_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PropV {
    return prop_vertex(vi, ii, u.sun_view_proj, fu.size.zw);
}

struct PropHit {
    t: f32,
    n: vec3<f32>,
    prim: Prim,
    ok: bool,
}

// The nearest solid of the prop along a ray. `lit` leaves out what casts no shadow.
fn hit_prop(s: Site, ro: vec3<f32>, rd: vec3<f32>, shadow: bool) -> PropHit {
    var best: PropHit;
    best.ok = false;
    best.t = 1e30;
    for (var k = 0u; k < PROP_PRIMS; k++) {
        let p = prop_prim(s, k);
        if p.r <= 0.0 || (shadow && p.mat == MAT_EMBER) {
            continue;
        }
        let h = hit_part(ro - p.c, rd, p.kind, p.r, p.ry, vec3<f32>(0.0, 1.0, 0.0));
        if h.ok && h.t < best.t {
            best.t = h.t;
            best.n = h.n;
            best.prim = p;
            best.ok = true;
        }
    }
    return best;
}

@fragment
fn fs_prop(i: PropV) -> GOut {
    let s = site_of(i);
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, s.base), fu.size.xy);
    let h = hit_prop(s, ray[0], ray[1], false);
    if !h.ok {
        discard;
    }
    let p = ray[0] + ray[1] * h.t;
    var o: GOut;
    // A little shade where a solid meets the ground.
    let low = clamp(1.0 - (p.y - s.base.y) / max(s.size * 0.25, 0.1), 0.0, 1.0);
    o.albedo = gbuf(h.prim.mat, h.prim.tone - low * 0.6, 0.0);
    if h.prim.mat == MAT_EMBER {
        o.albedo.b = 1.0; // emissive: unlit
    }
    o.normal = vec4<f32>(h.n * 0.5 + 0.5, 0.92);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = vec4<f32>(p, 1.0);
    return o;
}

@fragment
fn fs_prop_shadow(i: PropV) -> @builtin(frag_depth) f32 {
    let s = site_of(i);
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let h = hit_prop(s, ray[0], ray[1], true);
    if !h.ok {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(ray[0] + ray[1] * h.t, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}

// --- Chimney smoke: puffs that rise, drift downwind, swell and shrink away (ADR 0028 §5) ---
// Each house sends a column of SMOKE_PUFFS puffs up from its chimney. A puff is a ball of
// smoke in the world, drawn as dabs; it takes a lit top and a shaded underside from the
// smoke ramp, mostly flat to the eye so it reads as a wisp. Puff size follows the house.

const SMOKE_PUFFS: u32 = 30u; // SMOKE_PUFFS in mod.rs
const WIND: vec2<f32> = vec2<f32>(0.57, -0.82);

struct SmokeV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) centre: vec4<f32>, // xyz: local m, w: radius (m)
    @location(1) @interpolate(flat) age: f32,
}

@vertex
fn vs_smoke(@builtin(vertex_index) vi: u32, h: HouseF) -> SmokeV {
    var o: SmokeV;
    let k = vi / 6u;
    // Not every hearth is lit at once.
    if !house_style(h).chimney || house_rnd(h, 8u) < 0.4 {
        o.clip = NO_CLIP;
        return o;
    }
    let f = house_frame(h);
    let scale = 0.62 * PROP_SCALE;
    let phase = f32(h.seed.x % 997u) / 997.0;
    let age = fract(f32(k) / f32(SMOKE_PUFFS) + u.focus.w * 0.06 + phase);
    let top_xz = f.c + f.along * chimney_x(h);
    let top = vec3<f32>(top_xz.x, f.floor_y + h.dims.y + 1.16 * h.dims.z, top_xz.y);
    // Rises a little, then is carried off downwind as a long thin wisp (hamlet reference).
    let rise = (1.0 - exp(-age * 6.0)) * 3.2 * scale + age * 1.2 * scale;
    let drift = (age * 8.0 + age * age * 3.0) * scale;
    let wobble = sin(age * 9.0 + phase * 6.0) * 0.45 * scale * age;
    let c = top + vec3<f32>(WIND.x * drift - WIND.y * wobble, rise, WIND.y * drift + WIND.x * wobble);
    // Grow, then shrink away: no alpha, so the puff fades by getting smaller.
    let r = (0.22 + 0.75 * age) * scale * sqrt(max(sin(3.14159 * min(age * 1.05, 1.0)), 0.0));
    o.centre = vec4<f32>(c, r);
    o.age = age;
    if r < u.eye.w * 0.5 {
        o.clip = NO_CLIP;
        return o;
    }
    o.clip = screen_box(u.view_proj, c - vec3<f32>(r), c + vec3<f32>(r), vi % 6u, fu.size.xy);
    return o;
}

@fragment
fn fs_smoke(i: SmokeV) -> GOut {
    let c = i.centre.xyz;
    let r = i.centre.w;
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, c), fu.size.xy);
    let h = hit_part(ray[0] - c, ray[1], PART_SPHEROID, r, r, vec3<f32>(0.0, 1.0, 0.0));
    if !h.ok {
        discard;
    }
    let p = ray[0] + ray[1] * h.t;
    // It breaks up as it drifts, cell by cell, as a crown frays into leaves.
    let cs = max(1.0, u.eye.w);
    let cell = vec3<i32>(floor((p - c) / cs));
    if hash2(vec2<i32>(cell.x ^ (cell.z * 7919), cell.y), u32(i.age * 97.0)) < i.age * 1.1 - 0.1 {
        discard;
    }
    // Mostly flat to the eye: a wisp, not a stack of lit balls.
    let q = vec2<f32>(dot(h.n, u.cam_right.xyz), dot(h.n, u.cam_up.xyz));
    let z = sqrt(max(1.0 - dot(q, q), 0.0));
    let n = normalize(u.cam_right.xyz * q.x * 0.35 + u.cam_up.xyz * (q.y * 0.35 + 0.4) + u.eye.xyz * z);
    var o: GOut;
    // Older puffs thin out to the light end of the ramp.
    o.albedo = gbuf(MAT_SMOKE, -1.1 + i.age * 0.7, 0.0);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.50);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = vec4<f32>(p, 1.0);
    return o;
}
