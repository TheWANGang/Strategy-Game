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

// Screen pixels per art pixel: the side of a dab (ART_SCALE in mod.rs).
const ART_PX: f32 = 3.0;

// The centre (in pixels) of the dab holding pixel `frag`, on the dab grid anchored at the
// local point `anchor`.
fn dab_centre(frag: vec2<f32>, anchor: vec3<f32>) -> vec2<f32> {
    let c = u.view_proj * vec4<f32>(anchor, 1.0);
    let a = round(vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5) * fu.size.xy);
    return a + (floor((frag - a) / ART_PX) + 0.5) * ART_PX;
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
    @location(2) dab: vec4<f32>, // the dab's centre (local m), w = 1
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
    o.dab = vec4<f32>(p, 1.0);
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
    let pad = 2.0 * (ART_PX + 1.0) / size;
    mn = vec3<f32>(mn.xy - pad, mn.z);
    mx = vec3<f32>(mx.xy + pad, mx.z);
    if any(mx.xy < vec2<f32>(-1.0)) || any(mn.xy > vec2<f32>(1.0)) || mx.z < 0.0 || mn.z > 1.0 {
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

@vertex
fn vs_part(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PartV {
    return part_vertex(vi, ii, u.view_proj, fu.size.xy);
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

// Close up, a leafy part is clusters of leaves with gaps between: the hit point's leaf
// cluster (cells of LEAF_CELL_M, gently warped so they don't read as cubes) is a gap, or a
// cluster with its own facing and shade. x: 1 for a gap, yzw: the cluster's random values.
fn leaf_gap(p: vec3<f32>, leaf: f32, px: f32, rim: f32) -> vec4<f32> {
    let g = leaf_gaps(px);
    if g <= 0.0 {
        return vec4<f32>(0.0, 0.5, 0.5, 0.5);
    }
    let w = p / LEAF_CELL_M;
    let q = w + 0.35 * sin(w.yzx * 1.7 + w.zxy * 0.9);
    let c = vec3<i32>(floor(q));
    let cz = c.z * 73856093;
    let k = vec2<i32>(c.x ^ cz, c.y);
    let r = vec3<f32>(hash2(k, 71u), hash2(k, 72u), hash2(k, 73u));
    // Gaps gather towards a clump's rim (`rim`: 0 facing the eye, 1 edge-on), so clumps end
    // in ragged sprays of leaves rather than round outlines.
    let share = (mix(0.9, 0.42, leaf) + 0.4 * rim * rim) * g;
    return vec4<f32>(select(0.0, 1.0, hash2(k, 70u) < share), r);
}

@fragment
fn fs_part(i: PartV) -> GOut {
    // One dab grid per tree, anchored at its crown.
    let ray = ray_from(u.inv_view_proj, dab_centre(i.clip.xy, i.c.xyz), fu.size.xy);
    let kind = part_kind(i.b);
    let hit = hit_part(ray[0] - i.a.xyz, ray[1], kind, i.a.w, i.b.x, i.d.xyz);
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
    } else {
        if kind == PART_SPHEROID {
            let lg = leaf_gap(p + u.origin.xyz, part_leaf(i.b.y), fu.view.y, 1.0 - abs(dot(hit.n, ray[1])));
            if lg.x > 0.5 {
                discard;
            }
            let gg = leaf_gaps(fu.view.y);
            n = normalize(n + (lg.yzw - 0.5) * 1.2 * gg);
            tone += (lg.y - 0.5) * 0.6 * gg;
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
    o.albedo = gbuf(mat, tone, 0.0);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.92);
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    o.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    o.dab = vec4<f32>(p, 1.0);
    return o;
}

@fragment
fn fs_part_shadow(i: PartV) -> @builtin(frag_depth) f32 {
    let ray = ray_from(fu.inv_sun_vp, i.clip.xy, fu.size.zw);
    let kind = part_kind(i.b);
    let hit = hit_part(ray[0] - i.a.xyz, ray[1], kind, i.a.w, i.b.x, i.d.xyz);
    if !hit.ok {
        discard;
    }
    let p = ray[0] + ray[1] * hit.t;
    if kind == PART_SPHEROID && leaf_gap(p + u.origin.xyz, part_leaf(i.b.y), fu.view.y, 0.0).x > 0.5 {
        discard;
    }
    let clip = u.sun_view_proj * vec4<f32>(p, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}
