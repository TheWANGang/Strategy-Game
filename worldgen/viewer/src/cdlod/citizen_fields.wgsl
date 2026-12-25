// People as solids: a screen box for each part of a body, hit in closed form per dab like the
// props. Part of the FOREST module (shaders.rs). Who they are and how they hold themselves is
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
    @location(3) @interpolate(flat) paint: vec4<f32>,  // tone, how tall (m), radius at the far end, depth for width
    @location(4) @interpolate(flat) who: vec4<u32>,    // id, dress, material, kind + 16 * what
}

fn citizen_vertex(vi: u32, ii: u32, c: CitizenF, vp: mat4x4<f32>, size: vec2<f32>, lift: f32) -> CitizenV {
    var o: CitizenV;
    let feet = vec3<f32>(c.pos_yaw.x, prop_sites[ii * 2u].x + lift, c.pos_yaw.z);
    let h = c.gait.z;
    let what = c.who.y;
    var bones = citizen_figure(c.who.x, what & 15u, (what >> 4u) & 15u, what >> 8u, c.gait.x, c.gait.y, bitcast<f32>(c.who.z), h / fu.view.y);
    let b = bone_on_slope(bones[vi / 6u], ii, what >> 8u);
    if b.r <= 0.0 {
        o.clip = NO_CLIP;
        return o;
    }
    let least = bone_least(h);
    let r = max(b.r, least);
    let ry = max(b.ry, select(0.0, least, b.kind == PART_SPHEROID));
    o.pos_yaw = vec4<f32>(feet, c.pos_yaw.w);
    o.middle = vec4<f32>(b.c, r);
    o.axis = vec4<f32>(b.axis, ry);
    let r2 = max(b.r2, least);
    o.paint = vec4<f32>(b.tone, h, r2, b.flat);
    o.who = vec4<u32>(c.who.x, what >> 8u, b.mat, b.kind | (b.what << 4u));
    let ahead = vec2<f32>(cos(c.pos_yaw.w), sin(c.pos_yaw.w));
    let m = feet + citizen_turned(b.c, ahead) * h;
    let e = bone_extent(b, h, ahead);
    o.clip = screen_box(vp, m - e, m + e, vi % 6u, size);
    return o;
}

// A wagon lies along the ground; people and beasts stand upright on it.
fn bone_on_slope(bone: Bone, ii: u32, dress: u32) -> Bone {
    var b = bone;
    if dress == DRESS_WAGON {
        let up = normalize(vec2<f32>(1.0, prop_sites[ii * 2u].y));
        b.c = vec3<f32>(b.c.x * up.x - b.c.y * up.y, b.c.x * up.y + b.c.y * up.x, b.c.z);
        b.axis = vec3<f32>(b.axis.x * up.x - b.axis.y * up.y, b.axis.x * up.y + b.axis.y * up.x, b.axis.z);
    }
    return b;
}

// No part is thinner than a dab (in heights).
fn bone_least(h: f32) -> f32 {
    return 0.42 * fu.view.y / h;
}

// How far a part reaches from its middle (m).
fn bone_extent(b: Bone, h: f32, ahead: vec2<f32>) -> vec3<f32> {
    let least = bone_least(h);
    let r = max(b.r, least);
    let ry = max(b.ry, select(0.0, least, b.kind == PART_SPHEROID));
    var e = abs(citizen_turned(b.axis, ahead)) * ry + max(r, max(b.r2, least));
    if b.kind == PART_SPHEROID {
        e = vec3<f32>(r, ry, r);
    }
    return e * h + 0.5 * fu.view.y;
}

// One box round all the parts, to light them in: theirs overlap.
@vertex
fn vs_citizen_whole(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32, c: CitizenF) -> @builtin(position) vec4<f32> {
    let h = c.gait.z;
    let what = c.who.y;
    var bones = citizen_figure(c.who.x, what & 15u, (what >> 4u) & 15u, what >> 8u, c.gait.x, c.gait.y, bitcast<f32>(c.who.z), h / fu.view.y);
    let ahead = vec2<f32>(cos(c.pos_yaw.w), sin(c.pos_yaw.w));
    var lo = vec3<f32>(1e9);
    var hi = vec3<f32>(-1e9);
    for (var k = 0u; k < CITIZEN_BONES; k++) {
        let b = bone_on_slope(bones[k], ii, what >> 8u);
        if b.r > 0.0 {
            let m = citizen_turned(b.c, ahead) * h;
            let e = bone_extent(b, h, ahead);
            lo = min(lo, m - e);
            hi = max(hi, m + e);
        }
    }
    if lo.x > hi.x {
        return NO_CLIP;
    }
    let feet = vec3<f32>(c.pos_yaw.x, prop_sites[ii * 2u].x, c.pos_yaw.z);
    return screen_box(u.view_proj, feet + lo, feet + hi, vi, fu.size.xy);
}

// From the figure's frame (x ahead, z to its left) to the world's.
fn citizen_turned(v: vec3<f32>, ahead: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(v.x * ahead.x - v.z * ahead.y, v.y, v.x * ahead.y + v.z * ahead.x);
}

@vertex
fn vs_citizen(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32, c: CitizenF) -> CitizenV {
    var o = citizen_vertex(vi, ii, c, u.view_proj, fu.size.xy, 0.0);
    o.clip = to_atlas(o.clip, o.pos_yaw.xyz);
    return o;
}

@vertex
fn vs_citizen_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32, c: CitizenF) -> CitizenV {
    // The ground looks its shadow up from a little above itself (`lt_sunlit`). For anything as
    // small as a person that would cut the shadow off at the ankles, so they stand as much
    // higher in the shadow map and it starts at their feet.
    return citizen_vertex(vi, ii, c, u.sun_view_proj, fu.size.zw, clamp(u.eye.w * 0.8, 0.5, 10.0));
}

struct CitizenHit {
    t: f32, // m along the ray, or < 0
    n: vec3<f32>, // in the figure's frame
    q: vec3<f32>,
}

// A limb of radius `ra` at -`half` and `rb` at +`half`, `flat` times as deep (x) as wide. With
// `cut` it ends flat at -`half`: it is only ever seen from above, so that end needs no face.
fn hit_taper(o_far: vec3<f32>, d_in: vec3<f32>, ra: f32, rb: f32, half_in: vec3<f32>, flat: f32, cut: bool) -> PartHit {
    var h: PartHit;
    h.ok = false;
    h.t = 0.0;
    h.n = vec3<f32>(0.0, 1.0, 0.0);
    // In a space where it is round.
    let k = vec3<f32>(1.0 / flat, 1.0, 1.0);
    let stretch = length(d_in * k);
    let d = d_in * k / stretch;
    // From the ray's closest approach, as `hit_part` does and why.
    let t0 = -dot(o_far * k, d);
    let o = o_far * k + d * t0;
    let half = half_in * k;
    let ba = 2.0 * half;
    let oa = o + half;
    let ob = o - half;
    let rr = ra - rb;
    let m0 = dot(ba, ba);
    let m1 = dot(ba, oa);
    let m2 = dot(ba, d);
    let m3 = dot(d, oa);
    let m5 = dot(oa, oa);
    let d2 = m0 - rr * rr;
    var t = 1e30;
    var n = vec3<f32>(0.0);
    let k2 = d2 - m2 * m2;
    let k1 = d2 * m3 - m1 * m2 + m2 * rr * ra;
    let k0 = d2 * m5 - m1 * m1 + m1 * rr * ra * 2.0 - m0 * ra * ra;
    let disc = k1 * k1 - k0 * k2;
    if d2 > 0.0 && disc >= 0.0 && abs(k2) > 1e-9 {
        let s = (-sqrt(disc) - k1) / k2;
        let y = m1 - ra * rr + s * m2;
        if y > 0.0 && y < d2 {
            t = s;
            n = d2 * (oa + s * d) - ba * y;
        }
    }
    if t > 1e29 {
        let h1 = m3 * m3 - m5 + ra * ra;
        if h1 > 0.0 && !cut {
            t = -m3 - sqrt(h1);
            n = oa + t * d;
        }
        let m6 = dot(d, ob);
        let h2 = m6 * m6 - dot(ob, ob) + rb * rb;
        let s = -m6 - sqrt(max(h2, 0.0));
        if h2 > 0.0 && s < t && (!cut || dot(ob + s * d, ba) > 0.0) {
            t = s;
            n = ob + s * d;
        }
    }
    if t < 1e29 {
        h.ok = true;
        h.t = (t + t0) / stretch;
        h.n = normalize(n * k);
    }
    return h;
}

// The solids of a wagon that have edges (`PART_BOX`, `PART_WHEEL`), each in a frame
// of its own: x along its axis, z level and across it.
fn hit_made(o_far: vec3<f32>, d_in: vec3<f32>, kind: u32, axis: vec3<f32>, along: f32, wide: f32, high: f32, roll: f32, dab: f32) -> PartHit {
    var h: PartHit;
    h.ok = false;
    h.t = 0.0;
    h.n = vec3<f32>(0.0, 1.0, 0.0);
    let z = normalize(vec3<f32>(-axis.z, 0.0, axis.x));
    let y = cross(z, axis);
    // From the ray's closest approach, as `hit_part` does and why.
    let t0 = -dot(o_far, d_in);
    let near = o_far + d_in * t0;
    let o = vec3<f32>(dot(near, axis), dot(near, y), dot(near, z));
    var d = vec3<f32>(dot(d_in, axis), dot(d_in, y), dot(d_in, z));
    d = select(d, vec3<f32>(1e-6), abs(d) < vec3<f32>(1e-6));
    var t = -1e30;
    var n = vec3<f32>(0.0);
    if kind == PART_WHEEL {
        // Its near face where there is wood, else the tread.
        let s = (-sign(d.x) * along - o.x) / d.x;
        let p = o + d * s;
        if wheel_solid(vec2<f32>(-p.z, p.y) * vec2<f32>(sign(axis.z + 1e-6), 1.0), wide, roll, dab) {
            t = s;
            n = vec3<f32>(-sign(d.x), 0.0, 0.0);
        } else {
            let a = dot(d.yz, d.yz);
            let b = dot(o.yz, d.yz);
            let disc = b * b - a * (dot(o.yz, o.yz) - wide * wide);
            let c = (-b - sqrt(max(disc, 0.0))) / a;
            if disc < 0.0 || abs(o.x + d.x * c) > along {
                return h;
            }
            t = c;
            n = vec3<f32>(0.0, (o.yz + d.yz * c) / wide);
        }
    } else {
        let half = vec3<f32>(along, high, wide);
        let a = (-sign(d) * half - o) / d;
        let b = (sign(d) * half - o) / d;
        t = max(a.x, max(a.y, a.z));
        if t > min(b.x, min(b.y, b.z)) {
            return h;
        }
        n = -sign(d) * vec3<f32>(vec3<f32>(t) == a);
    }
    n = normalize(n);
    h.ok = true;
    h.t = t + t0;
    h.n = axis * n.x + y * n.y + z * n.z;
    return h;
}

fn hit_citizen(i: CitizenV, ro: vec3<f32>, rd: vec3<f32>) -> CitizenHit {
    let h = i.paint.y;
    let ahead = vec2<f32>(cos(i.pos_yaw.w), sin(i.pos_yaw.w));
    let left = vec2<f32>(-ahead.y, ahead.x);
    let rel = ro - i.pos_yaw.xyz;
    let o = vec3<f32>(dot(rel.xz, ahead), rel.y, dot(rel.xz, left)) / h;
    let d = vec3<f32>(dot(rd.xz, ahead), rd.y, dot(rd.xz, left));
    let kind = i.who.w & 15u;
    if kind == PART_TAPER || kind == PART_BELL {
        let th = hit_taper(o - i.middle.xyz, d, i.middle.w, i.paint.z, i.axis.xyz * i.axis.w, i.paint.w, kind == PART_BELL);
        // A cloak hangs open in front.
        let there = th.ok && !((i.who.w >> 4u) == BONE_CLOAK && th.n.x > 0.55);
        return CitizenHit(select(-1.0, th.t * h, there), th.n, o + d * th.t);
    }
    if kind == PART_BOX || kind == PART_WHEEL {
        let mh = hit_made(o - i.middle.xyz, d, kind, i.axis.xyz, i.axis.w, i.middle.w, i.paint.z, i.paint.w, fu.view.y / h);
        return CitizenHit(select(-1.0, mh.t * h, mh.ok), mh.n, o + d * mh.t);
    }
    let ph = hit_part(o - i.middle.xyz, d, kind, i.middle.w, i.axis.w, i.axis.xyz);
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
    let bone = Bone(i.middle.xyz, i.middle.w, i.axis.xyz, i.axis.w, i.who.w & 15u, i.who.z, i.paint.x, i.who.w >> 4u, i.paint.z, i.paint.w);
    let look = citizen_paint(bone, hit.q, hit.n, i.who.x, i.who.y, fu.view.y / i.paint.y);
    let n = citizen_facing(citizen_turned(hit.n, vec2<f32>(cos(i.pos_yaw.w), sin(i.pos_yaw.w))), u.sun.xyz);
    var o: GOut;
    o.albedo = gbuf(look.mat, look.tone, look.ao);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.88); // 0.88: a person (cdlod_light.wgsl)
    // The ground is drawn in dabs a pixel or so proud of its true height.
    let clip = u.view_proj * vec4<f32>(p + u.eye.xyz * 1.2 * fu.view.y, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = thing_dab(p, i.clip.xy, o.depth);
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
