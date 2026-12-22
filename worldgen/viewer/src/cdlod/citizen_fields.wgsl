// People as solids: a screen box for each part of a body, hit in closed form per dab like the props. Part of
// the FOREST module (shaders.rs). Who they are and how they hold themselves is
// art/citizens.wgsl; where they are and what they do comes from whatever place they are in
// (citizens.rs).

// Keep in step with `CitizenInst` in citizens.rs.
struct CitizenF {
    @location(5) pos_yaw: vec4<f32>, // local x, height if given, local z, heading
    @location(6) gait: vec4<f32>,    // double steps taken, pace (0..1), how tall (m), footing
    @location(7) who: vec4<u32>,     // id, act + 16 * load + 256 * dress
}

// One part of a body. Each has a box of its own, so a pixel tests one solid and the figure is
// worked out per part, not per pixel.
struct CitizenV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) pos_yaw: vec4<f32>,
    @location(1) @interpolate(flat) middle: vec4<f32>, // in heights, w: radius
    @location(2) @interpolate(flat) axis: vec4<f32>,   // w: half length
    @location(3) @interpolate(flat) paint: vec2<f32>,  // tone, how tall (m)
    @location(4) @interpolate(flat) who: vec4<u32>,    // id, dress, material, kind + 16 * what
}

fn citizen_vertex(vi: u32, ii: u32, c: CitizenF, vp: mat4x4<f32>, size: vec2<f32>) -> CitizenV {
    var o: CitizenV;
    let feet = vec3<f32>(c.pos_yaw.x, prop_sites[ii * 2u].x, c.pos_yaw.z);
    let h = c.gait.z;
    let what = c.who.y;
    var bones = citizen_figure(c.who.x, what & 15u, (what >> 4u) & 15u, what >> 8u, c.gait.x, c.gait.y, u.focus.w, h / fu.view.y);
    let b = bones[vi / 6u];
    if b.r <= 0.0 || unknown_beyond(feet.xz, BUILT_CUT_M) {
        o.clip = NO_CLIP;
        return o;
    }
    let least = 0.42 * fu.view.y / h; // no part thinner than a dab
    let r = max(b.r, least);
    let ry = max(b.ry, select(0.0, least, b.kind == PART_SPHEROID));
    o.pos_yaw = vec4<f32>(feet, c.pos_yaw.w);
    o.middle = vec4<f32>(b.c, r);
    o.axis = vec4<f32>(b.axis, ry);
    o.paint = vec2<f32>(b.tone, h);
    o.who = vec4<u32>(c.who.x, what >> 8u, b.mat, b.kind | (b.what << 4u));
    let ahead = vec2<f32>(cos(c.pos_yaw.w), sin(c.pos_yaw.w));
    let m = feet + citizen_turned(b.c, ahead) * h;
    var e = abs(citizen_turned(b.axis, ahead)) * ry + r;
    if b.kind == PART_SPHEROID {
        e = vec3<f32>(r, ry, r);
    }
    e = e * h + 0.5 * fu.view.y;
    o.clip = screen_box(vp, m - e, m + e, vi % 6u, size);
    return o;
}

// From the figure's frame (x ahead, z to its left) to the world's.
fn citizen_turned(v: vec3<f32>, ahead: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(v.x * ahead.x - v.z * ahead.y, v.y, v.x * ahead.y + v.z * ahead.x);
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
}

fn hit_citizen(i: CitizenV, ro: vec3<f32>, rd: vec3<f32>) -> CitizenHit {
    let h = i.paint.y;
    let ahead = vec2<f32>(cos(i.pos_yaw.w), sin(i.pos_yaw.w));
    let left = vec2<f32>(-ahead.y, ahead.x);
    let rel = ro - i.pos_yaw.xyz;
    let o = vec3<f32>(dot(rel.xz, ahead), rel.y, dot(rel.xz, left)) / h;
    let d = vec3<f32>(dot(rd.xz, ahead), rd.y, dot(rd.xz, left));
    let ph = hit_part(o - i.middle.xyz, d, i.who.w & 15u, i.middle.w, i.axis.w, i.axis.xyz);
    return CitizenHit(select(-1.0, ph.t * h, ph.ok), ph.n, o + d * ph.t);
}

@fragment
fn fs_citizen(i: CitizenV) -> GOut {
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, i.pos_yaw.xyz), fu.size.xy);
    let hit = hit_citizen(i, ray[0], ray[1]);
    if hit.t < 0.0 {
        discard;
    }
    let p = ray[0] + ray[1] * hit.t;
    let bone = Bone(i.middle.xyz, i.middle.w, i.axis.xyz, i.axis.w, i.who.w & 15u, i.who.z, i.paint.x, i.who.w >> 4u);
    let look = citizen_paint(bone, hit.q, hit.n, i.who.x, i.who.y, fu.view.y / i.paint.y);
    let n = citizen_turned(hit.n, vec2<f32>(cos(i.pos_yaw.w), sin(i.pos_yaw.w)));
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
