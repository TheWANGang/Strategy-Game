// Trace every screen pixel through the baked height field: no geometry, so the surface is
// continuous and every pixel gets its own material texture, light and shadow.

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> cells: array<Cell>;
@group(0) @binding(2) var<storage, read> heights: array<u32>;
@group(0) @binding(3) var<storage, read> surface: array<u32>;

fn tex_dims() -> vec2<i32> { return vec2<i32>(width() * texels(), height() * texels()); }

fn load_hw(x: i32, z: i32) -> vec2<f32> {
    let d = tex_dims();
    let i = clamp(z, 0, d.y - 1) * d.x + clamp(x, 0, d.x - 1);
    return unpack2x16float(heights[i]);
}

// Bilinear (ground, water) at world position (cells).
fn sample_hw(p: vec2<f32>) -> vec2<f32> {
    let f = p * f32(texels()) - 0.5;
    let i = vec2<i32>(floor(f));
    let t = f - floor(f);
    let a = load_hw(i.x, i.y);
    let b = load_hw(i.x + 1, i.y);
    let c = load_hw(i.x, i.y + 1);
    let d = load_hw(i.x + 1, i.y + 1);
    return mix(mix(a, b, t.x), mix(c, d, t.x), t.y);
}

fn visible_height(p: vec2<f32>, water_surface: bool) -> f32 {
    let hw = sample_hw(p);
    return select(hw.x, hw.y, water_surface);
}

fn inside(p: vec2<f32>) -> bool {
    return p.x >= 0.0 && p.y >= 0.0 && p.x < g.dims.x && p.y < g.dims.y;
}

fn surf(p: vec2<f32>) -> f32 {
    if !inside(p) { return -100.0; }
    let hw = sample_hw(p);
    return max(hw.x, hw.y);
}

fn load_surface(p: vec2<f32>) -> u32 {
    let d = tex_dims();
    let t = vec2<i32>(floor(p * f32(texels())));
    return surface[clamp(t.y, 0, d.y - 1) * d.x + clamp(t.x, 0, d.x - 1)];
}

struct VOut {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VOut {
    var out: VOut;
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    out.clip = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

struct FOut {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

fn bayer(px: vec2<f32>) -> f32 {
    let x = u32(px.x) & 3u;
    let y = u32(px.y) & 3u;
    var m = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);
    return (f32(m[y * 4u + x]) + 0.5) / 16.0;
}

fn finish(col: vec3<f32>, px: vec2<f32>) -> vec3<f32> {
    if g.mode.w == 0u { return col; }
    let levels = 28.0;
    return floor(col * levels + bayer(px)) / levels;
}

fn sky(px: vec2<f32>) -> vec3<f32> {
    let v = px.y / g.target_px.y;
    return mix(rgb(70.0, 96.0, 128.0), rgb(150.0, 172.0, 186.0), v);
}

fn haze_colour() -> vec3<f32> { return rgb(168.0, 186.0, 196.0); }

// ---------- materials: a texture per material, at roughly pixel scale ----------

fn grain(p: vec2<f32>, scale: f32, salt: u32) -> f32 {
    let q = vec2<i32>(floor(p * scale));
    return unit(hash_i(q.x, q.y, salt)) - 0.5;
}

fn land_colour(m: u32, p: vec2<f32>, h: f32, n: vec3<f32>, c: Cell) -> vec3<f32> {
    let gs = f32(texels()) * 2.0;
    let gr = grain(p, gs, 7u) * g.look.w;
    let macro_v = fbm(p * 0.9, 811u) - 0.5;
    let steep = 1.0 - n.y;
    var col = vec3<f32>(0.0);
    switch m {
        case 6u: { // sand: warm, with ripples
            let rip = sin(p.x * 9.0 + p.y * 5.0 + fbm(p * 2.0, 3u) * 6.0) * 0.5 + 0.5;
            col = mix(rgb(222.0, 200.0, 146.0), rgb(236.0, 220.0, 170.0), rip) * (1.0 + gr * 0.12);
        }
        case 7u: { col = mix(rgb(128.0, 142.0, 74.0), rgb(150.0, 150.0, 84.0), macro_v + 0.5); } // alluvium
        case 8u: { // marsh: patchy greens and wet dark pools
            col = mix(rgb(78.0, 104.0, 66.0), rgb(104.0, 122.0, 70.0), fbm(p * 4.0, 5u));
            if fbm(p * 6.0, 9u) < 0.36 { col = rgb(58.0, 82.0, 76.0); }
        }
        case 9u: { col = mix(rgb(104.0, 150.0, 64.0), rgb(136.0, 170.0, 72.0), fbm(p * 2.5, 11u)); } // grassland
        case 10u: { // farmland: soft field patchwork
            let f = vec2<i32>(floor(p * 2.2 + vec2<f32>(fbm(p, 13u), fbm(p + 9.0, 13u)) * 0.8));
            let k = unit(hash_i(f.x, f.y, 17u));
            col = mix(rgb(150.0, 160.0, 76.0), rgb(196.0, 176.0, 96.0), k);
        }
        case 11u: { col = mix(rgb(190.0, 170.0, 92.0), rgb(166.0, 160.0, 84.0), fbm(p * 2.0, 19u)); } // savanna
        case 12u: { col = mix(rgb(168.0, 158.0, 102.0), rgb(146.0, 146.0, 96.0), fbm(p * 2.0, 23u)); } // steppe
        case 13u: { // desert: dunes
            let dune = sin(p.x * 3.0 + p.y * 1.3 + fbm(p * 1.2, 29u) * 5.0) * 0.5 + 0.5;
            col = mix(rgb(214.0, 172.0, 112.0), rgb(236.0, 200.0, 140.0), dune);
        }
        case 14u, 15u, 16u: { // forest floor (crowns are coloured separately)
            col = mix(rgb(56.0, 84.0, 46.0), rgb(72.0, 98.0, 52.0), fbm(p * 3.0, 31u));
        }
        case 17u: { col = mix(rgb(138.0, 140.0, 116.0), rgb(160.0, 150.0, 120.0), fbm(p * 3.0, 37u)); } // tundra
        case 18u, 19u: { // rock: strata that follow height
            let band = fbm(vec2<f32>(h * 7.0, p.x * 0.3 + p.y * 0.3), 41u);
            col = mix(rgb(132.0, 118.0, 104.0), rgb(170.0, 154.0, 134.0), band);
            if m == 19u { col = col * 0.92; }
        }
        case 20u, 21u: { col = mix(rgb(226.0, 232.0, 240.0), rgb(246.0, 248.0, 252.0), fbm(p * 3.0, 43u)); } // snow, glacier
        default: { col = rgb(130.0, 150.0, 90.0); }
    }
    // Steep ground shows bare earth and rock; high ground gets snow caps.
    if m != 20u && m != 21u {
        col = mix(col, mix(rgb(124.0, 104.0, 84.0), rgb(118.0, 110.0, 104.0), fbm(p * 5.0, 47u)), smoothstep(0.35, 0.75, steep));
        let snow_line = 9.5 + c.temperature * 0.35;
        let snow = smoothstep(snow_line, snow_line + 1.0, h + (fbm(p * 2.0, 53u) - 0.5) * 1.2) * smoothstep(0.75, 0.45, steep);
        col = mix(col, rgb(240.0, 244.0, 250.0), snow);
    }
    col = col * (1.0 + gr * 0.14 + macro_v * 0.12);
    return col;
}

fn crown_colour(kind: u32, p: vec2<f32>, canopy: f32) -> vec3<f32> {
    var a = vec3<f32>(0.0);
    var b = vec3<f32>(0.0);
    switch kind {
        case 0u: { a = rgb(30.0, 70.0, 52.0); b = rgb(52.0, 98.0, 66.0); }   // conifer
        case 2u: { a = rgb(26.0, 86.0, 38.0); b = rgb(58.0, 128.0, 50.0); }  // rainforest
        case 3u: { a = rgb(92.0, 112.0, 48.0); b = rgb(128.0, 140.0, 64.0); } // acacia
        default: { a = rgb(44.0, 100.0, 44.0); b = rgb(86.0, 140.0, 58.0); }  // broadleaf
    }
    // Leafy clumps at pixel scale; higher parts of the crown catch more light.
    let leaf = fbm(p * f32(texels()) * 1.6, 61u);
    var col = mix(a, b, clamp(leaf * 0.9 + canopy * 0.6, 0.0, 1.0));
    col = col * (1.0 + grain(p, f32(texels()) * 2.0, 67u) * 0.18 * g.look.w);
    return col;
}

fn hash_colour(v: u32) -> vec3<f32> {
    let h = hash2(vec2<u32>(v, v * 7u + 3u));
    return vec3<f32>(f32(h & 0xffu), f32((h >> 8u) & 0xffu), f32((h >> 16u) & 0xffu)) / 255.0 * 0.75 + 0.2;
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

// Diagnostic views: colour by a data layer of the cell.
fn layer_colour(c: Cell) -> vec3<f32> {
    let land = (cflags(c) & IS_LAND) != 0u;
    switch g.mode.x {
        case 1u: { return hypsometric(c.elevation); }
        case 2u: { return hash_colour(plate(c) + 11u) * select(0.6, 1.0, land); }
        case 3u: {
            let col = ramp((c.temperature + 25.0) / 60.0, rgb(60.0, 80.0, 220.0), rgb(240.0, 240.0, 200.0), rgb(220.0, 50.0, 30.0));
            return select(mix(col, rgb(20.0, 30.0, 60.0), 0.45), col, land);
        }
        case 4u: {
            let col = ramp(c.moisture, rgb(200.0, 150.0, 80.0), rgb(120.0, 200.0, 110.0), rgb(30.0, 80.0, 200.0));
            return select(mix(col, rgb(20.0, 30.0, 60.0), 0.6), col, land);
        }
        case 5u: {
            if !land { return hash_colour(c.basin * 13u + 5u); }
            let r = clamp(log(f32(c.flow) + 1.0) / 9.0, 0.0, 1.0);
            return mix(rgb(70.0, 70.0, 70.0), rgb(110.0, 200.0, 255.0), r * r);
        }
        case 6u: {
            var col = select(rgb(30.0, 40.0, 70.0), rgb(70.0, 70.0, 70.0), land);
            let r = resources(c);
            if (r & 1u) != 0u { col = rgb(130.0, 190.0, 80.0); }
            if (r & 2u) != 0u { col = rgb(40.0, 110.0, 50.0); }
            if (r & 4u) != 0u { col = rgb(180.0, 180.0, 190.0); }
            if (r & 8u) != 0u { col = rgb(200.0, 90.0, 60.0); }
            if (r & 16u) != 0u { col = rgb(20.0, 20.0, 20.0); }
            if (r & 32u) != 0u { col = rgb(170.0, 60.0, 200.0); }
            return col;
        }
        default: { return hash_colour(biome(c) * 31u + 2u); }
    }
}

fn normal_at(p: vec2<f32>, water_surface: bool) -> vec3<f32> {
    let e = 1.0 / f32(texels());
    let hl = visible_height(p - vec2<f32>(e, 0.0), water_surface);
    let hr = visible_height(p + vec2<f32>(e, 0.0), water_surface);
    let hu = visible_height(p - vec2<f32>(0.0, e), water_surface);
    let hd = visible_height(p + vec2<f32>(0.0, e), water_surface);
    return normalize(vec3<f32>(hl - hr, 2.0 * e, hu - hd));
}

fn sun_visibility(pos: vec3<f32>) -> f32 {
    if g.extra.z < 0.5 { return 1.0; }
    let sun = normalize(g.sun.xyz);
    let step = 1.4 / f32(texels());
    var p = pos + sun * step * 1.5;
    var vis = 1.0;
    for (var i = 0; i < 56; i = i + 1) {
        if p.y > g.extra.x { break; }
        let s = surf(p.xz);
        if s > p.y + 0.01 {
            vis = 0.0;
            break;
        }
        p = p + sun * step * (1.0 + f32(i) * 0.06);
    }
    return vis;
}

@fragment
fn fs_main(in: VOut) -> FOut {
    var out: FOut;
    let px = in.clip.xy;
    let ndc = vec2<f32>(px.x / g.target_px.x * 2.0 - 1.0, 1.0 - px.y / g.target_px.y * 2.0);
    let a = g.inv_view_proj * vec4<f32>(ndc, 0.0, 1.0);
    let b = g.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let o = a.xyz / a.w;
    let d = normalize(b.xyz / b.w - o);
    out.depth = 1.0;
    out.colour = vec4<f32>(finish(sky(px), px), 1.0);
    if d.y >= -0.001 { return out; }

    // March from where the ray enters the slab of possible heights.
    let horiz = max(length(d.xz), 0.05);
    var t = max((o.y - g.extra.x) / -d.y, 0.0);
    let t_end = (o.y - g.extra.y) / -d.y;
    let base_step = 0.7 / f32(texels()) / horiz;
    var hit = false;
    var side = false;
    var prev_inside = inside((o + d * t).xz);
    for (var i = 0; i < 400; i = i + 1) {
        if t > t_end { break; }
        let p = o + d * t;
        let ins = inside(p.xz);
        let s = surf(p.xz);
        if ins && p.y <= s {
            hit = true;
            side = !prev_inside;
            break;
        }
        prev_inside = ins;
        t = t + max(base_step, (p.y - max(s, g.extra.y)) * 0.45);
    }
    if !hit { return out; }
    // Refine the hit between the last two samples.
    var lo = t - base_step * 2.0;
    var hi = t;
    if !side {
        for (var k = 0; k < 6; k = k + 1) {
            let m = (lo + hi) * 0.5;
            let p = o + d * m;
            if p.y <= surf(p.xz) { hi = m; } else { lo = m; }
        }
        t = hi;
    }
    let pos = o + d * t;
    let clip = g.view_proj * vec4<f32>(pos, 1.0);
    out.depth = clamp(clip.z / clip.w, 0.0, 1.0);

    let sun = normalize(g.sun.xyz);
    let sun_col = rgb(255.0, 240.0, 214.0);
    let amb_col = rgb(120.0, 140.0, 170.0);
    var col = vec3<f32>(0.0);

    if side {
        // The world's cut edge: soil and rock strata, like a diorama.
        let band = fbm(vec2<f32>(pos.y * 5.0, pos.x + pos.z), 71u);
        col = mix(rgb(92.0, 72.0, 56.0), rgb(70.0, 62.0, 60.0), band) * 0.75;
        if pos.y < 0.0 { col = col * 0.7; }
        out.colour = vec4<f32>(finish(col, px), 1.0);
        return out;
    }

    let hw = sample_hw(pos.xz);
    let ci = vec2<i32>(floor(pos.xz));
    let c = cell_at(ci.x, ci.y);
    let sf = load_surface(pos.xz);
    let m = sf & 0xffu;
    let canopy = f32((sf >> 8u) & 0xffu) / 255.0;
    let kind = (sf >> 24u) & 0xffu;
    let water_hit = hw.y > hw.x + 0.001;

    if water_hit {
        let depth = hw.y - hw.x;
        let n = normal_at(pos.xz, true);
        let bed = land_colour(select(m, 6u, m <= 5u), pos.xz, hw.x, n, c) * 0.8;
        var deep = mix(rgb(40.0, 150.0, 160.0), rgb(26.0, 70.0, 130.0), smoothstep(0.0, 1.2, depth));
        deep = mix(deep, rgb(16.0, 30.0, 74.0), smoothstep(1.0, 3.0, depth));
        col = mix(bed, deep, clamp(1.0 - exp(-depth * 3.5), 0.0, 1.0));
        // Soft waves and sun glints.
        let wv = fbm(pos.xz * 3.0 + vec2<f32>(g.dims.w * 0.15, g.dims.w * 0.08), 81u);
        col = col * (0.95 + wv * 0.1);
        let glint = grain(pos.xz + vec2<f32>(g.dims.w * 0.05, 0.0), f32(texels()) * 1.5, 83u);
        if glint > 0.485 && depth > 0.2 { col = col + vec3<f32>(0.22); }
        // Foam on sea and lake shores; rivers stay clear.
        let river = (cflags(c) & IS_LAND) != 0u;
        if river {
            col = mix(rgb(70.0, 130.0, 160.0), rgb(40.0, 96.0, 140.0), smoothstep(0.0, 0.15, depth)) * (0.95 + wv * 0.1);
        } else {
            let foam = 1.0 - smoothstep(0.0, 0.05 + wv * 0.04, depth);
            col = mix(col, rgb(232.0, 244.0, 240.0), foam * 0.8);
        }
        if (cflags(c) & SEASONAL_ICE) != 0u && m == 5u { col = mix(col, rgb(222.0, 234.0, 242.0), 0.6); }
        // Shadows from the land fall on the water too.
        let vis = sun_visibility(vec3<f32>(pos.xz.x, hw.y, pos.z));
        col = col * mix(0.7, 1.0, vis);
    } else {
        let n = normal_at(pos.xz, false);
        if g.mode.x != 0u {
            col = layer_colour(c);
        } else if canopy > 0.3 && g.extra.w < 0.5 {
            // Zoomed too far out for tree sprites: forests become a leafy canopy texture.
            col = crown_colour(kind, pos.xz, 0.5);
        } else if canopy > 0.3 {
            // Forest floor, darker under the trees.
            col = land_colour(select(m, 6u, m <= 5u), pos.xz, hw.x, n, c) * 0.72;
        } else {
            col = land_colour(select(m, 6u, m <= 5u), pos.xz, hw.x, n, c);
        }
        // Light: sun with shadows, sky light with a little occlusion.
        let vis = sun_visibility(pos);
        let lambert = max(dot(n, sun), 0.0);
        let ring = 0.7 / f32(texels()) * 3.0;
        let around = (sample_hw(pos.xz + vec2<f32>(ring, 0.0)).x + sample_hw(pos.xz - vec2<f32>(ring, 0.0)).x
            + sample_hw(pos.xz + vec2<f32>(0.0, ring)).x + sample_hw(pos.xz - vec2<f32>(0.0, ring)).x) * 0.25;
        let ao = clamp(1.0 - (around - hw.x) * 1.6, 0.55, 1.1);
        let sky_light = amb_col * (0.55 + 0.25 * n.y) * ao;
        col = col * (sky_light + sun_col * lambert * vis * 0.95);
    }

    // Hovered cell.
    if g.hover.z == 1 && ci.x == g.hover.x && ci.y == g.hover.y {
        col = mix(col, rgb(255.0, 250.0, 170.0), 0.3);
    }

    // Distance haze.
    let dist = (out.depth - 0.5) * 5999.0;
    let zoom = g.target_px.z;
    let haze = smoothstep(-zoom * 0.3, zoom * 3.0, dist) * g.target_px.w;
    col = mix(col, haze_colour(), haze);
    out.colour = vec4<f32>(finish(col, px), 1.0);
    return out;
}
