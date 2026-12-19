// Stylised engine, final pass: soft outlines, crease highlights, sky, haze and grade.

struct Frame {
    view_proj: mat4x4<f32>,
    sun_view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    sun: vec4<f32>,
    eye: vec4<f32>,
    focus: vec4<f32>,
    params: vec4<f32>,
    size: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var gnormal: texture_2d<f32>;
@group(0) @binding(3) var gdepth: texture_depth_2d;

// Camera depth range (near 1, far 6000), to turn depth differences into world units.
const DEPTH_RANGE: f32 = 5999.0;

@vertex
fn vs_post(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

fn bayer(p: vec2<f32>) -> f32 {
    var m = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    let x = u32(p.x) & 3u;
    let y = u32(p.y) & 3u;
    return (m[y * 4u + x] + 0.5) / 16.0;
}

fn depth_at(p: vec2<i32>, dims: vec2<i32>) -> f32 {
    return textureLoad(gdepth, clamp(p, vec2<i32>(0), dims - 1), 0);
}

fn finish(c: vec3<f32>, ndc: vec2<f32>, fc: vec2<f32>) -> vec4<f32> {
    var col = c;
    let lum = dot(col, vec3<f32>(0.3, 0.59, 0.11));
    col = mix(vec3<f32>(lum), col, 1.08);
    // Gentle vignette pulls the eye to the middle of the view.
    let v = smoothstep(0.6, 1.25, length(ndc * vec2<f32>(0.85, 1.0)));
    col = col * (1.0 - 0.2 * v) + vec3<f32>(-0.01, -0.005, 0.02) * v;
    // A little ordered dither before 8-bit output keeps gradients from banding.
    col = col + (bayer(fc) - 0.5) / 64.0;
    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

@fragment
fn fs_post(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(fc.xy);
    let dims = vec2<i32>(textureDimensions(scene));
    let ndc = vec2<f32>(fc.x / u.size.x * 2.0 - 1.0, 1.0 - fc.y / u.size.y * 2.0);
    let haze_col = vec3<f32>(0.74, 0.82, 0.89);
    let d = depth_at(p, dims);
    if d >= 1.0 {
        let t = clamp(fc.y / u.size.y, 0.0, 1.0);
        let sky = mix(vec3<f32>(0.42, 0.62, 0.84), haze_col, t);
        return finish(sky, ndc, fc.xy);
    }
    var col = textureLoad(scene, p, 0).rgb;
    let nk = textureLoad(gnormal, p, 0);
    let n = nk.xyz * 2.0 - 1.0;
    let kind = nk.w;
    let outline = u.params.z;

    // Soft outline on the near side of a silhouette: a darker, cooler version of the
    // object's own colour, never black.
    let thr = (u.cam_right.w * 1.5 + 0.05) / DEPTH_RANGE;
    var edge = false;
    let offs = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
    for (var k = 0; k < 4; k++) {
        if depth_at(p + offs[k], dims) > d + thr {
            edge = true;
        }
    }
    if edge && kind > 0.5 {
        col = col * mix(vec3<f32>(1.0), vec3<f32>(0.6, 0.62, 0.78), outline);
    } else if kind > 0.9 {
        // Light catches the top of a crease in the ground.
        let q = clamp(p + vec2<i32>(0, -1), vec2<i32>(0), dims - 1);
        let nq = textureLoad(gnormal, q, 0);
        let nn = nq.xyz * 2.0 - 1.0;
        if nq.w > 0.9 && dot(n, nn) < 0.9 && n.y > nn.y {
            col = col * (1.0 + 0.14 * outline) + vec3<f32>(0.03, 0.02, 0.0) * outline;
        }
    }

    // Atmospheric perspective: ground further from the camera than the point looked at
    // fades towards the sky colour, in dithered steps.
    let w4 = u.inv_view_proj * vec4<f32>(ndc, d, 1.0);
    let world = w4.xyz / w4.w;
    let along = dot(world - u.focus.xyz, u.eye.xyz);
    let far = clamp(-along / (u.eye.w * 2.5), 0.0, 1.0);
    var hz = u.focus.w * far;
    hz = floor(hz * 8.0 + bayer(fc.xy)) / 8.0;
    col = mix(col, haze_col, clamp(hz, 0.0, 0.85));
    return finish(col, ndc, fc.xy);
}
