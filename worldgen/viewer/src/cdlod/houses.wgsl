// Chimney smoke over settlement houses (ADR 0028 §5). The houses themselves are fields traced
// per dab (house_fields.wgsl); this draws the puffs from each house's chimney top.

const MAT_SMOKE: u32 = 19u;

fn gbuf(id: u32, tone: f32, ao: f32) -> vec4<f32> {
    return vec4<f32>(f32(id) / 255.0, clamp(0.5 + tone * 0.125, 0.0, 1.0), 0.0, clamp(ao, 0.0, 0.45));
}

struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,
    tile_rect: vec4<f32>,
    focus: vec4<f32>,
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir, w: art_px_m
    world: vec4<f32>,     // x: tile_res
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    hearth: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;

struct HouseIn {
    @location(2) pos_yaw: vec4<f32>, // local x, local z, yaw, length
    @location(3) dims: vec4<f32>,    // width, wall, roof, door side
    @location(4) seed: vec4<u32>,
}

fn ground(local_xz: vec2<f32>) -> f32 {
    let world_xz = local_xz + u.origin.xz;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let res = i32(u.world.x);
    let t = vec2<i32>(round(uv * (u.world.x - 1.0)));
    return textureLoad(tile_tex, clamp(t, vec2<i32>(0), vec2<i32>(res - 1)), 0).r;
}

// World position of a point given in unit-mesh coordinates (x, z, yw, yr).
fn house_point(unit: vec4<f32>, h: HouseIn) -> vec3<f32> {
    let len = h.pos_yaw.w;
    let wid = h.dims.x;
    let yaw = h.pos_yaw.z;
    let along = vec2<f32>(cos(yaw), sin(yaw));
    let across = vec2<f32>(-sin(yaw), cos(yaw));
    let c = h.pos_yaw.xy;
    let hx = along * len * 0.5;
    let hz = across * wid * 0.5;
    let floor_y = (ground(c + hx + hz) + ground(c + hx - hz) + ground(c - hx + hz) + ground(c - hx - hz)) * 0.25;
    let xz = c + along * (unit.x * len) + across * (unit.y * wid);
    return vec3<f32>(xz.x, floor_y + unit.z * h.dims.y + unit.w * h.dims.z, xz.y);
}

struct GOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) dab: vec4<f32>, // the dab's centre (local m), w = 1
}

// Screen pixels per art pixel: the side of a dab (ART_SCALE in mod.rs).
const ART_PX: f32 = 3.0;

// --- Chimney smoke: pixel puffs that rise, drift downwind, swell and fade (ADR 0028 §5) ---
// Each house sends a column of PUFFS puffs up from its chimney. A puff is a camera-facing
// disc drawn in dabs (art-pixel squares on a grid anchored at its centre) and lit as a
// little sphere, so it takes a lit top and a shaded underside from the smoke ramp. Puff size follows the house scale.

const PUFFS: u32 = 30u;
const WIND: vec2<f32> = vec2<f32>(0.57, -0.82);

struct SOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) q: vec2<f32>,                    // -1..1 across the puff
    @location(1) @interpolate(flat) r_px: f32,    // radius in art pixels
    @location(2) @interpolate(flat) age: f32,
    @location(3) local: vec3<f32>,
}

@vertex
fn vs_smoke(@builtin(vertex_index) vi: u32, h: HouseIn) -> SOut {
    var o: SOut;
    let k = vi / 6u;
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let c = corners[vi % 6u];
    let px = max(u.eye.w, 0.05);
    let scale = h.dims.y / 2.4; // house scale relative to a true-size cottage
    let phase = f32(h.seed.x % 997u) / 997.0;
    let age = fract(f32(k) / f32(PUFFS) + u.focus.w * 0.06 + phase);
    let top = house_point(vec4<f32>(0.34, 0.12, 1.0, 1.3), h);
    // Rises a little, then is carried off downwind as a long thin wisp (hamlet reference).
    let rise = (1.0 - exp(-age * 6.0)) * 3.2 * scale + age * 1.2 * scale;
    let drift = (age * 8.0 + age * age * 3.0) * scale;
    let wobble = sin(age * 9.0 + phase * 6.0) * 0.45 * scale * age;
    let centre = top + vec3<f32>(WIND.x * drift - WIND.y * wobble, rise, WIND.y * drift + WIND.x * wobble);
    // Grow, then shrink away: no alpha, so the puff fades by getting smaller.
    let r_m = (0.22 + 0.75 * age) * scale * sqrt(max(sin(3.14159 * min(age * 1.05, 1.0)), 0.0));
    let r_px = floor(r_m / px + 0.5);
    if r_px < 1.0 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    let bc = u.view_proj * vec4<f32>(centre, 1.0);
    let pxs = vec2<f32>(
        px * (u.view_proj * vec4<f32>(u.cam_right.xyz, 0.0)).x,
        px * (u.view_proj * vec4<f32>(u.cam_up.xyz, 0.0)).y,
    );
    o.clip = vec4<f32>(bc.xy + c * (r_px + 0.5) * pxs, bc.z, 1.0);
    o.local = centre + (u.cam_right.xyz * c.x + u.cam_up.xyz * c.y) * (r_px + 0.5) * px;
    o.q = c * (r_px + 0.5) / r_px;
    o.r_px = r_px;
    o.age = age;
    return o;
}

@fragment
fn fs_smoke(i: SOut) -> GOut {
    // Dabs on a grid anchored at the puff's centre (q = 0): the disc test runs at each dab's
    // centre, so the puff is the same dab disc wherever it drifts.
    let dq = vec2<f32>(dpdx(i.q.x), dpdy(i.q.y));
    let dlx = dpdx(i.local);
    let dly = dpdy(i.local);
    let a = round(i.clip.xy - i.q / dq);
    let to_c = a + (floor((i.clip.xy - a) / ART_PX) + 0.5) * ART_PX - i.clip.xy;
    let q = i.q + to_c * dq;
    if length(q) > 1.0 {
        discard;
    }
    let qn = clamp(q, vec2<f32>(-1.0), vec2<f32>(1.0));
    let z = sqrt(max(1.0 - dot(qn, qn), 0.0));
    // Mostly flat to the camera: a wisp, not a stack of lit balls.
    let n = normalize(u.cam_right.xyz * qn.x * 0.35 + u.cam_up.xyz * (qn.y * 0.35 + 0.4) + u.eye.xyz * z);
    var out: GOut;
    // Older puffs thin out to the light end of the ramp.
    out.albedo = gbuf(MAT_SMOKE, -1.1 + i.age * 0.7, 0.0);
    out.normal = vec4<f32>(n * 0.5 + 0.5, 0.50);
    out.dab = vec4<f32>(i.local + dlx * to_c.x + dly * to_c.y, 1.0);
    return out;
}
