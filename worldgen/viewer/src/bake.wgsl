// Bake a fine height field (texels() samples per cell edge) from the cells, once per world:
// natural coastlines from a continuous field, fine relief, rivers, and tree crowns as part
// of the surface so they are lit and cast shadows like everything else.

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> cells: array<Cell>;
@group(0) @binding(2) var<storage, read_write> heights: array<u32>;   // pack2x16float(ground, water)
@group(0) @binding(3) var<storage, read_write> surface: array<u32>;   // material | canopy << 8 | flags << 16 | kind << 24

// Continuous field value of a cell: land heights above, seabed below the sea.
fn field(c: Cell) -> f32 {
    let scale = g.dims.z;
    let lift = g.look.x;
    if (cflags(c) & IS_LAND) != 0u {
        return lift + max(c.elevation, 0.0) * scale;
    }
    if is_lake(c) {
        return lift + c.water * scale - 0.45;
    }
    return max(c.elevation * scale * 0.3, -3.0) - 0.05;
}

fn field_smooth(p: vec2<f32>) -> vec3<f32> {
    let f = p - 0.5;
    let i = vec2<i32>(floor(f));
    let t = f - floor(f);
    let h00 = field(cell_at(i.x, i.y));
    let h10 = field(cell_at(i.x + 1, i.y));
    let h01 = field(cell_at(i.x, i.y + 1));
    let h11 = field(cell_at(i.x + 1, i.y + 1));
    let h = mix(mix(h00, h10, t.x), mix(h01, h11, t.x), t.y);
    let dx = mix(h10 - h00, h11 - h01, t.y);
    let dz = mix(h01 - h00, h11 - h10, t.x);
    return vec3<f32>(h, dx, dz);
}

// Tree density and kind for a material: (density, kind) with kind 0 conifer, 1 broadleaf,
// 2 rainforest, 3 acacia.
fn trees_for(c: Cell) -> vec2<f32> {
    if (cflags(c) & IS_LAND) == 0u || (cflags(c) & IS_RIVER) != 0u { return vec2<f32>(0.0, 0.0); }
    switch material(c) {
        case 16u: { return vec2<f32>(0.85, 0.0); }
        case 14u: { return vec2<f32>(0.8, 1.0); }
        case 15u: { return vec2<f32>(0.95, 2.0); }
        case 11u: { return vec2<f32>(0.12, 3.0); }
        case 8u: { return vec2<f32>(0.25, 1.0); }
        case 9u, 17u: {
            if c.moisture > 0.55 { return vec2<f32>(0.12, select(1.0, 0.0, c.temperature < 6.0)); }
            return vec2<f32>(0.0, 0.0);
        }
        case 18u: {
            if c.temperature > -2.0 && c.moisture > 0.5 { return vec2<f32>(0.2, 0.0); }
            return vec2<f32>(0.0, 0.0);
        }
        default: { return vec2<f32>(0.0, 0.0); }
    }
}

@compute @workgroup_size(8, 8)
fn bake(@builtin(global_invocation_id) id: vec3<u32>) {
    let s = texels();
    let tw = width() * s;
    let th = height() * s;
    if i32(id.x) >= tw || i32(id.y) >= th { return; }
    let fs = f32(s);
    let p = (vec2<f32>(id.xy) + 0.5) / fs;

    // Domain warp: bends coastlines and borders off the cell grid.
    let q = p * 0.75;
    let pw = p + (vec2<f32>(fbm(q, 101u), fbm(q + 31.7, 203u)) - 0.5) * 1.4;
    let cn = cell_at(i32(floor(pw.x)), i32(floor(pw.y)));
    let sm = field_smooth(pw);
    var ground = sm.x;
    let land = ground > 0.0;

    // Fine relief, rougher on steep ground and in the mountains.
    let slope = min(length(sm.yz), 3.0);
    if land {
        let rough = g.look.y * (0.15 + slope * 0.35);
        // Ridged noise on steep ground (crests and gullies), soft noise on gentle ground.
        let ridge = 1.0 - abs(fbm(pw * 2.3, 401u) * 2.0 - 1.0);
        let soft = fbm(pw * 3.1, 403u) - 0.5;
        let k = smoothstep(0.3, 1.2, slope);
        ground = ground + mix(soft, (ridge * ridge - 0.45) * 1.3, k) * rough + (fbm(pw * 9.0, 409u) - 0.5) * rough * 0.3;
        ground = max(ground, 0.02);
    } else {
        ground = ground + (fbm(pw * 2.0, 421u) - 0.5) * 0.25;
    }

    // Water surface: the sea at 0, lakes at their own level, rivers just above their bed.
    var water = 0.0;
    if is_lake(cn) && (cflags(cn) & IS_LAND) == 0u {
        water = g.look.x + cn.water * g.dims.z - 0.15;
    }
    if land {
        // Rivers: ribbons along each river cell's downstream segment (flow_dir), so they
        // join up into channels; wider with more upstream flow.
        let ci = vec2<i32>(floor(pw));
        var best = 1e9;
        var best_w = 0.0;
        for (var dz = -1; dz <= 1; dz = dz + 1) {
            for (var dx = -1; dx <= 1; dx = dx + 1) {
                let c = cell_at(ci.x + dx, ci.y + dz);
                if (cflags(c) & IS_RIVER) == 0u { continue; }
                let dir = (c.p1 >> 8u) & 0xffu;
                if dir > 7u { continue; }
                var offs = array<vec2<f32>, 8>(
                    vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0), vec2<f32>(-1.0, 1.0),
                    vec2<f32>(-1.0, 0.0), vec2<f32>(-1.0, -1.0), vec2<f32>(0.0, -1.0), vec2<f32>(1.0, -1.0),
                );
                let a = vec2<f32>(f32(ci.x + dx), f32(ci.y + dz)) + 0.5;
                let b = a + offs[dir];
                let ab = b - a;
                let t = clamp(dot(pw - a, ab) / dot(ab, ab), 0.0, 1.0);
                let d = length(pw - (a + ab * t));
                if d < best {
                    best = d;
                    best_w = clamp(log(f32(c.flow) + 1.0) / 18.0, 0.07, 0.4);
                }
            }
        }
        if best < best_w {
            water = sm.x - 0.07;
            ground = min(ground, sm.x - 0.07 - 0.12 * (1.0 - best / best_w) - 0.03);
        }
    }

    // Tree crowns, on a jittered grid in unwarped space.
    var canopy = 0.0;
    var kind = 0.0;
    let ct = trees_for(cn);
    let density = ct.x * g.look.z;
    if density > 0.0 && ground > water + 0.02 {
        kind = ct.y;
        let sp = select(0.36, 0.42, kind == 2.0);
        let gp = p / sp;
        let gi = vec2<i32>(floor(gp));
        var top = 0.0;
        for (var dz = -1; dz <= 1; dz = dz + 1) {
            for (var dx = -1; dx <= 1; dx = dx + 1) {
                let k = gi + vec2<i32>(dx, dz);
                let hh = hash_i(k.x, k.y, 501u);
                if unit(hh) > density { continue; }
                let centre = vec2<f32>(k) + vec2<f32>(unit(hash_i(k.x, k.y, 503u)), unit(hash_i(k.x, k.y, 507u))) * 0.8 + 0.1;
                let size = 0.55 + 0.45 * unit(hash_i(k.x, k.y, 509u));
                // Lumpy, irregular crown outline.
                let off = gp - centre;
                let ang = atan2(off.y, off.x);
                let lump = 1.0 + 0.18 * sin(ang * 3.0 + f32(hh & 15u)) + 0.1 * sin(ang * 5.0 + f32((hh >> 4u) & 15u));
                let r = 0.62 * size * lump;
                let d = length(off) / r;
                if d >= 1.0 { continue; }
                var hgt = 0.0;
                if kind == 0.0 {
                    hgt = (1.0 - d) * 1.5 * size; // pointed conifer
                } else if kind == 3.0 {
                    hgt = select(0.0, 0.55 * size, d < 0.9) + (1.0 - d) * 0.1; // flat acacia crown
                } else {
                    hgt = sqrt(1.0 - d * d) * 0.95 * size; // rounded broadleaf
                }
                top = max(top, hgt);
            }
        }
        canopy = top * sp * 1.1;
        ground = ground + canopy;
    }

    let idx = u32(id.y) * u32(tw) + u32(id.x);
    heights[idx] = pack2x16float(vec2<f32>(ground, water));
    let canopy8 = u32(clamp(canopy * 400.0, 0.0, 255.0));
    surface[idx] = material(cn) | (canopy8 << 8u) | (cflags(cn) << 16u) | (u32(kind) << 24u);
}
