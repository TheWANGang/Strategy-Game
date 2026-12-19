// 2.5D isometric terrain: every cell is a column, pulled from a storage buffer in the
// vertex shader (no vertex buffers). Each cell emits a top quad and the two side walls
// that face the camera.

struct Globals {
    view_proj: mat4x4<f32>,
    sun: vec4<f32>,         // xyz = direction towards the sun
    dims: vec4<f32>,        // width, height, units per metre, time
    look: vec4<f32>,        // terrace step (0 = off), land lift, pixel grain, unused
    target_px: vec4<f32>,   // render target width, height, 0, 0
    mode: vec4<u32>,        // view mode, wrap_x, wall x sign (0 = -x, 1 = +x), wall z sign
    hover: vec4<i32>,       // hovered cell x, y, enabled, unused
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

// Must match `surface_units` in renderer.rs.
fn surface(c: Cell) -> f32 {
    let scale = g.dims.z;
    let lift = g.look.y;
    let f = cflags(c);
    if (f & IS_LAND) == 0u {
        if material(c) == MAT_LAKE || c.water > 0.5 {
            return lift + c.water * scale - 0.15;
        }
        return 0.0;
    }
    var h = lift + max(c.elevation, 0.0) * scale;
    let step = g.look.x;
    if step > 0.0 {
        h = max(lift, floor(h / step) * step);
    }
    if (f & IS_RIVER) != 0u {
        h = h - 0.12;
    }
    return h;
}

// Returns -1 for out of bounds (no neighbour); otherwise the wrapped index.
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

fn surface_at(x: i32, y: i32, fallback: f32) -> f32 {
    let i = cell_index(x, y);
    if i < 0 { return fallback; }
    return surface(cells[i]);
}

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) @interpolate(flat) normal: vec3<f32>,
    @location(2) @interpolate(flat) cell: u32,
    @location(3) @interpolate(flat) face: u32, // 0 = top, 1 = wall
    @location(4) depth_below_top: f32,
};

const BASE: f32 = -3.0;

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) inst: u32) -> VOut {
    var out: VOut;
    let ci = vi / 18u;
    let local = vi % 18u;
    let face = local / 6u; // 0 top, 1 x wall, 2 z wall
    let corner = local % 6u;
    let cx = i32(ci % u32(width()));
    let cy = i32(ci / u32(width()));
    let c = cells[ci];
    let top = surface(c);

    // Quad corners (u, v) in [0,1]^2, two triangles.
    var uv = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let q = uv[corner];
    let x_off = (f32(inst) - select(0.0, 1.0, g.mode.y == 1u)) * f32(width());
    let ox = f32(cx) + x_off;
    let oz = f32(cy);

    var p = vec3<f32>(0.0);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    var below = 0.0;
    if face == 0u {
        p = vec3<f32>(ox + q.x, top, oz + q.y);
        if (cflags(c) & IS_LAND) != 0u {
            // Hillshade normal from neighbouring surfaces (central differences).
            let hl = surface_at(cx - 1, cy, top);
            let hr = surface_at(cx + 1, cy, top);
            let hu = surface_at(cx, cy - 1, top);
            let hd = surface_at(cx, cy + 1, top);
            n = normalize(vec3<f32>(hl - hr, 2.0, hu - hd));
        }
    } else {
        // Wall towards the neighbour on the camera side, from the neighbour's surface up to ours.
        var dx = 0;
        var dz = 0;
        if face == 1u {
            dx = select(-1, 1, g.mode.z == 1u);
        } else {
            dz = select(-1, 1, g.mode.w == 1u);
        }
        let bottom = min(surface_at(cx + dx, cy + dz, BASE), top);
        let y = mix(top, bottom, q.y);
        below = top - y;
        if face == 1u {
            let wx = select(0.0, 1.0, dx > 0);
            p = vec3<f32>(ox + wx, y, oz + q.x);
            n = vec3<f32>(f32(dx), 0.0, 0.0);
        } else {
            let wz = select(0.0, 1.0, dz > 0);
            p = vec3<f32>(ox + q.x, y, oz + wz);
            n = vec3<f32>(0.0, 0.0, f32(dz));
        }
    }
    out.clip = g.view_proj * vec4<f32>(p, 1.0);
    out.world = p;
    out.normal = n;
    out.cell = ci;
    out.face = select(1u, 0u, face == 0u);
    out.depth_below_top = below;
    return out;
}

// ---------- colour ----------

fn hash2(p: vec2<u32>) -> u32 {
    var h = (p.x * 0x8da6b343u) ^ (p.y * 0xd8163841u);
    h = (h ^ (h >> 13u)) * 0x85ebca6bu;
    h = h ^ (h >> 16u);
    return h;
}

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
        let lip = 0.18;
        if in.depth_below_top > lip {
            let band = floor(in.world.y * 2.0);
            let soil = rgb(122.0, 92.0, 66.0);
            let rock = rgb(98.0, 88.0, 84.0);
            let t = smoothstep(0.5, 3.0, in.depth_below_top);
            col = mix(soil, rock, t);
            col = col * (0.92 + 0.08 * f32(hash2(vec2<u32>(u32(band + 1000.0), 7u)) & 1u));
        }
    }

    // Per-pixel grain: a few sub-texels per cell, stable (no shimmer), from shade_seed + position.
    let grain = g.look.z;
    if grain > 0.0 {
        let gp = vec2<u32>(vec2<i32>(floor((in.world.xz + in.world.yy * 0.5) * grain) + 100000.0));
        let h = hash2(gp ^ vec2<u32>(shade(c) * 2654435761u, shade(c)));
        let j = (f32(h & 0xffu) / 255.0 - 0.5) * select(0.05, 0.11, land);
        col = col * (1.0 + j);
    }
    let sj = (f32(shade(c)) / 255.0 - 0.5) * 0.06;
    col = col * (1.0 + sj);

    // Lighting.
    let sun = normalize(g.sun.xyz);
    let lambert = max(dot(in.normal, sun), 0.0);
    var light = 0.52 + 0.62 * lambert;
    if !land && in.face == 0u { light = 0.9 + 0.15 * lambert; }
    col = col * light;

    // Water glint (subtle, animated).
    if !land && in.face == 0u && g.mode.x == 0u {
        let gp = vec2<u32>(vec2<i32>(floor(in.world.xz * 3.0) + 100000.0));
        let h = hash2(gp + vec2<u32>(u32(g.dims.w * 1.5), 0u));
        if (h & 0x3ffu) < 6u { col = col + vec3<f32>(0.18); }
    }

    // Hovered cell outline.
    if g.hover.z == 1 {
        let hx = ((g.hover.x % width()) + width()) % width();
        if i32(in.cell) == g.hover.y * width() + hx {
            col = mix(col, vec3<f32>(1.0, 1.0, 0.6), 0.45);
        }
    }
    return vec4<f32>(col, 1.0);
}
