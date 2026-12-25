// Trees as part hierarchies and houses as fields, each drawn in its own screen box (ADR 0028 §4).
// cover.wgsl, canopy.wgsl, forest_common.wgsl and house_fields.wgsl are prepended (mod.rs).
//
// Trees: the expansion pass (tree_parts.wgsl) refines each visible tree into simple solids
// (spheroids, cones, a bole) no finer than about a pixel. Each part is drawn as one screen
// box, and each dab in it hits the part in one closed-form step: where its ray meets
// the solid, the surface normal there, then material, tone, normal and depth into the
// G-buffer. Below 2 px of lattice the trees hand over cell by cell to the canopy the ground
// draws (canopy.wgsl). The shadow entries draw the same parts from the sun.
//
// Houses are still traced fields (house_fields.wgsl), one box each.
//
// Both are drawn as dabs: each object lays a grid of art-pixel squares over the screen,
// anchored at its own centre (so the grid moves with the object, at pixel precision), and
// each dab is the object as seen along the ray through the dab's centre. A dab is one
// depth, one normal, one colour; the light pass shades it once (g_dab: its centre).

// The pixel corner the dab grid anchored at the local point `anchor` is laid from.
fn dab_anchor(anchor: vec3<f32>) -> vec2<f32> {
    let c = u.view_proj * vec4<f32>(anchor, 1.0);
    return round(vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5) * fu.size.xy);
}

// The atlas (things.rs) has a tile for each way a dab grid can lie over the pixels, and a texel
// for each dab. Texel (k, l) of tile (x, y) is the dab from pixel (x + (k - 1) n, y + (l - 1) n) of
// the sheet, which lies `fu.sheet.xy` off the screen's.

// A corner of an object's screen box, moved to the object's tile and kept within it.
fn to_atlas(clip: vec4<f32>, anchor: vec3<f32>) -> vec4<f32> {
    if fu.atlas.z < 0.5 || all(clip == NO_CLIP) {
        return clip;
    }
    let n = dab_px();
    let a = dab_anchor(anchor) + fu.sheet.xy;
    let tile = a - n * floor(a / n);
    let px = vec2<f32>(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5) * fu.size.xy + fu.sheet.xy;
    let at = (tile * fu.atlas.xy + clamp((px - tile) / n + 1.0, vec2<f32>(0.0), fu.sheet.zw)) / (n * fu.atlas.xy);
    return vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, clip.zw);
}

// A thing's dab as the G-buffer has it, or the atlas: there `at` is the dab's centre.
fn thing_dab(p: vec3<f32>, frag: vec2<f32>, depth: f32) -> vec4<f32> {
    if fu.atlas.z > 0.5 {
        return dab_pack(p, 1.0, dab_centre(frag, vec3<f32>(0.0)), depth);
    }
    return dab_pack(p, 1.0, frag, depth);
}

// The centre (in screen pixels) of the dab drawn at `frag`: of its texel in the atlas, or of
// the dab holding that pixel on the grid anchored at `anchor`.
fn dab_centre(frag: vec2<f32>, anchor: vec3<f32>) -> vec2<f32> {
    if fu.atlas.z > 0.5 {
        let tile = floor(frag / fu.atlas.xy);
        return tile + (floor(frag - tile * fu.atlas.xy) - 0.5) * dab_px() - fu.sheet.xy;
    }
    let a = dab_anchor(anchor);
    return a + (floor((frag - a) / dab_px()) + 0.5) * dab_px();
}


fn gbuf(id: u32, tone: f32, ao: f32) -> vec4<f32> {
    return vec4<f32>(f32(id) / 255.0, clamp(0.5 + tone * 0.125, 0.0, 1.0), 0.0, clamp(ao, 0.0, 0.45));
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
    @location(2) dab: vec4<f32>, // the dab's centre (frame.wgsl `dab_pack`)
    @builtin(frag_depth) depth: f32,
}

// A dab in the atlas, which keeps depths as a colour: they outlast the view they were drawn in.
struct AtlasOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) dab: vec4<f32>,
    @location(3) kept: f32,
    @builtin(frag_depth) depth: f32,
}

fn atlas_out(g: GOut) -> AtlasOut {
    return AtlasOut(g.albedo, g.normal, g.dab, g.depth + fu.atlas.w, g.depth);
}

// A house hit: normal from its field, material from its painted parts.
fn shade_house(p: vec3<f32>, h: HouseF, ground: vec2<f32>, at: vec2<f32>) -> GOut {
    let px = fu.view.y;
    let f = house_frame(h, ground);
    let q = to_house(p, f);
    let e = max(0.05, 0.3 * px);
    let ex = vec3<f32>(e, 0.0, 0.0);
    let ey = vec3<f32>(0.0, e, 0.0);
    let ez = vec3<f32>(0.0, 0.0, e);
    // (In a loop, so that the compiler lays the field out once and not six times.)
    var nl = vec3<f32>(0.0);
    for (var k = 0; k < 6; k++) {
        let to = select(1.0, -1.0, (k & 1) == 1) * select(select(ez, ey, k < 4), ex, k < 2);
        nl += to * house_sdf(q + to, h, px).x;
    }
    nl = normalize(nl + vec3<f32>(0.0, 1e-6, 0.0));
    if house_style(h).kind == KIND_HEDGE {
        // Lit as a rounded row, not leaf by leaf (the leaves carry their own tone).
        nl = normalize(vec3<f32>(0.0, clamp(q.y / h.dims.y, 0.15, 1.0), q.z / max(h.dims.x * 0.5, px)));
    }
    let part = u32(house_sdf(q, h, px).y);
    if house_style(h).kind == KIND_GROWN {
        nl = grown_normal(q, nl, part, h, house_style(h), px);
    }
    let look = house_paint(q, nl, part, h, px);
    let n = normalize(vec3<f32>(nl.x * f.along.x + nl.z * f.across.x, nl.y, nl.x * f.along.y + nl.z * f.across.y));
    var o: GOut;
    o.albedo = gbuf(look.mat, look.tone, look.ao);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = thing_dab(p, at, o.depth);
    return o;
}


const NO_CLIP: vec4<f32> = vec4<f32>(2.0, 2.0, 2.0, 1.0);

fn box_corner(k: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    return c[k];
}

// A screen box round the world box `lo..hi` under `vp`, padded by a dab and a pixel of
// `size` (a dab whose centre is inside the object can reach past its outline).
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
    let pad = 2.0 * (dab_px() + 1.0) / size;
    mn = vec3<f32>(mn.xy - pad, mn.z);
    mx = vec3<f32>(mx.xy + pad, mx.z);
    if any(mx.xy < fu.seen.xy) || any(mn.xy > fu.seen.zw) || mx.z < 0.0 || mn.z > 1.0 {
        return NO_CLIP;
    }
    let c = box_corner(k);
    return vec4<f32>(mix(mn.xy, mx.xy, c), clamp(mn.z, 0.0, 1.0), 1.0);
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


@group(1) @binding(2) var<storage, read> parts: array<Part>;

struct PartV {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) a: vec4<f32>,
    @location(1) @interpolate(flat) b: vec4<f32>,
    @location(2) @interpolate(flat) c: vec4<f32>,
    @location(3) @interpolate(flat) d: vec4<f32>,
}

fn part_kind(b: vec4<f32>) -> u32 {
    return u32(b.y + 0.5) % 16u;
}

fn part_vertex(vi: u32, ii: u32, vp: mat4x4<f32>, size: vec2<f32>) -> PartV {
    var o: PartV;
    let p = parts[ii];
    o.a = p.a;
    o.b = p.b;
    o.c = p.c;
    o.d = p.d;
    var ext = vec3<f32>(p.a.w, p.b.x, p.a.w);
    if part_kind(p.b) == PART_CROWN {
        ext *= CROWN_REACH;
    }
    if part_kind(p.b) == PART_NEEDLES {
        ext = needles_box(p.a.w, p.b.x);
    }
    if part_kind(p.b) == PART_LIMB {
        ext = abs(p.d.xyz) * p.b.x + vec3<f32>(p.a.w);
    }
    if p.a.w <= 0.0 {
        o.clip = NO_CLIP;
        return o;
    }
    o.clip = screen_box(vp, p.a.xyz - ext, p.a.xyz + ext, vi % 6u, size);
    return o;
}

// Whether a part is nowhere near the strip being drawn: most are not, and their box is dear.
fn part_afar(p: Part) -> bool {
    if fu.atlas.z < 1.5 {
        return false;
    }
    let c = (u.view_proj * vec4<f32>(p.a.xyz, 1.0)).xy;
    let far = (2.0 * (p.a.w + p.b.x) + 2.0 * fu.view.y) / u.sun.w * vec2<f32>(1.0, fu.size.x / fu.size.y);
    return any(c + far < fu.seen.xy) || any(c - far > fu.seen.zw);
}

@vertex
fn vs_part(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PartV {
    if part_afar(parts[ii]) {
        var off: PartV;
        off.clip = NO_CLIP;
        return off;
    }
    var o = part_vertex(vi, ii, u.view_proj, fu.size.xy);
    o.clip = to_atlas(o.clip, o.c.xyz);
    return o;
}

@vertex
fn vs_part_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PartV {
    return part_vertex(vi, ii, u.sun_view_proj, fu.size.zw);
}

struct PartHit {
    t: f32,
    n: vec3<f32>,
    ok: bool,
}

// Where a ray first meets a part, solved in closed form (no stepping), and the outward
// normal there. `o` is the ray origin relative to the part's centre.
fn hit_part(o_far: vec3<f32>, d: vec3<f32>, kind: u32, r: f32, ry: f32, axis: vec3<f32>) -> PartHit {
    // Solve from the ray's closest approach to the part, not from its far-off origin: with
    // the origin hundreds of metres away, f32 cancellation swallows a twig a few cm thick.
    let t0 = -dot(o_far, d);
    let h0 = hit_part_near(o_far + d * t0, d, kind, r, ry, axis, -t0);
    var h = h0;
    h.t = h0.t + t0;
    return h;
}

fn hit_part_near(o: vec3<f32>, d: vec3<f32>, kind: u32, r: f32, ry: f32, axis: vec3<f32>, tmin: f32) -> PartHit {
    var h: PartHit;
    h.ok = false;
    h.t = 1e30;
    if kind == PART_LIMB {
        // Capsule from -axis*ry to +axis*ry: the body, else the nearer end's sphere.
        let pa = -axis * ry;
        let ba = 2.0 * ry * axis;
        let oa = o - pa;
        let baba = dot(ba, ba);
        let bard = dot(ba, d);
        let baoa = dot(ba, oa);
        let a = baba - bard * bard;
        let b = baba * dot(d, oa) - baoa * bard;
        let c = baba * dot(oa, oa) - baoa * baoa - r * r * baba;
        let disc = b * b - a * c;
        if disc >= 0.0 && a > 1e-8 {
            var t = (-b - sqrt(disc)) / a;
            let y = baoa + t * bard;
            var ok = y > 0.0 && y < baba;
            if !ok {
                let oc = select(o - axis * ry, oa, y <= 0.0);
                let bb = dot(d, oc);
                let h2 = bb * bb - (dot(oc, oc) - r * r);
                if h2 > 0.0 {
                    t = -bb - sqrt(h2);
                    ok = true;
                }
            }
            if ok && t > tmin {
                let q = o + d * t - pa;
                let s = clamp(dot(q, ba) / baba, 0.0, 1.0);
                h.t = t;
                h.n = normalize(q - ba * s);
                h.ok = true;
            }
        }
    } else if kind == PART_SPHEROID {
        let s = vec3<f32>(1.0 / r, 1.0 / ry, 1.0 / r);
        let os = o * s;
        let ds = d * s;
        let a = dot(ds, ds);
        let b = dot(os, ds);
        let c = dot(os, os) - 1.0;
        let disc = b * b - a * c;
        if disc >= 0.0 {
            let t = (-b - sqrt(disc)) / a;
            if t > tmin {
                h.t = t;
                h.n = normalize((os + ds * t) * s);
                h.ok = true;
            }
        }
    } else if kind == PART_CONE {
        // x² + z² = (k·(apex − y))², between the base (y = −ry) and the apex (y = ry).
        let k = r / (2.0 * ry);
        let k2 = k * k;
        let q = o - vec3<f32>(0.0, ry, 0.0); // from the apex
        let a = d.x * d.x + d.z * d.z - k2 * d.y * d.y;
        let b = q.x * d.x + q.z * d.z - k2 * q.y * d.y;
        let c = q.x * q.x + q.z * q.z - k2 * q.y * q.y;
        let disc = b * b - a * c;
        if disc >= 0.0 && abs(a) > 1e-6 {
            let sq = sqrt(disc);
            let ta = (-b - sq) / a;
            let tb = (-b + sq) / a;
            for (var i = 0; i < 2; i++) {
                let t = select(tb, ta, i == 0);
                let y = q.y + d.y * t;
                if t > tmin && t < h.t && y <= 0.0 && y >= -2.0 * ry {
                    let p = q + d * t;
                    h.t = t;
                    h.n = normalize(vec3<f32>(p.x, -k2 * p.y, p.z));
                    h.ok = true;
                }
            }
        }
        // The base, seen from below.
        if abs(d.y) > 1e-6 {
            let t = (-ry - o.y) / d.y;
            let p = o + d * t;
            if t > tmin && t < h.t && dot(p.xz, p.xz) <= r * r {
                h.t = t;
                h.n = vec3<f32>(0.0, -1.0, 0.0);
                h.ok = true;
            }
        }
    } else {
        // Upright cylinder, open ends (its top sits in the crown, its foot in the ground).
        let a = d.x * d.x + d.z * d.z;
        let b = o.x * d.x + o.z * d.z;
        let c = o.x * o.x + o.z * o.z - r * r;
        let disc = b * b - a * c;
        if disc >= 0.0 && a > 1e-6 {
            let t = (-b - sqrt(disc)) / a;
            let y = o.y + d.y * t;
            if t > tmin && abs(y) <= ry {
                h.t = t;
                h.n = normalize(vec3<f32>(o.x + d.x * t, 0.0, o.z + d.z * t));
                h.ok = true;
            }
        }
    }
    return h;
}

// A tree's leaves (PART_CROWN): world-fixed leaf cells, never smaller than a pixel, filling
// a lobed spheroid (centre `o`'s origin, radii r, ry). Leaves live in its outer shell, as on
// a real crown, and a cell holds leaves by its own random draw against the shell's density
// and the season, so the crown is foliage with holes, not a ball, at every zoom. The ray is
// walked cell by cell (3D DDA) from where it enters the spheroid. `n`: the face of the cell
// it entered by; `rnd`: the cell's own random value, for its shade.
const CROWN_REACH: f32 = 1.4;

struct CrownHit {
    t: f32,
    n: vec3<f32>,
    rnd: f32,
    ok: bool,
}

fn crown_hit(o_far: vec3<f32>, d: vec3<f32>, centre_w: vec3<f32>, r: f32, ry: f32, leaf: f32, px: f32) -> CrownHit {
    var h: CrownHit;
    h.ok = false;
    h.t = 1e30;
    let t_near = -dot(o_far, d);
    let o = o_far + d * t_near;
    let sc = vec3<f32>(1.0 / r, 1.0 / ry, 1.0 / r);
    // The lobes reach past the spheroid: walk within one CROWN_REACH times its size.
    let os = o * sc / CROWN_REACH;
    let ds = d * sc / CROWN_REACH;
    let a = dot(ds, ds);
    let b = dot(os, ds);
    let disc = b * b - a * (dot(os, os) - 1.0);
    if disc < 0.0 {
        return h;
    }
    let sq = sqrt(disc);
    let t0 = max((-b - sq) / a, -t_near);
    let t1 = (-b + sq) / a;
    let cs = max(LEAF_CELL_M, 1.0 * px);
    // Lobes: slow waves, turned and shifted per tree, bulge and dent the outline.
    let ph = fract(centre_w.xz * vec2<f32>(0.0131, 0.0173)) * 6.2831853;
    let k = 2.6 / r;
    // The leaf cells lie on a lattice turned and tipped per tree, so no edge lines up with the
    // screen or with the neighbours'. `rot` takes crown-relative offsets into it.
    let ca = cos(ph.x);
    let sa = sin(ph.x);
    let cb = cos(0.35 + 0.3 * sin(ph.y));
    let sb = sin(0.35 + 0.3 * sin(ph.y));
    let rot = mat3x3<f32>(vec3<f32>(ca, sb * sa, cb * sa), vec3<f32>(0.0, cb, -sb), vec3<f32>(-sa, sb * ca, cb * ca));
    let rot_t = transpose(rot);
    let dl = rot * d;
    let shift = fract(centre_w * 0.37) * 50.0;
    let pw0 = rot * (o + d * t0) + shift;
    var cell = floor(pw0 / cs);
    let st = select(vec3<f32>(-1.0), vec3<f32>(1.0), dl > vec3<f32>(0.0));
    let inv = 1.0 / max(abs(dl), vec3<f32>(1e-6));
    var tm = ((cell + max(st, vec3<f32>(0.0))) * cs - pw0) * st * inv;
    let td = cs * inv;
    var t = 0.0;
    var face = -dl;
    let dens_max = mix(0.18, 0.9, leaf);
    let near = leaf_sprays(px);
    for (var i = 0; i < 96; i++) {
        if t0 + t > t1 {
            break;
        }
        // The cell's centre back in crown-relative metres.
        let q = rot_t * ((cell + 0.5) * cs - shift);
        // Big lobes (the crown's masses) and smaller bumps on them, from crossed waves.
        let lobe = 0.2 * (sin(q.x * k + ph.x) + sin((q.y + 0.7 * q.z) * k * 0.9 + ph.y) + sin((q.z - 0.6 * q.x) * k * 1.1 + ph.x + ph.y))
            + 0.1 * (sin((q.x + q.y) * k * 2.3 + ph.y) + sin((q.z - q.y) * k * 2.7 + ph.x));
        let e = length(q * sc) + lobe;
        // Leaves thin out towards the outline, so the silhouette frays into sprays.
        let dens = smoothstep(1.0, 0.72, e) * smoothstep(0.2, 0.5, e) * dens_max;
        let ci = vec3<i32>(cell);
        let key = vec2<i32>(ci.x ^ (ci.z * 73856093), ci.y);
        if hash2(key, 70u) < dens {
            h.t = t_near + t0 + t;
            h.n = rot_t * face;
            h.rnd = hash2(key, 71u);
            h.ok = true;
            if near <= 0.0 {
                return h;
            }
            // The cell comes apart into sprays, with gaps that show the cells behind it. (From the
            // middle of the face, so that rounding never puts a dab on the wrong side of it.)
            let s = vec3<i32>(floor((pw0 + dl * t - face * 0.5 * LEAF_SPRAY_M) / LEAF_SPRAY_M));
            let spray = vec2<i32>(s.x ^ (s.z * 73856093), s.y);
            let rnd = hash2(spray, 74u);
            if rnd >= 0.38 * near {
                h.rnd = mix(h.rnd, 1.6 * rnd - 0.55, 0.75 * near);
                h.n *= 1.0 - 0.6 * near;
                return h;
            }
            h.ok = false;
        }
        // Step into the next cell along the nearest boundary.
        if tm.x < tm.y && tm.x < tm.z {
            t = tm.x;
            tm.x += td.x;
            cell.x += st.x;
            face = vec3<f32>(-st.x, 0.0, 0.0);
        } else if tm.y < tm.z {
            t = tm.y;
            tm.y += td.y;
            cell.y += st.y;
            face = vec3<f32>(0.0, -st.y, 0.0);
        } else {
            t = tm.z;
            tm.z += td.z;
            cell.z += st.z;
            face = vec3<f32>(0.0, 0.0, -st.z);
        }
    }
    return h;
}

// Half size of the box a conifer's needles fill: its longest boughs, and the lowest hanging.
fn needles_box(r: f32, ry: f32) -> vec3<f32> {
    return vec3<f32>(1.15 * r, ry + 0.35 * r, 1.15 * r);
}

struct NeedleHit {
    t: f32,
    n: vec3<f32>,
    tone: f32,
    shade: f32,
    ok: bool,
}

// A conifer's needles (PART_NEEDLES): the walk of `crown_hit`, through cells filled by the
// tree's own boughs (art/conifers.wgsl). `o_far`: the ray's origin from the crown's middle.
fn needle_hit(o_far: vec3<f32>, d: vec3<f32>, r: f32, ry: f32, seed: u32, px: f32) -> NeedleHit {
    var h: NeedleHit;
    h.ok = false;
    h.t = 1e30;
    let t_near = -dot(o_far, d);
    let o = o_far + d * t_near;
    let ext = needles_box(r, ry);
    let span = ray_box(o, d, -ext, ext);
    let t0 = max(span.x, -t_near);
    if span.y <= t0 {
        return h;
    }
    let tree = conifer_of(r, 2.0 * ry, seed);
    let cs = max(NEEDLE_CELL_M, px);
    // Cells on a lattice turned and tipped per tree, as a broadleaf's.
    let ph = 6.2831853 * vec2<f32>(seed_rnd(seed, 210u), seed_rnd(seed, 211u));
    let ca = cos(ph.x);
    let sa = sin(ph.x);
    let cb = cos(0.35 + 0.3 * sin(ph.y));
    let sb = sin(0.35 + 0.3 * sin(ph.y));
    let rot = mat3x3<f32>(vec3<f32>(ca, sb * sa, cb * sa), vec3<f32>(0.0, cb, -sb), vec3<f32>(-sa, sb * ca, cb * ca));
    let rot_t = transpose(rot);
    let dl = rot * d;
    let pw0 = rot * (o + d * t0);
    var cell = floor(pw0 / cs);
    let st = select(vec3<f32>(-1.0), vec3<f32>(1.0), dl > vec3<f32>(0.0));
    let inv = 1.0 / max(abs(dl), vec3<f32>(1e-6));
    var tm = ((cell + max(st, vec3<f32>(0.0))) * cs - pw0) * st * inv;
    let td = cs * inv;
    var t = 0.0;
    var face = -dl;
    for (var i = 0; i < 320; i++) {
        if t0 + t > span.y {
            break;
        }
        let q = rot_t * ((cell + 0.5) * cs) + vec3<f32>(0.0, ry, 0.0);
        let f = needles_at(tree, q, cs);
        let ci = vec3<i32>(cell);
        let key = vec2<i32>(ci.x ^ (ci.z * 73856093), ci.y ^ i32(seed * 7919u));
        if f.dens > 0.0 && hash2(key, 72u) < f.dens {
            let rnd = hash2(key, 73u);
            h.t = t_near + t0 + t;
            h.n = normalize(f.n + 0.3 * (rot_t * face) + (rnd - 0.5) * vec3<f32>(0.5, 0.3, -0.5));
            h.tone = f.tone + (rnd - 0.5) * 0.6;
            h.shade = f.shade;
            h.ok = true;
            return h;
        }
        if tm.x < tm.y && tm.x < tm.z {
            t = tm.x;
            tm.x += td.x;
            cell.x += st.x;
            face = vec3<f32>(-st.x, 0.0, 0.0);
        } else if tm.y < tm.z {
            t = tm.y;
            tm.y += td.y;
            cell.y += st.y;
            face = vec3<f32>(0.0, -st.y, 0.0);
        } else {
            t = tm.z;
            tm.z += td.z;
            cell.z += st.z;
            face = vec3<f32>(0.0, 0.0, -st.z);
        }
    }
    return h;
}

@fragment
fn fs_part(i: PartV) -> GOut {
    return part_dab(i);
}

@fragment
fn fs_part_atlas(i: PartV) -> AtlasOut {
    return atlas_out(part_dab(i));
}

fn part_dab(i: PartV) -> GOut {
    // One dab grid per tree, anchored at its crown.
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, i.c.xyz), fu.size.xy);
    let kind = part_kind(i.b);
    var hit: PartHit;
    var cell_rnd = 0.5;
    var needle_tone = 0.0;
    var shade = 0.0;
    if kind == PART_CROWN {
        let ch = crown_hit(ray[0] - i.a.xyz, ray[1], i.a.xyz + u.origin.xyz, i.a.w, i.b.x, part_leaf(i.b.y), fu.view.y);
        hit.t = ch.t;
        hit.ok = ch.ok;
        cell_rnd = ch.rnd;
        // A leaf cluster faces mostly out from the crown, a little towards the cell's side.
        let p0 = ray[0] + ray[1] * ch.t;
        let hull = normalize((p0 - i.a.xyz) / vec3<f32>(i.a.w, i.b.x, i.a.w) + vec3<f32>(0.0, 1e-3, 0.0));
        hit.n = normalize(hull + 0.5 * ch.n + (cell_rnd - 0.5) * vec3<f32>(0.8, 0.4, -0.8));
    } else if kind == PART_NEEDLES {
        let nh = needle_hit(ray[0] - i.a.xyz, ray[1], i.a.w, i.b.x, part_seed(i.b.y), fu.view.y);
        hit.t = nh.t;
        hit.ok = nh.ok;
        hit.n = nh.n;
        needle_tone = nh.tone;
        shade = 0.22 * nh.shade;
    } else {
        hit = hit_part(ray[0] - i.a.xyz, ray[1], kind, i.a.w, i.b.x, i.d.xyz);
    }
    if !hit.ok {
        discard;
    }
    let p = ray[0] + ray[1] * hit.t;
    let mat = part_mat(i.b.y);
    let detail = i.b.w;
    let h = i.d.w;
    var n = hit.n;
    var tone = i.b.z;
    if kind == PART_TRUNK || kind == PART_LIMB {
        tone -= 0.3;
    } else if kind == PART_NEEDLES {
        // Its boughs say what is lit and what is inside; under a few pixels, the stand's mean.
        n = normalize(mix(i.d.xyz, n, detail));
        let low = 1.0 - clamp((p.y - i.c.w) / h, 0.0, 1.0);
        tone += mix(-0.67, needle_tone + 0.3 - 0.4 * low, detail);
        shade *= detail;
    } else {
        if kind == PART_CROWN {
            tone += (cell_rnd - 0.5) * 0.6;
        }
        // Facing into the crown (its underside and the gaps between clumps) is shaded,
        // facing out is open; the lower crown sits in the stand's shade.
        let out = dot(n, normalize(p - i.c.xyz + vec3<f32>(0.0, 1e-3, 0.0)));
        var occ = clamp(0.3 - 0.5 * out, 0.0, 1.0);
        // A crown under a few pixels shows only the stand's mean: the ground's slope and shade.
        n = normalize(mix(i.d.xyz, n, detail));
        occ = mix(0.35, occ, detail);
        tone -= occ * 1.4;
        tone -= mix(0.3, 1.0 - clamp((p.y - i.c.w) / h, 0.0, 1.0), detail) * 0.6;
    }
    var o: GOut;
    o.albedo = gbuf(mat, tone, shade);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = thing_dab(p, i.clip.xy, o.depth);
    return o;
}

@fragment
fn fs_part_shadow(i: PartV) -> @builtin(frag_depth) f32 {
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let kind = part_kind(i.b);
    var t = 0.0;
    if kind == PART_CROWN {
        let ch = crown_hit(ray[0] - i.a.xyz, ray[1], i.a.xyz + u.origin.xyz, i.a.w, i.b.x, part_leaf(i.b.y), fu.view.y);
        if !ch.ok {
            discard;
        }
        t = ch.t;
    } else if kind == PART_NEEDLES {
        let nh = needle_hit(ray[0] - i.a.xyz, ray[1], i.a.w, i.b.x, part_seed(i.b.y), fu.view.y);
        if !nh.ok {
            discard;
        }
        t = nh.t;
    } else {
        let hit = hit_part(ray[0] - i.a.xyz, ray[1], kind, i.a.w, i.b.x, i.d.xyz);
        if !hit.ok {
            discard;
        }
        t = hit.t;
    }
    let p = ray[0] + ray[1] * t;
    let clip = u.sun_view_proj * vec4<f32>(p, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
