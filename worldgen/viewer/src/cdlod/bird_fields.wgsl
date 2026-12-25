// Birds, and what drifts on the air: a screen box for each part, hit in closed form per dab like
// people (citizen_fields.wgsl). Part of the FOREST module (shaders.rs). What they look like is
// art/birds.wgsl; where they are, birds.rs.

// Keep in step with `BirdInst` in birds.rs.
struct BirdF {
    @location(5) place: vec4<f32>, // local m, size (m)
    @location(6) pose: vec4<f32>,  // heading, pitch, bank, where the wings are in their beat
    @location(7) who: vec4<u32>,   // id, kind, effort (f32 bits)
}

struct BirdV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) place: vec4<f32>,
    @location(1) @interpolate(flat) pose: vec4<f32>,
    @location(2) @interpolate(flat) a: vec4<f32>,
    @location(3) @interpolate(flat) b: vec4<f32>,
    @location(4) @interpolate(flat) who: vec4<u32>, // id, kind, part, 1: flat
}

// Ahead, up and left of a bird in the world.
fn bird_frame(pose: vec4<f32>) -> mat3x3<f32> {
    let c = cos(pose.y);
    let ahead = vec3<f32>(cos(pose.x) * c, sin(pose.y), sin(pose.x) * c);
    let level = vec3<f32>(-sin(pose.x), 0.0, cos(pose.x));
    let over = cross(level, ahead);
    let left = level * cos(pose.z) + over * sin(pose.z);
    return mat3x3<f32>(ahead, over * cos(pose.z) - level * sin(pose.z), left);
}

fn bird_vertex(vi: u32, i: BirdF, vp: mat4x4<f32>, size: vec2<f32>) -> BirdV {
    var o: BirdV;
    let px = fu.view.y / i.place.w;
    let k = vi / 6u;
    let part = bird_part(i.who.y, k, i.pose.w, bitcast<f32>(i.who.z), px);
    if part.ra <= 0.0 {
        o.clip = NO_CLIP;
        return o;
    }
    // Nothing thinner than a dab, or it would come and go as it moves.
    let least = select(0.45, 0.8, part.flat) * px;
    let ra = max(part.ra, least);
    let rb = max(part.rb, least);
    o.place = i.place;
    o.pose = i.pose;
    o.a = vec4<f32>(part.a, ra);
    o.b = vec4<f32>(part.b, rb);
    o.who = vec4<u32>(i.who.x, i.who.y, k, select(0u, 1u, part.flat));
    let e = bird_extent(i, part, px);
    o.clip = screen_box(vp, i.place.xyz + e[0] * i.place.w, i.place.xyz + e[1] * i.place.w, vi % 6u, size);
    return o;
}

// The corners of the box a part lies in, from the bird's middle (in its sizes).
fn bird_extent(i: BirdF, part: BirdPart, px: f32) -> array<vec3<f32>, 2> {
    let least = select(0.45, 0.8, part.flat) * px;
    let ra = max(part.ra, least);
    let rb = max(part.rb, least);
    let f = bird_frame(i.pose);
    let a = f * part.a;
    let b = f * part.b;
    var lo = min(a, b);
    var hi = max(a, b);
    if part.flat {
        // (Not `f * (part.a - ...)`: naga 30 makes Metal of that which does not compile.)
        let a2 = a - f[0] * ra;
        let b2 = b - f[0] * rb;
        lo = min(lo, min(a2, b2)) - 0.5 * px;
        hi = max(hi, max(a2, b2)) + 0.5 * px;
    } else {
        lo -= max(ra, rb);
        hi += max(ra, rb);
    }
    return array<vec3<f32>, 2>(lo, hi);
}

// One box round all the parts, to light them in: theirs overlap.
@vertex
fn vs_bird_whole(@builtin(vertex_index) vi: u32, i: BirdF) -> @builtin(position) vec4<f32> {
    let px = fu.view.y / i.place.w;
    var lo = vec3<f32>(1e9);
    var hi = vec3<f32>(-1e9);
    for (var k = 0u; k < BIRD_PARTS; k++) {
        let part = bird_part(i.who.y, k, i.pose.w, bitcast<f32>(i.who.z), px);
        if part.ra > 0.0 {
            let e = bird_extent(i, part, px);
            lo = min(lo, e[0]);
            hi = max(hi, e[1]);
        }
    }
    if lo.x > hi.x {
        return NO_CLIP;
    }
    return screen_box(u.view_proj, i.place.xyz + lo * i.place.w, i.place.xyz + hi * i.place.w, vi, fu.size.xy);
}

@vertex
fn vs_bird(@builtin(vertex_index) vi: u32, i: BirdF) -> BirdV {
    var o = bird_vertex(vi, i, u.view_proj, fu.size.xy);
    o.clip = to_atlas(o.clip, i.place.xyz);
    return o;
}

@vertex
fn vs_bird_shadow(@builtin(vertex_index) vi: u32, i: BirdF) -> BirdV {
    return bird_vertex(vi, i, u.sun_view_proj, fu.size.zw);
}

struct BirdHit {
    t: f32, // m along the ray, or < 0
    n: vec3<f32>, // in the world, towards whoever looks
    s: f32,
    back: f32,
    above: bool,
}

fn hit_bird(i: BirdV, ro: vec3<f32>, rd: vec3<f32>) -> BirdHit {
    let miss = BirdHit(-1.0, vec3<f32>(0.0, 1.0, 0.0), 0.0, 0.0, true);
    let f = bird_frame(i.pose);
    let px = fu.view.y / i.place.w;
    let o = (ro - i.place.xyz) * f / i.place.w; // (a vector times a turn: the turn undone)
    let d = rd * f;
    if i.who.w == 0u {
        let m = (i.a.xyz + i.b.xyz) * 0.5;
        let h = hit_taper(o - m, d, i.a.w, i.b.w, (i.b.xyz - i.a.xyz) * 0.5, 1.0, false);
        return BirdHit(select(-1.0, h.t * i.place.w, h.ok), f * h.n, 0.0, 0.0, h.n.y > -0.2);
    }
    let run = i.b.xyz - i.a.xyz;
    let across = vec3<f32>(0.0, run.yz);
    var n = normalize(vec3<f32>(0.0, across.z, -across.y));
    n = select(-n, n, n.y > 0.0);
    let facing = dot(n, d);
    if abs(facing) < 0.02 {
        return miss;
    }
    let t = dot(i.a.xyz - o, n) / facing;
    let q = o + d * t;
    let long = length(across);
    let along = dot(q - i.a.xyz, across) / long;
    let s = along / long;
    let c = clamp(s, 0.0, 1.0);
    let depth = mix(i.a.w, i.b.w, c);
    let behind = i.a.x + run.x * c - q.x;
    let slack = 0.3 * px;
    if along < -slack || along > long + slack || behind < -slack || behind > depth + slack {
        return miss;
    }
    let back = clamp(behind / depth, 0.0, 1.0);
    if !bird_covers(i.who.y, i.who.z, c, back, px) {
        return miss;
    }
    let above = facing < 0.0;
    return BirdHit(t * i.place.w, f * select(-n, n, above), c, back, above);
}

@fragment
fn fs_bird(i: BirdV) -> GOut {
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, i.place.xyz), fu.size.xy);
    let hit = hit_bird(i, ray[0], ray[1]);
    if hit.t < 0.0 {
        discard;
    }
    let p = ray[0] + ray[1] * hit.t;
    let look = bird_paint(i.who.y, i.who.z, i.who.x, hit.s, hit.back, hit.above, fu.view.y / i.place.w);
    var o: GOut;
    o.albedo = gbuf(look.mat, look.tone, look.ao);
    o.normal = vec4<f32>(bird_facing(hit.n, u.sun.xyz) * 0.5 + 0.5, 0.88); // 0.88: lit as people are, with no outline
    let clip = u.view_proj * vec4<f32>(p + u.eye.xyz * 1.2 * fu.view.y, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = thing_dab(p, i.clip.xy, o.depth);
    return o;
}

@fragment
fn fs_bird_shadow(i: BirdV) -> @builtin(frag_depth) f32 {
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let hit = hit_bird(i, ray[0], ray[1]);
    if hit.t < 0.0 {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(ray[0] + ray[1] * hit.t, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
