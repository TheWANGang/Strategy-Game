// Houses as fields, traced per dab like the trees (ADR 0028 §4). Prepended to
// forest.wgsl after forest_common.wgsl (mod.rs).
//
// A house is one or more gabled volumes, and a hedge is a run of leafy ones; what each looks
// like is art/houses.wgsl. Each volume is drawn as a screen box round its bounds and traced
// only inside it, so the cost follows the pixels it covers.

// Keep in step with `HouseInst` in mod.rs (drawn as instances).
struct HouseF {
    @location(2) pos_yaw: vec4<f32>, // local x, local z, yaw, length (m)
    @location(3) dims: vec4<f32>,    // width, wall height, roof height (m), door side (+1 / -1)
    // x: random (16 bits; the hedge's slope above them once in a fragment), y: floor (m, bits,
    // where w = 1), z: style (settlement.rs `House::style`), w: 1 if the floor is known.
    @location(4) seed: vec4<u32>,
}

struct HouseFrame {
    c: vec2<f32>,
    along: vec2<f32>,
    across: vec2<f32>,
    floor_y: f32,
    slope: f32, // the ground's rise along it (m per m): a hedge follows it, a floor is level
}

const SLOPE_STEPS: f32 = 8192.0;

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
        f.slope = f32(h.seed.x >> 16u) / SLOPE_STEPS - 4.0;
    } else {
        let ahead = ground_at(f.c + hx + hz + o) + ground_at(f.c + hx - hz + o);
        let behind = ground_at(f.c - hx + hz + o) + ground_at(f.c - hx - hz + o);
        f.floor_y = (ahead + behind) * 0.25;
        let rise = clamp((ahead - behind) * 0.5 / max(h.pos_yaw.w, 0.1), -3.9, 3.9);
        f.slope = select(0.0, rise, house_style(h).kind != KIND_BUILDING);
    }
    return f;
}

fn to_house(p: vec3<f32>, f: HouseFrame) -> vec3<f32> {
    let d = p.xz - f.c;
    let x = dot(d, f.along);
    return vec3<f32>(x, p.y - f.floor_y - f.slope * x, dot(d, f.across));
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
    @location(3) @interpolate(flat) look: vec2<u32>, // random + slope, style
}

fn house_of(i: HouseV) -> HouseF {
    return HouseF(i.pos_yaw, i.dims, vec4<u32>(i.look.x, bitcast<u32>(i.floor_y), i.look.y, 1u));
}

// The house's bounds in its own frame (with eaves and chimney).
fn house_lo(h: HouseF) -> vec3<f32> {
    let deep = select(-2.5, -BRIDGE_DEEP_M, house_style(h).kind == KIND_BRIDGE);
    return vec3<f32>(-h.pos_yaw.w * 0.5 - 2.0, deep, -h.dims.x * 0.75 - 1.5);
}
fn house_hi(h: HouseF) -> vec3<f32> {
    return vec3<f32>(h.pos_yaw.w * 0.5 + 2.0, h.dims.y + h.dims.z * 1.35 + 1.5, h.dims.x * 0.75 + 1.5);
}

fn house_vertex(vi: u32, h: HouseF, vp: mat4x4<f32>, size: vec2<f32>) -> HouseV {
    var o: HouseV;
    o.pos_yaw = h.pos_yaw;
    o.dims = h.dims;
    let f = house_frame(h);
    o.floor_y = f.floor_y;
    o.look = vec2<u32>((h.seed.x & 0xffffu) | (u32((f.slope + 4.0) * SLOPE_STEPS) << 16u), h.seed.z);
    // A hedge hands over to the line its plot draws on the ground, each run at its own moment.
    let kind = house_style(h).kind;
    if (kind == KIND_HEDGE || kind == KIND_QUAY) && h.dims.x < fu.view.y * (0.55 + 0.35 * house_rnd(h, 9u)) {
        o.clip = NO_CLIP;
        return o;
    }
    // A world box round the turned house box.
    let lo = house_lo(h);
    let hi = house_hi(h);
    let ex = abs(f.along) * hi.x + abs(f.across) * hi.z;
    let tilt = abs(f.slope) * hi.x;
    let c = vec3<f32>(f.c.x, f.floor_y, f.c.y);
    o.clip = screen_box(vp, c + vec3<f32>(-ex.x, lo.y - tilt, -ex.y), c + vec3<f32>(ex.x, hi.y + tilt, ex.y), vi % 6u, size);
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
    let dx = dot(rd.xz, f.along);
    let d = vec3<f32>(dx, rd.y - f.slope * dx, dot(rd.xz, f.across));
    let span = ray_box(o, d, house_lo(h), house_hi(h));
    if span.y < span.x {
        return -1.0;
    }
    var t = max(span.x, 0.0);
    for (var i = 0; i < 64; i++) {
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
