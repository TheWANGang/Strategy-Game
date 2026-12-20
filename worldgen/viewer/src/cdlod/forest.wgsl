// Trees as fields, each traced inside its own screen box (ADR 0028 §4).
// cover.wgsl, canopy.wgsl, forest_common.wgsl and house_fields.wgsl are prepended (mod.rs).
//
// Each tree in the forest map is drawn as one screen-space box round its bounds; the
// fragment shader sphere-traces that tree's signed distance field along the art pixel's ray
// and writes material, tone, normal and depth into the G-buffer. Cost follows the pixels a
// tree covers, so open ground and sky cost nothing. The shape is limited to what one art
// pixel can show (`px`, metres per art pixel): crown clumps and conifer tiers fade out as
// they shrink below about 4 px, and the bole draws back into the crown below about 8 px
// tall. Below 2 px of lattice the trees hand over cell by cell to the canopy the ground
// draws (canopy.wgsl). The shadow entries trace the same field from the sun.

@group(1) @binding(1) var forest_map: texture_2d<f32>;

fn gbuf(id: u32, tone: f32, ao: f32) -> vec4<f32> {
    return vec4<f32>(f32(id) / 255.0, clamp(0.5 + tone * 0.125, 0.0, 1.0), 0.0, clamp(ao, 0.0, 0.45));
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
    // (Hidden inside the crown entirely once the tree is a few pixels tall.)
    let trunk = select(1e9, sd_trunk(q, mix(crown_low, -3.0, show), trunk_top, rt), show > 0.0);
    return TreeD(crown, trunk);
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


@group(1) @binding(2) var<storage, read> tree_list: array<u32>;

struct TreeV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) foot: vec3<f32>,
    @location(1) @interpolate(flat) info: vec4<f32>, // height, form, foliage material, early
    @location(2) @interpolate(flat) seed: u32,
    // Ground normal at the stand's scale: what a crown too small to show sides leans to.
    @location(3) @interpolate(flat) slope_n: vec3<f32>,
}

const NO_CLIP: vec4<f32> = vec4<f32>(2.0, 2.0, 2.0, 1.0);

fn box_corner(k: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    return c[k];
}

// A screen box round the world box `lo..hi` under `vp`, padded by a pixel of `size`.
fn screen_box(vp: mat4x4<f32>, lo: vec3<f32>, hi: vec3<f32>, k: u32, size: vec2<f32>) -> vec4<f32> {
    var mn = vec3<f32>(1e9);
    var mx = vec3<f32>(-1e9);
    for (var i = 0u; i < 8u; i++) {
        let p = vec3<f32>(
            select(lo.x, hi.x, (i & 1u) != 0u),
            select(lo.y, hi.y, (i & 2u) != 0u),
            select(lo.z, hi.z, (i & 4u) != 0u),
        );
        let c = vp * vec4<f32>(p, 1.0);
        let n = c.xyz / c.w;
        mn = min(mn, n);
        mx = max(mx, n);
    }
    let pad = 2.0 / size;
    mn = vec3<f32>(mn.xy - pad, mn.z);
    mx = vec3<f32>(mx.xy + pad, mx.z);
    if any(mx.xy < vec2<f32>(-1.0)) || any(mn.xy > vec2<f32>(1.0)) || mx.z < 0.0 || mn.z > 1.0 {
        return NO_CLIP;
    }
    let c = box_corner(k);
    return vec4<f32>(mix(mn.xy, mx.xy, c), clamp(mn.z, 0.0, 1.0), 1.0);
}

fn tree_vertex(vi: u32, ii: u32, vp: mat4x4<f32>, size: vec2<f32>) -> TreeV {
    var o: TreeV;
    let side = u32(fu.map.w);
    let idx = tree_list[ii];
    let t = vec2<i32>(i32(idx % side), i32(idx / side));
    let m = textureLoad(forest_map, t, 0);
    let early = m.w >= 25600.0; // AUTUMN_FLAG, forest_map.wgsl
    let code = select(m.w, m.w - 25600.0, early);
    let kk = floor(code / 100.0);
    let h = code - kk * 100.0;
    let seed = tree_seed(fu.cell0.xy + t);
    if m.w < 0.5 || !cell_shows_tree(seed, fu.view.z) {
        o.clip = NO_CLIP;
        return o;
    }
    let sp_m = fu.map.z;
    let foot_xz = fu.map.xy + (vec2<f32>(t) + 0.5) * sp_m + m.xz;
    o.foot = vec3<f32>(foot_xz.x, m.y, foot_xz.y);
    o.info = vec4<f32>(h, f32(u32(kk) / 32u), f32(u32(kk) % 32u), select(0.0, 1.0, early));
    o.seed = seed;
    let gw = foot_xz + u.origin.xz;
    let st = max(sp_m, 2.0 * fu.view.y);
    let dx = ground_at(gw + vec2<f32>(st, 0.0)) - ground_at(gw - vec2<f32>(st, 0.0));
    let dz = ground_at(gw + vec2<f32>(0.0, st)) - ground_at(gw - vec2<f32>(0.0, st));
    o.slope_n = normalize(vec3<f32>(-dx, st, -dz));
    let r = 0.62 * h;
    o.clip = screen_box(vp, o.foot - vec3<f32>(r, 4.0, r), o.foot + vec3<f32>(r, 1.05 * h, r), vi % 6u, size);
    return o;
}

@vertex
fn vs_tree(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> TreeV {
    return tree_vertex(vi, ii, u.view_proj, fu.size.xy);
}

@vertex
fn vs_tree_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> TreeV {
    return tree_vertex(vi, ii, u.sun_view_proj, fu.size.zw);
}

// Entry and exit of a ray through an axis-aligned box (t1 < t0: missed).
fn ray_box(ro: vec3<f32>, rd: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> vec2<f32> {
    let inv = 1.0 / select(rd, vec3<f32>(1e-6), abs(rd) < vec3<f32>(1e-6));
    let ta = (lo - ro) * inv;
    let tb = (hi - ro) * inv;
    let tmin = min(ta, tb);
    let tmax = max(ta, tb);
    return vec2<f32>(max(max(tmin.x, tmin.y), tmin.z), min(min(tmax.x, tmax.y), tmax.z));
}

struct TreeHit {
    q: vec3<f32>, // hit point, tree frame (foot at the origin)
    t: f32,
    ok: bool,
}

fn trace_tree(ro: vec3<f32>, rd: vec3<f32>, i: TreeV) -> TreeHit {
    var o: TreeHit;
    o.ok = false;
    let h = i.info.x;
    let form = u32(i.info.y);
    let px = fu.view.y;
    let eps = max(0.3 * px, 0.03);
    let r = 0.62 * h;
    let lo = ro - i.foot;
    let span = ray_box(lo, rd, vec3<f32>(-r, -4.0, -r), vec3<f32>(r, 1.05 * h, r));
    if span.y < span.x {
        return o;
    }
    var t = max(span.x, 0.0);
    for (var k = 0; k < 48; k++) {
        if t > span.y {
            return o;
        }
        let q = lo + rd * t;
        let td = tree_sdf(q, h, form, i.seed, px);
        let d = min(td.crown, td.trunk);
        if d < eps {
            o.q = q;
            o.t = t;
            o.ok = true;
            return o;
        }
        t += max(d, eps * 0.5);
    }
    return o;
}

@fragment
fn fs_tree(i: TreeV) -> GOut {
    let ray = ray_from(u.inv_view_proj, i.clip.xy, fu.size.xy);
    let hit = trace_tree(ray[0], ray[1], i);
    if !hit.ok {
        discard;
    }
    let q = hit.q;
    let h = i.info.x;
    let form = u32(i.info.y);
    let px = fu.view.y;
    // Normal from the field (tetrahedral differences), then occlusion from it: the inner
    // crown and its underside step darker.
    let e = max(min(0.4 * px, 0.08 * h), 0.15);
    // Occlusion reach stays within the tree, however coarse the pixel.
    let h1 = max(min(0.8 * px, 0.12 * h), 0.5);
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
        let td = tree_sdf(q + dir * tp.w, h, form, i.seed, px);
        let d = min(td.crown, td.trunk);
        if k < 4 {
            grad += tp.xyz * d;
            if k == 3 {
                n = normalize(grad);
            }
        } else {
            occ += clamp((tp.w - d) / tp.w, 0.0, 1.0) * select(0.55, 0.45, k == 5);
        }
    }
    // Band limit on shading: a crown under a few art pixels has no lit and shaded sides of
    // its own to show, only the stand's mean (upward normal, the stand's shade). Without
    // this each 1-2 px tree gets a sunlit top and a dark flank, which speckles and swims
    // when panning.
    let detail = smoothstep(1.5, 4.0, h * 0.6 / px);
    n = normalize(mix(i.slope_n, n, detail));
    occ = mix(0.35, occ, detail);
    let td = tree_sdf(q, h, form, i.seed, px);
    var mat = u32(i.info.z);
    var tone = (seed_rnd(i.seed, 8u) - 0.5) * mix(0.35, 0.7, detail) - 0.9 - occ * 1.4;
    // The lower crown sits in the stand's shade.
    tone -= mix(0.3, 1.0 - clamp(q.y / h, 0.0, 1.0), detail) * 0.6;
    if td.trunk < td.crown {
        mat = select(MAT_BARK, MAT_BIRCHBARK, form == FORM_NARROW);
        tone = -0.3 - occ;
    } else if i.info.w > 0.5 && seed_rnd(i.seed, 9u) < smoothstep(2.5, 5.0, h * 0.6 / px) {
        // Early autumn shows once the crown is big enough to read as a tree.
        mat = MAT_AUTUMN;
    }
    var o: GOut;
    o.albedo = gbuf(mat, tone, 0.0);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    let clip = u.view_proj * vec4<f32>(i.foot + q, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    return o;
}

@fragment
fn fs_tree_shadow(i: TreeV) -> @builtin(frag_depth) f32 {
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let hit = trace_tree(ray[0], ray[1], i);
    if !hit.ok {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(i.foot + hit.q, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
