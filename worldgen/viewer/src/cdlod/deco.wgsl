// Settlement decoration (settlement.rs): path segments and plots in local metres.
struct Deco {
    counts: vec4<u32>,                 // x: segments, y: plots
    segs: array<vec4<f32>, 512>,       // p0.xz, p1.xz
    plots: array<vec4<f32>, 2560>,      // [cx, cz, yaw, kind], [half x, half z, 0, 0]
    groups: array<vec4<f32>, 384>,     // per street or row of plots: [box min xz, box max xz], [seg0, seg1, plot0, plot1]
}
@group(0) @binding(6) var<storage, read> deco: Deco;


fn seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ba = b - a;
    let h = clamp(dot(p - a, ba) / max(dot(ba, ba), 1e-4), 0.0, 1.0);
    return length(p - a - ba * h);
}

// Plot-local coordinates (x along the plot's yaw, y across).
fn plot_local(p: vec2<f32>, k: u32) -> vec2<f32> {
    let c = deco.plots[k * 2u];
    let d = p - c.xy;
    let cs = cos(c.z);
    let sn = sin(c.z);
    return vec2<f32>(d.x * cs + d.y * sn, -d.x * sn + d.y * cs);
}

// Whether a plot lies within `plot_m` of here, or a path's line within `path_m`.
fn cleared(local_xz: vec2<f32>, plot_m: f32, path_m: f32) -> bool {
    var hit = u.hearth.w > 0.5 && length(local_xz - u.hearth.xz) < 28.0;
    let n_plots = min(deco.counts.y, 1280u);
    for (var k = 0u; k < n_plots; k++) {
        let q = plot_local(local_xz, k);
        let half = deco.plots[k * 2u + 1u].xy + vec2<f32>(plot_m);
        hit = hit || (abs(q.x) < half.x && abs(q.y) < half.y);
    }
    let n_segs = min(deco.counts.x, 512u);
    for (var k = 0u; k < n_segs; k++) {
        let sg = deco.segs[k];
        hit = hit || seg_dist(local_xz, sg.xy, sg.zw) < path_m;
    }
    return hit;
}

