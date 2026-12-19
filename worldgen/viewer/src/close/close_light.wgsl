// Close view lighting pass: lights the geometry buffers. Prefixed with common.wgsl.

@group(0) @binding(3) var g_albedo: texture_2d<f32>;
@group(0) @binding(4) var g_normal: texture_2d<f32>;
@group(0) @binding(5) var g_depth: texture_depth_2d;
@group(0) @binding(6) var g_anchor: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn world_at(px: vec2<i32>, size: vec2<i32>, d: f32) -> vec3<f32> {
    let uv = (vec2<f32>(px) + 0.5) / vec2<f32>(size);
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    let w = u.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// Ambient occlusion from the depth around a pixel: how much of the nearby picture is
// nearer the eye than this surface, within about a metre and a half.
fn occlusion(px: vec2<i32>, size: vec2<i32>, p: vec3<f32>, n: vec3<f32>) -> f32 {
    let reach = clamp(1.2 / u.light.z, 2.0, 8.0);
    var dark = 0.0;
    for (var k = 0; k < 8; k++) {
        let a = f32(k) * 0.785 + hash2(px, 50u) * 0.785;
        let r = reach * (0.5 + 0.5 * f32(k % 2));
        let q = clamp(px + vec2<i32>(vec2<f32>(cos(a), sin(a)) * r), vec2<i32>(0), size - 1);
        let d = textureLoad(g_depth, q, 0);
        if d >= 1.0 {
            continue;
        }
        let o = world_at(q, size, d) - p;
        let dist = length(o);
        if dist > 0.05 {
            dark += max(dot(n, o / dist) - 0.15, 0.0) * smoothstep(2.5, 0.6, dist);
        }
    }
    return clamp(1.0 - dark / 8.0 * 1.6, 0.25, 1.0);
}

// ---- pixel marks ------------------------------------------------------------------------------
// Every surface is painted in flat-coloured rectangular marks attached to its element (the
// ground, a house, a tree, a person), not to the screen. Each mark takes the light at its
// own centre, so it is one colour; its size depends on what is drawn (blades of grass,
// straws of thatch, planks, leaves, small marks on people). Marks have a fixed size in
// the world: zooming in grows them, then they split in two, one by one.

// Mark size in screen pixels at the start of a zoom step: width, height.
fn mark_size(kind: u32) -> vec2<f32> {
    switch kind {
        case 1u: { return vec2<f32>(2.0, 5.0); }  // grass: blades
        case 2u: { return vec2<f32>(3.0, 2.0); }  // soil, sand, paths
        case 3u: { return vec2<f32>(3.0, 3.0); }  // gravel
        case 4u: { return vec2<f32>(5.0, 4.0); }  // rock
        case 5u: { return vec2<f32>(6.0, 4.0); }  // snow
        case 6u: { return vec2<f32>(4.0, 2.0); }  // tilled rows
        case 7u: { return vec2<f32>(2.0, 6.0); }  // thatch: straws
        case 8u: { return vec2<f32>(4.0, 4.0); }  // daub
        case 9u: { return vec2<f32>(4.0, 3.0); }  // stone
        case 10u: { return vec2<f32>(5.0, 2.0); } // wood: planks
        case 11u: { return vec2<f32>(4.0, 4.0); } // leaves
        case 12u: { return vec2<f32>(2.0, 4.0); } // bark
        case 13u: { return vec2<f32>(3.0, 3.0); } // turf
        case 14u: { return vec2<f32>(2.0, 2.0); } // people and fine parts
        case 31u: { return vec2<f32>(2.0, 2.0); } // embers
        default: { return vec2<f32>(3.0, 3.0); }
    }
}

struct Mark {
    cell: vec3<i32>,     // x, y, and 1 if split
    centre: vec2<f32>,   // in the element's view-plane metres
}

// The mark a point of an element is in.
fn mark_of(anchor: vec3<f32>, element: f32, kind: u32) -> Mark {
    let l = vec2<f32>(dot(anchor, u.cam_right.xyz), dot(anchor, u.cam_up.xyz));
    let m = u.light.z;
    let level = log2(m);
    let step = exp2(ceil(level));
    // How far this zoom step has gone: marks grow from their size to twice it.
    let grown = ceil(level) - level;
    let size = mark_size(kind) * u.sky_colour.w * step;
    let e = i32(element);
    // Stagger columns of tall marks and rows of wide ones, so marks don't line up.
    var offset = vec2<f32>(0.0);
    if size.y > size.x {
        offset.y = hash2(vec2<i32>(i32(floor(l.x / size.x)), e), 60u) * size.y;
    } else {
        offset.x = hash2(vec2<i32>(i32(floor(l.y / size.y)), e), 61u) * size.x;
    }
    let coarse = vec2<i32>(floor((l + offset) / size));
    var mk: Mark;
    if hash3(vec3<i32>(coarse, e), 62u) < grown {
        let half = size * 0.5;
        let fine = vec2<i32>(floor((l + offset) / half));
        mk.cell = vec3<i32>(fine, 1);
        mk.centre = (vec2<f32>(fine) + 0.5) * half - offset;
    } else {
        mk.cell = vec3<i32>(coarse, 0);
        mk.centre = (vec2<f32>(coarse) + 0.5) * size - offset;
    }
    return mk;
}

fn class_at(a: vec4<f32>) -> u32 {
    return u32(round(a.a * 32.0));
}

// The pixel that stands for a mark: its centre, if that pixel shows the same mark;
// else a point part way there; else the pixel itself.
fn mark_pixel(px: vec2<i32>, size: vec2<i32>, here: vec2<f32>, mk: Mark, element: f32, kind: u32) -> vec2<i32> {
    let m = u.light.z;
    let to_centre = (mk.centre - here) / m;
    for (var k = 0; k < 3; k++) {
        let f = 1.0 - f32(k) * 0.4;
        let q = clamp(px + vec2<i32>(round(vec2<f32>(to_centre.x, -to_centre.y) * f)), vec2<i32>(0), size - 1);
        if textureLoad(g_depth, q, 0) >= 1.0 {
            continue;
        }
        let qa = textureLoad(g_anchor, q, 0);
        if abs(qa.w - element) > 0.5 || class_at(textureLoad(g_albedo, q, 0)) != kind {
            continue;
        }
        let qm = mark_of(qa.xyz, qa.w, kind);
        if all(qm.cell == mk.cell) {
            return q;
        }
    }
    return px;
}

@fragment
fn fs_light(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let here = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(g_depth));
    if textureLoad(g_depth, here, 0) >= 1.0 {
        return vec4<f32>(u.sky_colour.rgb * 1.1, 1.0);
    }
    let own = textureLoad(g_anchor, here, 0);
    let kind = class_at(textureLoad(g_albedo, here, 0));
    let mk = mark_of(own.xyz, own.w, kind);
    let l = vec2<f32>(dot(own.xyz, u.cam_right.xyz), dot(own.xyz, u.cam_up.xyz));
    // Light the whole mark as its centre is lit.
    let px = mark_pixel(here, size, l, mk, own.w, kind);
    let d = textureLoad(g_depth, px, 0);
    let a = textureLoad(g_albedo, px, 0);
    let nn = textureLoad(g_normal, px, 0);
    let n = normalize(nn.xyz);
    let p = world_at(px, size, d);
    if kind == 31u {
        return vec4<f32>(a.rgb * (2.5 + u.fire.w * 0.6), 1.0);
    }
    // Light in bands, as pixel art is shaded: the sun in three steps, the shade of
    // nooks in two. Where bands meet, whole marks fall one side or the other.
    let dither = hash3(vec3<i32>(mk.cell.xy, i32(own.w) * 3 + mk.cell.z), 63u) - 0.5;
    let ao = 0.55 + 0.45 * steps((occlusion(px, size, p, n) - 0.25) / 0.75, 2.0, dither);
    let sun = steps(sun_amount(n, p), 3.0, dither);
    var c = a.rgb * (u.sun_colour.rgb * sun + ambient_light(n, p, ao));
    // Wet ground and leaves shine a little.
    let wet = nn.w;
    if wet > 0.01 {
        c += specular(n, p, mix(20.0, 90.0, wet)) * wet * 0.5;
    }
    return vec4<f32>(c, 1.0);
}
