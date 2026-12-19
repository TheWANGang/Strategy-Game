// Discrete stepped-column voxel close tier (ADR 0029 hybrid foundation).
// Samples the EXACT SAME cached `tile_tex` (bed_height, water_surface, signed_bank_dist, moisture)
// as CDLOD — zero duplicated world truth. Materializes real flat-topped columns with exposed
// vertical side faces showing physical geology (topsoil cap -> subsoil -> wet bank -> rock strata).

const NO_WATER: f32 = -1.0e5;

struct Frame {
    view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: floating origin, w: col_step_m (horizontal column size)
    tile_rect: vec4<f32>, // xy: tile min corner (m), zw: tile span (m)
    focus: vec4<f32>,     // xyz: focus local, w: vert_step_m (vertical voxel step)
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir, w: grid_side
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>, // xyz: camera right, w: tree_scale
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;
@group(0) @binding(2) var tile_samp: sampler;
@group(0) @binding(3) var shadow_map: texture_depth_2d;
@group(0) @binding(4) var shadow_samp: sampler_comparison;

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local_pos: vec3<f32>,
    @location(1) world_xz: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) @interpolate(flat) top_y: f32,
    @location(4) @interpolate(flat) bed_raw: f32,
    @location(5) @interpolate(flat) water_y: f32,
    @location(6) @interpolate(flat) bank_dist: f32,
    @location(7) @interpolate(flat) moist: f32,
}

struct GOut {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec4<f32>,
}

fn hash2(c: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x9E3779B1u) ^ (bitcast<u32>(c.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

fn sample_tile(world_xz: vec2<f32>) -> vec4<f32> {
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fc = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fc));
    let t = fc - vec2<f32>(i0);
    let a = textureLoad(tile_tex, clamp(i0, vec2<i32>(0), vec2<i32>(max_i)), 0);
    let b = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 0), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let c = textureLoad(tile_tex, clamp(i0 + vec2<i32>(0, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let d = textureLoad(tile_tex, clamp(i0 + vec2<i32>(1, 1), vec2<i32>(0), vec2<i32>(max_i)), 0);
    let elev = mix(mix(a.r, b.r, t.x), mix(c.r, d.r, t.x), t.y);
    let bdist = mix(mix(a.b, b.b, t.x), mix(c.b, d.b, t.x), t.y);
    let moist = mix(mix(a.a, b.a, t.x), mix(c.a, d.a, t.x), t.y);
    let nearest = select(select(a.g, b.g, t.x > 0.5), select(c.g, d.g, t.x > 0.5), t.y > 0.5);
    return vec4<f32>(elev, nearest, bdist, moist);
}

// 5 visible faces of a unit column (top + 4 sides): 30 vertices (10 triangles).
fn box_vert(vi: u32) -> vec3<f32> {
    // Faces: 0=top(+Y), 1=+X, 2=-X, 3=+Z, 4=-Z
    let face = vi / 6u;
    let k = vi % 6u;
    var q = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let uv = q[k];
    if face == 0u { return vec3<f32>(uv.x, 1.0, 1.0 - uv.y); } // +Y
    if face == 1u { return vec3<f32>(1.0, uv.y, 1.0 - uv.x); } // +X
    if face == 2u { return vec3<f32>(0.0, uv.y, uv.x); }       // -X
    if face == 3u { return vec3<f32>(uv.x, uv.y, 1.0); }       // +Z
    return vec3<f32>(1.0 - uv.x, uv.y, 0.0);                   // -Z
}

fn box_norm(vi: u32) -> vec3<f32> {
    let face = vi / 6u;
    if face == 0u { return vec3<f32>(0.0, 1.0, 0.0); }
    if face == 1u { return vec3<f32>(1.0, 0.0, 0.0); }
    if face == 2u { return vec3<f32>(-1.0, 0.0, 0.0); }
    if face == 3u { return vec3<f32>(0.0, 0.0, 1.0); }
    return vec3<f32>(0.0, 0.0, -1.0);
}

fn build_col(vi: u32, ii: u32, for_shadow: bool) -> VOut {
    var o: VOut;
    let side = u32(u.eye.w);
    let ix = i32(ii % side) - i32(side / 2u);
    let iz = i32(ii / side) - i32(side / 2u);

    let col_m = u.origin.w;
    let step_y = u.focus.w;

    // Snap column centres to canonical world integer cells so nothing crawls when panning.
    let base_cell = floor((u.origin.xz + u.focus.xz) / col_m);
    let cell_w = vec2<i32>(i32(base_cell.x) + ix, i32(base_cell.y) + iz);
    let world_xz = (vec2<f32>(cell_w) + 0.5) * col_m;

    if any(world_xz < vec2<f32>(0.0)) || any(world_xz > u.world.yz) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }

    let s = sample_tile(world_xz);
    let bed_raw = s.r;
    let water_raw = s.g;
    let bank_dist = s.b;
    let moist = s.a;

    // Quantize terrain height onto real discrete geological strata steps.
    let is_water = water_raw > NO_WATER * 0.5 && water_raw >= bed_raw - 0.1;
    let bed_q = floor(bed_raw / step_y + 0.5) * step_y;
    let water_q = select(NO_WATER, floor(water_raw / step_y + 0.5) * step_y, is_water);
    let top_y = select(bed_q, max(bed_q, water_q), is_water);

    // Column extends deeply down beneath neighbouring minima so side cuts never leave gaps.
    let base_y = top_y - max(step_y * 16.0, 48.0);
    let bv = box_vert(vi);
    let local_min_xz = world_xz - u.origin.xz - vec2<f32>(col_m * 0.5);
    let pos = vec3<f32>(
        local_min_xz.x + bv.x * col_m,
        mix(base_y, top_y, bv.y),
        local_min_xz.y + bv.z * col_m,
    );

    o.local_pos = pos;
    o.world_xz = world_xz;
    o.normal = box_norm(vi);
    o.top_y = top_y;
    o.bed_raw = bed_raw;
    o.water_y = water_raw;
    o.bank_dist = bank_dist;
    o.moist = moist;
    if for_shadow {
        o.clip = u.sun_view_proj * vec4<f32>(pos, 1.0);
    } else {
        o.clip = u.view_proj * vec4<f32>(pos, 1.0);
    }
    return o;
}

@vertex
fn vs_voxel(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    return build_col(vi, ii, false);
}

@vertex
fn vs_voxel_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> @builtin(position) vec4<f32> {
    return build_col(vi, ii, true).clip;
}

fn sunlit(local_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    let s = u.sun_view_proj * vec4<f32>(local_pos + n * 1.6, 1.0);
    let uv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || s.z > 1.0 {
        return 1.0;
    }
    return textureSampleCompareLevel(shadow_map, shadow_samp, uv, s.z - 0.0020);
}

fn shade_light(albedo: vec3<f32>, sun_dot: f32, sh: f32, up_k: f32) -> vec3<f32> {
    let shadow_tint = albedo * vec3<f32>(0.34, 0.41, 0.54) + vec3<f32>(0.015, 0.022, 0.055);
    let lit_tint = albedo * vec3<f32>(1.10, 1.06, 0.92) + vec3<f32>(0.03, 0.024, 0.005);
    return mix(shadow_tint, lit_tint, smoothstep(0.08, 0.72, sun_dot * sh * 0.92 + up_k * 0.16));
}

@fragment
fn fs_voxel(i: VOut) -> GOut {
    let col_m = u.origin.w;
    let step_y = u.focus.w;
    let cell_i = vec2<i32>(floor(i.world_xz / col_m));
    let jitter = (hash2(cell_i, 17u) - 0.5) * 0.09;
    let jitter2 = hash2(cell_i, 31u);

    let is_water = i.water_y > NO_WATER * 0.5 && i.water_y >= i.bed_raw - 0.1;
    let is_top = i.normal.y > 0.5;
    let depth_from_top = i.top_y - i.local_pos.y;

    var albedo: vec3<f32>;
    var kind = 1.0;

    // Shared real-world surface palette so gentle terrace sides match their top material (2/2.5D calm).
    let desert = vec3<f32>(0.68, 0.59, 0.44);
    let steppe = vec3<f32>(0.60, 0.55, 0.40);
    let meadow = vec3<f32>(0.47, 0.57, 0.32);
    let forest = vec3<f32>(0.30, 0.42, 0.24);
    let sand = vec3<f32>(0.76, 0.69, 0.53);
    let mud = vec3<f32>(0.29, 0.24, 0.19);
    let snow = vec3<f32>(0.90, 0.93, 0.96);

    var land_base = desert;
    if i.moist > 0.26 { land_base = steppe; }
    if i.moist > 0.42 { land_base = meadow; }
    if i.moist > 0.64 { land_base = forest; }
    let is_sand = i.bed_raw < 20.0 && i.moist < 0.72;
    if is_sand {
        land_base = sand;
    }
    if i.bank_dist < 16.0 {
        land_base = mud;
    } else if i.bank_dist < 85.0 {
        land_base = mix(land_base, vec3<f32>(0.34, 0.48, 0.24), 0.60);
    }
    if i.bed_raw > 2000.0 {
        land_base = snow;
    }

    if is_water && is_top {
        // Real discrete water column surface tinted by true hydrological depth + quiet horizontal sheen.
        let depth = max(i.water_y - i.bed_raw, 0.0);
        let foam = vec3<f32>(0.80, 0.89, 0.92);
        let shallow = vec3<f32>(0.27, 0.57, 0.69);
        let mid = vec3<f32>(0.16, 0.39, 0.60);
        let deep = vec3<f32>(0.10, 0.23, 0.44);
        let is_river = i.bank_dist < 8.0;
        if is_river {
            albedo = mix(mid, shallow, select(0.28, 0.62, i.bank_dist > -4.0));
            if jitter2 > 0.90 {
                albedo = mix(albedo, vec3<f32>(0.58, 0.79, 0.86), 0.38); // calm current glint
            }
        } else if depth < 2.2 {
            albedo = foam;
        } else if depth < 24.0 {
            albedo = shallow;
        } else if depth < 120.0 {
            albedo = mid;
        } else {
            albedo = deep;
        }
        albedo *= 1.0 + jitter * 0.35;
        kind = 0.33;
    } else if is_top {
        albedo = land_base * (1.0 + jitter * 0.9);
        // Real-world grounded micro-soul: grass tuft clusters, rare wildflower notes, beach pebbles.
        if is_sand && i.bed_raw < 10.0 && jitter2 > 0.88 {
            albedo *= vec3<f32>(0.88, 0.85, 0.79); // damp coastal pebble
        } else if !is_sand && i.moist > 0.42 && i.bank_dist > 18.0 && i.bed_raw < 1200.0 {
            if jitter2 > 0.84 {
                albedo *= vec3<f32>(0.87, 0.95, 0.80); // darker grass clump
            } else if jitter2 < 0.025 {
                albedo = mix(albedo, vec3<f32>(0.88, 0.84, 0.60), 0.55); // quiet sunlit wildflower note
            }
        }
    } else {
        // 2/2.5D restraint: match gentle slope sides to their surface material (no Lego contour rings!).
        // Only expose dark earth on real carved riverbanks and stratified rock on real vertical cliffs.
        let strata_band = i32(floor(i.local_pos.y / max(step_y, 1.0)));
        let strata_tone = hash2(vec2<i32>(strata_band, 7), 91u);
        let rock_slate = vec3<f32>(0.37, 0.36, 0.37);
        let rock_ochre = vec3<f32>(0.55, 0.48, 0.39);
        let wet_bank = vec3<f32>(0.22, 0.19, 0.15);

        if is_water {
            albedo = vec3<f32>(0.14, 0.34, 0.53);
            kind = 0.33;
        } else if i.bank_dist < 18.0 && depth_from_top < step_y * 2.5 {
            albedo = wet_bank; // carved damp mud riverbank
        } else if depth_from_top > step_y * 3.0 {
            albedo = mix(rock_slate, rock_ochre, smoothstep(0.25, 0.75, strata_tone)); // real cliff face
        } else if is_sand {
            albedo = sand * 0.91; // soft warm damp sand step
        } else {
            albedo = land_base * 0.88; // soft olive/moss slope step
        }
        albedo *= 0.97 + jitter * 0.3;
    }

    let sun_dot = max(dot(i.normal, u.sun.xyz), 0.0);
    let sh = sunlit(i.local_pos, i.normal);
    // Keep gentle slope side-faces luminous in 2/2.5D instead of collapsing into dark contour ink.
    let up_fill = select(i.normal.y, 0.72, !is_top && i.bank_dist >= 18.0 && depth_from_top <= step_y * 3.0);
    var col = shade_light(albedo, sun_dot, sh, up_fill);

    // Subtle distance haze keeps horizons calm.
    let haze_col = vec3<f32>(0.58, 0.70, 0.83);
    let along = dot(i.local_pos - u.focus.xyz, u.eye.xyz);
    let far = clamp(-along / (u.sun.w * 2.6 + 1.0), 0.0, 1.0);
    col = mix(col, haze_col, far * 0.32);

    var out: GOut;
    out.colour = vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    out.normal = vec4<f32>(i.normal * 0.5 + 0.5, kind);
    return out;
}
