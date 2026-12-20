// Props as solids: boulders, river cobbles, reed beds, shrubs, the hearth and chimney smoke
// (ADR 0028 §4). Prepended to forest.wgsl after house_fields.wgsl (mod.rs).
//
// Each prop is a few simple solids standing in the world (spheroids sunk into the ground,
// upright cones), not a picture held up to the camera: it turns with the world, sits in the
// ground and casts a shadow. Like the tree parts it is drawn as dabs in one screen box and
// each dab is hit in closed form (`hit_part`, forest.wgsl).
//
// Sites lie on a world-fixed 12 m lattice round the focus. What grows at a site follows the
// ground there (water, banks, crags, moist meadow); the layer hands over to bare ground as
// the view widens, per prop at its own moment.

// Sites per side of the lattice round the focus (PROP_SIDE in mod.rs) and their spacing (m).
const PROP_SIDE: u32 = 192u;
const PROP_SPACING_M: f32 = 12.0;
// Props share the size exaggeration of houses and trees (SIZE_EXAGGERATION in mod.rs).
const PROP_SCALE: f32 = 2.0;
// Most solids in one prop.
const PROP_PRIMS: u32 = 6u;

const PROP_BOULDER: u32 = 0u;
const PROP_COBBLE: u32 = 1u;
const PROP_REEDS: u32 = 2u;
const PROP_SHRUB: u32 = 3u;
const PROP_HEARTH: u32 = 4u;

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
    if !in_tile(world_xz) {
        return s;
    }
    let t = sample_tile(world_xz);
    let bed = t.r;
    let water = t.g;
    let bank = t.b;
    let moist = t.a;
    let wet = water > NO_WATER * 0.5 && water >= bed - 0.1;
    let depth = max(water - bed, 0.0);
    let step_m = max(u.tile_rect.z / max(u.world.x, 1.0), 1.0);
    let concav = clamp((ground_at(world_xz + vec2<f32>(step_m, 0.0)) + ground_at(world_xz - vec2<f32>(step_m, 0.0))
        + ground_at(world_xz + vec2<f32>(0.0, step_m)) + ground_at(world_xz - vec2<f32>(0.0, step_m))
        - 4.0 * bed) / max(step_m * 0.35, 1.0), -1.0, 1.0);

    var kind = 99u;
    var size = 0.0;
    if wet && bank < 8.0 && depth < 0.9 && r2 > 0.52 {
        kind = PROP_COBBLE; // stepping stones in a shallow ford
        size = 0.6 + r3 * 0.5;
    } else if bank > -3.5 && bank < 15.0 && (!wet || depth < 0.7) && r2 > 0.58 {
        kind = PROP_REEDS;
        size = 1.4 + r3 * 0.8;
    } else if !wet && ((concav < -0.10 && r2 > 0.74) || (bed < 18.0 && r2 > 0.86)
        || (bank < 26.0 && r2 > 0.83) || (moist < 0.38 && r2 > 0.90)) {
        kind = PROP_BOULDER; // crag outcrops, coastal stones, river boulders
        size = 1.4 + r3 * 1.8;
    } else if !wet && bed >= 16.0 && bed < 1450.0 && moist > 0.40 && r2 > 0.82 {
        kind = PROP_SHRUB; // meadow and glade scrub
        size = 1.3 + r3 * 1.0;
    }
    size *= PROP_SCALE;
    // Under half a dab a prop would only flicker.
    if kind == 99u || size < u.eye.w * 0.5 {
        return s;
    }
    let local = world_xz - u.origin.xz;
    s.ok = true;
    s.kind = kind;
    s.base = vec3<f32>(local.x, select(bed, max(bed, water), wet), local.y);
    s.size = size;
    s.seed = r3;
    return s;
}

struct PropV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) site: u32,
}

fn prop_vertex(vi: u32, ii: u32, vp: mat4x4<f32>, size: vec2<f32>) -> PropV {
    var o: PropV;
    o.site = ii;
    let s = prop_site(ii);
    if !s.ok {
        o.clip = NO_CLIP;
        return o;
    }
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
        let h = hit_part(ro - p.c, rd, p.kind, p.r, p.ry);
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
    let s = prop_site(i.site);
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
    let s = prop_site(i.site);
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
    let f = house_frame(h);
    let scale = h.dims.y / 2.4; // house scale relative to a true-size cottage
    let phase = f32(h.seed.x % 997u) / 997.0;
    let age = fract(f32(k) / f32(SMOKE_PUFFS) + u.focus.w * 0.06 + phase);
    let top_xz = f.c + f.along * (0.34 * h.pos_yaw.w) + f.across * (0.12 * h.dims.x);
    let top = vec3<f32>(top_xz.x, f.floor_y + h.dims.y + 1.3 * h.dims.z, top_xz.y);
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
    let h = hit_part(ray[0] - c, ray[1], PART_SPHEROID, r, r);
    if !h.ok {
        discard;
    }
    let p = ray[0] + ray[1] * h.t;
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

// --- Rock forms: sea stacks and tors stored by worldgen as points (landmarks.rs) ---
// Drawn like props (a screen box each, solids hit per dab), but from instances, so they
// stand wherever worldgen put them and at every zoom where they span half a dab.

const ROCK_PRIMS: u32 = 4u; // stack: 3 blocks + cap; tor: 4 blocks

// Keep in step with `RockInst` in mod.rs.
struct RockF {
    @location(2) pos: vec4<f32>,  // local x, local z, top height (m), base radius (m)
    @location(3) dims: vec4<f32>, // kind (0 stack, 1 tor), seed in [0, 1)
    @location(4) unused: vec4<u32>,
}

struct RockSite {
    ok: bool,
    kind: u32,
    base: vec3<f32>,
    top: f32,
    r: f32,
    seed: f32,
}

fn rock_site(pos: vec4<f32>, dims: vec4<f32>) -> RockSite {
    var s: RockSite;
    s.ok = false;
    let world_xz = pos.xy + u.origin.xz;
    if !in_tile(world_xz) {
        return s;
    }
    s.kind = u32(dims.x + 0.5);
    s.r = pos.w * PROP_SCALE;
    if s.r < u.eye.w * 0.5 {
        return s;
    }
    let g = ground_at(world_xz);
    s.base = vec3<f32>(pos.x, g, pos.y);
    // A stack's top is above the sea; a tor's above its ground. Both share the props' size
    // exaggeration.
    s.top = select(g, u.world.w, s.kind == 0u) + pos.z * PROP_SCALE;
    s.seed = dims.y;
    s.ok = true;
    return s;
}

struct RockV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) pos: vec4<f32>,
    @location(1) @interpolate(flat) dims: vec4<f32>,
}

fn rock_vertex(vi: u32, f: RockF, vp: mat4x4<f32>, size: vec2<f32>) -> RockV {
    var o: RockV;
    o.pos = f.pos;
    o.dims = f.dims;
    let s = rock_site(f.pos, f.dims);
    if !s.ok {
        o.clip = NO_CLIP;
        return o;
    }
    let e = s.r * 1.6;
    o.clip = screen_box(vp, s.base - vec3<f32>(e, s.r * 0.3, e), vec3<f32>(s.base.x + e, s.top + s.r * 0.5, s.base.z + e), vi % 6u, size);
    return o;
}

@vertex
fn vs_rock(@builtin(vertex_index) vi: u32, f: RockF) -> RockV {
    return rock_vertex(vi, f, u.view_proj, fu.size.xy);
}

@vertex
fn vs_rock_shadow(@builtin(vertex_index) vi: u32, f: RockF) -> RockV {
    return rock_vertex(vi, f, u.sun_view_proj, fu.size.zw);
}

fn hit_rock(s: RockSite, ro: vec3<f32>, rd: vec3<f32>) -> PropHit {
    var best: PropHit;
    best.ok = false;
    best.t = 1e30;
    for (var k = 0u; k < ROCK_PRIMS; k++) {
        let p = rock_form_prim(s.kind, s.base, s.top, s.r, s.seed, k);
        if p.r <= 0.0 {
            continue;
        }
        let h = hit_part(ro - p.c, rd, p.kind, p.r, p.ry);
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
fn fs_rock(i: RockV) -> GOut {
    let s = rock_site(i.pos, i.dims);
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, s.base), fu.size.xy);
    let h = hit_rock(s, ray[0], ray[1]);
    if !h.ok {
        discard;
    }
    let p = ray[0] + ray[1] * h.t;
    var o: GOut;
    o.albedo = gbuf(h.prim.mat, h.prim.tone, 0.0);
    o.normal = vec4<f32>(h.n * 0.5 + 0.5, 0.92);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = vec4<f32>(p, 1.0);
    return o;
}

@fragment
fn fs_rock_shadow(i: RockV) -> @builtin(frag_depth) f32 {
    let s = rock_site(i.pos, i.dims);
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let h = hit_rock(s, ray[0], ray[1]);
    if !h.ok {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(ray[0] + ray[1] * h.t, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
