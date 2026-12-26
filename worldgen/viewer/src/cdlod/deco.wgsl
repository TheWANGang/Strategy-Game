// Settlement ground marks (`Deco` in mod.rs), in local metres: path segments and plots, in
// groups (a street or a row of plots), in towns; and the roofs of buildings too far off to trace.
struct Deco {
    counts: vec4<u32>, // segments, plots, groups, towns
    rows: array<vec4<f32>>, // the segments, then two rows each for the others and the roofs, in that order
}
@group(0) @binding(6) var<storage, read> deco: Deco;

// p0.xz, p1.xz
fn deco_seg(k: u32) -> vec4<f32> {
    return deco.rows[k];
}

// [cx, cz, yaw, kind], [half x, half z, how much of it is there, a farm's look (`Plot::look`)]
fn deco_plot(k: u32, row: u32) -> vec4<f32> {
    return deco.rows[deco.counts.x + k * 2u + row];
}

// A farm's outline follows its plot as further rows: three sides to each, as the angle a side
// faces and its distance from the plot's middle, [a0, d0, a1, PLOT_SIDES], [d1, a2, d2, 0].
const PLOT_SIDES: f32 = 9.0;
const PLOT_LAND: f32 = 5.0;

// Half the width of a cart road (m). Keep in step with roads.rs.
const CART_ROAD_HALF_M: f32 = 4.6;
const GREAT_ROAD_HALF_M: f32 = 5.6;

// How far the boundaries of the land stray from the straight (m). It is the place that strays and
// not the farm, so neighbours still share one line. Keep in step with `farm_warp` in settlement.rs.
fn farm_warp(xz: vec2<f32>) -> vec2<f32> {
    return (vec2<f32>(vnoise(xz / 46.0, 401u), vnoise(xz / 46.0, 402u)) - 0.5) * 15.0
        + (vec2<f32>(vnoise(xz / 13.0, 403u), vnoise(xz / 13.0, 404u)) - 0.5) * 3.6;
}

// The same for a house plot, whose front stays on its street: the further back, the more it goes
// with the land. `q`: its own point. Keep in step with `Rect::croft` in settlement.rs.
fn croft_bent(q: vec2<f32>, half: vec2<f32>, yaw: f32, xz: vec2<f32>) -> vec2<f32> {
    let w = farm_warp(xz) * 0.75 * smoothstep(0.0, 26.0, q.y + half.y);
    let cs = cos(yaw);
    let sn = sin(yaw);
    return q + vec2<f32>(w.x * cs + w.y * sn, w.y * cs - w.x * sn);
}

// How far inside the farm of plot `k` its own point `q` lies (m; below 0 outside).
fn farm_inside(q: vec2<f32>, k: u32) -> f32 {
    var out = -1e4;
    for (var s = k + 1u; s < min(k + 6u, deco.counts.y); s++) {
        let a = deco_plot(s, 0u);
        if a.w != PLOT_SIDES {
            break;
        }
        let b = deco_plot(s, 1u);
        for (var j = 0; j < 3; j++) {
            let side = select(select(b.yz, vec2<f32>(a.z, b.x), j == 1), a.xy, j == 0);
            let d = dot(q, vec2<f32>(cos(side.x), sin(side.x))) - side.y;
            // Corners round off.
            let h = max(9.0 - abs(out - d), 0.0) / 9.0;
            out = max(out, d) + h * h * 2.25;
        }
    }
    return -out;
}

// [box min xz, box max xz], [seg0, seg1, plot0, plot1]
fn deco_group(k: u32, row: u32) -> vec4<f32> {
    return deco.rows[deco.counts.x + (deco.counts.y + k) * 2u + row];
}

// [box min xz, box max xz], [group0, group1, group2, 1 for a cart road, 2 for a great one]: groups of marks, then of roofs, whose
// groups end in [roof0, roof1, 0, 0]
fn deco_town(k: u32, row: u32) -> vec4<f32> {
    return deco.rows[deco.counts.x + (deco.counts.y + deco.counts.z + k) * 2u + row];
}

// [cx, cz, yaw, half length], [half width, wall, roof (m), look (`House::far_style`)]
fn deco_roof(k: u32, row: u32) -> vec4<f32> {
    return deco.rows[deco.counts.x + (deco.counts.y + deco.counts.z + deco.counts.w + k) * 2u + row];
}

fn in_box(p: vec2<f32>, b: vec4<f32>) -> bool {
    return all(p >= b.xy) && all(p <= b.zw);
}

fn seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ba = b - a;
    let h = clamp(dot(p - a, ba) / max(dot(ba, ba), 1e-4), 0.0, 1.0);
    return length(p - a - ba * h);
}

// Plot-local coordinates (x along the plot's yaw, y across).
fn plot_local(p: vec2<f32>, k: u32) -> vec2<f32> {
    let c = deco_plot(k, 0u);
    let d = p - c.xy;
    let cs = cos(c.z);
    let sn = sin(c.z);
    return vec2<f32>(d.x * cs + d.y * sn, -d.x * sn + d.y * cs);
}

// How far the ground here has been taken into use, 0 to 1: what grows wild goes, each plant at
// a moment of its own. All of it within `plot_m` of a plot that is all there, or `path_m` of a
// path's line.
fn clearing(local_xz: vec2<f32>, plot_m: f32, path_m: f32) -> f32 {
    var used = select(0.0, 1.0, u.hearth.w > 0.5 && length(local_xz - u.hearth.xz) < 28.0);
    for (var t = 0u; t < deco.counts.w; t++) {
        if !in_box(local_xz, deco_town(t, 0u)) {
            continue;
        }
        let span = vec2<u32>(deco_town(t, 1u).xy);
        for (var g = span.x; g < span.y; g++) {
            if !in_box(local_xz, deco_group(g, 0u)) {
                continue;
            }
            let rng = vec4<u32>(deco_group(g, 1u));
            for (var k = rng.x; k < rng.y; k++) {
                let sg = deco_seg(k);
                if seg_dist(local_xz, sg.xy, sg.zw) < path_m {
                    used = 1.0;
                }
            }
            for (var k = rng.z; k < rng.w; k++) {
                let size = deco_plot(k, 1u);
                let kind = deco_plot(k, 0u).w;
                if kind == PLOT_SIDES {
                    continue;
                }
                let p = plot_local(local_xz, k);
                let q = abs(p);
                if all(q < size.xy + plot_m) && (kind != PLOT_LAND || farm_inside(p, k) > -plot_m) {
                    used = max(used, size.z);
                }
            }
        }
    }
    return used;
}
