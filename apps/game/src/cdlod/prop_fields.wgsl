// Props as solids: reed beds, shrubs, the hearth and chimney smoke
// (ADR 0028 §4). Prepended to forest.wgsl after house_fields.wgsl (mod.rs).
//
// Each prop is a few simple solids standing in the world (spheroids sunk into the ground,
// upright cones), not a picture held up to the camera: it turns with the world, sits in the
// ground and casts a shadow. Like the tree parts it is drawn as dabs in one screen box and
// each dab is hit in closed form (`hit_part`, forest.wgsl).
//
// Sites lie on a world-fixed 6 m lattice round the focus. What grows at a site follows its
// habitat and the ground there (art/props.wgsl `plant_at`); the layer hands over to bare ground as the view
// widens, per prop at its own moment. Loose stones are not props: the ground draws its own
// (synth.wgsl), where the rock and the current put them.

// Sites per side of the lattice round the focus (PROP_SIDE in mod.rs) and their spacing (m).
const PROP_SIDE: u32 = 288u;
const PROP_SPACING_M: f32 = 6.0;
// Props share the size exaggeration of houses and trees (SIZE_EXAGGERATION in mod.rs).
const PROP_SCALE: f32 = 2.0;
// Most solids in one prop.
const PROP_PRIMS: u32 = 6u;
const HEARTH_PRIMS: u32 = 14u;
// The logs people sit on round the hearth take the first slots of the lattice, whose sites (its
// far corner) never come into view. `SEATS` and `SEAT_M` in citizens_village.rs.
const HEARTH_SEATS: u32 = 3u;
const HEARTH_SEAT_M: f32 = 5.6;

struct Site {
    ok: bool,
    kind: u32,       // PROP_* (art/props.wgsl)
    mat: u32,        // its leading material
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

// What `cs_prop_sites` finds on the ground each frame, two vec4 a slot, so the corners of every
// box and shadow box only read it:
//   slots 0 .. MAX_CITIZENS: the height each person stands at (x), and the rise along a wagon (y). They come first because
//   they move: a still view works out these slots only;
//   then a slot for each house (one if there are none): its floor height (x) and the ground's rise along it (y);
//   then the props: base + size, kind + seed + material (kind < 0 for none).
// Prop 0 is the settlement hearth; the rest are lattice sites.
//
// Everything here reads the ground through the one `sample_tile` call in `cs_prop_sites`.
// Shader compilers inline `synth_at` whole at every place it is called, and it is most of the
// code there is: with a call per corner and per neighbour these pipelines took over a minute to
// compile on a GTX 1080, and the browser kills a GPU process that hangs that long. So a new
// ground reading is another point in `at`, never another call (shaders.rs tests this).
const MAX_CITIZENS: u32 = 2048u; // MAX_CITIZENS in citizens.rs
@group(1) @binding(3) var<storage, read> prop_sites: array<vec4<f32>>;
@group(1) @binding(4) var<storage, read_write> prop_sites_out: array<vec4<f32>>;
// `HouseInst` in mod.rs, as `HouseF`.
struct HouseRow {
    pos_yaw: vec4<f32>,
    dims: vec4<f32>,
    seed: vec4<u32>,
}
@group(1) @binding(5) var<storage, read> house_rows: array<HouseRow>;
// `CitizenInst` in citizens.rs, as `CitizenF`, with the bridge they are on.
struct CitizenRow {
    pos_yaw: vec4<f32>,
    gait: vec4<f32>, // w: footing: 0 the ground, 1 the height given, 2 a bridge
    who: vec4<u32>,
    deck: vec4<f32>, // the bridge: local x, z, heading, length
    deck_size: vec4<f32>, // its width and hump; z: 1 for a landing stage
}
@group(1) @binding(7) var<storage, read> citizen_rows: array<CitizenRow>;

// What a lattice site reads from the ground, kept from frame to frame in a world-anchored ring
// (site g in slot g mod PROP_SIDE), so only sites new to the lattice, or a zoom step
// (`ground_band_step`, `river_zoom_step`), read it again.
struct PropGround {
    key: vec4<i32>, // site x, z; zoom steps (never 0); unused
    tile: vec4<f32>, // `sample_tile` at the site
    more: vec4<f32>, // x: slope
}
@group(1) @binding(6) var<storage, read_write> prop_ground: array<PropGround>;

// Water stands on the ground read as `t` (`sample_tile`).
fn tile_wet(t: vec4<f32>) -> bool {
    return t.g > NO_WATER * 0.5 && t.g >= t.r - 0.1;
}

@compute @workgroup_size(64)
fn cs_prop_sites(@builtin(global_invocation_id) gid: vec3<u32>) {
    let slot = gid.x;
    let houses = arrayLength(&house_rows);
    let is_citizen = slot < MAX_CITIZENS;
    let house = slot - MAX_CITIZENS;
    let is_house = !is_citizen && house < houses;
    let ii = house - houses;
    let is_prop = !is_citizen && !is_house;
    let is_hearth = is_prop && ii <= HEARTH_SEATS;
    let seat_round = f32(ii - 1u) / f32(HEARTH_SEATS);
    if (is_prop && ii >= 1u + PROP_SIDE * PROP_SIDE) || (is_citizen && slot >= arrayLength(&citizen_rows)) {
        return;
    }
    prop_sites_out[slot * 2u] = vec4<f32>(0.0);
    prop_sites_out[slot * 2u + 1u] = vec4<f32>(-1.0, 0.0, 0.0, 0.0);

    // Where to read the ground.
    var at: array<vec2<f32>, 5>;
    var reads = 0u;
    let step_m = max(ground_band(), 1.0);
    var r2 = 0.0;
    var r3 = 0.0;
    var kept = 0u;
    var key = vec4<i32>(0);
    let on_bridge = is_citizen && citizen_rows[min(slot, arrayLength(&citizen_rows) - 1u)].gait.w > 1.5;
    let is_wagon = is_citizen && (citizen_rows[min(slot, arrayLength(&citizen_rows) - 1u)].who.y >> 8u) == DRESS_WAGON;
    if is_citizen && !on_bridge {
        let c = citizen_rows[slot];
        if c.gait.w > 0.5 {
            prop_sites_out[slot * 2u] = vec4<f32>(c.pos_yaw.y, 0.0, 0.0, 0.0);
            return;
        }
        at[0] = c.pos_yaw.xz + u.origin.xz;
        reads = 1u;
        if is_wagon {
            // Under each axle.
            let to = vec2<f32>(cos(c.pos_yaw.w), sin(c.pos_yaw.w)) * WAGON_AXLE * c.gait.z;
            at[1] = at[0] - to;
            at[0] += to;
            reads = 2u;
        }
    } else if is_house || on_bridge {
        // The four corners.
        var c: vec2<f32>;
        var yaw: f32;
        var size: vec2<f32>;
        if on_bridge {
            let r = citizen_rows[slot];
            c = r.deck.xy;
            yaw = r.deck.z;
            size = vec2<f32>(r.deck.w, r.deck_size.x);
        } else {
            let h = house_rows[house];
            c = h.pos_yaw.xy;
            yaw = h.pos_yaw.z;
            size = vec2<f32>(h.pos_yaw.w, h.dims.x);
        }
        let along = vec2<f32>(cos(yaw), sin(yaw));
        let hx = along * size.x * 0.5;
        let hz = vec2<f32>(-along.y, along.x) * size.y * 0.5;
        c += u.origin.xz;
        at[0] = c + hx + hz;
        at[1] = c + hx - hz;
        at[2] = c - hx + hz;
        at[3] = c - hx - hz;
        reads = 4u;
    } else if is_hearth {
        if u.hearth.w < 0.5 || u.sun.w > 2600.0 {
            return;
        }
        at[0] = u.hearth.xz + u.origin.xz;
        if ii > 0u {
            at[0] += vec2<f32>(cos(seat_round * 6.2831853), sin(seat_round * 6.2831853)) * (HEARTH_SEAT_M - 0.25); // (they sit on its middle, leaning in)
        }
        reads = 1u;
    } else {
        let ix = i32((ii - 1u) % PROP_SIDE) - i32(PROP_SIDE / 2u);
        let iz = i32((ii - 1u) / PROP_SIDE) - i32(PROP_SIDE / 2u);
        let anchor = vec2<i32>(floor((u.origin.xz + u.focus.xz) / PROP_SPACING_M));
        let gx = anchor.x + ix;
        let gz = anchor.y + iz;
        let r0 = prop_hash(gx, gz, 11u);
        let r1 = prop_hash(gx, gz, 23u);
        r2 = prop_hash(gx, gz, 37u);
        r3 = prop_hash(gx, gz, 53u);
        // The layer hands over to bare ground as the view widens, each prop at its own moment,
        // before the lattice's edge (860 m from the focus) can come into view.
        let share = 1.0 - smoothstep(330.0, 560.0, u.sun.w);
        if r0 * 0.999 >= share {
            return;
        }
        let xz = (vec2<f32>(f32(gx), f32(gz)) + 0.5 + (vec2<f32>(r0, r1) - 0.5) * 0.9) * PROP_SPACING_M;
        // Most sites end here, before the ground is evaluated.
        if !in_tile(xz) || r2 >= PLANT_MOST {
            return;
        }
        at[0] = xz;
        at[1] = xz + vec2<f32>(max(step_m, 2.0), 0.0);
        at[2] = xz + vec2<f32>(0.0, max(step_m, 2.0));
        let side = i32(PROP_SIDE);
        kept = u32((((gz % side) + side) % side) * side + ((gx % side) + side) % side);
        key = vec4<i32>(gx, gz, (1000 + ground_band_step()) * 4096 + 1000 + river_zoom_step(), 0);
        if any(prop_ground[kept].key != key) {
            reads = 3u; // the neighbours give the slope
        }
    }

    var g: array<vec4<f32>, 5>;
    for (var k = 0u; k < reads; k++) {
        g[k] = sample_tile(at[k]);
    }
    // A landing stage stands over the water, not on its bed.
    var on_jetty = false;
    if on_bridge {
        on_jetty = citizen_rows[slot].deck_size.z > 0.5;
    } else if is_house {
        let r = house_rows[house];
        on_jetty = is_jetty(house_style(HouseF(r.pos_yaw, r.dims, r.seed)));
    }
    if on_jetty {
        for (var k = 0u; k < 4u; k++) {
            if tile_wet(g[k]) {
                g[k].r = max(g[k].r, g[k].g);
            }
        }
    }

    if on_bridge {
        // The deck stands on the banks as the bridge does (`house_frame`, `bridge_top`).
        let r = citizen_rows[slot];
        let x = dot(r.pos_yaw.xz - r.deck.xy, vec2<f32>(cos(r.deck.z), sin(r.deck.z)));
        let ahead = g[0].r + g[1].r;
        let behind = g[2].r + g[3].r;
        let deck = (ahead + behind) * 0.25 + (ahead - behind) * 0.5 / max(r.deck.w, 0.1) * x;
        let e = x / (r.deck.w * 0.5);
        let over = select(0.15 + r.deck_size.y * (1.0 - e * e), jetty_top(x, r.deck.w, r.deck_size.y), on_jetty);
        let climb = (ahead - behind) * 0.5 / max(r.deck.w, 0.1) - r.deck_size.y * 4.0 * e / max(r.deck.w, 0.1);
        prop_sites_out[slot * 2u] = vec4<f32>(deck + over, climb * cos(r.pos_yaw.w - r.deck.z), 0.0, 0.0);
        return;
    }
    if is_wagon {
        let rise = (g[0].r - g[1].r) * 0.5 / (WAGON_AXLE * citizen_rows[slot].gait.z);
        prop_sites_out[slot * 2u] = vec4<f32>((g[0].r + g[1].r) * 0.5, clamp(rise, -0.6, 0.6), 0.0, 0.0);
        return;
    }
    if is_citizen {
        prop_sites_out[slot * 2u] = vec4<f32>(g[0].r, 0.0, 0.0, 0.0);
        return;
    }
    if is_house {
        // Floor level: the mean of the corners, so the house sits into the slope.
        let ahead = g[0].r + g[1].r;
        let behind = g[2].r + g[3].r;
        let rise = clamp((ahead - behind) * 0.5 / max(house_rows[house].pos_yaw.w, 0.1), -3.9, 3.9);
        prop_sites_out[slot * 2u] = vec4<f32>((ahead + behind) * 0.25, rise, 0.0, 0.0);
        return;
    }
    if is_hearth {
        let local = at[0] - u.origin.xz;
        prop_sites_out[slot * 2u] = vec4<f32>(local.x, g[0].r, local.y, 1.6 * PROP_SCALE);
        prop_sites_out[slot * 2u + 1u] = vec4<f32>(f32(PROP_HEARTH), 0.5, f32(MAT_ROCK), 0.0);
        if ii > 0u {
            prop_sites_out[slot * 2u + 1u] = vec4<f32>(f32(PROP_SEAT), seat_round, f32(MAT_BARK), 0.0);
        }
        return;
    }
    if reads > 0u {
        let slope = length(vec2<f32>(g[1].r - g[0].r, g[2].r - g[0].r)) / max(step_m, 2.0);
        prop_ground[kept] = PropGround(key, g[0], vec4<f32>(slope, 0.0, 0.0, 0.0));
    }
    let tile = prop_ground[kept].tile;
    let bed = tile.r;
    let water = tile.g;
    var here: PlantSite;
    here.habitat = habitat_at(at[0], u.eye.w);
    here.clump = cv_noise(at[0] / 19.0, 341u) * 0.65 + cv_noise(at[0] / 7.0, 342u) * 0.35;
    here.wet = tile_wet(tile);
    here.depth = max(water - bed, 0.0);
    here.bank = tile.b;
    here.moist = tile.a;
    here.above_sea = bed - u.world.w;
    here.slope = prop_ground[kept].more.x;
    let plant = plant_at(here, r2, r3);
    let size = plant.size * PROP_SCALE;
    // Under half a dab a prop would only flicker.
    if plant.kind == PROP_NONE || size < u.eye.w * 0.5 {
        return;
    }
    // Nor does anything grow wild on paving, under a bridge, in a plot or on a path.
    let local = at[0] - u.origin.xz;
    if clearing(local, 1.0, 4.5) > r3 * 0.99 || on_railway(at[0], 2.0) {
        return;
    }
    prop_sites_out[slot * 2u] = vec4<f32>(local.x, select(bed, max(bed, water), here.wet), local.y, size);
    prop_sites_out[slot * 2u + 1u] = vec4<f32>(f32(plant.kind), r3, f32(plant.mat), 0.0);
}

// Floor height (local m) of house `ii`, and the ground's rise along it (m per m).
fn house_ground(ii: u32) -> vec2<f32> {
    return prop_sites[(MAX_CITIZENS + ii) * 2u].xy;
}

fn stored_site(ii: u32) -> Site {
    let slot = MAX_CITIZENS + max(u32(fu.view.w), 1u) + ii;
    let a = prop_sites[slot * 2u];
    let b = prop_sites[slot * 2u + 1u];
    var s: Site;
    s.ok = b.x >= 0.0;
    s.kind = u32(max(b.x, 0.0));
    s.base = a.xyz;
    s.size = a.w;
    s.seed = b.y;
    s.mat = u32(b.z);
    return s;
}

// The site rides to the fragment, so the ground is evaluated once per prop corner.
struct PropV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) base_size: vec4<f32>,
    @location(1) @interpolate(flat) kind_seed: vec3<f32>,
}

fn site_of(i: PropV) -> Site {
    var s: Site;
    s.ok = true;
    s.base = i.base_size.xyz;
    s.size = i.base_size.w;
    s.kind = u32(i.kind_seed.x);
    s.seed = i.kind_seed.y;
    s.mat = u32(i.kind_seed.z);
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
    o.kind_seed = vec3<f32>(f32(s.kind), s.seed, f32(s.mat));
    if s.kind == PROP_HEARTH {
        // Room for its flames and smoke.
        let lo = s.base - vec3<f32>(3.4, 0.6, 3.4);
        o.clip = screen_box(vp, lo, s.base + vec3<f32>(3.4, 9.0, 3.4), vi % 6u, size);
        return o;
    }
    let e = s.size * 0.75;
    o.clip = screen_box(vp, s.base - vec3<f32>(e, s.size * 0.3, e), s.base + vec3<f32>(e, s.size * 1.6, e), vi % 6u, size);
    return o;
}

@vertex
fn vs_prop(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PropV {
    var o = prop_vertex(vi, ii, u.view_proj, fu.size.xy);
    o.clip = to_atlas(o.clip, site_of(o).base);
    return o;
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
    let prims = select(PROP_PRIMS, HEARTH_PRIMS, s.kind == PROP_HEARTH);
    for (var k = 0u; k < prims; k++) {
        let p = prop_prim(s, k);
        if p.r <= 0.0 || (shadow && p.mat == MAT_EMBER) {
            continue;
        }
        let h = hit_part(ro - p.c, rd, p.kind, p.r, p.ry, p.axis);
        if h.ok && h.t < best.t {
            best.t = h.t;
            best.n = h.n;
            best.prim = p;
            best.ok = true;
        }
    }
    return best;
}

struct FireSeen {
    shade: i32, // of the ember ramp; -1: nothing
    smoke: f32, // tone of the smoke; < -9: none
    p: vec3<f32>,
}

// The fire along a ray, as far as `most` (where something solid is met).
fn see_fire(s: Site, ro: vec3<f32>, rd: vec3<f32>, most: f32) -> FireSeen {
    var o = FireSeen(-1, -10.0, s.base);
    let heat = u.weather_ground.w;
    let t = fire_clock();
    // Sparks first: they are single dabs, over everything.
    for (var k = 0u; k < FIRE_SPARKS; k++) {
        let sp = spark_at(k, t, heat);
        let v = s.base + sp.xyz - ro;
        let along = dot(v, rd);
        if sp.w < 0.95 && along < most && length(v - rd * along) < 0.56 * fu.view.y {
            o.shade = select(3, 5, sp.w < 0.4);
            o.p = s.base + sp.xyz;
            return o;
        }
    }
    let span = ray_box(ro, rd, s.base + vec3<f32>(-3.2, 0.0, -3.2), s.base + vec3<f32>(3.2, 8.8, 3.2));
    let end = min(span.y, most);
    const STEPS: i32 = 40;
    let dt = (end - span.x) / f32(STEPS);
    if dt <= 0.0 {
        return o;
    }
    var sum = 0.0;
    var murk = 0.0;
    for (var k = 0; k < STEPS; k++) {
        let p = ro + rd * (span.x + (f32(k) + 0.5) * dt);
        let q = p - s.base;
        let f = flame_at(q, t, heat) * dt;
        if f > 0.0 && sum == 0.0 {
            o.p = p;
        }
        sum += f;
        if murk == 0.0 || sum == 0.0 {
            let m = fire_smoke_at(q, t, heat) * dt;
            if m > 0.0 && murk == 0.0 && sum == 0.0 {
                o.p = p;
            }
            murk += m;
        }
    }
    o.shade = flame_shade(sum);
    if o.shade < 0 && murk > 0.16 {
        // Smoke has no half-tones either: thin smoke is a scatter of dabs.
        let c = vec2<i32>(floor(vec2<f32>(dot(o.p, u.cam_right.xyz), dot(o.p, u.cam_up.xyz)) / fu.view.y));
        if f32((c.x + c.y) & 1) * 0.35 + 0.16 < murk {
            o.smoke = -0.3 - 0.9 * clamp(murk, 0.0, 1.0);
        }
    }
    return o;
}

@fragment
fn fs_prop(i: PropV) -> GOut {
    return prop_dab(i);
}

@fragment
fn fs_prop_atlas(i: PropV) -> AtlasOut {
    return atlas_out(prop_dab(i));
}

fn prop_dab(i: PropV) -> GOut {
    let s = site_of(i);
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, s.base), fu.size.xy);
    let h = hit_prop(s, ray[0], ray[1], false);
    if s.kind == PROP_HEARTH {
        // Flames wrap round the logs: what burns just behind one also licks over it.
        let wrap = select(0.0, 0.22, h.ok && h.prim.mat == MAT_BARK);
        let fire = see_fire(s, ray[0], ray[1], h.t + wrap);
        if fire.shade >= 0 || fire.smoke > -9.0 {
            var f: GOut;
            f.albedo = gbuf(MAT_EMBER, f32(fire.shade) - 3.0, 0.0);
            f.albedo.b = 1.0;
            if fire.shade < 0 {
                f.albedo = gbuf(MAT_SMOKE, fire.smoke, 0.0);
            }
            f.normal = vec4<f32>(0.5, 1.0, 0.5, 0.50);
            let clip = u.view_proj * vec4<f32>(fire.p, 1.0);
            f.depth = clamp(clip.z / clip.w, 0.0, 1.0);
            f.dab = thing_dab(fire.p, i.clip.xy, f.depth);
            return f;
        }
    }
    if !h.ok {
        discard;
    }
    let p = ray[0] + ray[1] * h.t;
    let skin = prop_skin(s, h.prim, h.n, p, dot(h.n, -ray[1]), u.eye.w);
    if skin.gap {
        discard;
    }
    var o: GOut;
    // A little shade where a solid meets the ground.
    let low = select(clamp(1.0 - (p.y - s.base.y) / max(s.size * 0.25, 0.1), 0.0, 1.0), 0.0, s.kind == PROP_HEARTH || s.kind == PROP_SEAT);
    o.albedo = gbuf(skin.mat, skin.tone - low * 1.6, 0.0);
    o.normal = vec4<f32>(skin.n * 0.5 + 0.5, 0.92);
    if s.kind == PROP_HEARTH && h.prim.mat != MAT_ROCK {
        // Coals and logs are one burning heap: glowing lumps (unlit), and char between them.
        let glow = coal_shade(p - s.base, fire_clock(), u.weather_ground.w, h.prim.mat == MAT_BARK);
        o.albedo = gbuf(MAT_BARK, -1.6, 0.0);
        o.normal.w = 0.88; // no outline
        if glow >= 0 {
            o.albedo = gbuf(MAT_EMBER, f32(glow) - 3.0, 0.0);
            o.albedo.b = 1.0;
        }
    }
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = thing_dab(p, i.clip.xy, o.depth);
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
fn vs_smoke(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32, h: HouseF) -> SmokeV {
    var o: SmokeV;
    let k = vi / 6u;
    // Not every hearth is lit at once.
    if !house_style(h).chimney || house_style(h).undone > 0.0 || house_style(h).ruin > 0.12 || house_rnd(h, 8u) < 0.4 {
        o.clip = NO_CLIP;
        return o;
    }
    let f = house_frame(h, house_ground(ii));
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
    o.clip = to_atlas(screen_box(u.view_proj, c - vec3<f32>(r), c + vec3<f32>(r), vi % 6u, fu.size.xy), c);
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
    o.dab = thing_dab(p, i.clip.xy, o.depth);
    return o;
}
