// World view composite, as the map finishes its picture: soft outlines in a darker, cooler
// shade of the thing in front, haze with distance, sky, a little saturation and a gentle
// vignette. The lit picture is already display colour.

@group(0) @binding(0) var hdr: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var<uniform> post: array<vec4<f32>, 100>;
// 0: x outline strength, y outline depth step, z haze per metre, w exposure
// 1: rgb haze colour (linear), w metres per unit of depth
// 2..5: inverse view-projection (columns)
// 6: mist: x level (m), y thickness (m), z density (per m), w time (s)
// 7: xyz towards the sun, w palette strength
// 8: rgb sunlight, w 1 / sin(pitch)
// 9: rgb skylight, w number of palette colours
// 10: xy wind (m/s), z art pixel (m)
// 11: xyz towards the eye
// 12..: the palette: xyz OKLab, w the colour as 0xRRGGBB

const PALETTE: i32 = 12;

@vertex
fn vs_post(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn hash2(p: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(p.x) * 0x9E3779B1u) ^ (bitcast<u32>(p.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

fn vnoise(p: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash2(i, salt);
    let b = hash2(i + vec2<i32>(1, 0), salt);
    let c = hash2(i + vec2<i32>(0, 1), salt);
    let d = hash2(i + vec2<i32>(1, 1), salt);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn bayer(px: vec2<u32>) -> f32 {
    var m = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    return (m[(px.y % 4u) * 4u + (px.x % 4u)] + 0.5) / 16.0;
}

// ACES filmic curve (Narkowicz's fit).
fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Linear sRGB to OKLab (Ottosson).
fn oklab(c: vec3<f32>) -> vec3<f32> {
    let l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    let m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    let s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    let q = pow(max(vec3<f32>(l, m, s), vec3<f32>(0.0)), vec3<f32>(1.0 / 3.0));
    return vec3<f32>(
        0.2104542553 * q.x + 0.7936177850 * q.y - 0.0040720468 * q.z,
        1.9779984951 * q.x - 2.4285922050 * q.y + 0.4505937099 * q.z,
        0.0259040371 * q.x + 0.7827717662 * q.y - 0.8086757660 * q.z,
    );
}

fn unpack(hex: f32) -> vec3<f32> {
    let h = u32(hex);
    return vec3<f32>(f32((h >> 16u) & 255u), f32((h >> 8u) & 255u), f32(h & 255u)) / 255.0;
}

fn world_at(px: vec2<i32>, size: vec2<i32>, d: f32) -> vec3<f32> {
    let uv = (vec2<f32>(px) + 0.5) / vec2<f32>(size);
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    let w = mat4x4<f32>(post[2], post[3], post[4], post[5]) * ndc;
    return w.xyz / w.w;
}

@fragment
fn fs_post(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(hdr));
    var c = textureLoad(hdr, px, 0).rgb;
    let d = textureLoad(depth, px, 0);
    let dither = bayer(vec2<u32>(px));

    // Outlines belong to the thing in front: the pixel just outside its edge takes a dark
    // shade of that thing's own colour (a "selective outline"), not a darkened background.
    if post[0].x > 0.0 {
        var nearer = 0.0;
        var front = c;
        for (var k = 0; k < 4; k++) {
            var off = vec2<i32>(1, 0);
            if k == 1 { off = vec2<i32>(-1, 0); }
            if k == 2 { off = vec2<i32>(0, 1); }
            if k == 3 { off = vec2<i32>(0, -1); }
            let q = clamp(px + off, vec2<i32>(0), size - 1);
            let gap = d - textureLoad(depth, q, 0);
            if gap > nearer {
                nearer = gap;
                front = textureLoad(hdr, q, 0).rgb;
            }
        }
        if nearer > post[0].y {
            let dark = front * vec3<f32>(0.6, 0.62, 0.78);
            c = mix(c, dark, post[0].x);
        }
    }

    let ndc = vec2<f32>(frag.x / f32(size.x) * 2.0 - 1.0, 1.0 - frag.y / f32(size.y) * 2.0);
    let haze_col = vec3<f32>(0.74, 0.82, 0.89);
    if d >= 1.0 {
        let t = clamp(frag.y / f32(size.y), 0.0, 1.0);
        c = mix(vec3<f32>(0.42, 0.62, 0.84), haze_col, t);
    } else {
        // Aerial perspective: things farther than the middle of the view fade into the air.
        let far_m = (d - 0.5) * post[1].w;
        let haze = clamp(1.0 - exp(-max(far_m, 0.0) * post[0].z), 0.0, 0.6);
        c = mix(c, haze_col, haze);
        // Ground mist, low down in drifting banks (off unless asked for).
        if post[6].z > 0.0 {
            let p = world_at(px, size, d);
            let t = post[6].w;
            let drift = p.xz - post[10].xy * t * 0.4;
            let bank = vnoise(drift / 26.0, 61u) * 0.7 + vnoise(drift / 7.0 + t * 0.05, 62u) * 0.3;
            let above = (p.y - post[6].x) / post[6].y;
            let amount = post[6].z * post[6].y * exp(-clamp(above, -0.6, 6.0)) * post[8].w * smoothstep(0.3, 0.8, bank) * 2.0;
            let mist = clamp(floor(clamp(1.0 - exp(-amount), 0.0, 0.6) * 5.0 + 0.5) / 5.0, 0.0, 0.6);
            c = mix(c, haze_col, mist);
        }
    }
    let lum = dot(c, vec3<f32>(0.3, 0.59, 0.11));
    c = mix(vec3<f32>(lum), c, 1.08);
    // A gentle vignette pulls the eye to the middle of the view.
    let v = smoothstep(0.6, 1.25, length(ndc * vec2<f32>(0.85, 1.0)));
    c = c * (1.0 - 0.2 * v) + vec3<f32>(-0.01, -0.005, 0.02) * v;
    let o = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    var out = o;

    // The master palette: the nearest colour, or now and then the second nearest where a
    // pixel lies between two (ordered dither), so every surface shares one set of colours.
    let count = i32(post[9].w);
    if post[7].w > 0.0 && count > 1 {
        let lab = oklab(pow(o, vec3<f32>(2.2)));
        var best = 1e9;
        var second = 1e9;
        var a = 0;
        var b = 0;
        for (var k = 0; k < count; k++) {
            let e = post[PALETTE + k].xyz - lab;
            let dist = dot(e, e * vec3<f32>(1.4, 1.0, 1.0));
            if dist < best {
                second = best;
                b = a;
                best = dist;
                a = k;
            } else if dist < second {
                second = dist;
                b = k;
            }
        }
        let between = sqrt(best) / (sqrt(best) + sqrt(second) + 1e-6);
        var pick = a;
        if dither < (between - 0.3) * 2.5 {
            pick = b;
        }
        out = mix(out, unpack(post[PALETTE + pick].w), post[7].w);
    }
    return vec4<f32>(out, 1.0);
}
