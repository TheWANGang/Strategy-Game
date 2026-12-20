// World-fixed, Töpfer-generalized 2/2.5D micro-props & settlement campfire hearth (ADR 0029).
// Outputs DEMODULATED G-buffer (`g_albedo` + `g_normal`, `surf_class = 0.92` for selective outlines;
// `albedo.a = 0.95` for glowing hearth embers picked up by the 2.5D Radiance Cascade pass).
//
// Fixed canonical world spacing (`12.0 m` stepped hierarchically by 1 or 2) eliminates zoom swimming!

const NO_WATER: f32 = -1.0e5;

// Material ids: row + 1 in assets/palettes/materials.gpl (see palette.rs).
const MAT_ROCK: u32 = 5u;
const MAT_LUSH: u32 = 7u;
const MAT_MARSH: u32 = 8u;
const MAT_EMBER: u32 = 18u;

fn gbuf(id: u32, tone: f32, ao: f32) -> vec4<f32> {
    return vec4<f32>(f32(id) / 255.0, clamp(0.5 + tone * 0.125, 0.0, 1.0), 0.0, clamp(ao, 0.0, 0.45));
}

struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: floating origin, w: grid_res
    tile_rect: vec4<f32>, // xy: tile min corner (m), zw: tile span (m)
    focus: vec4<f32>,     // xyz: focus local, w: time (s)
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir, w: art_px_m
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>, // xyz: camera right
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
    hearth: vec4<f32>,    // xyz: nearest settlement hearth (local), w: active
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;
@group(0) @binding(2) var tile_samp: sampler;

struct POut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) albedo: vec3<f32>, // x: material id, y: tone
    @location(2) @interpolate(flat) kind: f32, // 0 = boulder/cobble, 1 = reed, 2 = shrub, 3 = hearth fire
    @location(3) @interpolate(flat) seed: f32,
    @location(4) local: vec3<f32>, // the card point (local m)
}

struct GOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) dab: vec4<f32>, // the dab's centre (local m), w = 1
}

// Screen pixels per art pixel: the side of a dab (ART_SCALE in mod.rs).
const ART_PX: f32 = 3.0;

fn hash_u(x: u32) -> u32 {
    var h = x * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    return (h >> 22u) ^ h;
}

fn rnd(a: u32, b: u32, c: u32) -> f32 {
    return f32(hash_u(a ^ hash_u(b ^ hash_u(c))) & 0xffffffu) / 16777216.0;
}

fn sample_tile(world_xz: vec2<f32>) -> vec4<f32> {
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fc = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fc));
    let t = fc - vec2<f32>(i0);
    let a = textureLoad(tile_tex, clamp(i0, vec2<i32>(0), vec2<i32>(max_i)), 0);
    let b = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 0), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let c = textureLoad(tile_tex, clamp(i0 + vec2<i32>(0, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let d = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let elev = mix(mix(a.r, b.r, t.x), mix(c.r, d.r, t.x), t.y);
    let bdist = mix(mix(a.b, b.b, t.x), mix(c.b, d.b, t.x), t.y);
    let moist = mix(mix(a.a, b.a, t.x), mix(c.a, d.a, t.x), t.y);
    let nearest = select(select(a.g, b.g, t.x > 0.5), select(c.g, d.g, t.x > 0.5), t.y > 0.5);
    return vec4<f32>(elev, nearest, bdist, moist);
}

fn card_corner(k: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    return c[k];
}

@vertex
fn vs_prop(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> POut {
    var o: POut;
    let c = card_corner(vi % 6u);

    // Instance 0: warm settlement campfire / hearth beacon when within the active tile!
    if ii == 0u {
        if u.hearth.w < 0.5 || u.sun.w > 2600.0 {
            o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return o;
        }
        let h_world = u.hearth.xz + u.origin.xz;
        let hs = sample_tile(h_world);
        let base_y = max(hs.r, select(hs.r, hs.g, hs.g > NO_WATER * 0.5));
        let scale_f = clamp(u.eye.w * 2.2, 3.2, 9.0);
        let pos = vec3<f32>(u.hearth.x, base_y, u.hearth.z)
            + u.cam_right.xyz * (c.x * scale_f)
            + vec3<f32>(0.0, c.y * scale_f * 1.35, 0.0);
        o.uv = c;
        o.albedo = vec3<f32>(f32(MAT_EMBER), 0.0, 0.0);
        o.kind = 3.0;
        o.seed = 0.5;
        o.local = pos;
        o.clip = u.view_proj * vec4<f32>(pos, 1.0);
        return o;
    }

    // World-fixed lattice (12 m spacing), every site at its true size at every zoom. Keep
    // `side` in step with PROP_SIDE in mod.rs.
    let side = 192u;
    let ix = i32((ii - 1u) % side) - i32(side / 2u);
    let iz = i32((ii - 1u) / side) - i32(side / 2u);
    let step_mult = 1;
    let base_spacing = 12.0;
    let focus_world = u.origin.xz + u.focus.xz;
    let anchor_cell = vec2<i32>(floor(focus_world / (base_spacing * f32(step_mult)))) * step_mult;
    let gx = anchor_cell.x + ix * step_mult;
    let gz = anchor_cell.y + iz * step_mult;

    let r0 = rnd(bitcast<u32>(gx), bitcast<u32>(gz), 11u);
    let r1 = rnd(bitcast<u32>(gx), bitcast<u32>(gz), 23u);
    let r2 = rnd(bitcast<u32>(gx), bitcast<u32>(gz), 37u);
    let r3 = rnd(bitcast<u32>(gx), bitcast<u32>(gz), 53u);

    // Zooming out, props hand over as a layer (per prop, by a random threshold) before the
    // lattice's edge (96 sites = 1.15 km from the focus) could come into view, instead of
    // thinning and growing with zoom.
    let share = 1.0 - smoothstep(450.0, 700.0, u.sun.w);
    if r0 * 0.999 >= share {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let world_xz = vec2<f32>(
        (f32(gx) + 0.5 + (r0 - 0.5) * 0.82) * base_spacing,
        (f32(gz) + 0.5 + (r1 - 0.5) * 0.82) * base_spacing,
    );
    let tile_max = u.tile_rect.xy + u.tile_rect.zw;
    if any(world_xz < u.tile_rect.xy) || any(world_xz > tile_max) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let s = sample_tile(world_xz);
    let bed = s.r;
    let water = s.g;
    let bank_dist = s.b;
    let moist = s.a;
    let depth = max(water - bed, 0.0);
    let is_water = water > NO_WATER * 0.5 && water >= bed - 0.1;

    // 4-tap concavity check so boulders cluster naturally on rocky crags & river fords!
    let step_m = max(u.tile_rect.z / max(u.world.x, 1.0), 1.0);
    let s_e = sample_tile(world_xz + vec2<f32>(step_m, 0.0));
    let s_w = sample_tile(world_xz - vec2<f32>(step_m, 0.0));
    let s_n = sample_tile(world_xz + vec2<f32>(0.0, step_m));
    let s_s = sample_tile(world_xz - vec2<f32>(0.0, step_m));
    let concav = clamp((s_e.r + s_w.r + s_n.r + s_s.r - 4.0 * bed) / max(step_m * 0.35, 1.0), -1.0, 1.0);

    var kind = -1.0;
    var w = 0.0;
    var h = 0.0;
    var albedo = vec3<f32>(f32(MAT_ROCK), 0.0, 0.0);
    let unit_m = base_spacing;

    if is_water && bank_dist < 8.0 && depth < 0.90 && r2 > 0.52 {
        // Stepping-stone ford cobble emerging slightly in shallow wading riffles!
        kind = 0.0;
        w = unit_m * (0.28 + r3 * 0.22);
        h = w * 0.58;
        albedo = vec3<f32>(f32(MAT_ROCK), r3 - 0.5, 0.0);
    } else if bank_dist > -3.5 && bank_dist < 15.0 && (!is_water || depth < 0.7) && r2 > 0.58 {
        kind = 1.0; // river sedge / reed cluster
        w = unit_m * (0.36 + r3 * 0.24);
        h = unit_m * (0.64 + r3 * 0.36);
        albedo = vec3<f32>(f32(MAT_MARSH), r3 - 0.2, 0.0);
    } else if !is_water && ((concav < -0.10 && r2 > 0.74) || (bed < 18.0 && r2 > 0.86) || (bank_dist < 26.0 && r2 > 0.83) || (moist < 0.38 && r2 > 0.90)) {
        kind = 0.0; // crag outcrop boulder / coastal stone / river cobble
        w = unit_m * (0.36 + r3 * 0.40);
        h = w * (0.62 + r3 * 0.35);
        albedo = vec3<f32>(f32(MAT_ROCK), r3 - 0.5, 0.0);
    } else if !is_water && bed >= 16.0 && bed < 1450.0 && moist > 0.40 && r2 > 0.82 {
        kind = 2.0; // meadow / glade scrub bush
        w = unit_m * (0.50 + r3 * 0.34);
        h = w * (0.64 + r3 * 0.24);
        albedo = vec3<f32>(f32(MAT_LUSH), r3 - 0.5, 0.0);
    }

    if kind < 0.0 || w < u.eye.w * 0.45 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let local_xz = world_xz - u.origin.xz;
    let base_y = select(bed, max(bed, water) - 0.25, is_water);
    let pos = vec3<f32>(local_xz.x, base_y, local_xz.y)
        + u.cam_right.xyz * (c.x * w)
        + vec3<f32>(0.0, c.y * h, 0.0);

    o.uv = c;
    o.albedo = albedo;
    o.kind = kind;
    o.seed = r0 + r1;
    o.local = pos;
    o.clip = u.view_proj * vec4<f32>(pos, 1.0);
    return o;
}

@fragment
fn fs_prop(i: POut) -> GOut {
    // Drawn as dabs: a grid of art-pixel squares anchored at the card's foot (uv 0), each
    // the card as it is at the dab's centre.
    let duv = vec2<f32>(dpdx(i.uv.x), dpdy(i.uv.y));
    let dlx = dpdx(i.local);
    let dly = dpdy(i.local);
    let a = round(i.clip.xy - i.uv / duv);
    let to_c = a + (floor((i.clip.xy - a) / ART_PX) + 0.5) * ART_PX - i.clip.xy;
    let uv = i.uv + to_c * duv;
    let x = abs(uv.x);
    let y = uv.y;
    var out: GOut;
    out.dab = vec4<f32>(i.local + dlx * to_c.x + dly * to_c.y, 1.0);

    if i.kind > 2.5 {
        // Settlement campfire: dark stone ring at base + glowing golden-amber flame core (`albedo.a = 0.95`).
        if y < 0.24 {
            if x > 0.88 { discard; }
            let stone_n = normalize(vec3<f32>(uv.x * 0.5, 0.6, 0.5));
            out.albedo = gbuf(MAT_ROCK, -1.0, 0.15);
            out.normal = vec4<f32>(stone_n * 0.5 + 0.5, 0.92);
            return out;
        }
        let fy = (y - 0.20) / 0.80;
        let flame_w = (1.0 - fy) * 0.62 + 0.08 * sin(fy * 9.0);
        if x > flame_w { discard; }
        // Emissive ember: hotter (lighter shade) toward the core.
        let heat = 1.0 - x / max(flame_w, 0.05);
        out.albedo = vec4<f32>(f32(MAT_EMBER) / 255.0, 0.5 + (heat * 2.0 - 1.0) * 0.25, 1.0, 0.0);
        out.normal = vec4<f32>(0.5, 1.0, 0.5, 0.92);
        return out;
    }

    if i.kind < 0.5 {
        let r = length(vec2<f32>(x, (y - 0.42) * 1.15));
        if r > 0.82 - 0.10 * sin(uv.x * 5.0 + i.seed * 6.0) { discard; }
    } else if i.kind < 1.5 {
        let blade = sin((uv.x + (i.seed - 1.0) * 0.15) * 10.5) * 0.5 + 0.5;
        let tip = 1.0 - x * 0.55;
        if y > tip || blade < 0.48 * y + 0.18 { discard; }
    } else {
        let r = length(vec2<f32>(x, (y - 0.36) * 1.25));
        let lump = 0.72 + 0.24 * sin(uv.x * 4.5 + i.seed * 7.0) * cos(y * 5.0 + i.seed * 5.0);
        if r > lump { discard; }
    }

    let n = normalize(vec3<f32>(uv.x * 0.45, 0.42 + y * 0.58, 0.35));
    let base_ao = (1.0 - smoothstep(0.0, 0.35, y)) * 0.20;
    out.albedo = gbuf(u32(i.albedo.x), i.albedo.y, base_ao);
    out.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    return out;
}
