// Trees as fields, traced once per art pixel (ADR 0028 §4).
// forest_common.wgsl and cover.wgsl are prepended (mod.rs).
//
// A fullscreen pass after the terrain: each art pixel's ray drops to the forest layer (ground
// to ground + FOREST_TOP_M) and sphere-traces the trees standing around it, read from the
// forest map. The shapes are limited to what one art pixel can show (`px`, metres per art
// pixel):
//   - crown clumps and conifer tiers fade out as they shrink below about 4 px;
//   - neighbouring crowns blend over about one pixel, so a closed stand reads as one canopy;
//   - trunks draw back into the crown as the tree shrinks below about 8 px tall;
//   - when the lattice itself nears 2 px, the stand blends into a canopy height field built
//     from world-fixed octaves, each fading in as it grows past ~3 px.
// So nothing switches representation with zoom: the same field just carries less detail.
// The hit writes material, tone and normal into the G-buffer (`surf_class = 0.92` for
// selective outlines), and the shadow entry traces the same field from the sun.

@group(1) @binding(1) var forest_map: texture_2d<f32>;

fn gbuf(id: u32, tone: f32, ao: f32) -> vec4<f32> {
    return vec4<f32>(f32(id) / 255.0, clamp(0.5 + tone * 0.125, 0.0, 1.0), 0.0, clamp(ao, 0.0, 0.45));
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

fn sd_ellipsoid(p: vec3<f32>, r: vec3<f32>) -> f32 {
    let k0 = length(p / r);
    let k1 = length(p / (r * r));
    return k0 * (k0 - 1.0) / max(k1, 1e-4);
}

// Capped cone centred on the origin, from y = -h (radius r1) to y = h (radius r2).
fn sd_cone(p: vec3<f32>, h: f32, r1: f32, r2: f32) -> f32 {
    let q = vec2<f32>(length(p.xz), p.y);
    let k1 = vec2<f32>(r2, h);
    let k2 = vec2<f32>(r2 - r1, 2.0 * h);
    let ca = vec2<f32>(q.x - min(q.x, select(r2, r1, q.y < 0.0)), abs(q.y) - h);
    let cb = q - k1 + k2 * clamp(dot(k1 - q, k2) / dot(k2, k2), 0.0, 1.0);
    let s = select(1.0, -1.0, cb.x < 0.0 && ca.y < 0.0);
    return s * sqrt(min(dot(ca, ca), dot(cb, cb)));
}

fn sd_trunk(p: vec3<f32>, y0: f32, y1: f32, r: f32) -> f32 {
    let y = clamp(p.y, y0, y1);
    return length(vec3<f32>(p.x, p.y - y, p.z)) - r;
}

struct TreeD {
    crown: f32,
    trunk: f32,
}

// One tree's field, foot at the origin. `h`: height (m), `px`: art pixel (m).
fn tree_sdf(q: vec3<f32>, h: f32, form: u32, seed: u32, px: f32) -> TreeD {
    let r1 = seed_rnd(seed, 11u);
    let r2 = seed_rnd(seed, 12u);
    let width = 0.88 + 0.24 * r1;
    // Each tree turned its own way, so clumps don't line up across a stand.
    let ang = r2 * 6.2831853;
    let cs = cos(ang);
    let sn = sin(ang);
    let qr = vec3<f32>(q.x * cs + q.z * sn, q.y, -q.x * sn + q.z * cs);

    var crown = 1e9;
    var crown_low = 0.25 * h;
    var trunk_top = 0.55 * h;
    if form == FORM_CONIFER {
        let y0 = 0.12 * h;
        let rb = 0.24 * h * width;
        let half = (h - y0) * 0.5;
        var d = sd_cone(q - vec3<f32>(0.0, y0 + half, 0.0), half, rb, 0.0);
        // Whorled tiers, each widest at its foot; they fade as a tier nears 2 px.
        let nt = 4.0 + floor(r1 * 3.0);
        let th = (h - y0) / nt;
        let saw = fract((q.y - y0) / th);
        let r_here = rb * clamp(1.0 - (q.y - y0) / (h - y0), 0.0, 1.0);
        d += smoothstep(1.5, 4.0, th / px) * 0.32 * r_here * saw;
        crown = d * 0.8;
        crown_low = y0;
        trunk_top = y0 + 0.25 * h;
    } else {
        var c = vec3<f32>(0.0, 0.6 * h, 0.0);
        var r = vec3<f32>(0.32 * h * width, 0.34 * h, 0.32 * h * width);
        switch form {
            case 2u: { // FORM_HIGH: a flat high crown on a bare bole
                c = vec3<f32>(0.0, 0.8 * h, 0.0);
                r = vec3<f32>(0.28 * h * width, 0.16 * h, 0.28 * h * width);
                crown_low = 0.66 * h;
                trunk_top = 0.8 * h;
            }
            case 3u: { // FORM_NARROW
                c = vec3<f32>(0.0, 0.6 * h, 0.0);
                r = vec3<f32>(0.18 * h * width, 0.36 * h, 0.18 * h * width);
                crown_low = 0.26 * h;
                trunk_top = 0.7 * h;
            }
            case 4u: { // FORM_WILLOW: broad, low and rounded
                c = vec3<f32>(0.0, 0.5 * h, 0.0);
                r = vec3<f32>(0.4 * h * width, 0.3 * h, 0.4 * h * width);
                crown_low = 0.2 * h;
                trunk_top = 0.5 * h;
            }
            default: {
                crown_low = 0.28 * h;
            }
        }
        var d = sd_ellipsoid(q - c, r);
        // Clumps of foliage at two scales, each fading as its size nears 2 px.
        let rh = r.x;
        let f1 = 2.6 / rh;
        let a1 = 0.32 * rh * smoothstep(1.5, 4.0, rh * 0.8 / px);
        let n1 = sin(qr.x * f1 + r1 * 6.0) * sin(qr.y * f1 * 1.2 + r2 * 5.0) * sin(qr.z * f1 + 1.7);
        let f2 = 6.0 / rh;
        let a2 = 0.12 * rh * smoothstep(1.5, 4.0, rh * 0.33 / px);
        let n2 = sin(qr.x * f2 + 2.1) * sin(qr.y * f2 + r1 * 4.0) * sin(qr.z * f2 + r2 * 3.0);
        crown = (d + a1 * n1 + a2 * n2) * 0.6;
    }
    // The bole draws back up into the crown as the tree shrinks below about 8 px tall.
    let show = smoothstep(4.0, 8.0, h / px);
    let rt = max(0.03 * h, 0.5 * px);
    let trunk = sd_trunk(q, mix(crown_low, -3.0, show), trunk_top, rt);
    return TreeD(crown, trunk);
}

struct Part {
    d: f32,
    mat: u32,
    tone: f32,
}

// The trees around `p` (4x4 lattice cells nearest to it: crowns reach well past their own
// cell in a closed stand), blended into one canopy.
fn trees_field(p: vec3<f32>, px: f32) -> Part {
    let sp_m = fu.map.z;
    let side = i32(fu.map.w);
    let rel = (p.xz - fu.map.xy) / sp_m;
    let base = vec2<i32>(floor(rel - 0.5)) - vec2<i32>(1);
    let k = max(0.8, px * 0.9);
    var dc = 1e9;
    var dt = 1e9;
    var best = 1e9;
    var mat = 0u;
    var tone = 0.0;
    var bark = MAT_BARK;
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            let t = base + vec2<i32>(i, j);
            if any(t < vec2<i32>(0)) || any(t >= vec2<i32>(side)) {
                continue;
            }
            let m = textureLoad(forest_map, t, 0);
            if m.w < 0.5 {
                continue;
            }
            let early = m.w >= 25600.0; // AUTUMN_FLAG, forest_map.wgsl
            let w_code = select(m.w, m.w - 25600.0, early);
            let kk = floor(w_code / 100.0);
            let h = w_code - kk * 100.0;
            let code = u32(kk);
            let foot = fu.map.xy + (vec2<f32>(t) + 0.5) * sp_m + m.xz;
            let q = p - vec3<f32>(foot.x, m.y, foot.y);
            // Cheap bound first: a cylinder round the whole tree.
            let bound = max(length(q.xz) - 0.62 * h, max(q.y - 1.05 * h, -4.0 - q.y));
            if bound > min(dc, dt) + k {
                continue;
            }
            let form = code / 32u;
            let seed = tree_seed(fu.cell0.xy + t);
            let td = tree_sdf(q, h, form, seed, px);
            if td.crown < best {
                best = td.crown;
                mat = code % 32u;
                // Early autumn shows once the crown is big enough to read as a tree.
                if early && seed_rnd(seed, 9u) < smoothstep(2.5, 5.0, h * 0.6 / px) {
                    mat = MAT_AUTUMN;
                }
                tone = (seed_rnd(seed, 8u) - 0.5) * 0.7;
                bark = select(MAT_BARK, MAT_BIRCHBARK, form == FORM_NARROW);
            }
            dc = smin(dc, td.crown, k);
            dt = min(dt, td.trunk);
        }
    }
    if dt < dc {
        return Part(dt, bark, 0.0);
    }
    return Part(dc, mat, tone);
}

// Crowns seen as domes on a world-fixed jittered lattice of spacing `lam` (m): 1 at a dome's
// top, 0 in the gaps between domes.
fn domes(world: vec2<f32>, lam: f32, salt: u32) -> f32 {
    let q = world / lam;
    let c = vec2<i32>(floor(q));
    var best = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let k = c + vec2<i32>(i, j);
            let centre = vec2<f32>(k) + 0.5 + (vec2<f32>(cv_hash(k, salt), cv_hash(k, salt + 1u)) - 0.5) * 0.7;
            let r = 0.62 + 0.2 * cv_hash(k, salt + 2u);
            let d = length(q - centre) / r;
            best = max(best, 1.0 - d * d);
        }
    }
    return best;
}

// The real trees seen as domes: the same lattice, jitter and thinning as the forest map
// (forest_map.wgsl), so the canopy's finest octave is the trees the close view shows.
fn tree_domes(world: vec2<f32>, dens: f32) -> f32 {
    let sp_m = fu.map.z;
    let c = vec2<i32>(floor(world / sp_m));
    var best = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let k = c + vec2<i32>(i, j);
            let seed = tree_seed(k);
            if seed_rnd(seed, 3u) > dens {
                continue;
            }
            let jit = vec2<f32>(seed_rnd(seed, 1u), seed_rnd(seed, 2u)) - 0.5;
            let centre = (vec2<f32>(k) + 0.5 + jit * 0.82) * sp_m;
            let d = length(world - centre) / (0.56 * sp_m);
            best = max(best, 1.0 - d * d);
        }
    }
    return best;
}

// The canopy as a height field, for views where single trees would be under ~2 px: closed
// stands as a mass of crown groups, open woodland as scattered clumps whose share follows the
// land cover's canopy. Built from world-fixed octaves that each fade in once they span about
// 3 px, so zooming in adds detail instead of moving it.
fn slab_field(p: vec3<f32>, g: f32, px: f32) -> Part {
    let world = p.xz + u.origin.xz;
    let cv = cover_at(world);
    let c = cv.canopy * settlement_keep(p.xz);
    let dens = smoothstep(0.03, 0.72, c);
    var fbm = (cv_noise(world / 192.0, 401u) - 0.5) * 0.5;
    fbm += (cv_noise(world / 96.0, 402u) - 0.5) * 0.32 * smoothstep(2.0, 4.0, 96.0 / px);
    fbm += (cv_noise(world / 48.0, 403u) - 0.5) * 0.22 * smoothstep(2.0, 4.0, 48.0 / px);
    // No canopy over water and channels, as no tree stands there.
    let bank = sample_tile(world).b;
    let ok = cv.sp_a != SP_NONE && in_tile(world) && bank > 14.0;
    let occ = select(-1.0, dens - 0.5 + fbm * 1.4, ok);
    let hs = 36.0 * (0.5 + 0.5 * smoothstep(0.0, 0.6, cv.age)) * (0.75 + 0.25 * smoothstep(0.15, 0.8, c));
    // Crown groups at four scales, from stands down to the trees themselves.
    let fs = smoothstep(2.0, 4.0, 192.0 / px);
    let f0 = smoothstep(2.0, 4.0, 96.0 / px);
    let f1 = smoothstep(2.0, 4.0, 48.0 / px);
    let f2 = smoothstep(1.4, 2.6, 24.0 / px);
    var bump = 0.0;
    if fs > 0.0 {
        bump += 0.5 * fs * (domes(world, 192.0, 400u) - 0.5);
    }
    if f0 > 0.0 {
        bump += 0.4 * f0 * (domes(world, 96.0, 410u) - 0.5);
    }
    if f1 > 0.0 {
        bump += 0.3 * f1 * (domes(world, 48.0, 420u) - 0.5);
    }
    if f2 > 0.0 {
        bump += 0.35 * f2 * (tree_domes(world, dens) - 0.5);
    }
    // Where no canopy stands the field's surface sinks well under the ground (by more than
    // the trace's hit tolerance), so the ray reaches the ground and misses.
    let sink = 8.0 + px;
    let top = g - sink + (hs * (1.0 + bump * 0.7) + sink) * smoothstep(-0.04, 0.04, occ);
    // Material: the stand's two species in world-fixed patches.
    let sp = select(cv.sp_b, cv.sp_a, cv_noise(world / 70.0, 406u) < cv.mix || cv.sp_b == SP_NONE);
    // Low parts of the canopy lie in its own shade: gaps between crown groups step darker.
    // Matches the trees' mean shade (their field occlusion darkens them about half a step).
    let tone = (cv_noise(world / 130.0, 408u) - 0.5) * 0.5 + bump * 1.8 - 0.45;
    return Part((p.y - top) * 0.5, foliage_mat(sp), tone);
}

// The whole forest field at `p` (ground height `g` below it).
fn forest_field(p: vec3<f32>, g: f32) -> Part {
    let px = fu.view.y;
    let w = fu.view.z; // share of single trees: 1 while the lattice spans 2+ px
    var t = Part(1e9, 0u, 0.0);
    var s = Part(1e9, 0u, 0.0);
    if w > 0.0 {
        t = trees_field(p, px);
    }
    if w < 1.0 {
        s = slab_field(p, g, px);
    }
    if w >= 1.0 {
        return t;
    }
    if w <= 0.0 {
        return s;
    }
    let d = mix(s.d, min(t.d, FOREST_TOP_M), w);
    let use_t = t.d < s.d;
    return Part(d, select(s.mat, t.mat, use_t), select(s.tone, t.tone, use_t));
}

struct Hit {
    p: vec3<f32>,
    ok: bool,
}

// March a ray down into the forest layer and sphere-trace the field there.
fn trace(ro: vec3<f32>, rd: vec3<f32>) -> Hit {
    var out: Hit;
    out.ok = false;
    if rd.y > -0.02 {
        return out;
    }
    let px = fu.view.y;
    let eps = max(0.3 * px, 0.05);
    let horiz = length(rd.xz);
    var t = max((fu.view.x - ro.y) / rd.y, 0.0);
    for (var i = 0; i < 160; i++) {
        let p = ro + rd * t;
        let g = ground_at(p.xz + u.origin.xz);
        if p.y < g - 1.0 {
            return out;
        }
        let above = p.y - (g + FOREST_TOP_M);
        if above > 0.0 {
            // Above the forest layer: close in on it, safe for ground slopes up to 1.2.
            t += max(above / (-rd.y + horiz * 1.2), 0.5);
            continue;
        }
        let d = forest_field(p, g).d;
        if d < eps {
            out.p = p;
            out.ok = true;
            return out;
        }
        t += clamp(d, eps * 0.8, max(6.0, px));
    }
    return out;
}

fn ray_from(inv: mat4x4<f32>, frag: vec2<f32>, size: vec2<f32>) -> array<vec3<f32>, 2> {
    let uv = frag / size;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let a = inv * vec4<f32>(ndc, 0.0, 1.0);
    let b = inv * vec4<f32>(ndc, 1.0, 1.0);
    let pa = a.xyz / a.w;
    let pb = b.xyz / b.w;
    return array<vec3<f32>, 2>(pa, normalize(pb - pa));
}

@vertex
fn vs_forest(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

struct GOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// A house hit: normal from its field, material from its painted parts.
fn shade_house(p: vec3<f32>, h: HouseF) -> GOut {
    let px = fu.view.y;
    let f = house_frame(h);
    let q = to_house(p, f);
    let e = max(0.05, 0.3 * px);
    let ex = vec3<f32>(e, 0.0, 0.0);
    let ey = vec3<f32>(0.0, e, 0.0);
    let ez = vec3<f32>(0.0, 0.0, e);
    let nl = normalize(vec3<f32>(
        house_sdf(q + ex, h, px).x - house_sdf(q - ex, h, px).x,
        house_sdf(q + ey, h, px).x - house_sdf(q - ey, h, px).x,
        house_sdf(q + ez, h, px).x - house_sdf(q - ez, h, px).x,
    ));
    let part = u32(house_sdf(q, h, px).y);
    let look = house_paint(q, nl, part, h, px);
    let n = normalize(vec3<f32>(nl.x * f.along.x + nl.z * f.across.x, nl.y, nl.x * f.along.y + nl.z * f.across.y));
    var o: GOut;
    o.albedo = gbuf(u32(look.x), look.y, 0.0);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    return o;
}

@fragment
fn fs_forest(@builtin(position) frag: vec4<f32>) -> GOut {
    let ray = ray_from(u.inv_view_proj, frag.xy, fu.size.xy);
    let hit = trace(ray[0], ray[1]);
    let t_tree = select(1e9, dot(hit.p - ray[0], ray[1]), hit.ok);
    let hh = trace_houses(ray[0], ray[1], t_tree);
    if hh.k >= 0 {
        return shade_house(ray[0] + ray[1] * hh.t, houses[hh.k]);
    }
    if !hit.ok {
        discard;
    }
    let p = hit.p;
    let px = fu.view.y;
    let g = ground_at(p.xz + u.origin.xz);
    let part = forest_field(p, g);

    // Normal from the field (tetrahedral differences), then occlusion from the field itself:
    // the inner crown and the foot of the canopy step darker. One loop keeps the shader small.
    let e = max(0.2, 0.4 * px);
    let h1 = max(1.2, 0.8 * px);
    var taps = array<vec4<f32>, 6>(
        vec4<f32>(1.0, -1.0, -1.0, e),
        vec4<f32>(-1.0, -1.0, 1.0, e),
        vec4<f32>(-1.0, 1.0, -1.0, e),
        vec4<f32>(1.0, 1.0, 1.0, e),
        vec4<f32>(0.0, 0.0, 0.0, h1),
        vec4<f32>(0.0, 0.0, 0.0, h1 * 2.5),
    );
    var n = vec3<f32>(0.0, 1.0, 0.0);
    var grad = vec3<f32>(0.0);
    var occ = 0.0;
    for (var k = 0; k < 6; k++) {
        let tp = taps[k];
        let dir = select(tp.xyz, n, k >= 4);
        let d = forest_field(p + dir * tp.w, g).d;
        if k < 4 {
            grad += tp.xyz * d;
            if k == 3 {
                n = normalize(grad);
            }
        } else {
            occ += clamp((tp.w - d) / tp.w, 0.0, 1.0) * select(0.55, 0.45, k == 5);
        }
    }

    var o: GOut;
    o.albedo = gbuf(part.mat, part.tone - 0.9 - occ * 1.4, 0.0);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    return o;
}

@fragment
fn fs_forest_shadow(@builtin(position) frag: vec4<f32>) -> @builtin(frag_depth) f32 {
    let ray = ray_from(fu.inv_sun_vp, frag.xy, fu.size.zw);
    let hit = trace(ray[0], ray[1]);
    let t_tree = select(1e9, dot(hit.p - ray[0], ray[1]), hit.ok);
    let hh = trace_houses(ray[0], ray[1], t_tree);
    if hh.k < 0 && !hit.ok {
        discard;
    }
    let p = select(hit.p, ray[0] + ray[1] * hh.t, hh.k >= 0);
    let clip = u.sun_view_proj * vec4<f32>(p, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
