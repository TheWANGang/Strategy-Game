// Unified CDLOD carrier + Orthographic View-Ray Micro-Relief Surfacer (ADR 0029).
// Outputs a DEMODULATED art-pixel G-buffer:
//   g_albedo: rgb = unlit discrete material sRGB colour, a = micro-pocket self-shade (0..0.45)
//   g_normal: xyz = encoded world + micro-relief normal, w = surface class (0.20 water, 0.50 land, 0.76 cliff/crag)
//
// Close views march a 6-step orthographic view ray through an analytical world-anchored 2.5D
// micro-volume field (overlapping rounded grass clumps, sedge tussocks, crag bedrock ribs, and
// river/ford cobbles), resolving every art pixel to ONE discrete MaterialId. As `art_px_m` widens,
// micro-relief attenuates smoothly by Imhof/Töpfer generalization into a calm painted relief map.

const NO_WATER: f32 = -1.0e5;

struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    origin: vec4<f32>,    // xyz: canonical origin_m, w: grid_res
    tile_rect: vec4<f32>, // xy: tile canonical min corner (m), zw: tile span (m)
    focus: vec4<f32>,     // xyz: focus local, w: time (s)
    sun: vec4<f32>,       // xyz: sun dir, w: half_width_m
    eye: vec4<f32>,       // xyz: eye dir (target -> camera), w: art_px_m
    world: vec4<f32>,     // x: tile_res, y: world_w_m, z: world_h_m, w: sea_level_m
    cam_right: vec4<f32>, // xyz: camera right, w: topfer_keep
    cam_up: vec4<f32>,    // xyz: camera up, w: shadow_texel
    hearth: vec4<f32>,    // xyz: nearest settlement hearth (local), w: active (0/1)
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var tile_tex: texture_2d<f32>;
@group(0) @binding(2) var tile_samp: sampler;

struct VertIn {
    @location(0) grid_uv: vec2<f32>,
}

struct NodeIn {
    @location(1) origin_local_xz: vec2<f32>,
    @location(2) size_m: f32,
    @location(3) lod: f32,
    @location(4) morph_start_m: f32,
    @location(5) morph_end_m: f32,
}

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local_pos: vec3<f32>,
    @location(1) world_xz: vec2<f32>,
}

struct GOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
}

fn hash2(c: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x9E3779B1u) ^ (bitcast<u32>(c.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

fn vnoise(q: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash2(i, salt);
    let b = hash2(i + vec2<i32>(1, 0), salt);
    let c = hash2(i + vec2<i32>(0, 1), salt);
    let d = hash2(i + vec2<i32>(1, 1), salt);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn sample_tile(world_xz: vec2<f32>) -> vec4<f32> {
    let res = i32(u.world.x);
    let max_i = res - 1;
    let uv = clamp((world_xz - u.tile_rect.xy) / u.tile_rect.zw, vec2<f32>(0.0), vec2<f32>(1.0));
    let fcoord = uv * (u.world.x - 1.0);
    let i0 = vec2<i32>(floor(fcoord));
    let t = fcoord - vec2<f32>(i0);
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

@vertex
fn vs_cdlod_shadow(v: VertIn, n: NodeIn) -> @builtin(position) vec4<f32> {
    let res = u.origin.w;
    var local_xz = n.origin_local_xz + v.grid_uv * n.size_m;
    let d = length(local_xz - u.focus.xz);
    let morph_k = clamp((d - n.morph_start_m) / max(n.morph_end_m - n.morph_start_m, 1.0), 0.0, 1.0);
    let frac_part = fract(v.grid_uv * res * 0.5) * 2.0 / res;
    local_xz -= frac_part * n.size_m * morph_k;
    let world_xz = clamp(local_xz + u.origin.xz, vec2<f32>(0.0), u.world.yz);
    let clamped_local = world_xz - u.origin.xz;
    let s = sample_tile(world_xz);
    let y = select(s.r, max(s.r, s.g), s.g > NO_WATER * 0.5);
    return u.sun_view_proj * vec4<f32>(clamped_local.x, y, clamped_local.y, 1.0);
}

@vertex
fn vs_cdlod(v: VertIn, n: NodeIn) -> VOut {
    let res = u.origin.w;
    var local_xz = n.origin_local_xz + v.grid_uv * n.size_m;
    let d = length(local_xz - u.focus.xz);
    let morph_k = clamp((d - n.morph_start_m) / max(n.morph_end_m - n.morph_start_m, 1.0), 0.0, 1.0);
    let frac_part = fract(v.grid_uv * res * 0.5) * 2.0 / res;
    local_xz -= frac_part * n.size_m * morph_k;

    let world_xz = clamp(local_xz + u.origin.xz, vec2<f32>(0.0), u.world.yz);
    let clamped_local = world_xz - u.origin.xz;
    let s = sample_tile(world_xz);
    let y = select(s.r, max(s.r, s.g), s.g > NO_WATER * 0.5);

    var o: VOut;
    o.local_pos = vec3<f32>(clamped_local.x, y, clamped_local.y);
    o.world_xz = world_xz;
    o.clip = u.view_proj * vec4<f32>(o.local_pos, 1.0);
    return o;
}

struct MicroSample {
    h: f32,
    grad: vec2<f32>,
    cell_seed: f32,
    cell_tone: f32,
    is_stone: bool,
}

// Analytical 2.5D overlapping volumetric clump & cobble field anchored in canonical world metres.
// Evaluates a 2x2 cellular dome neighborhood so rounded grass cushions, sedge tussocks, and
// river/crag stones physically overlap each other along the oblique view ray (ADR 0028 §7).
fn eval_micro_clumps(xz: vec2<f32>, cell_m: f32, stone_prob: f32) -> MicroSample {
    let q = xz / cell_m;
    let base = vec2<i32>(floor(q));
    var best_h = 0.0;
    var best_g = vec2<f32>(0.0);
    var best_seed = 0.5;
    var best_tone = 0.5;
    var best_stone = false;

    for (var dz = 0; dz <= 1; dz++) {
        for (var dx = 0; dx <= 1; dx++) {
            let c = base + vec2<i32>(dx, dz);
            let jx = hash2(c, 13u);
            let jz = hash2(c, 29u);
            let seed = hash2(c, 47u);
            let tone = hash2(c, 67u);
            let centre = (vec2<f32>(c) + vec2<f32>(0.18 + jx * 0.64, 0.18 + jz * 0.64)) * cell_m;
            let diff = xz - centre;
            let is_st = seed < stone_prob;
            let rad = cell_m * select(0.58 + tone * 0.24, 0.44 + tone * 0.22, is_st);
            let r2 = dot(diff, diff) / max(rad * rad, 1e-3);
            if r2 < 1.0 {
                // Rounded cushion dome for vegetation tufts; firmer faceted dome for stones/cobbles.
                let profile = select(sqrt(1.0 - r2), (1.0 - r2) * 1.12, is_st);
                let peak = select(0.55 + tone * 0.45, 0.62 + tone * 0.50, is_st);
                let h = profile * peak;
                if h > best_h {
                    best_h = h;
                    best_g = -diff / max(rad * rad * max(profile, 0.22), 1e-3) * peak;
                    best_seed = seed;
                    best_tone = tone;
                    best_stone = is_st;
                }
            }
        }
    }
    return MicroSample(best_h, best_g, best_seed, best_tone, best_stone);
}

@fragment
fn fs_cdlod(i: VOut) -> GOut {
    let s = sample_tile(i.world_xz);
    let bed = s.r;
    let water = s.g;
    let bank_dist = s.b;
    let eco_moist = s.a;

    // 5-tap stencil on cached `tile_tex`: gives both surface normal AND Laplacian concavity
    // (`concav > 0` = soil-collecting swale/hollow; `concav < 0` = thin-soil rocky knoll/crag).
    let step_m = max(u.tile_rect.z / max(u.world.x, 1.0), 1.0);
    let s_e = sample_tile(i.world_xz + vec2<f32>(step_m, 0.0));
    let s_w = sample_tile(i.world_xz - vec2<f32>(step_m, 0.0));
    let s_n = sample_tile(i.world_xz + vec2<f32>(0.0, step_m));
    let s_s = sample_tile(i.world_xz - vec2<f32>(0.0, step_m));

    var n = normalize(vec3<f32>(s_w.r - s_e.r, 2.0 * step_m, s_s.r - s_n.r));
    let slope = 1.0 - n.y;
    let laplacian = (s_e.r + s_w.r + s_n.r + s_s.r - 4.0 * bed) / max(step_m * 0.35, 1.0);
    let concav = clamp(laplacian, -1.0, 1.0);

    // Annual solar insolation aspect (south-west sunny slopes warmer/drier; north-east cooler/mossy).
    let insolation = dot(n.xz, normalize(vec2<f32>(-0.55, 0.83)));

    let is_water = water > NO_WATER * 0.5 && water >= bed - 0.05;
    let art_px_m = max(u.eye.w, 0.25);
    // Smooth Imhof generalization: volumetric micro-relief is vivid up close and fades out cleanly
    // before clumps shrink below an art pixel (zero sub-pixel aliasing!).
    let micro_vis = 1.0 - smoothstep(1.6, 5.2, art_px_m);

    // Calm macro landform variation.
    let macro_patch = vnoise(i.world_xz / 340.0, 3u) * 0.65 + vnoise(i.world_xz / 115.0, 5u) * 0.35 - 0.5;
    let broad_patch = vnoise(i.world_xz / 1200.0, 9u) - 0.5;

    var out: GOut;

    if is_water {
        let depth = max(water - bed, 0.0);
        let foam = vec3<f32>(0.79, 0.88, 0.91);
        let ford_riffle = vec3<f32>(0.34, 0.56, 0.62);
        let shallow = vec3<f32>(0.25, 0.53, 0.66);
        let mid = vec3<f32>(0.15, 0.38, 0.58);
        let deep = vec3<f32>(0.09, 0.22, 0.43);

        let swell = vnoise(i.world_xz / 210.0, 7u) - 0.5;
        let d_eff = depth + swell * 5.0;
        let is_river = bank_dist < 8.0;

        var w_col = deep;
        var w_shade = 0.0;
        var w_norm = vec3<f32>(0.0, 1.0, 0.0);

        if is_river {
            // Shallow gravel fords (< 0.95 m) reveal submerged river cobbles & white riffle crests!
            if depth < 0.95 && micro_vis > 0.05 {
                let cob = eval_micro_clumps(i.world_xz, 3.2, 0.75);
                if cob.is_stone && cob.h > 0.38 {
                    let stone_c = mix(vec3<f32>(0.38, 0.37, 0.35), vec3<f32>(0.52, 0.48, 0.41), cob.cell_tone);
                    w_col = mix(ford_riffle, stone_c, 0.58 * micro_vis);
                    w_norm = normalize(vec3<f32>(-cob.grad.x * 0.35, 1.0, -cob.grad.y * 0.35));
                } else {
                    w_col = mix(ford_riffle, foam, select(0.0, 0.45 * micro_vis, cob.cell_tone > 0.74));
                }
            } else {
                w_col = mix(mid, shallow, smoothstep(-18.0, 2.0, bank_dist));
                if bank_dist > -2.6 {
                    w_col = mix(w_col, vec3<f32>(0.21, 0.28, 0.23), 0.44);
                    w_shade = 0.14;
                }
            }
        } else if depth < 1.8 {
            w_col = foam;
        } else if d_eff < 24.0 {
            w_col = shallow;
        } else if d_eff < 120.0 {
            w_col = mid;
        } else {
            w_col = deep;
        }

        out.albedo = vec4<f32>(w_col, w_shade);
        out.normal = vec4<f32>(w_norm * 0.5 + 0.5, 0.20);
        return out;
    }

    // --- Physical Discrete Material Palette (earthy, cohesive, zero neon glare) ---
    let mat_sand       = vec3<f32>(0.76, 0.69, 0.53);
    let mat_wet_mud    = vec3<f32>(0.28, 0.24, 0.19);
    let mat_peat_swale = vec3<f32>(0.33, 0.43, 0.24);
    let mat_loam_soil  = vec3<f32>(0.47, 0.39, 0.29);
    let mat_desert     = vec3<f32>(0.69, 0.60, 0.45);
    let mat_steppe     = vec3<f32>(0.60, 0.55, 0.40);
    let mat_meadow_a   = vec3<f32>(0.48, 0.58, 0.33);
    let mat_meadow_b   = vec3<f32>(0.42, 0.53, 0.29);
    let mat_forest_duff= vec3<f32>(0.30, 0.42, 0.24);
    let mat_heather    = vec3<f32>(0.49, 0.45, 0.35);
    let mat_wildflower = vec3<f32>(0.84, 0.79, 0.52);
    let mat_slate_rock = vec3<f32>(0.40, 0.39, 0.39);
    let mat_ochre_rock = vec3<f32>(0.59, 0.51, 0.42);
    let mat_snow       = vec3<f32>(0.91, 0.93, 0.96);

    // Effective site ecology from TWI moisture, regolith concavity, and solar aspect.
    let eff_moist = clamp(eco_moist + concav * 0.14 - insolation * 0.05, 0.0, 1.0);
    let crag_exposure = clamp(-concav * 1.35 + slope * 1.6 - eff_moist * 0.35, 0.0, 1.0);
    let rock_edge = 0.20 + 0.07 * vnoise(i.world_xz / 310.0, 85u);
    let is_cliff = slope > rock_edge;

    // --- Policarpo 6-Step Orthographic View-Ray Micro-Relief March (Close Playable Views) ---
    // Keep sandy beaches calm and serene; concentrate exposed stones on real crags, cliffs, and river gravel bars.
    let clump_cell_m = 3.6;
    let is_beach_zone = bed < 20.0 && eff_moist < 0.72;
    let stone_prob = clamp(
        crag_exposure * 0.42
        + select(0.0, 0.22, bank_dist < 16.0 && !is_beach_zone)
        + select(0.0, 0.025, is_beach_zone && bed < 8.0),
        0.005,
        0.65,
    );

    var ray_xz = i.world_xz;
    var micro = MicroSample(0.0, vec2<f32>(0.0), hash2(vec2<i32>(floor(i.world_xz / clump_cell_m)), 47u), 0.5, false);
    var micro_amp = 0.0;
    var micro_pocket_ao = 0.0;

    if micro_vis > 0.01 && !is_cliff {
        // Vegetation clumps grow lush in moist TWI swales, shorter on dry steppe, low cobbles on shores.
        micro_amp = micro_vis * mix(0.45, 1.35, smoothstep(0.22, 0.72, eff_moist));
        if bed < 20.0 && eff_moist < 0.70 {
            micro_amp = micro_vis * 0.35;
        }
        // Trace from top of micro-canopy (`h = 1`) down to soil (`h = 0`) along oblique eye ray.
        let ray_span_xz = (u.eye.xz / max(u.eye.y, 0.35)) * micro_amp;
        var hit_t = 0.0;
        for (var st = 0; st < 6; st++) {
            let h_test = 1.0 - f32(st) / 5.0;
            let p_xz = i.world_xz + ray_span_xz * h_test;
            let ms = eval_micro_clumps(p_xz, clump_cell_m, stone_prob);
            if ms.h >= h_test {
                micro = ms;
                ray_xz = p_xz;
                hit_t = h_test;
                break;
            }
        }
        if hit_t == 0.0 {
            micro = eval_micro_clumps(i.world_xz, clump_cell_m, stone_prob);
        }
        // Tilt normal by volumetric dome gradient so each pixel clump catches real 3D sun & shade!
        n = normalize(vec3<f32>(
            n.x - micro.grad.x * micro_amp * 0.52,
            n.y,
            n.z - micro.grad.y * micro_amp * 0.52,
        ));
        // Deepen root crevices between overlapping clumps (`micro.h` near 0).
        micro_pocket_ao = (1.0 - smoothstep(0.08, 0.58, micro.h)) * 0.24 * micro_vis;
    }

    // --- Discrete Material Resolution (Noita / ADR 0028 §3 Spatial Interleaving) ---
    // Every pixel picks ONE clean physical material using `micro.cell_seed` at transition borders
    // so tufts encroach onto sand/soil and stones scatter across crags without RGB mud.
    let pick = (micro.cell_seed - 0.5) * 0.16 * micro_vis + macro_patch * 0.05;
    var albedo = mat_desert;
    var surf_class = 0.50;

    if is_cliff {
        // Stratified sedimentary cliff ledges (alternating warm sandstone & cool slate beds).
        let strata_y = bed + vnoise(i.world_xz / 340.0, 86u) * 38.0;
        let ledge = fract(strata_y / 14.0);
        let strata_band = sin(strata_y * 0.052) * 0.5 + 0.5;
        albedo = select(mat_slate_rock, mat_ochre_rock, strata_band > 0.46);
        if micro_vis > 0.05 && ledge < 0.16 {
            micro_pocket_ao = 0.22 * micro_vis; // crisp horizontal bedding crevice
        }
        surf_class = 0.76;
    } else if micro.is_stone && micro_vis > 0.15 && micro.h > 0.18 {
        // Discrete exposed fieldstone, crag rib, or river/beach cobble!
        albedo = select(mat_slate_rock, mat_ochre_rock, micro.cell_tone > 0.52);
        surf_class = 0.76;
    } else if bed + pick * 35.0 < 20.0 && eff_moist < 0.72 {
        // Sandy beach with encroaching dune grass tufts along the upper shore.
        albedo = mat_sand;
    } else if bank_dist + pick * 18.0 < 13.0 {
        // Damp alluvial riverbank mud.
        albedo = mat_wet_mud;
    } else if micro_vis > 0.25 && micro.h < 0.07 && eff_moist < 0.54 {
        // Loam / earth glimpsed subtly in deep gaps between drier steppe tufts.
        albedo = mix(mat_loam_soil, mat_steppe, 0.45);
    } else {
        // Physical biome & plateau TWI mosaic (defeats blank plateaus organically!).
        let m_pick = eff_moist + pick * 0.75;
        if crag_exposure > 0.58 && m_pick < 0.46 {
            albedo = mat_heather; // windswept upland heath / dry knoll
        } else if m_pick < 0.22 {
            albedo = mat_desert;
        } else if m_pick < 0.36 {
            albedo = mat_steppe;
        } else if m_pick < 0.62 {
            albedo = select(mat_meadow_a, mat_meadow_b, micro.cell_tone > 0.52);
            // Rare sunlit wildflower grace notes in lush sheltered meadows only.
            if micro_vis > 0.45 && eff_moist > 0.48 && micro.h > 0.72 && micro.cell_tone > 0.988 && insolation > -0.05 {
                albedo = mat_wildflower;
            }
        } else if concav > 0.10 && slope < 0.08 {
            albedo = mat_peat_swale; // damp TWI sedge/peat hollow on plateaus & valley floors
        } else {
            albedo = mat_forest_duff;
        }

        if bank_dist < 88.0 {
            let rip_in = bank_dist + (micro.cell_seed - 0.5) * 24.0;
            if rip_in < 54.0 {
                albedo = select(mat_peat_swale, mat_meadow_b, micro.cell_tone > 0.55);
            }
        }
    }

    // Alpine snowdrifts pooling first in concave hollows (`concav * 190.0`) before bare ridges.
    let snow_line = 2080.0 - concav * 190.0 + macro_patch * 320.0 + broad_patch * 220.0;
    if bed + pick * 180.0 > snow_line && n.y > 0.45 {
        albedo = mat_snow;
    }

    // Quiet, cohesive world-space tonal breath (never per-pixel static).
    let clump_breath = (micro.cell_tone - 0.5) * 0.07 * micro_vis;
    albedo *= (1.0 + broad_patch * 0.09) * (1.0 + macro_patch * 0.09 + clump_breath);

    out.albedo = vec4<f32>(clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(micro_pocket_ao, 0.0, 0.45));
    out.normal = vec4<f32>(n * 0.5 + 0.5, surf_class);
    return out;
}
