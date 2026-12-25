// Railway solids as fields, traced per dab like the houses (house_fields.wgsl). Part of the
// FOREST module (shaders.rs): track, structures and rolling stock (railway.rs `RailInst`).
// What each looks like is art/railway.wgsl.
//
// A piece's frame runs along the line: x along it, y up from rail level, z across. The frame
// bends with the curve and leans with the grade, so neighbouring pieces meet without a joint,
// and `run.w` counts metres along the line, so sleepers and arches carry on across them.

// Keep in step with `RailInst` in railway.rs.
struct RailF {
    @location(5) pos_yaw: vec4<f32>,
    @location(6) run: vec4<f32>,    // length, rise per metre, curvature, distance along
    @location(7) anchor: vec4<f32>, // dab grid anchor, how far down it reaches
    @location(8) look: vec4<u32>,   // kind, variant, seed, arch span (f32 bits)
}

struct RailV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) pos_yaw: vec4<f32>,
    @location(1) @interpolate(flat) run: vec4<f32>,
    @location(2) @interpolate(flat) anchor: vec4<f32>,
    @location(3) @interpolate(flat) look: vec4<u32>,
}

fn rail_of(i: RailV) -> RailF {
    return RailF(i.pos_yaw, i.run, i.anchor, i.look);
}

fn to_rail(p: vec3<f32>, r: RailF) -> vec3<f32> {
    let along = vec2<f32>(cos(r.pos_yaw.w), sin(r.pos_yaw.w));
    let d = p.xz - r.pos_yaw.xz;
    let x = dot(d, along);
    return vec3<f32>(x, p.y - r.pos_yaw.y - r.run.y * x, dot(d, vec2<f32>(-along.y, along.x)) - 0.5 * r.run.z * x * x);
}

fn rail_vertex(vi: u32, r: RailF, vp: mat4x4<f32>, size: vec2<f32>, shadow: bool) -> RailV {
    var o: RailV;
    o.pos_yaw = r.pos_yaw;
    o.run = r.run;
    o.anchor = r.anchor;
    o.look = r.look;
    // Track lies too low to throw a shadow worth a texel.
    if shadow && r.look.x == RAIL_TRACK {
        o.clip = NO_CLIP;
        return o;
    }
    let half = rail_half(r, fu.view.y);
    let along = vec2<f32>(cos(r.pos_yaw.w), sin(r.pos_yaw.w));
    let sag = 0.5 * abs(r.run.z) * half.x * half.x;
    let ex = abs(along) * half.x + abs(along.yx) * (half.z + sag);
    let tilt = abs(r.run.y) * half.x;
    let lo = r.pos_yaw.xyz - vec3<f32>(ex.x, r.anchor.w + tilt, ex.y);
    let hi = r.pos_yaw.xyz + vec3<f32>(ex.x, half.y + tilt, ex.y);
    o.clip = screen_box(vp, lo, hi, vi % 6u, size);
    return o;
}

@vertex
fn vs_rail(@builtin(vertex_index) vi: u32, r: RailF) -> RailV {
    var o = rail_vertex(vi, r, u.view_proj, fu.size.xy, false);
    o.clip = to_atlas(o.clip, r.anchor.xyz);
    return o;
}

@vertex
fn vs_rail_shadow(@builtin(vertex_index) vi: u32, r: RailF) -> RailV {
    return rail_vertex(vi, r, u.sun_view_proj, fu.size.zw, true);
}

// Distance along the ray to the solid, or -1.
fn trace_rail(ro: vec3<f32>, rd: vec3<f32>, r: RailF) -> f32 {
    let px = fu.view.y;
    let eps = clamp(0.12 * px, 0.02, 0.4);
    let half = rail_half(r, px);
    // The box in the piece's frame, unbent: the bend is taken up in its width.
    let along = vec2<f32>(cos(r.pos_yaw.w), sin(r.pos_yaw.w));
    let across = vec2<f32>(-along.y, along.x);
    let rel = ro - r.pos_yaw.xyz;
    let ox = dot(rel.xz, along);
    let dx = dot(rd.xz, along);
    let o = vec3<f32>(ox, rel.y - r.run.y * ox, dot(rel.xz, across));
    let d = vec3<f32>(dx, rd.y - r.run.y * dx, dot(rd.xz, across));
    let sag = 0.5 * abs(r.run.z) * half.x * half.x;
    let span = ray_box(o, d, vec3<f32>(-half.x, -r.anchor.w, -half.z - sag), vec3<f32>(half.x, half.y, half.z + sag));
    if span.y < span.x {
        return -1.0;
    }
    var t = max(span.x, 0.0);
    for (var i = 0; i < 80; i++) {
        if t > span.y {
            return -1.0;
        }
        let q = o + d * t;
        let h = rail_sdf(vec3<f32>(q.x, q.y, q.z - 0.5 * r.run.z * q.x * q.x), r, px).x;
        if h < eps {
            return t;
        }
        t += max(h, eps * 0.5);
    }
    return -1.0;
}

@fragment
fn fs_rail(i: RailV) -> GOut {
    return rail_dab(i);
}

@fragment
fn fs_rail_atlas(i: RailV) -> AtlasOut {
    return atlas_out(rail_dab(i));
}

fn rail_dab(i: RailV) -> GOut {
    let r = rail_of(i);
    let px = fu.view.y;
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, r.anchor.xyz), fu.size.xy);
    let t = trace_rail(ray[0], ray[1], r);
    if t < 0.0 {
        discard;
    }
    let p = ray[0] + ray[1] * t;
    let q = to_rail(p, r);
    let e = max(0.04, 0.25 * px);
    let ex = vec3<f32>(e, 0.0, 0.0);
    let ey = vec3<f32>(0.0, e, 0.0);
    let ez = vec3<f32>(0.0, 0.0, e);
    let nl = normalize(vec3<f32>(
        rail_sdf(q + ex, r, px).x - rail_sdf(q - ex, r, px).x,
        rail_sdf(q + ey, r, px).x - rail_sdf(q - ey, r, px).x,
        rail_sdf(q + ez, r, px).x - rail_sdf(q - ez, r, px).x,
    ) + vec3<f32>(0.0, 1e-5, 0.0));
    let look = rail_paint(q, nl, u32(rail_sdf(q, r, px).y), r, px);
    let along = vec2<f32>(cos(r.pos_yaw.w), sin(r.pos_yaw.w));
    let n = normalize(vec3<f32>(nl.x * along.x - nl.z * along.y, nl.y, nl.x * along.y + nl.z * along.x));
    var o: GOut;
    o.albedo = gbuf(look.mat, look.tone, look.ao);
    // Track is part of the ground: no outline round it. The rest stands.
    o.normal = vec4<f32>(n * 0.5 + 0.5, select(0.92, 0.50, r.look.x == RAIL_TRACK));
    // The ground under it is drawn in dabs a pixel or two proud of its true height.
    let near = u.eye.xyz * select(0.0, 1.5 * px, r.look.x == RAIL_TRACK || r.look.x >= RAIL_LOCO);
    let clip = u.view_proj * vec4<f32>(p + near, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = thing_dab(p, i.clip.xy, o.depth);
    return o;
}

@fragment
fn fs_rail_shadow(i: RailV) -> @builtin(frag_depth) f32 {
    let r = rail_of(i);
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let t = trace_rail(ray[0], ray[1], r);
    if t < 0.0 {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(ray[0] + ray[1] * t, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}

// --- Steam: balls left along the way (railway.rs `Train::steam`) ---

struct PuffV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) centre: vec4<f32>,
    @location(1) @interpolate(flat) age: vec4<f32>,
}

@vertex
fn vs_puff(@builtin(vertex_index) vi: u32, @location(5) centre: vec4<f32>, @location(6) age: vec4<f32>) -> PuffV {
    var o: PuffV;
    o.centre = centre;
    o.age = age;
    if centre.w < u.eye.w * 0.5 {
        o.clip = NO_CLIP;
        return o;
    }
    o.clip = to_atlas(screen_box(u.view_proj, centre.xyz - centre.w, centre.xyz + centre.w, vi % 6u, fu.size.xy), centre.xyz);
    return o;
}

@fragment
fn fs_puff(i: PuffV) -> GOut {
    let c = i.centre.xyz;
    let r = i.centre.w;
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, c), fu.size.xy);
    let h = hit_part(ray[0] - c, ray[1], PART_SPHEROID, r, r, vec3<f32>(0.0, 1.0, 0.0));
    if !h.ok {
        discard;
    }
    let p = ray[0] + ray[1] * h.t;
    let look = steam_paint(p - c, h.n, r, i.age, u.eye.w);
    if look.mat == 0u {
        discard;
    }
    var o: GOut;
    o.albedo = gbuf(look.mat, look.tone, look.ao);
    o.albedo.b = 1.0; // unlit: the paint carries its own light
    o.normal = vec4<f32>(normalize(h.n * 0.6 + vec3<f32>(0.0, 0.55, 0.0)) * 0.5 + 0.5, 0.50);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = thing_dab(p, i.clip.xy, o.depth);
    return o;
}
