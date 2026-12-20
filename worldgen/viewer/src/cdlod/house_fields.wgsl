// Houses as fields, traced per dab like the trees (ADR 0028 §4). Prepended to
// forest.wgsl after forest_common.wgsl (mod.rs).
//
// Each house is a signed distance field in its own frame (x along its length, y up from the
// floor, z across): walls with a footing, a gabled roof with eaves and a chimney. Its parts
// keep to what an art pixel can show: the eaves and the chimney sink into the roof as they
// near two pixels, and the painted timber frame, door, windows and thatch courses appear only
// where they span a pixel. Each house is drawn as a screen box round its bounds and traced
// only inside it, so the cost follows the pixels it covers.

const MAT_ROCK: u32 = 5u;
const MAT_THATCH: u32 = 16u;
const MAT_PLASTER: u32 = 17u;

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
    f.floor_y = (ground_at(f.c + hx + hz + o) + ground_at(f.c + hx - hz + o)
        + ground_at(f.c - hx + hz + o) + ground_at(f.c - hx - hz + o)) * 0.25;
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

// x: distance, y: part (0 wall, 1 roof, 2 chimney).
fn house_sdf(q: vec3<f32>, h: HouseF, px: f32) -> vec2<f32> {
    let len = h.pos_yaw.w;
    let wid = h.dims.x;
    let wall = h.dims.y;
    let roof = h.dims.z;
    // Walls, with a footing running a little below the floor.
    let foot = 2.0;
    let walls = sd_box(q - vec3<f32>(0.0, (wall - foot) * 0.5, 0.0), vec3<f32>(len * 0.5, (wall + foot) * 0.5, wid * 0.5));
    // Roof: a gable prism. Its eaves overhang the walls by about half a metre (scaled with
    // the house), drawn back under the walls' line once the overhang is under two pixels.
    let eave_m = 0.12 * wid;
    let eave = eave_m * smoothstep(1.0, 2.0, eave_m / px);
    let half_z = wid * 0.5 + eave;
    let base_y = wall - roof * 0.24 * (eave / max(0.12 * wid, 1e-3));
    let apex_y = wall + roof;
    let slope = vec2<f32>(apex_y - base_y, half_z);       // across, up
    let nrm = normalize(vec2<f32>(slope.x, slope.y));      // outward normal of a slope (|z|, y)
    let plane = dot(vec2<f32>(abs(q.z), q.y - apex_y), nrm);
    let r2 = max(plane, base_y - q.y);
    let roof_d = max(r2, abs(q.x) - (len * 0.5 + eave));
    // Chimney near one gable; it sinks into the roof as it nears two pixels across.
    let cw = 0.06 * wid;
    let show = smoothstep(1.0, 2.0, 2.0 * cw / px);
    let c_top = mix(wall + roof * 0.5, wall + roof * 1.3, show);
    let chim = sd_box(
        q - vec3<f32>(0.34 * len, (wall + c_top) * 0.5, 0.12 * wid),
        vec3<f32>(max(0.04 * len, cw), (c_top - wall) * 0.5, cw),
    );
    var out = vec2<f32>(walls, 0.0);
    if roof_d < out.x {
        out = vec2<f32>(roof_d, 1.0);
    }
    if show > 0.0 && chim < out.x {
        out = vec2<f32>(chim, 2.0);
    }
    return out;
}

// Material and tone of a house surface point: the painted parts appear only where they
// span at least a pixel.
fn house_paint(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, px: f32) -> vec2<f32> {
    let len = h.pos_yaw.w;
    let wid = h.dims.x;
    let wall = h.dims.y;
    if part == 2u {
        return vec2<f32>(f32(MAT_ROCK), 0.0);
    }
    if part == 1u {
        // Thatch courses: a darker row every third art pixel down the slope and a dark drip
        // line along the eaves, only where the roof is big enough for them to read.
        if wid > px * 9.0 {
            let course = i32(floor((q.y - wall) / (px * 0.8)));
            if course % 3 == 0 || abs(q.z) > wid * 0.58 {
                return vec2<f32>(f32(MAT_THATCH), -1.0);
            }
            return vec2<f32>(f32(MAT_THATCH), 0.0);
        }
        return vec2<f32>(f32(MAT_THATCH), 0.6); // small roofs: one bright, readable shape
    }
    if q.y < 0.0 {
        return vec2<f32>(f32(MAT_ROCK), 0.0); // stone footing where the ground falls away
    }
    var mat = MAT_PLASTER;
    var tone = 0.0;
    let long_wall = abs(n.z) > 0.7;
    // Timber frame: corner posts and a sill beam, each one art pixel.
    let along_m = len * 0.5 - abs(q.x);
    let across_m = wid * 0.5 - abs(q.z);
    if select(across_m, along_m, long_wall) < px * 0.9 || q.y < px * 0.6 {
        mat = MAT_BARK;
        tone = 0.5;
    }
    // Door on the long side facing the path; small dark windows either side.
    if long_wall && sign(q.z) == sign(h.dims.w) && abs(q.x) < 0.09 * len && q.y < wall * 0.75 {
        mat = MAT_BARK;
        tone = -1.0;
    }
    if long_wall && abs(abs(q.x) - 0.3 * len) < 0.06 * len && q.y > wall * 0.4 && q.y < wall * 0.68 {
        mat = MAT_ROCK;
        tone = -3.0;
    }
    return vec2<f32>(f32(mat), tone);
}

struct HouseV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) pos_yaw: vec4<f32>,
    @location(1) @interpolate(flat) dims: vec4<f32>,
}

fn house_of(i: HouseV) -> HouseF {
    return HouseF(i.pos_yaw, i.dims, vec4<u32>(0u));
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
