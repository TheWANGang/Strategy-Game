// Houses as fields, traced per dab like the trees (ADR 0028 §4). Prepended to
// forest.wgsl after forest_common.wgsl (mod.rs).
//
// Each house is a signed distance field in its own frame (x along its length, y up from the
// floor, z across): walls with a footing, a gabled roof with eaves and a chimney. Its parts
// keep to what an art pixel can show: the eaves and the chimney sink into the roof as they
// near two pixels, and the painted timber frame, door, windows and thatch courses appear only
// where they span a pixel. Each house is drawn as a screen box round its bounds and traced
// only inside it, so the cost follows the pixels it covers.

// Keep in step with `HouseInst` in mod.rs (drawn as instances).
struct HouseF {
    @location(2) pos_yaw: vec4<f32>, // local x, local z, yaw, length (m)
    @location(3) dims: vec4<f32>,    // width, wall height, roof height (m), door side (+1 / -1)
    @location(4) seed: vec4<u32>,
}

struct HouseFrame {
    c: vec2<f32>,
    along: vec2<f32>,
    across: vec2<f32>,
    floor_y: f32,
}

fn house_frame(h: HouseF) -> HouseFrame {
    var f: HouseFrame;
    f.c = h.pos_yaw.xy;
    f.along = vec2<f32>(cos(h.pos_yaw.z), sin(h.pos_yaw.z));
    f.across = vec2<f32>(-f.along.y, f.along.x);
    // Floor level: the mean of the corners, so the house sits into the slope.
    let hx = f.along * h.pos_yaw.w * 0.5;
    let hz = f.across * h.dims.x * 0.5;
    let o = u.origin.xz;
    // A fragment gets the floor from its vertex (seed.w = 1), so the ground is evaluated once
    // per house corner, not per pixel.
    if h.seed.w == 1u {
        f.floor_y = bitcast<f32>(h.seed.y);
    } else {
        f.floor_y = (ground_at(f.c + hx + hz + o) + ground_at(f.c + hx - hz + o)
            + ground_at(f.c - hx + hz + o) + ground_at(f.c - hx - hz + o)) * 0.25;
    }
    return f;
}

fn to_house(p: vec3<f32>, f: HouseFrame) -> vec3<f32> {
    let d = p.xz - f.c;
    return vec3<f32>(dot(d, f.along), p.y - f.floor_y, dot(d, f.across));
}

fn sd_box(p: vec3<f32>, b: vec3<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec3<f32>(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
}

struct HouseV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) pos_yaw: vec4<f32>,
    @location(1) @interpolate(flat) dims: vec4<f32>,
    @location(2) @interpolate(flat) floor_y: f32,
}

fn house_of(i: HouseV) -> HouseF {
    return HouseF(i.pos_yaw, i.dims, vec4<u32>(0u, bitcast<u32>(i.floor_y), 0u, 1u));
}

// The house's bounds in its own frame (with eaves and chimney).
fn house_lo(h: HouseF) -> vec3<f32> {
    return vec3<f32>(-h.pos_yaw.w * 0.5 - 1.5, -2.5, -h.dims.x * 0.5 - 1.5);
}
fn house_hi(h: HouseF) -> vec3<f32> {
    return vec3<f32>(h.pos_yaw.w * 0.5 + 1.5, h.dims.y + h.dims.z * 1.35 + 0.5, h.dims.x * 0.5 + 1.5);
}

fn house_vertex(vi: u32, h: HouseF, vp: mat4x4<f32>, size: vec2<f32>) -> HouseV {
    var o: HouseV;
    o.pos_yaw = h.pos_yaw;
    o.dims = h.dims;
    let f = house_frame(h);
    o.floor_y = f.floor_y;
    // A world box round the turned house box.
    let lo = house_lo(h);
    let hi = house_hi(h);
    let ex = abs(f.along) * hi.x + abs(f.across) * hi.z;
    let c = vec3<f32>(f.c.x, f.floor_y, f.c.y);
    o.clip = screen_box(vp, c + vec3<f32>(-ex.x, lo.y, -ex.y), c + vec3<f32>(ex.x, hi.y, ex.y), vi % 6u, size);
    return o;
}

@vertex
fn vs_house(@builtin(vertex_index) vi: u32, h: HouseF) -> HouseV {
    return house_vertex(vi, h, u.view_proj, fu.size.xy);
}

@vertex
fn vs_house_shadow(@builtin(vertex_index) vi: u32, h: HouseF) -> HouseV {
    return house_vertex(vi, h, u.sun_view_proj, fu.size.zw);
}

// Distance along the ray to the house, or -1.
fn trace_house(ro: vec3<f32>, rd: vec3<f32>, h: HouseF) -> f32 {
    let px = fu.view.y;
    let eps = max(0.3 * px, 0.03);
    let f = house_frame(h);
    let o = to_house(ro, f);
    let d = vec3<f32>(dot(rd.xz, f.along), rd.y, dot(rd.xz, f.across));
    let span = ray_box(o, d, house_lo(h), house_hi(h));
    if span.y < span.x {
        return -1.0;
    }
    var t = max(span.x, 0.0);
    for (var i = 0; i < 40; i++) {
        if t > span.y {
            return -1.0;
        }
        let hd = house_sdf(o + d * t, h, px).x;
        if hd < eps {
            return t;
        }
        t += max(hd, eps * 0.5);
    }
    return -1.0;
}

@fragment
fn fs_house(i: HouseV) -> GOut {
    let h = house_of(i);
    // One dab grid per house, anchored at its middle.
    let f = house_frame(h);
    let anchor = vec3<f32>(f.c.x, f.floor_y, f.c.y);
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, anchor), fu.size.xy);
    let t = trace_house(ray[0], ray[1], h);
    if t < 0.0 {
        discard;
    }
    return shade_house(ray[0] + ray[1] * t, h);
}

@fragment
fn fs_house_shadow(i: HouseV) -> @builtin(frag_depth) f32 {
    let h = house_of(i);
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let t = trace_house(ray[0], ray[1], h);
    if t < 0.0 {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(ray[0] + ray[1] * t, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
