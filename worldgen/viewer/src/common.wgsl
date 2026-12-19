// Shared by bake.wgsl and march.wgsl (concatenated in renderer.rs).

struct Globals {
    view_proj: mat4x4<f32>,
    sun: vec4<f32>,         // xyz = direction towards the sun
    dims: vec4<f32>,        // world width, height (cells), units per metre, time
    look: vec4<f32>,        // land lift, roughness, forest amount, texture grain
    target_px: vec4<f32>,   // render target width, height, camera zoom, haze strength
    mode: vec4<u32>,        // view mode, wrap_x (unused: 0), texels per cell, pixel-art
    hover: vec4<i32>,       // hovered cell x, y, enabled, unused
    extra: vec4<f32>,       // highest surface, lowest surface, shadows (0/1), tree sprite scale (0 = hidden)
    inv_view_proj: mat4x4<f32>,
};

struct Cell {
    elevation: f32,
    water: f32,
    temperature: f32,
    moisture: f32,
    p0: u32, // material | biome << 8 | flags << 16 | shade << 24
    p1: u32, // resources | flow_dir << 8 | plate << 16
    basin: u32,
    flow: u32,
};

const IS_LAND: u32 = 1u;
const IS_COAST: u32 = 2u;
const IS_RIVER: u32 = 4u;
const IS_ESTUARY: u32 = 8u;
const SEASONAL_ICE: u32 = 128u;
const MAT_RIVER: u32 = 4u;
const MAT_LAKE: u32 = 3u;

fn material(c: Cell) -> u32 { return c.p0 & 0xffu; }
fn biome(c: Cell) -> u32 { return (c.p0 >> 8u) & 0xffu; }
fn cflags(c: Cell) -> u32 { return (c.p0 >> 16u) & 0xffu; }
fn shade(c: Cell) -> u32 { return (c.p0 >> 24u) & 0xffu; }
fn resources(c: Cell) -> u32 { return c.p1 & 0xffu; }
fn plate(c: Cell) -> u32 { return (c.p1 >> 16u) & 0xffffu; }

fn width() -> i32 { return i32(g.dims.x); }
fn height() -> i32 { return i32(g.dims.y); }
fn texels() -> i32 { return i32(g.mode.z); }

fn cell_at(x: i32, z: i32) -> Cell {
    let cx = clamp(x, 0, width() - 1);
    let cz = clamp(z, 0, height() - 1);
    return cells[cz * width() + cx];
}

fn is_lake(c: Cell) -> bool { return material(c) == MAT_LAKE || c.water > 0.5; }

fn hash2(p: vec2<u32>) -> u32 {
    var h = (p.x * 0x8da6b343u) ^ (p.y * 0xd8163841u);
    h = (h ^ (h >> 13u)) * 0x85ebca6bu;
    h = h ^ (h >> 16u);
    return h;
}

fn hash_i(x: i32, z: i32, salt: u32) -> u32 {
    return hash2(vec2<u32>(u32(x + 1048576) ^ (salt * 0x9e3779b9u), u32(z + 1048576) + salt * 7919u));
}

fn unit(h: u32) -> f32 { return f32(h & 0xffffu) / 65535.0; }

fn vnoise(p: vec2<f32>, salt: u32) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let ix = i32(i.x);
    let iz = i32(i.y);
    let a = unit(hash_i(ix, iz, salt));
    let b = unit(hash_i(ix + 1, iz, salt));
    let c = unit(hash_i(ix, iz + 1, salt));
    let d = unit(hash_i(ix + 1, iz + 1, salt));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p: vec2<f32>, salt: u32) -> f32 {
    return vnoise(p, salt) * 0.5 + vnoise(p * 2.03 + 17.0, salt + 1u) * 0.3 + vnoise(p * 4.1 + 41.0, salt + 2u) * 0.2;
}

fn rgb(r: f32, g: f32, b: f32) -> vec3<f32> { return vec3<f32>(r, g, b) / 255.0; }
