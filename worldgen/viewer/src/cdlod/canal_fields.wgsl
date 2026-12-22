// Canal solids as fields, traced per dab like the railways' (rail_fields.wgsl). Part of the
// FOREST module (shaders.rs): locks, aqueducts, boats and their wakes (canal.rs `CanalInst`).
// What each looks like is art/canal.wgsl.
//
// A solid's frame: x along it (a lock's runs downstream), y up from the water it stands in (a
// lock's lower pound), z to its right.

// Keep in step with `CanalInst` in canal.rs.
struct CanalF {
    @location(5) pos_yaw: vec4<f32>,
    @location(6) dims: vec4<f32>,  // half length, half width inside, middle to chamber, lift
    @location(7) works: vec4<f32>, // wall, coping over the water, channel's half width, depth
    @location(8) state: vec4<f32>, // chamber water, upper gate, lower gate, flow | bend, along, bay | speed
    @location(9) reach: vec4<f32>, // head, tail, how deep and how high it reaches
    @location(10) look: vec4<u32>, // kind, class, stone, seed
}

struct CanalV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) pos_yaw: vec4<f32>,
    @location(1) @interpolate(flat) dims: vec4<f32>,
    @location(2) @interpolate(flat) works: vec4<f32>,
    @location(3) @interpolate(flat) state: vec4<f32>,
    @location(4) @interpolate(flat) reach: vec4<f32>,
    @location(5) @interpolate(flat) look: vec4<u32>,
}

fn canal_of(i: CanalV) -> CanalF {
    return CanalF(i.pos_yaw, i.dims, i.works, i.state, i.reach, i.look);
}

// The solid's box in its own frame.
fn canal_lo(c: CanalF, px: f32) -> vec3<f32> {
    let w = canal_half(c, px);
    return vec3<f32>(-w.x, -c.reach.z, -w.y);
}
fn canal_hi(c: CanalF, px: f32) -> vec3<f32> {
    let w = canal_half(c, px);
    return vec3<f32>(w.x, c.reach.w, w.y);
}

fn canal_vertex(vi: u32, c: CanalF, vp: mat4x4<f32>, size: vec2<f32>, shadow: bool) -> CanalV {
    var o: CanalV;
    o.pos_yaw = c.pos_yaw;
    o.dims = c.dims;
    o.works = c.works;
    o.state = c.state;
    o.reach = c.reach;
    o.look = c.look;
    if shadow && (c.look.x == CANAL_WAKE || c.look.x == CANAL_BOW) {
        o.clip = NO_CLIP;
        return o;
    }
    let px = fu.view.y;
    let half = canal_half(c, px);
    let along = abs(vec2<f32>(cos(c.pos_yaw.w), sin(c.pos_yaw.w)));
    let ex = along * half.x + along.yx * half.y;
    let lo = c.pos_yaw.xyz - vec3<f32>(ex.x, c.reach.z, ex.y);
    let hi = c.pos_yaw.xyz + vec3<f32>(ex.x, c.reach.w, ex.y);
    o.clip = screen_box(vp, lo, hi, vi % 6u, size);
    return o;
}

@vertex
fn vs_canal(@builtin(vertex_index) vi: u32, c: CanalF) -> CanalV {
    return canal_vertex(vi, c, u.view_proj, fu.size.xy, false);
}

@vertex
fn vs_canal_shadow(@builtin(vertex_index) vi: u32, c: CanalF) -> CanalV {
    return canal_vertex(vi, c, u.sun_view_proj, fu.size.zw, true);
}

fn to_canal(v: vec3<f32>, yaw: f32) -> vec3<f32> {
    let along = vec2<f32>(cos(yaw), sin(yaw));
    return vec3<f32>(dot(v.xz, along), v.y, dot(v.xz, vec2<f32>(-along.y, along.x)));
}

// Distance along the ray to the solid, or -1.
fn trace_canal(ro: vec3<f32>, rd: vec3<f32>, c: CanalF, still: bool) -> f32 {
    let px = fu.view.y;
    let eps = clamp(0.12 * px, 0.02, 0.4);
    let o = to_canal(ro - c.pos_yaw.xyz, c.pos_yaw.w);
    let d = to_canal(rd, c.pos_yaw.w);
    let span = ray_box(o, d, canal_lo(c, px), canal_hi(c, px));
    if span.y < span.x {
        return -1.0;
    }
    var t = max(span.x, 0.0);
    for (var i = 0; i < 110; i++) {
        if t > span.y {
            return -1.0;
        }
        let h = canal_sdf(o + d * t, c, px, still).x;
        if h < eps {
            return t;
        }
        t += max(h, eps * 0.5);
    }
    return -1.0;
}

@fragment
fn fs_canal(i: CanalV) -> GOut {
    let c = canal_of(i);
    let px = fu.view.y;
    // Still works share the world's dab grid; a boat carries its own.
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, c.pos_yaw.xyz), fu.size.xy);
    let t = trace_canal(ray[0], ray[1], c, false);
    if t < 0.0 {
        discard;
    }
    let p = ray[0] + ray[1] * t;
    let q = to_canal(p - c.pos_yaw.xyz, c.pos_yaw.w);
    let e = max(0.04, 0.25 * px);
    let ex = vec3<f32>(e, 0.0, 0.0);
    let ey = vec3<f32>(0.0, e, 0.0);
    let ez = vec3<f32>(0.0, 0.0, e);
    let nl = normalize(vec3<f32>(
        canal_sdf(q + ex, c, px, false).x - canal_sdf(q - ex, c, px, false).x,
        canal_sdf(q + ey, c, px, false).x - canal_sdf(q - ey, c, px, false).x,
        canal_sdf(q + ez, c, px, false).x - canal_sdf(q - ez, c, px, false).x,
    ) + vec3<f32>(0.0, 1e-5, 0.0));
    let part = u32(canal_sdf(q, c, px, false).y);
    let water = part == CP_WATER;
    let look = canal_paint(q, nl, part, c, px, to_canal(u.sun.xyz, c.pos_yaw.w), u.focus.w);
    if look.mat == 0u {
        discard;
    }
    let along = vec2<f32>(cos(c.pos_yaw.w), sin(c.pos_yaw.w));
    let n = normalize(vec3<f32>(nl.x * along.x - nl.z * along.y, nl.y, nl.x * along.y + nl.z * along.x));
    var o: GOut;
    o.albedo = gbuf(look.mat, look.tone, look.ao);
    if water {
        o.albedo.b = 1.0; // its paint carries its own light, as the ground's water does
    }
    o.normal = vec4<f32>(n * 0.5 + 0.5, select(0.92, 0.50, water));
    // The ground round it is drawn in dabs a few pixels proud of its true height.
    let near = u.eye.xyz * select(3.0, 1.5, c.look.x == CANAL_BOAT) * px;
    let clip = u.view_proj * vec4<f32>(p + near, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = vec4<f32>(p, 1.0);
    return o;
}

@fragment
fn fs_canal_shadow(i: CanalV) -> @builtin(frag_depth) f32 {
    let c = canal_of(i);
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    // The kept shadow map holds what stands still: a lock's walls, not its gates.
    let t = trace_canal(ray[0], ray[1], c, true);
    if t < 0.0 {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(ray[0] + ray[1] * t, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
