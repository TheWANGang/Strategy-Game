// Stylised engine: low-resolution mesh rendering with hue-shifted light bands,
// sun shadows and procedural leaf-card trees. See stylized.rs.

struct Frame {
    view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    cam_right: vec4<f32>, // w: world units per pixel
    cam_up: vec4<f32>,    // w: time in seconds
    sun: vec4<f32>,       // direction to the sun; w: shadows on
    eye: vec4<f32>,       // direction to the camera; w: zoom
    focus: vec4<f32>,     // point looked at; w: haze strength
    params: vec4<f32>,    // x: trees shown, y: texture, z: outline, w: shadow map size
    size: vec4<f32>,      // x, y: target size in pixels; z: diagnostic layer shown
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_samp: sampler_comparison;

// ---- noise -------------------------------------------------------------------------------

fn hash_u(x: u32) -> u32 {
    var h = x * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    return (h >> 22u) ^ h;
}
fn hash3(a: u32, b: u32, c: u32) -> u32 {
    return hash_u(a ^ hash_u(b ^ hash_u(c)));
}
fn rnd(a: u32, b: u32, c: u32) -> f32 {
    return f32(hash3(a, b, c) & 0xffffffu) / 16777216.0;
}
fn vnoise(p: vec2<f32>, s: u32) -> f32 {
    let i = floor(p);
    let f = p - i;
    let w = f * f * (3.0 - 2.0 * f);
    let ix = bitcast<u32>(i32(i.x));
    let iy = bitcast<u32>(i32(i.y));
    let a = rnd(ix, iy, s);
    let b = rnd(ix + 1u, iy, s);
    let c = rnd(ix, iy + 1u, s);
    let d = rnd(ix + 1u, iy + 1u, s);
    return mix(mix(a, b, w.x), mix(c, d, w.x), w.y);
}
// ---- light -------------------------------------------------------------------------------

// Four light bands. Shadows shift towards blue-violet, light towards warm yellow:
// the colour changes hue with light, not only brightness.
fn ramp(albedo: vec3<f32>, light: f32) -> vec3<f32> {
    if light < 0.2 {
        return albedo * vec3<f32>(0.30, 0.33, 0.52) + vec3<f32>(0.02, 0.025, 0.075);
    }
    if light < 0.45 {
        return albedo * vec3<f32>(0.58, 0.62, 0.80) + vec3<f32>(0.015, 0.02, 0.055);
    }
    if light < 0.8 {
        return albedo;
    }
    return albedo * vec3<f32>(1.08, 1.05, 0.95) + vec3<f32>(0.06, 0.05, 0.02);
}

fn shadow_tap(uv: vec2<f32>, z: f32) -> f32 {
    return textureSampleCompareLevel(shadow_map, shadow_samp, uv, z);
}

// 1 = in sunlight, 0 = in shadow.
fn sunlit(world: vec3<f32>, bias: f32) -> f32 {
    if u.sun.w < 0.5 {
        return 1.0;
    }
    let s = u.sun_view_proj * vec4<f32>(world, 1.0);
    let uv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0 || s.z > 1.0 {
        return 1.0;
    }
    let t = 0.6 / u.params.w;
    let z = s.z - bias;
    return (shadow_tap(uv + vec2<f32>(-t, -t), z) + shadow_tap(uv + vec2<f32>(t, -t), z)
        + shadow_tap(uv + vec2<f32>(-t, t), z) + shadow_tap(uv + vec2<f32>(t, t), z)) * 0.25;
}

fn texture_amount() -> f32 {
    // Fade fine texture out when a pixel covers a lot of ground, to avoid sparkle.
    return clamp(1.6 - u.cam_right.w * 4.0, 0.0, 1.0) * u.params.y;
}

struct GOut {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec4<f32>, // xyz: normal, w: 1 terrain, 0.66 tree, 0.33 water
}

// ---- terrain -----------------------------------------------------------------------------

struct TerrainIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo: vec4<f32>,
    @location(3) extra: vec4<f32>, // x: snow, y: forest, z: farmland
}

struct TerrainOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo: vec3<f32>,
    @location(3) extra: vec4<f32>,
    @location(4) layer: vec3<f32>,
}

@vertex
fn vs_terrain(v: TerrainIn, @location(4) layer: vec4<f32>) -> TerrainOut {
    var o: TerrainOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.world = v.pos;
    o.normal = v.normal;
    o.albedo = v.albedo.rgb;
    o.extra = v.extra;
    o.layer = layer.rgb;
    return o;
}

@fragment
fn fs_terrain(i: TerrainOut) -> GOut {
    let n = normalize(i.normal);
    let p = i.world;
    var o: GOut;
    o.normal = vec4<f32>(n * 0.5 + 0.5, 1.0);
    if u.size.z > 0.5 {
        // Diagnostic layer: flat data colours with plain shading, for reading the data.
        let shade = 0.6 + 0.4 * max(dot(n, u.sun.xyz), 0.0) * sunlit(p + n * 0.03, 0.0004);
        o.colour = vec4<f32>(i.layer * shade, 1.0);
        return o;
    }
    let tex = texture_amount();
    // Clumps a few pixels across: they push light across band edges in blobs, which reads
    // as painted texture rather than noise.
    let clump = vnoise(p.xz * 5.0, 3u) * 0.65 + vnoise(p.xz * 13.0, 5u) * 0.35 - 0.5;
    var albedo = i.albedo * (1.0 + (vnoise(p.xz * 1.1, 9u) - 0.5) * 0.16);
    // Colour blends between materials step in irregular clusters instead of airbrushing.
    albedo = floor(albedo * 14.0 + vnoise(p.xz * 6.0, 15u)) / 14.0;

    // Farmland: a patchwork of small fields in a few crop colours, with darker hedgerows.
    if i.extra.z > 0.5 {
        let q = p.xz * 2.2 + vec2<f32>(vnoise(p.xz * 0.6, 21u), vnoise(p.xz * 0.6 + 7.0, 21u)) * 1.2;
        let f = floor(q);
        let k = rnd(bitcast<u32>(i32(f.x)), bitcast<u32>(i32(f.y)), 23u);
        var crop = albedo * vec3<f32>(0.9, 1.04, 0.8);
        if k > 0.66 {
            crop = albedo * vec3<f32>(1.22, 1.1, 0.78);
        } else if k > 0.33 {
            crop = albedo * vec3<f32>(1.05, 0.92, 0.74);
        }
        let e = q - f;
        if min(min(e.x, e.y), min(1.0 - e.x, 1.0 - e.y)) < 0.07 * tex + 0.001 {
            crop = albedo * vec3<f32>(0.62, 0.72, 0.5);
        }
        albedo = mix(albedo, crop, smoothstep(0.5, 0.8, i.extra.z));
    }

    let steep = 1.0 - n.y;
    if steep + clump * 0.3 * tex > 0.4 {
        let band = vnoise(vec2<f32>(p.y * 6.0, (p.x + p.z) * 0.4), 41u);
        albedo = mix(vec3<f32>(0.50, 0.45, 0.41), vec3<f32>(0.66, 0.60, 0.53), band);
    }
    var clump_light = clump * 0.24 * tex;
    if i.extra.x + clump * 0.6 > 0.55 && n.y > 0.5 {
        albedo = vec3<f32>(0.93, 0.95, 0.98);
        clump_light = clump_light * 0.4;
    }

    var light_bonus = 0.0;
    if i.extra.y > 0.3 {
        if u.params.x > 0.5 {
            albedo = albedo * 0.8; // forest floor under trees
        } else {
            // Trees too small to draw: a canopy of lit clumps instead.
            albedo = albedo * vec3<f32>(0.9, 1.15, 0.85);
            light_bonus = (vnoise(p.xz * 4.0, 31u) - 0.5) * 0.7;
        }
    }

    let sun = sunlit(p + n * 0.03, 0.0004);
    let lambert = max(dot(n, u.sun.xyz), 0.0);
    var light = lambert * sun * 0.85 + 0.15 + n.y * 0.1 + light_bonus;
    light += clump_light;
    // Light dither: random 2x2-pixel cells anchored to the ground (not the screen), so it
    // doesn't swim when panning and has no regular grid pattern.
    let dc = floor(p.xz / (u.cam_right.w * 2.0));
    light += (rnd(bitcast<u32>(i32(dc.x)), bitcast<u32>(i32(dc.y)), 51u) - 0.5) * 0.07 * tex;
    o.colour = vec4<f32>(ramp(albedo, light), 1.0);
    return o;
}

@vertex
fn vs_terrain_shadow(v: TerrainIn) -> @builtin(position) vec4<f32> {
    return u.view_proj * vec4<f32>(v.pos, 1.0);
}

// ---- props: people, buildings, markers -----------------------------------------------------

struct PropOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo: vec3<f32>,
}

@vertex
fn vs_prop(v: TerrainIn) -> PropOut {
    var o: PropOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.world = v.pos;
    o.normal = v.normal;
    o.albedo = v.albedo.rgb;
    return o;
}

@fragment
fn fs_prop(i: PropOut) -> GOut {
    let n = normalize(i.normal);
    var o: GOut;
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.66);
    let sun = sunlit(i.world + n * 0.01, 0.0002);
    let light = max(dot(n, u.sun.xyz), 0.0) * sun * 0.85 + 0.2 + n.y * 0.1;
    o.colour = vec4<f32>(ramp(i.albedo, light), 1.0);
    return o;
}

// ---- water -------------------------------------------------------------------------------

struct WaterIn {
    @location(0) pos: vec3<f32>,
    @location(1) info: vec2<f32>, // x: ground height, y: river
}

struct WaterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) info: vec2<f32>,
}

@vertex
fn vs_water(v: WaterIn) -> WaterOut {
    var o: WaterOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.world = v.pos;
    o.info = v.info;
    return o;
}

@fragment
fn fs_water(i: WaterOut) -> GOut {
    let p = i.world;
    let depth = p.y - i.info.x;
    if depth < 0.0 {
        discard;
    }
    let t = u.cam_up.w;
    let wave = vnoise(p.xz * 3.0 + vec2<f32>(t * 0.3, t * 0.2), 7u) * 0.6
        + vnoise(p.xz * 7.0 - vec2<f32>(t * 0.25, t * 0.4), 8u) * 0.4;
    let d = depth + (wave - 0.5) * 0.08;
    let foam = vec3<f32>(0.88, 0.94, 0.95);
    let shallow = vec3<f32>(0.36, 0.72, 0.72);
    let mid = vec3<f32>(0.17, 0.45, 0.66);
    let deep = vec3<f32>(0.10, 0.21, 0.45);
    var col = deep;
    if i.info.y > 0.5 {
        col = mix(shallow, mid, 0.65);
    } else {
        let surf = 0.03 + 0.02 * sin(t * 1.3 + p.x * 0.7 + p.z * 0.5);
        if d < surf {
            col = foam;
        } else if d < 0.25 {
            col = shallow;
        } else if d < 1.0 {
            col = mid;
        }
    }
    let sun = sunlit(p, 0.0004);
    if sun < 0.5 {
        col = col * vec3<f32>(0.58, 0.64, 0.82);
    } else if wave > 0.8 && d > 0.08 {
        col = col * 1.2 + vec3<f32>(0.08, 0.08, 0.06);
    }
    var o: GOut;
    o.colour = vec4<f32>(col, 1.0);
    o.normal = vec4<f32>(0.5, 1.0, 0.5, 0.33);
    return o;
}

// ---- trees -------------------------------------------------------------------------------
// Each tree is a trunk plus a cloud of small camera-facing leaf cards. Every card is lit as
// part of one rounded crown and as a little rounded clump of its own.

const CARDS: u32 = 30u;

struct TreeIn {
    @location(0) pos_size: vec4<f32>,
    @location(1) info: vec4<u32>, // x: kind, y: seed, z: rgba colour, w: snowy
}

struct TreeOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo: vec3<f32>,
    @location(3) centre: vec3<f32>,
    @location(4) @interpolate(flat) misc: vec4<f32>, // x: trunk, y: snowy, z: outerness, w: random
}

fn quad_corner(k: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    return c[k];
}

@vertex
fn vs_tree(@builtin(vertex_index) vi: u32, t: TreeIn) -> TreeOut {
    let card = vi / 6u;
    let c = quad_corner(vi % 6u);
    let kind = t.info.x;
    let seed = t.info.y;
    let size = t.pos_size.w;
    let base = t.pos_size.xyz;
    let right = u.cam_right.xyz;
    let up = u.cam_up.xyz;
    var o: TreeOut;
    o.uv = c;
    o.albedo = unpack4x8unorm(t.info.z).rgb;
    let r0 = rnd(seed, card, 1u);
    let r1 = rnd(seed, card, 2u);
    let r2 = rnd(seed, card, 3u);
    var world = base;
    if card == 0u {
        // Trunk: upright, facing the camera around the vertical axis only.
        let rh = normalize(vec3<f32>(right.x, 0.0, right.z) + vec3<f32>(1e-5, 0.0, 0.0));
        var height = size * 0.45;
        var width = size * 0.045;
        if kind == 0u { height = size * 0.3; width = size * 0.04; }
        if kind == 3u { height = size * 0.75; width = size * 0.035; }
        world = base + rh * c.x * width + vec3<f32>(0.0, (c.y * 0.5 + 0.5) * height - 0.03, 0.0);
        o.normal = rh * c.x;
        o.centre = base + vec3<f32>(0.0, height * 0.5, 0.0);
        o.albedo = vec3<f32>(0.36, 0.25, 0.18);
        o.misc = vec4<f32>(1.0, 0.0, 0.0, r0);
    } else {
        var centre = vec3<f32>(0.0);
        var n = vec3<f32>(0.0, 1.0, 0.0);
        var half = size * 0.12;
        var outer = 1.0;
        if kind == 0u {
            // Conifer: cards on a cone, in loose tiers, smaller towards the tip.
            let h = r0;
            let ang = r1 * 6.2831853;
            let rr = mix(0.45, 1.0, r2);
            let radius = (1.0 - h) * 0.27 * size + 0.02;
            let d = vec3<f32>(cos(ang), 0.0, sin(ang));
            centre = base + vec3<f32>(0.0, (0.22 + 0.74 * h) * size, 0.0) + d * radius * rr;
            n = normalize(d * rr + vec3<f32>(0.0, 0.6, 0.0));
            half = size * (0.07 + 0.07 * (1.0 - h));
            outer = rr;
        } else {
            var mid = vec3<f32>(0.0, 0.62, 0.0) * size;
            var radii = vec3<f32>(0.30, 0.27, 0.30) * size;
            if kind == 2u { radii = vec3<f32>(0.34, 0.28, 0.34) * size; mid = vec3<f32>(0.0, 0.66, 0.0) * size; }
            if kind == 3u { radii = vec3<f32>(0.42, 0.09, 0.42) * size; mid = vec3<f32>(0.0, 0.8, 0.0) * size; }
            let z = r0 * 2.0 - 1.0;
            let ang = r1 * 6.2831853;
            let ring = sqrt(max(1.0 - z * z, 0.0));
            let d = vec3<f32>(ring * cos(ang), z, ring * sin(ang));
            let rr = mix(0.4, 1.0, sqrt(r2));
            centre = base + mid + d * rr * radii;
            n = normalize(d * rr + vec3<f32>(0.0, 0.25, 0.0));
            if kind == 3u { n = normalize(d * rr + vec3<f32>(0.0, 0.8, 0.0)); }
            half = size * 0.13 * (1.25 - 0.4 * rr);
            outer = rr;
        }
        world = centre + (right * c.x + up * c.y) * half;
        o.normal = n;
        o.centre = centre;
        o.misc = vec4<f32>(0.0, f32(t.info.w), outer, r0 + r1);
    }
    o.clip = u.view_proj * vec4<f32>(world, 1.0);
    return o;
}

fn leaf_mask(uv: vec2<f32>, r: f32) -> bool {
    let edge = 0.6 + 0.4 * vnoise(uv * 2.2 + vec2<f32>(r * 17.0, r * 29.0), 13u);
    return length(uv) <= edge;
}

@fragment
fn fs_tree(i: TreeOut) -> GOut {
    var o: GOut;
    if i.misc.x > 0.5 {
        let n = normalize(i.normal + u.eye.xyz * 0.8);
        let light = max(dot(n, u.sun.xyz), 0.0) * sunlit(i.centre, 0.0004) * 0.8 + 0.15;
        o.colour = vec4<f32>(ramp(i.albedo, light), 1.0);
        o.normal = vec4<f32>(n * 0.5 + 0.5, 0.66);
        return o;
    }
    if !leaf_mask(i.uv, i.misc.w) {
        discard;
    }
    let r = min(length(i.uv), 1.0);
    let local = u.cam_right.xyz * i.uv.x + u.cam_up.xyz * i.uv.y + u.eye.xyz * sqrt(1.0 - r * r);
    let n = normalize(i.normal * 0.75 + local * 0.55);
    var albedo = i.albedo;
    if i.misc.y > 0.5 && n.y + (vnoise(i.uv * 3.0 + i.misc.w * 11.0, 17u) - 0.5) * 0.4 > 0.5 {
        albedo = vec3<f32>(0.90, 0.93, 0.97);
    }
    // Shadow is looked up at the clump centre, nudged towards the sun: a clump is lit or
    // shaded as a whole, which keeps the crown's shading in readable blobs.
    let sun = sunlit(i.centre + u.sun.xyz * 0.12, 0.0004);
    let lambert = max(dot(n, u.sun.xyz), 0.0);
    var light = lambert * sun * 0.8 + 0.1 + (i.misc.z - 0.5) * 0.3 + n.y * 0.06;
    // A small, fixed nudge per clump (not per pixel) varies band edges between clumps.
    light += (fract(i.misc.w * 7.31) - 0.5) * 0.08;
    o.colour = vec4<f32>(ramp(albedo, light), 1.0);
    o.normal = vec4<f32>(n * 0.5 + 0.5, 0.66);
    return o;
}

@fragment
fn fs_tree_shadow(i: TreeOut) {
    if i.misc.x < 0.5 && !leaf_mask(i.uv, i.misc.w) {
        discard;
    }
}
