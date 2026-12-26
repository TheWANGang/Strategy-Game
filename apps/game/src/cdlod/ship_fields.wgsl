// Ships as fields, traced per dab like the trains (rail_fields.wgsl). Part of the FOREST module
// (shaders.rs). A ship is several instances (ships.rs `ShipInst`), one to a part, so a pixel
// tests only the parts whose boxes cover it. What each looks like is art/ships.wgsl; fishing
// boats (boats.rs, art/boats.wgsl) are drawn by the same means.

// Keep in step with `ShipInst` in ships.rs.
struct ShipF {
    @location(5) pos_yaw: vec4<f32>, // the ship: amidships at the waterline (local m), heading
    @location(6) sway: vec4<f32>,    // rise per metre forward, per metre to starboard; drawn size; track's curvature (1/m, + = to starboard)
    @location(7) place: vec4<f32>,   // the part in the ship's frame (true m), and its heading there
    @location(8) anchor: vec4<f32>,  // dab grid anchor, speed (m/s, true)
    // Kind, variant (wake: metres run, f32 bits), seed, number. A boat's wake has its sail in `place`:
    // how far it is hoisted (y), its heading (w).
    @location(9) look: vec4<u32>,
}

struct ShipV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) pos_yaw: vec4<f32>,
    @location(1) @interpolate(flat) sway: vec4<f32>,
    @location(2) @interpolate(flat) place: vec4<f32>,
    @location(3) @interpolate(flat) anchor: vec4<f32>,
    @location(4) @interpolate(flat) look: vec4<u32>,
}

fn ship_of(i: ShipV) -> ShipF {
    return ShipF(i.pos_yaw, i.sway, i.place, i.anchor, i.look);
}

// Turns by -a and a about the upright, for the convention x along (cos a, sin a).
fn turn_in(v: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(v.x * c + v.z * s, v.y, v.z * c - v.x * s);
}
fn turn_out(v: vec3<f32>, a: f32) -> vec3<f32> {
    return turn_in(v, -a);
}

// A direction from the world into the ship's frame (true m), and on into the part's.
fn ship_dir(v: vec3<f32>, s: ShipF) -> vec3<f32> {
    let q = turn_in(v, s.pos_yaw.w) / s.sway.z;
    return vec3<f32>(q.x, q.y - s.sway.x * q.x - s.sway.y * q.z, q.z);
}
fn part_point(p: vec3<f32>, s: ShipF) -> vec3<f32> {
    return turn_in(ship_dir(p - s.pos_yaw.xyz, s) - s.place.xyz, s.place.w) / part_size(s.look.x);
}
fn part_world(q: vec3<f32>, s: ShipF) -> vec3<f32> {
    let h = turn_out(q * part_size(s.look.x), s.place.w) + s.place.xyz;
    return s.pos_yaw.xyz + turn_out(vec3<f32>(h.x, h.y + s.sway.x * h.x + s.sway.y * h.z, h.z) * s.sway.z, s.pos_yaw.w);
}

// An art pixel in the part's own metres.
fn part_px(s: ShipF) -> f32 {
    return u.eye.w / (s.sway.z * part_size(s.look.x));
}

fn is_wake(kind: u32) -> bool {
    return kind == SHIP_WAKE || kind == BOAT_WAKE;
}

const WAKE_LONG_M: f32 = 1300.0;

fn wake_box(s: ShipF) -> ShipBox {
    if s.look.x == BOAT_WAKE {
        let off = 0.5 * s.sway.w * s.sway.z * BOAT_WAKE_LONG * BOAT_WAKE_LONG;
        return ShipBox(vec3<f32>(-BOAT_WAKE_LONG, 0.0, -BOAT_WAKE_WIDE + min(off, 0.0)), vec3<f32>(12.0, 0.0, BOAT_WAKE_WIDE + max(off, 0.0)));
    }
    let reach = WAKE_LONG_M * 0.36 + 20.0;
    let bend = 0.5 * s.sway.w * s.sway.z * WAKE_LONG_M * WAKE_LONG_M;
    return ShipBox(vec3<f32>(-WAKE_LONG_M, 0.0, -reach + min(bend, 0.0)), vec3<f32>(170.0, 0.0, reach + max(bend, 0.0)));
}

fn solid_box(s: ShipF) -> ShipBox {
    if s.look.x >= BOAT_HULL {
        return boat_box(s.look.x, s.look.y, part_px(s));
    }
    return ship_box(s.look.x, part_px(s));
}

fn solid_sdf(q: vec3<f32>, kind: u32, variant: u32, px: f32) -> vec2<f32> {
    if kind >= BOAT_HULL {
        return boat_sdf(q, kind, variant, px);
    }
    return ship_sdf(q, kind, variant, px);
}

fn ship_vertex(vi: u32, s: ShipF, vp: mat4x4<f32>, size: vec2<f32>, shadow: bool) -> ShipV {
    var o: ShipV;
    o.pos_yaw = s.pos_yaw;
    o.sway = s.sway;
    o.place = s.place;
    o.anchor = s.anchor;
    o.look = s.look;
    let wake = is_wake(s.look.x);
    if shadow && wake {
        o.clip = NO_CLIP;
        return o;
    }
    var b = solid_box(s);
    if wake {
        b = wake_box(s);
    }
    // The screen box of the turned box's corners: closer than one squared to the world.
    var mn = vec3<f32>(1e9);
    var mx = vec3<f32>(-1e9);
    for (var i = 0u; i < 8u; i++) {
        let q = select(b.lo, b.hi, vec3<bool>((i & 1u) != 0u, (i & 2u) != 0u, (i & 4u) != 0u));
        let c = vp * vec4<f32>(part_world(q, s), 1.0);
        mn = min(mn, c.xyz / c.w);
        mx = max(mx, c.xyz / c.w);
    }
    let pad = 2.0 * (dab_px() + 1.0) / size;
    mn = vec3<f32>(mn.xy - pad, mn.z);
    mx = vec3<f32>(mx.xy + pad, mx.z);
    if any(mx.xy < vec2<f32>(-1.0)) || any(mn.xy > vec2<f32>(1.0)) || mx.z < 0.0 || mn.z > 1.0 {
        o.clip = NO_CLIP;
        return o;
    }
    o.clip = vec4<f32>(mix(mn.xy, mx.xy, box_corner(vi % 6u)), clamp(mn.z, 0.0, 1.0), 1.0);
    return o;
}

@vertex
fn vs_ship(@builtin(vertex_index) vi: u32, s: ShipF) -> ShipV {
    var o = ship_vertex(vi, s, u.view_proj, fu.size.xy, false);
    o.clip = to_atlas(o.clip, s.anchor.xyz);
    return o;
}

@vertex
fn vs_ship_shadow(@builtin(vertex_index) vi: u32, s: ShipF) -> ShipV {
    return ship_vertex(vi, s, u.sun_view_proj, fu.size.zw, true);
}

// Distance along the ray to the part, or -1.
fn trace_ship(ro: vec3<f32>, rd: vec3<f32>, s: ShipF) -> f32 {
    let px = part_px(s);
    let eps = clamp(0.1 * px, 0.02, 0.5);
    let o = part_point(ro, s);
    let d = turn_in(ship_dir(rd, s), s.place.w) / part_size(s.look.x);
    let b = solid_box(s);
    let span = ray_box(o, d, b.lo, b.hi);
    if span.y < max(span.x, 0.0) {
        return -1.0;
    }
    let per_m = 1.0 / length(d);
    var t = max(span.x, 0.0);
    for (var i = 0; i < 72; i++) {
        let h = solid_sdf(o + d * t, s.look.x, s.look.y, px).x;
        if h < eps {
            return t;
        }
        t += h * per_m;
        if t > span.y {
            return -1.0;
        }
    }
    return -1.0;
}

fn ship_depth(p: vec3<f32>) -> f32 {
    // The sea is drawn in dabs a pixel or two proud of its true height.
    let clip = u.view_proj * vec4<f32>(p + u.eye.xyz * 1.5 * u.eye.w, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}

// The wake: a patch of the sea's surface, let through wherever the water is undisturbed. It is
// drawn unlit, so the ship's shadow on it is worked out here, as the sea about it has it from the
// shadow map (ground_light.wgsl).
fn wake_hit(ray: array<vec3<f32>, 2>, s: ShipF, at: vec2<f32>) -> GOut {
    let p = ray[0] + ray[1] * ((s.pos_yaw.y - ray[0].y) / ray[1].y);
    let size = s.sway.z;
    let px = u.eye.w / size;
    let q = turn_in(p - s.pos_yaw.xyz, s.pos_yaw.w) / size;
    // Along and off the track, which is an arc.
    var along = vec2<f32>(q.x, q.z);
    let k = s.sway.w * size;
    if abs(k) > 1e-6 {
        let r = 1.0 / k;
        let c = vec2<f32>(q.x, (r - q.z) * sign(r));
        along = vec2<f32>(abs(r) * atan2(c.x, c.y), (abs(r) - length(c)) * sign(r));
    }
    // The hull is straight: beside it, so is the water it pushes.
    let boat = s.look.x == BOAT_WAKE;
    along = mix(q.xz, along, select(smoothstep(120.0, 260.0, abs(q.x)), smoothstep(3.0, 8.0, abs(q.x)), boat));
    let sun = turn_in(u.sun.xyz, s.pos_yaw.w);
    if boat {
        let level = boat_wake(along.x, along.y, bitcast<f32>(s.look.y), s.anchor.w, px);
        let shaded = boat_shades(q.xz, sun) || sail_shades(q.xz, sun, s.place.w, s.place.y);
        // Where the water is undisturbed it stays the sea's, which has its own shade.
        return wake_out(p, at, select(level, max(level - 1.0, 0.0), shaded && level >= 0.0));
    }
    var level = wake_shade(along.x, along.y, bitcast<f32>(s.look.y), s.anchor.w, px);
    let up = q + sun * (DECK_Y - 1.0) / max(sun.y, 0.05);
    let tower = ray_box(q, sun, vec3<f32>(-49.0, DECK_Y, 22.5), vec3<f32>(-17.0, DECK_Y + 28.0, 34.0));
    if deck_plan(up.xz) < 0.0 || tower.y > max(tower.x, 0.0) {
        level = select(level, max(level - 1.0, 0.0), level >= 0.0 && level < 4.5);
    }
    return wake_out(p, at, level);
}

fn wake_out(p: vec3<f32>, at: vec2<f32>, level: f32) -> GOut {
    var o: GOut;
    if level < 0.0 {
        discard;
    }
    o.albedo = gbuf(MAT_WATER, level - 3.0, 0.0);
    o.albedo.b = 1.0; // the band is the shade, as on the rest of the sea
    o.normal = vec4<f32>(0.5, 1.0, 0.5, 0.20);
    o.depth = ship_depth(p);
    o.dab = thing_dab(p, at, o.depth);
    return o;
}

@fragment
fn fs_ship(i: ShipV) -> GOut {
    let s = ship_of(i);
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, s.anchor.xyz), fu.size.xy);
    if is_wake(s.look.x) {
        return wake_hit(ray, s, i.clip.xy);
    }
    let t = trace_ship(ray[0], ray[1], s);
    if t < 0.0 {
        discard;
    }
    let p = ray[0] + ray[1] * t;
    let q = part_point(p, s);
    let px = part_px(s);
    let e = vec2<f32>(1.0, -1.0) * max(0.04, 0.2 * px);
    let k = s.look.x;
    let v = s.look.y;
    let nl = normalize(
        e.xyy * solid_sdf(q + e.xyy, k, v, px).x + e.yyx * solid_sdf(q + e.yyx, k, v, px).x
            + e.yxy * solid_sdf(q + e.yxy, k, v, px).x + e.xxx * solid_sdf(q + e.xxx, k, v, px).x
            + vec3<f32>(0.0, 1e-6, 0.0),
    );
    let part = u32(solid_sdf(q, k, v, px).y);
    var look: Paint;
    if k >= BOAT_HULL {
        look = boat_paint(q, nl, part, k, s.look.z, px);
    } else {
        look = ship_paint(q, nl, part, k, s.look.z, s.look.w, px);
    }
    // Small things are lit broadly from above, or their many faces break up into speckle.
    let small = k != SHIP_HULL && k != SHIP_ISLAND && k != BOAT_SAIL;
    var nw = normalize(turn_out(nl, s.place.w + s.pos_yaw.w) + vec3<f32>(0.0, select(0.0, 0.7, small), 0.0));
    // Sailcloth glows with the sun behind it: its far side is lit through, a little less.
    if k == BOAT_SAIL && part == BT_CLOTH {
        let lit = dot(nw, u.sun.xyz);
        nw = normalize(nw + u.sun.xyz * select(0.25, -1.5 * lit + 0.1, lit < 0.0));
    }
    var o: GOut;
    o.albedo = gbuf(look.mat, look.tone, look.ao);
    o.normal = vec4<f32>(nw * 0.5 + 0.5, 0.92);
    o.depth = ship_depth(p);
    o.dab = thing_dab(p, i.clip.xy, o.depth);
    return o;
}

@fragment
fn fs_ship_shadow(i: ShipV) -> @builtin(frag_depth) f32 {
    let s = ship_of(i);
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let t = trace_ship(ray[0], ray[1], s);
    if t < 0.0 {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(ray[0] + ray[1] * t, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
