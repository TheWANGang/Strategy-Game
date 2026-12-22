// People as solids: one screen box each, hit in closed form per dab like the props. Part of
// the FOREST module (shaders.rs). Who they are and how they hold themselves is
// art/citizens.wgsl; where they are and what they do comes from whatever place they are in
// (citizens.rs).

// Keep in step with `CitizenInst` in citizens.rs.
struct CitizenF {
    @location(5) pos_yaw: vec4<f32>, // local x, height if given, local z, heading
    @location(6) gait: vec4<f32>,    // double steps taken, pace (0..1), how tall (m), footing
    @location(7) who: vec4<u32>,     // id, act + 16 * load + 256 * dress
}

struct CitizenV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) pos_yaw: vec4<f32>,
    @location(1) @interpolate(flat) gait: vec4<f32>,
    @location(2) @interpolate(flat) who: vec2<u32>,
}

fn citizen_vertex(vi: u32, ii: u32, c: CitizenF, vp: mat4x4<f32>, size: vec2<f32>) -> CitizenV {
    var o: CitizenV;
    let feet = vec3<f32>(c.pos_yaw.x, prop_sites[ii * 2u].x, c.pos_yaw.z);
    o.pos_yaw = vec4<f32>(feet, c.pos_yaw.w);
    o.gait = c.gait;
    o.who = c.who.xy;
    let h = c.gait.z;
    let e = h * 0.62 + fu.view.y * 0.5;
    o.clip = screen_box(vp, feet - vec3<f32>(e, 0.1, e), feet + vec3<f32>(e, h * 1.22, e), vi % 6u, size);
    return o;
}

@vertex
fn vs_citizen(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32, c: CitizenF) -> CitizenV {
    return citizen_vertex(vi, ii, c, u.view_proj, fu.size.xy);
}

@vertex
fn vs_citizen_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32, c: CitizenF) -> CitizenV {
    return citizen_vertex(vi, ii, c, u.sun_view_proj, fu.size.zw);
}

struct CitizenHit {
    t: f32, // m along the ray, or < 0
    n: vec3<f32>, // in the figure's frame
    q: vec3<f32>,
    bone: Bone,
}

fn hit_citizen(i: CitizenV, ro: vec3<f32>, rd: vec3<f32>) -> CitizenHit {
    let px = fu.view.y;
    let h = i.gait.z;
    let ahead = vec2<f32>(cos(i.pos_yaw.w), sin(i.pos_yaw.w));
    let left = vec2<f32>(-ahead.y, ahead.x);
    let rel = ro - i.pos_yaw.xyz;
    let o = vec3<f32>(dot(rel.xz, ahead), rel.y, dot(rel.xz, left)) / h;
    let d = vec3<f32>(dot(rd.xz, ahead), rd.y, dot(rd.xz, left));
    var out: CitizenHit;
    out.t = -1.0;
    var best = 1e30;
    let what = i.who.y;
    // Up to 16 bones: a var, so they can be walked by index.
    var bones = citizen_figure(i.who.x, what & 15u, (what >> 4u) & 15u, what >> 8u, i.gait.x, i.gait.y, u.focus.w, h / px);
    let least = 0.42 * px / h; // no bone thinner than a dab
    for (var k = 0u; k < CITIZEN_BONES; k++) {
        let b = bones[k];
        if b.r <= 0.0 {
            continue;
        }
        let ph = hit_part(o - b.c, d, b.kind, max(b.r, least), max(b.ry, select(0.0, least, b.kind == PART_SPHEROID)), b.axis);
        if ph.ok && ph.t < best {
            best = ph.t;
            out.t = ph.t * h;
            out.n = ph.n;
            out.bone = b;
        }
    }
    out.q = o + d * best;
    return out;
}

@fragment
fn fs_citizen(i: CitizenV) -> GOut {
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, i.pos_yaw.xyz), fu.size.xy);
    let hit = hit_citizen(i, ray[0], ray[1]);
    if hit.t < 0.0 {
        discard;
    }
    let p = ray[0] + ray[1] * hit.t;
    let look = citizen_paint(hit.bone, hit.q, hit.n, i.who.x, i.who.y >> 8u, fu.view.y / i.gait.z);
    let ahead = vec2<f32>(cos(i.pos_yaw.w), sin(i.pos_yaw.w));
    let n = vec3<f32>(hit.n.x * ahead.x - hit.n.z * ahead.y, hit.n.y, hit.n.x * ahead.y + hit.n.z * ahead.x);
    var o: GOut;
    o.albedo = gbuf(look.mat, look.tone, look.ao);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    // The ground is drawn in dabs a pixel or so proud of its true height.
    let clip = u.view_proj * vec4<f32>(p + u.eye.xyz * 1.2 * fu.view.y, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = vec4<f32>(p, 1.0);
    return o;
}

@fragment
fn fs_citizen_shadow(i: CitizenV) -> @builtin(frag_depth) f32 {
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let hit = hit_citizen(i, ray[0], ray[1]);
    if hit.t < 0.0 {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(ray[0] + ray[1] * hit.t, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
