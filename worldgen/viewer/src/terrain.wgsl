// 2.5D isometric terrain in fine voxels. Each world cell is split into S × S sub-columns
// ("voxels"); only the sub-columns in view are drawn. Everything is pulled from a storage
// buffer in the vertex shader (no vertex buffers). Each sub-column emits a top quad and the
// two side walls that face the camera.

struct Globals {
    view_proj: mat4x4<f32>,
    sun: vec4<f32>,         // xyz = direction towards the sun
    dims: vec4<f32>,        // width, height, units per metre, time
    look: vec4<f32>,        // terrace step (0 = off), land lift, grain strength, detail noise
    target_px: vec4<f32>,   // render target width, height, camera zoom, haze strength
    mode: vec4<u32>,        // view mode, wrap_x, wall x sign (0 = -x, 1 = +x), wall z sign
    hover: vec4<i32>,       // hovered cell x, y, enabled, unused
    region: vec4<i32>,      // first sub-column x, z; sub-columns across, down
    detail: vec4<u32>,      // S (sub-columns per cell edge), 0, 0, 0
    pixel: vec4<f32>,       // pixel-art shading on (1/0), outline strength, tree scale, pixels per cell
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

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> cells: array<Cell>;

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

fn is_lake(c: Cell) -> bool { return material(c) == MAT_LAKE || c.water > 0.5; }

// Cell-level surface. Must match `surface_units` in renderer.rs.
fn surface(c: Cell) -> f32 {
    let scale = g.dims.z;
    let lift = g.look.y;
    if (cflags(c) & IS_LAND) == 0u {
        if is_lake(c) {
            return lift + c.water * scale - 0.15;
        }
        return 0.0;
    }
    return lift + max(c.elevation, 0.0) * scale;
}

// Wrapped cell index, or -1 outside the world.
fn cell_index(x: i32, y: i32) -> i32 {
    if y < 0 || y >= height() { return -1; }
    var xx = x;
    if g.mode.y == 1u {
        xx = ((x % width()) + width()) % width();
    } else if x < 0 || x >= width() {
        return -1;
    }
    return y * width() + xx;
}

// Clamped lookup (for smooth interpolation at the edges).
fn surface_clamped(x: i32, y: i32) -> f32 {
    var xx = x;
    if g.mode.y == 0u { xx = clamp(x, 0, width() - 1); }
    let i = cell_index(xx, clamp(y, 0, height() - 1));
    return surface(cells[i]);
}

fn hash2(p: vec2<u32>) -> u32 {
    var h = (p.x * 0x8da6b343u) ^ (p.y * 0xd8163841u);
    h = (h ^ (h >> 13u)) * 0x85ebca6bu;
    h = h ^ (h >> 16u);
    return h;
}

fn hash_i(x: i32, z: i32, salt: u32) -> u32 {
    return hash2(vec2<u32>(u32(x + 1048576) ^ salt, u32(z + 1048576) + salt * 7919u));
}

fn unit(h: u32) -> f32 { return f32(h & 0xffffu) / 65535.0; }

// Bilinear surface between cell centres, at continuous cell coordinates (px, pz).
// Returns (height, dh/dx, dh/dz). Must match `surface_smooth` in renderer.rs.
fn smooth_surface(px: f32, pz: f32) -> vec3<f32> {
    let fx = px - 0.5;
    let fz = pz - 0.5;
    let ix = i32(floor(fx));
    let iz = i32(floor(fz));
    let tx = fx - floor(fx);
    let tz = fz - floor(fz);
    let h00 = surface_clamped(ix, iz);
    let h10 = surface_clamped(ix + 1, iz);
    let h01 = surface_clamped(ix, iz + 1);
    let h11 = surface_clamped(ix + 1, iz + 1);
    let h = mix(mix(h00, h10, tx), mix(h01, h11, tx), tz);
    let dx = mix(h10 - h00, h11 - h01, tz);
    let dz = mix(h01 - h00, h11 - h10, tx);
    return vec3<f32>(h, dx, dz);
}

struct Column {
    valid: bool,
    cell: u32,
    h: f32,
    grad: vec2<f32>,
    land: bool,
};

const BASE: f32 = -3.0;

// One voxel column at sub-column (sx, sz).
fn column(sx: i32, sz: i32) -> Column {
    var col: Column;
    let s = i32(g.detail.x);
    let fs = f32(s);
    // Centre of the sub-column in cell units, jittered for choosing its cell, so that
    // borders between materials (and coastlines) dither into pixels.
    let cx = (f32(sx) + 0.5) / fs;
    let cz = (f32(sz) + 0.5) / fs;
    var jx = cx;
    var jz = cz;
    if s > 1 {
        let amp = 0.55;
        jx = cx + (unit(hash_i(sx, sz, 17u)) - 0.5) * amp + (unit(hash_i(sx >> 1u, sz >> 1u, 3u)) - 0.5) * amp;
        jz = cz + (unit(hash_i(sx, sz, 29u)) - 0.5) * amp + (unit(hash_i(sx >> 1u, sz >> 1u, 5u)) - 0.5) * amp;
    }
    let ci = cell_index(i32(floor(jx)), i32(floor(jz)));
    if ci < 0 {
        col.valid = false;
        col.h = BASE;
        return col;
    }
    col.valid = true;
    col.cell = u32(ci);
    let c = cells[ci];
    let f = cflags(c);
    col.land = (f & IS_LAND) != 0u;
    if !col.land {
        col.h = surface(c);
        col.grad = vec2<f32>(0.0);
        return col;
    }
    var sm = vec3<f32>(surface(c), 0.0, 0.0);
    if s > 1 { sm = smooth_surface(cx, cz); }
    var h = sm.x;
    // Fine relief: rougher on steep ground.
    let rough = g.look.w * (0.4 + min(length(sm.yz), 2.0));
    h = h + (unit(hash_i(sx, sz, 41u)) - 0.5) * rough * 0.25;
    let step = g.look.x;
    if step > 0.0 {
        h = floor(h / step) * step;
    }
    h = max(h, g.look.y * 0.6);
    if (f & IS_RIVER) != 0u {
        h = h - 0.12;
    }
    col.h = h;
    col.grad = sm.yz;
    return col;
}

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) @interpolate(flat) normal: vec3<f32>,
    @location(2) @interpolate(flat) cell: u32,
    @location(3) @interpolate(flat) face: u32, // 0 = top, 1 = wall
    @location(4) depth_below_top: f32,
    @location(5) @interpolate(flat) vox: u32,  // per-voxel hash
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VOut {
    var out: VOut;
    let idx = vi / 18u;
    let local = vi % 18u;
    let face = local / 6u; // 0 top, 1 x wall, 2 z wall
    let corner = local % 6u;
    let w = u32(g.region.z);
    let sx = g.region.x + i32(idx % w);
    let sz = g.region.y + i32(idx / w);
    let col = column(sx, sz);
    if !col.valid {
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0); // outside the clip volume
        return out;
    }
    let fs = f32(g.detail.x);
    let vs = 1.0 / fs; // voxel size in cell units

    var uv = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let q = uv[corner];
    let ox = f32(sx) * vs;
    let oz = f32(sz) * vs;
    let top = col.h;

    var p = vec3<f32>(0.0);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    var below = 0.0;
    if face == 0u {
        p = vec3<f32>(ox + q.x * vs, top, oz + q.y * vs);
        if col.land {
            n = normalize(vec3<f32>(-col.grad.x, 1.0, -col.grad.y));
        }
    } else {
        var dx = 0;
        var dz = 0;
        if face == 1u {
            dx = select(-1, 1, g.mode.z == 1u);
        } else {
            dz = select(-1, 1, g.mode.w == 1u);
        }
        let nb = column(sx + dx, sz + dz);
        let bottom = min(nb.h, top);
        let y = mix(top, bottom, q.y);
        below = top - y;
        if face == 1u {
            let wx = select(0.0, vs, dx > 0);
            p = vec3<f32>(ox + wx, y, oz + q.x * vs);
            n = vec3<f32>(f32(dx), 0.0, 0.0);
        } else {
            let wz = select(0.0, vs, dz > 0);
            p = vec3<f32>(ox + q.x * vs, y, oz + wz);
            n = vec3<f32>(0.0, 0.0, f32(dz));
        }
    }
    out.clip = g.view_proj * vec4<f32>(p, 1.0);
    out.world = p;
    out.normal = n;
    out.cell = col.cell;
    out.face = select(1u, 0u, face == 0u);
    out.depth_below_top = below;
    out.vox = hash_i(sx, sz, 77u);
    return out;
}

// ---------- sky ----------

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) vi: u32) -> SkyOut {
    var out: SkyOut;
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    out.clip = vec4<f32>(p * 2.0 - 1.0, 1.0, 1.0);
    out.uv = vec2<f32>(p.x, 1.0 - p.y);
    return out;
}

fn haze_colour() -> vec3<f32> { return vec3<f32>(0.62, 0.72, 0.80); }

fn vignette(px: vec2<f32>) -> f32 {
    if g.pixel.x > 0.5 { return 1.0; }
    let uv = px / g.target_px.xy - 0.5;
    return 1.0 - dot(uv, uv) * 0.55;
}

// 4x4 ordered (Bayer) dither threshold in [0, 1).
fn bayer(px: vec2<f32>) -> f32 {
    let x = u32(px.x) & 3u;
    let y = u32(px.y) & 3u;
    var m = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);
    return (f32(m[y * 4u + x]) + 0.5) / 16.0;
}

// Pixel-art colour: reduce to a few levels per channel with ordered dithering.
fn posterize(col: vec3<f32>, px: vec2<f32>) -> vec3<f32> {
    if g.pixel.x < 0.5 { return col; }
    let levels = 14.0;
    return floor(col * levels + bayer(px)) / levels;
}

// Lighting in flat bands (pixel art) or smooth.
fn band(x: f32, px: vec2<f32>) -> f32 {
    if g.pixel.x < 0.5 { return x; }
    let steps = 3.0;
    return floor(x * steps + bayer(px) * 0.6 + 0.2) / steps;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let top = vec3<f32>(0.20, 0.32, 0.50);
    let col = mix(haze_colour(), top, smoothstep(0.0, 1.0, 1.0 - in.uv.y));
    return vec4<f32>(posterize(col * vignette(in.clip.xy), in.clip.xy), 1.0);
}

// ---------- colour ----------


fn hash_colour(v: u32) -> vec3<f32> {
    let h = hash2(vec2<u32>(v, v * 7u + 3u));
    return vec3<f32>(f32(h & 0xffu), f32((h >> 8u) & 0xffu), f32((h >> 16u) & 0xffu)) / 255.0 * 0.75 + 0.2;
}

fn rgb(r: f32, g: f32, b: f32) -> vec3<f32> { return vec3<f32>(r, g, b) / 255.0; }

fn material_colour(m: u32) -> vec3<f32> {
    switch m {
        case 0u: { return rgb(24.0, 34.0, 86.0); }     // deep ocean
        case 1u: { return rgb(32.0, 66.0, 132.0); }    // ocean
        case 2u: { return rgb(48.0, 160.0, 170.0); }   // coastal shelf
        case 3u: { return rgb(56.0, 120.0, 170.0); }   // inland lake
        case 4u: { return rgb(70.0, 140.0, 200.0); }   // river
        case 5u: { return rgb(220.0, 236.0, 244.0); }  // sea ice
        case 6u: { return rgb(232.0, 212.0, 150.0); }  // sand
        case 7u: { return rgb(150.0, 160.0, 82.0); }   // alluvium
        case 8u: { return rgb(86.0, 116.0, 74.0); }    // marsh
        case 9u: { return rgb(122.0, 172.0, 76.0); }   // grassland
        case 10u: { return rgb(178.0, 176.0, 88.0); }  // farmland plain
        case 11u: { return rgb(196.0, 178.0, 96.0); }  // savanna
        case 12u: { return rgb(170.0, 160.0, 104.0); } // steppe
        case 13u: { return rgb(226.0, 190.0, 128.0); } // desert
        case 14u: { return rgb(54.0, 124.0, 58.0); }   // temperate forest
        case 15u: { return rgb(30.0, 104.0, 46.0); }   // tropical rainforest
        case 16u: { return rgb(44.0, 92.0, 70.0); }    // boreal forest
        case 17u: { return rgb(150.0, 152.0, 128.0); } // tundra
        case 18u: { return rgb(128.0, 112.0, 96.0); }  // highland rock
        case 19u: { return rgb(110.0, 100.0, 98.0); }  // mountain peak
        case 20u: { return rgb(236.0, 240.0, 246.0); } // alpine snow
        case 21u: { return rgb(196.0, 226.0, 240.0); } // glacier ice
        default: { return rgb(255.0, 0.0, 255.0); }
    }
}

fn water_colour(depth_m: f32) -> vec3<f32> {
    let shelf = rgb(64.0, 196.0, 190.0);
    let mid = rgb(30.0, 88.0, 160.0);
    let deep = rgb(22.0, 30.0, 84.0);
    let t1 = smoothstep(0.0, 400.0, depth_m);
    let t2 = smoothstep(400.0, 4000.0, depth_m);
    return mix(mix(shelf, mid, t1), deep, t2);
}

fn ramp(t: f32, a: vec3<f32>, b: vec3<f32>, c: vec3<f32>) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0);
    if x < 0.5 { return mix(a, b, x * 2.0); }
    return mix(b, c, x * 2.0 - 1.0);
}

fn hypsometric(e: f32) -> vec3<f32> {
    if e <= 0.0 {
        return mix(rgb(120.0, 180.0, 230.0), rgb(10.0, 20.0, 70.0), clamp(-e / 5000.0, 0.0, 1.0));
    }
    let t = clamp(e / 4500.0, 0.0, 1.0);
    if t < 0.35 { return mix(rgb(70.0, 140.0, 70.0), rgb(200.0, 200.0, 110.0), t / 0.35); }
    if t < 0.7 { return mix(rgb(200.0, 200.0, 110.0), rgb(150.0, 100.0, 70.0), (t - 0.35) / 0.35); }
    return mix(rgb(150.0, 100.0, 70.0), rgb(250.0, 250.0, 250.0), (t - 0.7) / 0.3);
}

fn base_colour(c: Cell, ci: u32) -> vec3<f32> {
    let f = cflags(c);
    let land = (f & IS_LAND) != 0u;
    let mode = g.mode.x;
    switch mode {
        case 1u: { // elevation & bathymetry
            return hypsometric(c.elevation);
        }
        case 2u: { // tectonic plates
            var col = hash_colour(plate(c) + 11u);
            if !land { col = col * 0.6; }
            return col;
        }
        case 3u: { // temperature
            let t = (c.temperature + 25.0) / 60.0;
            var col = ramp(t, rgb(60.0, 80.0, 220.0), rgb(240.0, 240.0, 200.0), rgb(220.0, 50.0, 30.0));
            if !land { col = mix(col, rgb(20.0, 30.0, 60.0), 0.45); }
            return col;
        }
        case 4u: { // moisture
            var col = ramp(c.moisture, rgb(200.0, 150.0, 80.0), rgb(120.0, 200.0, 110.0), rgb(30.0, 80.0, 200.0));
            if !land { col = mix(col, rgb(20.0, 30.0, 60.0), 0.6); }
            return col;
        }
        case 5u: { // basins & drainage
            if !land { return hash_colour(c.basin * 13u + 5u); }
            let r = clamp(log(f32(c.flow) + 1.0) / 9.0, 0.0, 1.0);
            return mix(rgb(70.0, 70.0, 70.0), rgb(110.0, 200.0, 255.0), r * r);
        }
        case 6u: { // resources by era
            var col = select(rgb(30.0, 40.0, 70.0), rgb(70.0, 70.0, 70.0), land);
            let r = resources(c);
            if (r & 1u) != 0u { col = rgb(130.0, 190.0, 80.0); }  // food
            if (r & 2u) != 0u { col = rgb(40.0, 110.0, 50.0); }   // timber
            if (r & 4u) != 0u { col = rgb(180.0, 180.0, 190.0); } // stone
            if (r & 8u) != 0u { col = rgb(200.0, 90.0, 60.0); }   // iron
            if (r & 16u) != 0u { col = rgb(20.0, 20.0, 20.0); }   // coal
            if (r & 32u) != 0u { col = rgb(170.0, 60.0, 200.0); } // oil
            return col;
        }
        case 7u: { // biome
            return hash_colour(biome(c) * 31u + 2u);
        }
        default: {}
    }
    // Composite.
    let m = material(c);
    if !land {
        var col = water_colour(max(c.water - c.elevation, 0.0));
        if (f & IS_COAST) != 0u { col = mix(col, rgb(200.0, 240.0, 235.0), 0.25); }
        if (f & SEASONAL_ICE) != 0u { col = mix(col, rgb(225.0, 238.0, 245.0), 0.55); }
        return col;
    }
    if (f & IS_RIVER) != 0u || m == MAT_RIVER {
        return rgb(64.0, 136.0, 200.0);
    }
    var col = material_colour(m);
    // Gentle biome blending: drier is warmer and paler, wetter is deeper.
    col = col * (0.92 + 0.16 * c.moisture);
    col = mix(col, col * vec3<f32>(1.06, 1.0, 0.92), clamp(c.temperature / 30.0, 0.0, 1.0) * 0.4);
    return col;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    let c = cells[in.cell];
    let f = cflags(c);
    let land = (f & IS_LAND) != 0u;
    var col = base_colour(c, in.cell);

    // Walls: a grassy lip, then soil and rock strata (only in the composite view).
    if in.face == 1u && land && g.mode.x == 0u {
        let lip = 0.12;
        if in.depth_below_top > lip {
            let soil = rgb(122.0, 92.0, 66.0);
            let rock = rgb(98.0, 88.0, 84.0);
            col = mix(soil, rock, smoothstep(0.3, 2.0, in.depth_below_top));
            let band = u32(floor(in.world.y * 6.0) + 1000.0);
            col = col * (0.9 + 0.1 * unit(hash2(vec2<u32>(band, in.vox & 3u))));
        }
    }

    // Per-voxel variation: stable, from the voxel hash and the cell's shade_seed.
    let strength = g.look.z;
    let v = unit(in.vox) - 0.5;
    col = col * (1.0 + v * strength * select(0.08, 0.16, land));
    col = col * (1.0 + (f32(shade(c)) / 255.0 - 0.5) * 0.05);

    // Lighting.
    let sun = normalize(g.sun.xyz);
    let lambert = band(max(dot(in.normal, sun), 0.0), in.clip.xy);
    var light = 0.50 + 0.65 * lambert;
    if !land && in.face == 0u { light = 0.92 + 0.12 * lambert; }
    col = col * light;

    // Water glint (subtle, animated).
    if !land && in.face == 0u && g.mode.x == 0u {
        let gp = vec2<u32>(vec2<i32>(floor(in.world.xz * f32(g.detail.x) * 1.5) + 100000.0));
        let h = hash2(gp + vec2<u32>(u32(g.dims.w * 1.5), 0u));
        if (h & 0x3ffu) < 5u { col = col + vec3<f32>(0.16); }
    }

    // Hovered cell highlight.
    if g.hover.z == 1 {
        let hx = ((g.hover.x % width()) + width()) % width();
        if i32(in.cell) == g.hover.y * width() + hx {
            col = mix(col, vec3<f32>(1.0, 1.0, 0.6), 0.35);
        }
    }

    // Atmospheric haze with distance from the camera's focus, then a soft vignette.
    let dist = (in.clip.z - 0.5) * 5999.0;
    let zoom = g.target_px.z;
    var haze = smoothstep(-zoom * 0.3, zoom * 2.5, dist) * g.target_px.w;
    if g.pixel.x > 0.5 { haze = floor(haze * 4.0 + bayer(in.clip.xy)) / 4.0; }
    col = mix(col, haze_colour(), haze);
    col = col * vignette(in.clip.xy);
    return vec4<f32>(posterize(col, in.clip.xy), 1.0);
}

// ---------- tree sprites ----------
// Upright billboards that always face the camera, drawn as tiny procedural pixel-art sprites.

struct TreeIn {
    @location(0) pos: vec3<f32>,   // base of the trunk
    @location(1) kind: u32,        // 0 conifer, 1 broadleaf, 2 rainforest, 3 palm/savanna
    @location(2) seed: u32,
};

struct TreeOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) kind: u32,
    @location(2) @interpolate(flat) seed: u32,
    @location(3) world: vec3<f32>,
};

const SPRITE_W: f32 = 9.0;
const SPRITE_H: f32 = 13.0;

@vertex
fn vs_tree(v: TreeIn, @builtin(vertex_index) vi: u32) -> TreeOut {
    var out: TreeOut;
    // Hide sprites when they would be only a few pixels tall.
    if g.pixel.w * g.pixel.z < 5.0 {
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, 0.0), vec2<f32>(0.5, 0.0), vec2<f32>(0.5, 1.0),
        vec2<f32>(-0.5, 0.0), vec2<f32>(0.5, 1.0), vec2<f32>(-0.5, 1.0),
    );
    let c = corners[vi];
    // Camera right vector from the view-projection (row 0 of the view rotation).
    let vp = g.view_proj;
    let right = normalize(vec3<f32>(vp[0].x, vp[1].x, vp[2].x));
    let size = g.pixel.z * (0.85 + 0.3 * unit(v.seed));
    let w = size * SPRITE_W / SPRITE_H;
    let p = v.pos + right * c.x * w + vec3<f32>(0.0, c.y * size, 0.0);
    out.clip = g.view_proj * vec4<f32>(p, 1.0);
    // Pull sprites slightly towards the camera so they sit on the ground they stand on.
    out.clip.z = out.clip.z - 0.00004;
    out.uv = vec2<f32>(c.x + 0.5, 1.0 - c.y);
    out.kind = v.kind;
    out.seed = v.seed;
    out.world = p;
    return out;
}

@fragment
fn fs_tree(in: TreeOut) -> @location(0) vec4<f32> {
    // Sprite texel coordinates: x in 0..9, y in 0..13 (0 = top).
    let t = floor(in.uv * vec2<f32>(SPRITE_W, SPRITE_H));
    let x = t.x - 4.0; // -4..4
    let y = t.y;
    var inside = false;
    var trunk = false;
    var shade = 0.0;
    switch in.kind {
        case 0u: { // conifer: stacked triangle
            let half = floor(y * 0.42);
            inside = y < 11.0 && abs(x) <= half;
            trunk = y >= 11.0 && abs(x) < 1.0;
        }
        case 3u: { // savanna acacia: flat crown on a thin trunk
            inside = y >= 2.0 && y <= 5.0 && abs(x) <= 4.0 - select(0.0, 1.0, y == 2.0 || y == 5.0);
            trunk = y > 5.0 && abs(x) < 1.0;
        }
        default: { // broadleaf / rainforest: round crown
            let r = select(3.6, 4.4, in.kind == 2u);
            let cy = select(4.5, 4.0, in.kind == 2u);
            inside = (x * x + (y - cy) * (y - cy)) <= r * r;
            trunk = y > cy + 2.0 && abs(x) < 1.0;
        }
    }
    if !inside && !trunk { discard; }
    var base = vec3<f32>(0.0);
    switch in.kind {
        case 0u: { base = rgb(40.0, 92.0, 66.0); }
        case 2u: { base = rgb(30.0, 110.0, 44.0); }
        case 3u: { base = rgb(118.0, 132.0, 56.0); }
        default: { base = rgb(62.0, 130.0, 58.0); }
    }
    base = base * (0.9 + 0.2 * unit(in.seed >> 3u));
    if trunk && !inside { base = rgb(92.0, 64.0, 44.0); }
    // Light from the upper left of the sprite, dark outline on its right and bottom edge.
    let lit = select(0.82, 1.12, x < 0.0 && !trunk);
    var col = base * lit;
    if inside && (x >= 2.0 && (hash2(vec2<u32>(u32(t.x), u32(t.y) + in.seed)) & 3u) == 0u) {
        col = col * 0.8;
    }
    let dist = (in.clip.z - 0.5) * 5999.0;
    let zoom = g.target_px.z;
    var haze = smoothstep(-zoom * 0.3, zoom * 2.5, dist) * g.target_px.w;
    if g.pixel.x > 0.5 { haze = floor(haze * 4.0 + bayer(in.clip.xy)) / 4.0; }
    col = mix(col, haze_colour(), haze);
    return vec4<f32>(posterize(col, in.clip.xy), 1.0);
}
