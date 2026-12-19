// Settlement houses (ADR 0028 §4, §8): simple 3D shapes drawn into art pixels with the
// material palettes. One small unit mesh (walls, gables, a two-slope roof with eaves, a
// chimney) is instanced per house and stretched by the house's length, width, wall and roof
// height. Faces are flat-shaded from screen derivatives, so the light pass gives each roof
// slope and wall one clean ramp shade. Output: the G-buffer (`surf_class = 0.92` outlines).

const MAT_ROCK: u32 = 5u;
const MAT_BARK: u32 = 14u;
const MAT_THATCH: u32 = 16u;
const MAT_PLASTER: u32 = 17u;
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

struct VIn {
    // Unit mesh: x along the length (-0.5..0.5), z across the width, and height as
    // `yw * wall + yr * roof`.
    @location(0) unit: vec4<f32>, // x, z, yw, yr
    @location(1) part: u32,       // 0 wall, 1 roof, 2 chimney
}

struct HouseIn {
    @location(2) pos_yaw: vec4<f32>, // local x, local z, yaw, length
    @location(3) dims: vec4<f32>,    // width, wall, roof, door side
    @location(4) seed: vec4<u32>,
}

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) unit: vec3<f32>,  // x, z, height above the floor (m)
    @location(2) @interpolate(flat) part: u32,
    @location(3) @interpolate(flat) door_side: f32,
    @location(4) @interpolate(flat) dims: vec3<f32>, // length, width, wall height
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

fn build(v: VIn, h: HouseIn) -> VOut {
    let len = h.pos_yaw.w;
    let wid = h.dims.x;
    let yaw = h.pos_yaw.z;
    let along = vec2<f32>(cos(yaw), sin(yaw));
    let across = vec2<f32>(-sin(yaw), cos(yaw));
    // Floor level: the mean of the corners, so the house sits into the slope; the walls run
    // down below the floor (unit yw < 0) as a foundation.
    let c = h.pos_yaw.xy;
    let hx = along * len * 0.5;
    let hz = across * wid * 0.5;
    let floor_y = (ground(c + hx + hz) + ground(c + hx - hz) + ground(c - hx + hz) + ground(c - hx - hz)) * 0.25;
    let height = v.unit.z * h.dims.y + v.unit.w * h.dims.z;
    let xz = c + along * (v.unit.x * len) + across * (v.unit.y * wid);
    var o: VOut;
    o.world = vec3<f32>(xz.x, floor_y + height, xz.y);
    o.unit = vec3<f32>(v.unit.x, v.unit.y, height);
    o.part = v.part;
    o.door_side = h.dims.w;
    o.dims = vec3<f32>(len, wid, h.dims.y);
    return o;
}

@vertex
fn vs_house(v: VIn, h: HouseIn) -> VOut {
    var o = build(v, h);
    o.clip = u.view_proj * vec4<f32>(o.world, 1.0);
    return o;
}

@vertex
fn vs_house_shadow(v: VIn, h: HouseIn) -> @builtin(position) vec4<f32> {
    let o = build(v, h);
    return u.sun_view_proj * vec4<f32>(o.world, 1.0);
}

struct GOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
}

@fragment
fn fs_house(i: VOut) -> GOut {
    var n = normalize(cross(dpdx(i.world), dpdy(i.world)));
    if dot(n, u.eye.xyz) < 0.0 {
        n = -n;
    }
    let px = max(u.eye.w, 0.05);
    var mat = MAT_PLASTER;
    var tone = 0.0;
    if i.part == 1u {
        mat = MAT_THATCH;
        // Thatch courses: a darker row every third art pixel down the slope, and a dark
        // drip line along the eaves.
        // Only where the roof is big enough on screen for courses to read as texture.
        if i.dims.y > px * 9.0 {
            let course = i32(floor(i.unit.z / (px * 0.8)));
            if course % 3 == 0 {
                tone = -1.0;
            }
            if abs(i.unit.y) > 0.58 {
                tone = -1.0;
            }
        } else {
            tone = 0.6; // small roofs: one bright, readable shape
        }
    } else if i.part == 2u {
        mat = MAT_ROCK;
    } else {
        // Timber frame: dark corner posts and a sill beam, read as single art pixels.
        let along_m = (0.5 - abs(i.unit.x)) * i.dims.x;
        let across_m = (0.5 - abs(i.unit.y)) * i.dims.y;
        let long_wall = abs(abs(i.unit.y) - 0.5) < 0.01;
        let corner = select(across_m, along_m, long_wall) < px * 0.9;
        if corner || abs(i.unit.z) < px * 0.6 {
            mat = MAT_BARK;
            tone = 0.5;
        }
        // Door on the long side facing the path; small dark windows either side.
        let on_door_side = abs(i.unit.y - 0.5 * i.door_side) < 0.02;
        if on_door_side && abs(i.unit.x) < 0.09 && i.unit.z < i.dims.z * 0.75 && i.unit.z > 0.0 {
            mat = MAT_BARK;
            tone = -1.0;
        }
        if abs(abs(i.unit.y) - 0.5) < 0.02 && abs(abs(i.unit.x) - 0.3) < 0.06
            && i.unit.z > i.dims.z * 0.4 && i.unit.z < i.dims.z * 0.68 {
            mat = MAT_ROCK;
            tone = -3.0;
        }
        if i.unit.z < 0.0 {
            mat = MAT_ROCK; // stone footing where the ground falls away
        }
    }
    var out: GOut;
    out.albedo = gbuf(mat, tone, 0.0);
    out.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    return out;
}

@fragment
fn fs_house_shadow() {}

// --- Chimney smoke: pixel puffs that rise, drift downwind, swell and fade (ADR 0028 §5) ---
// Each house sends a column of PUFFS puffs up from its chimney. A puff is a camera-facing
// disc drawn in whole art pixels and lit as a little sphere, so it takes a lit top and a
// shaded underside from the smoke ramp. Puff size follows the house scale.

const PUFFS: u32 = 30u;
const WIND: vec2<f32> = vec2<f32>(0.57, -0.82);

struct SOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) q: vec2<f32>,                    // -1..1 across the puff
    @location(1) @interpolate(flat) r_px: f32,    // radius in art pixels
    @location(2) @interpolate(flat) age: f32,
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
    // Snap the centre to the art-pixel grid so the disc is the same pixel shape every frame.
    let bc = u.view_proj * vec4<f32>(centre, 1.0);
    let pxs = vec2<f32>(
        px * (u.view_proj * vec4<f32>(u.cam_right.xyz, 0.0)).x,
        px * (u.view_proj * vec4<f32>(u.cam_up.xyz, 0.0)).y,
    );
    let sc = round((bc.xy + 1.0) / pxs) * pxs - 1.0;
    o.clip = vec4<f32>(sc + c * (r_px + 0.5) * pxs, bc.z, 1.0);
    o.q = c * (r_px + 0.5) / r_px;
    o.r_px = r_px;
    o.age = age;
    return o;
}

@fragment
fn fs_smoke(i: SOut) -> GOut {
    // The quad is snapped to the art-pixel grid, so this test runs once per art pixel and
    // gives the same pixel disc every frame.
    if length(i.q) > 1.0 {
        discard;
    }
    let qn = clamp(i.q, vec2<f32>(-1.0), vec2<f32>(1.0));
    let z = sqrt(max(1.0 - dot(qn, qn), 0.0));
    // Mostly flat to the camera: a wisp, not a stack of lit balls.
    let n = normalize(u.cam_right.xyz * qn.x * 0.35 + u.cam_up.xyz * (qn.y * 0.35 + 0.4) + u.eye.xyz * z);
    var out: GOut;
    // Older puffs thin out to the light end of the ramp.
    out.albedo = gbuf(MAT_SMOKE, -1.1 + i.age * 0.7, 0.0);
    out.normal = vec4<f32>(n * 0.5 + 0.5, 0.50);
    return out;
}
