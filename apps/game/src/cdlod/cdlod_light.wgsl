// Lighting of dabs, and the final picture (ADR 0029).
// Runs at screen pixels. Every pixel belongs to a dab (g_dab: the dab's centre), and every
// decision is made once per dab, at its centre, so a dab is one crisp palette colour:
//   1. Sun, cast shadow, contact shade and sky occlusion become ONE scalar light level.
//   2. That level indexes the material's authored ramp (palette.rs). Colours are never
//      multiplied, lerped or hazed, so every pixel is a palette colour.
//   3. Outlines and crag lips are decided at the dab centre, one art pixel out.
// Sky is the gradient behind everything.


@group(0) @binding(1) var g_albedo: texture_2d<f32>;
@group(0) @binding(2) var g_normal: texture_2d<f32>;
@group(0) @binding(3) var g_depth: texture_depth_2d;
@group(0) @binding(4) var shadow_map: texture_depth_2d;
@group(0) @binding(5) var shadow_samp: sampler_comparison;
@group(0) @binding(6) var palette: texture_2d<f32>;
@group(0) @binding(7) var g_dab: texture_2d<f32>; // the pixel's dab centre (frame.wgsl `dab_pack`)
// Region and parcel borders (borders.rs): each cell's parcel, and a table of
//   [0] hovered parcel + 1, [1] hover kind (0 none, 1 add, 2 remove),
//   [2] flags (1: every parcel border, 2: on), [3..5] grid width, height, cell_m (f32 bits),
//   [B_HEADER..+B_REGIONS] region colour rgb8 + selected << 24 (slot 0: unowned),
//   then per parcel: region slot | water << 8.
@group(0) @binding(8) var parcel_map: texture_2d<u32>;
@group(0) @binding(9) var<storage, read> borders: array<u32>;
@group(0) @binding(10) var land_cover: texture_2d<u32>; // cover.wgsl `cover_tex`
const PARCEL_ID: u32 = 0x0fffffffu; // the rest: how far the cells round it are its own (borders.rs)
const B_HEADER: u32 = 8u;
// The things atlas (things.wgsl), and its dabs' colours once lit.
@group(1) @binding(0) var<uniform> tiles: Tiles; // atlas.wgsl
@group(1) @binding(1) var a_albedo: texture_2d<f32>;
@group(1) @binding(2) var a_normal: texture_2d<f32>;
@group(1) @binding(3) var a_dab: texture_2d<f32>;
@group(1) @binding(4) var a_depth: texture_2d<f32>;
@group(1) @binding(5) var things_lit: texture_2d<f32>;
const B_REGIONS: u32 = 256u;

// What a frame's compose pass has to reckon with (mod.rs `Compose`). Built without what is not
// there: code that never runs still costs a tile GPU dear, by the registers it claims.
override AIR: bool = true; // clouds, rain, snow or lightning
override FIRE: bool = true; // a hearth near enough to throw light
override DIRECT: bool = true; // things drawn straight into the G-buffer, not lit yet

// Material ids: row + 1 in assets/palettes/materials.gpl (see palette.rs).
fn art_px() -> i32 {
    return i32(dab_px());
}

@vertex
fn vs_light(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn local_at(px: vec2<i32>, size: vec2<i32>, d: f32) -> vec3<f32> {
    let uv = (vec2<f32>(px) + 0.5) / vec2<f32>(size);
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    let w = u.inv_view_proj * ndc;
    return w.xyz / max(w.w, 1e-5);
}

fn sunlit(local_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    let bias_m = clamp(u.eye.w * 0.8, 0.5, 10.0);
    let s = u.sun_view_proj * vec4<f32>(local_pos + n * bias_m, 1.0);
    let uv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || s.z > 1.0 {
        return 1.0;
    }
    return textureSampleCompareLevel(shadow_map, shadow_samp, uv, s.z - 0.00004);
}

fn shade(id: u32, idx: i32) -> vec3<f32> {
    return textureLoad(palette, vec2<i32>(clamp(idx, 0, 5), i32(id) - 1), 0).rgb;
}

fn lit(id: u32, idx: i32) -> vec4<f32> {
    return vec4<f32>(shade(id, idx), 1.0);
}

// The screen pixel a local position lands on.
fn pixel_of(p: vec3<f32>, size: vec2<i32>) -> vec2<i32> {
    let c = u.view_proj * vec4<f32>(p, 1.0);
    let uv = vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5) * vec2<f32>(size);
    return clamp(vec2<i32>(floor(uv)), vec2<i32>(0), size - 1);
}

// G-buffer reads.
// The dab over a pixel: its centre (local m), w: 1 or a little more a thing, 3 ground, 4 a plant on it, 0 none.
fn dab_at(px: vec2<i32>) -> vec4<f32> {
    let d = textureLoad(g_dab, px, 0);
    return vec4<f32>(dab_unpack(d, vec2<f32>(px) + 0.5, textureLoad(g_depth, px, 0)), d.w);
}

fn albedo_at(x: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    return textureLoad(g_albedo, x, 0);
}

fn normal_at(x: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    return textureLoad(g_normal, x, 0);
}

// The parcel drawn at a world point (m): the largest quadratic B-spline weight over the 3x3
// cells round it, so borders round the cell staircase off. Same rule and order as
// borders.rs `smooth_parcel`, which picking uses.
struct ParcelAt {
    id: u32,
    lead: f32, // its weight over the next parcel's; 1: all nine cells are its own
}

fn parcel_weight(id: u32, r0: vec3<u32>, r1: vec3<u32>, r2: vec3<u32>, wx: vec3<f32>, wz: vec3<f32>) -> f32 {
    let own = vec3<u32>(id);
    let none = vec3<f32>(0.0);
    return dot(vec3<f32>(dot(select(none, wx, r0 == own), vec3<f32>(1.0)),
        dot(select(none, wx, r1 == own), vec3<f32>(1.0)),
        dot(select(none, wx, r2 == own), vec3<f32>(1.0))), wz);
}

fn parcel_row(i0: vec2<i32>, dz: i32, hi: vec2<i32>) -> vec3<u32> {
    let lo = vec2<i32>(0);
    return vec3<u32>(textureLoad(parcel_map, clamp(i0 + vec2<i32>(-1, dz), lo, hi), 0).r,
        textureLoad(parcel_map, clamp(i0 + vec2<i32>(0, dz), lo, hi), 0).r,
        textureLoad(parcel_map, clamp(i0 + vec2<i32>(1, dz), lo, hi), 0).r) & vec3<u32>(PARCEL_ID);
}

fn parcel_at_m(world_xz: vec2<f32>) -> ParcelAt {
    let hi = vec2<i32>(i32(borders[3]), i32(borders[4])) - 1;
    let c = world_xz / bitcast<f32>(borders[5]) - 0.5;
    let i0 = vec2<i32>(round(c));
    let r0 = parcel_row(i0, -1, hi);
    let r1 = parcel_row(i0, 0, hi);
    let r2 = parcel_row(i0, 1, hi);
    let mid = vec3<u32>(r1.y);
    if all(r0 == mid) && all(r1 == mid) && all(r2 == mid) {
        return ParcelAt(r1.y, 1.0);
    }
    let t = c - vec2<f32>(i0);
    let wx = vec3<f32>(0.5 * (0.5 - t.x) * (0.5 - t.x), 0.75 - t.x * t.x, 0.5 * (0.5 + t.x) * (0.5 + t.x));
    let wz = vec3<f32>(0.5 * (0.5 - t.y) * (0.5 - t.y), 0.75 - t.y * t.y, 0.5 * (0.5 + t.y) * (0.5 + t.y));
    var best = r0.x;
    var most = parcel_weight(best, r0, r1, r2, wx, wz);
    var next = 0.0;
    for (var k = 1; k < 9; k++) {
        let row = select(select(r2, r1, k < 6), r0, k < 3);
        let id = row[k % 3];
        if id == best {
            continue;
        }
        let w = parcel_weight(id, r0, r1, r2, wx, wz);
        if w > most + 1e-6 {
            next = max(next, most);
            most = w;
            best = id;
        } else {
            next = max(next, w);
        }
    }
    return ParcelAt(best, most - next);
}

fn parcel_entry(p: u32) -> u32 {
    let i = B_HEADER + B_REGIONS + p;
    return select(0u, borders[min(i, arrayLength(&borders) - 1u)], i < arrayLength(&borders));
}

fn rgb8(w: u32) -> vec3<f32> {
    return vec3<f32>(f32(w & 255u), f32((w >> 8u) & 255u), f32((w >> 16u) & 255u)) / 255.0;
}

// Borders over the lit ground, decided once per dab from the dab centres round it (so a
// border is a run of whole dabs, fixed to the world). Inside a region: its colour one dab
// thick along the edge (two when selected), then a faint wash two dabs further. The hovered
// parcel gets an outline coloured by what a click would do. Objects stand over borders.
fn border_overlay(col: vec3<f32>, dab0: vec3<f32>, lp: vec2<i32>, size: vec2<i32>, level: f32) -> vec3<f32> {
    let flags = borders[2];
    if (flags & 2u) == 0u {
        return col;
    }
    // Deep inside a parcel nothing within three dabs (the ground foreshortened at our pitch) can
    // differ: those land at most `floor(span + 1)` cells from this one, and look one further.
    let cell_m = bitcast<f32>(borders[5]);
    let span = u.eye.w * 3.0 * 1.8 / cell_m;
    let mid = vec2<i32>(round((dab0.xz + u.origin.xz) / cell_m - 0.5));
    let clear = textureLoad(parcel_map, clamp(mid, vec2<i32>(0), vec2<i32>(i32(borders[3]), i32(borders[4])) - 1), 0).r >> 28u;
    if f32(clear) >= floor(span + 1.0) + 1.0 {
        return col;
    }
    let here = parcel_at_m(dab0.xz + u.origin.xz);
    let p0 = here.id;
    let e0 = parcel_entry(p0);
    let slot0 = e0 & 255u;
    let reg0 = borders[B_HEADER + slot0];
    let selected = slot0 != 0u && (reg0 >> 24u) != 0u;
    let hover = borders[0];
    let is_hover = hover != 0u && p0 == hover - 1u;
    let show_parcels = (flags & 1u) != 0u;
    if slot0 == 0u && !is_hover && !show_parcels {
        return col;
    }

    // Ring 1: the next dab out in four directions; rings 2-3 for the selected edge and wash.
    let dirs = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
    var region_edge = 0;
    var hover_edge = false;
    var parcel_edge = false;
    for (var ring = 1; ring <= 3; ring++) {
        for (var k = 0; k < 4; k++) {
            let q = clamp(lp + dirs[k] * (art_px() * ring), vec2<i32>(0), size - 1);
            let dq = dab_at(q);
            // Over a step of `s` cells (its sides added up) the weights' difference moves by at
            // most 2 s: with a longer lead than that it is still the same parcel.
            let step = abs(dq.xz - dab0.xz);
            if dq.w > 0.5 && 2.0 * (step.x + step.y) >= (here.lead - 1e-4) * cell_m {
                let pq = parcel_at_m(dq.xz + u.origin.xz).id;
                if pq != p0 {
                    let eq = parcel_entry(pq);
                    if slot0 != 0u && (eq & 255u) != slot0 && region_edge == 0 {
                        region_edge = ring;
                    }
                    if ring == 1 && is_hover {
                        hover_edge = true;
                    }
                    // Every parcel border: one dab, on the lower id's side; none on coasts.
                    let land0 = (e0 & 256u) == 0u;
                    let landq = (eq & 256u) == 0u;
                    if ring == 1 && show_parcels && p0 < pq && land0 && landq {
                        parcel_edge = true;
                    }
                }
            }
        }
    }

    // Shade overlay colours with the dab's light so they lie on the ground, in a few steps.
    let shade = 0.62 + 0.11 * clamp(floor(level + 0.5), 0.0, 4.0);
    if hover_edge {
        let kind = borders[1];
        var hc = vec3<f32>(0.63, 0.63, 0.67);
        if kind == 1u {
            hc = vec3<f32>(0.96, 0.96, 0.94);
        } else if kind == 2u {
            hc = vec3<f32>(1.0, 0.78, 0.47);
        }
        return hc * (0.75 + 0.25 * shade);
    }
    let rc = rgb8(reg0);
    if region_edge == 1 || (region_edge == 2 && selected) {
        return rc * shade;
    }
    if parcel_edge {
        return mix(col, vec3<f32>(0.16, 0.13, 0.11), 0.65);
    }
    if region_edge > 0 {
        return mix(col, rc * shade, select(0.22, 0.32, selected));
    }
    return col;
}

@fragment
fn fs_light(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let size = vec2<i32>(textureDimensions(g_albedo));
    if !AIR {
        return vec4<f32>(fire_px(px, size).rgb, 1.0);
    }
    // The air between the ground and the camera (art/weather.wgsl): falling rain and snow, then
    // the cloud layer over them. The camera is orthographic, so a pixel's place across the
    // view is the same all along its ray, and the pattern stays put in the world.
    let d = textureLoad(g_depth, px, 0);
    var ground = local_at(px, size, min(d, 0.9999)) + u.origin.xyz;
    if d >= 1.0 {
        ground -= u.eye.xyz * (ground.y - u.world.w) / max(u.eye.y, 0.1); // sky: down to the sea
    }
    let air = vec2<f32>(dot(ground, u.cam_right.xyz), dot(ground, u.cam_up.xyz));
    let cloud = cloud_seen(air, ground.y);
    let ink = cloud_ink(cloud.x);
    let cloud_col = shade(ink.x, i32(ink.y));
    if cloud.y >= 1.0 {
        return vec4<f32>(cloud_col, 1.0);
    }
    var col = fire_px(px, size);
    let fall = falling(air, ground);
    let snowing = u.weather.z > u.weather.y;
    col = vec4<f32>(mix(col.rgb, shade(select(MAT_SMOKE, MAT_SNOW, snowing), fall.wash_shade), fall.wash), 1.0);
    col = vec4<f32>(mix(col.rgb, shade(MAT_SNOW, fall.drop_shade), fall.drop), 1.0);
    col = vec4<f32>(mix(col.rgb, shade(MAT_SNOW, 5), bolt_seen(air, ground)), 1.0);
    return vec4<f32>(mix(col.rgb, cloud_col, cloud.y), 1.0);
}

fn fire_px(px: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    let col = scene_px(px, size);
    if FIRE {
        return firelight(px, size, col);
    }
    return col;
}

// The hearth's light on a pixel's dab, less what stands between them: a short walk from the dab
// to the flames against the depth buffer, so people throw shadows outwards as they come and go.
fn firelight(px: vec2<i32>, size: vec2<i32>, col: vec4<f32>) -> vec4<f32> {
    let dab = dab_at(px);
    if u.hearth.w < 0.5 || u.eye.w > 1.0 || dab.w < 0.5 {
        return col;
    }
    let away = u.hearth.xz - dab.xz;
    let r = length(away);
    if r > FIRE_REACH_M {
        return col;
    }
    let is_ground = dab.w > 2.5;
    if !is_ground {
        let g = textureLoad(g_albedo, px, 0);
        if g.b > 0.5 || u32(round(g.r * 255.0)) == MAT_SMOKE {
            return col;
        }
    }
    let to = vec3<f32>(away.x, 1.3, away.y) / length(vec3<f32>(away.x, 1.3, away.y));
    var facing = 0.7;
    if !is_ground {
        // The true shape, from where the neighbouring dabs lie (people's normals are flattened
        // for the sun).
        let lp = pixel_of(dab.xyz, size);
        let a = dab_at(clamp(lp + vec2<i32>(art_px(), 0), vec2<i32>(0), size - 1)).xyz
            - dab_at(clamp(lp - vec2<i32>(art_px(), 0), vec2<i32>(0), size - 1)).xyz;
        let b = dab_at(clamp(lp - vec2<i32>(0, art_px()), vec2<i32>(0), size - 1)).xyz
            - dab_at(clamp(lp + vec2<i32>(0, art_px()), vec2<i32>(0), size - 1)).xyz;
        var n = cross(a, b);
        n = select(-n, n, dot(n, u.eye.xyz) > 0.0);
        n = select(u.eye.xyz, n / max(length(n), 1e-6), length(n) > 1e-6 && max(length(a), length(b)) < 1.2);
        facing = clamp(0.35 + dot(n, to) * 0.95, 0.0, 1.0);
    }
    let edge = 1.0 - smoothstep(0.6, 1.0, r / FIRE_REACH_M);
    let amount = fire_flicker(u.weather_ground.w, u.focus.w) * 10.0 / (r * r + 10.0) * facing * edge;
    let jitter = hash2(vec2<i32>(floor((dab.xz + dab.y) / max(u.eye.w, 0.03))), 95u);
    // Too faint to show even with nothing in the way: at the closest zoom, most of what it reaches.
    if fire_steps(amount, jitter) < 1.0 {
        return col;
    }
    var clear = 1.0;
    if r > 1.8 {
        let foot = dab.xyz + vec3<f32>(0.0, 0.12, 0.0);
        let start = select(0.45, 0.12, is_ground); // clear of one's own body
        for (var k = 0; k < 16; k++) {
            let t = mix(start / r, 1.0 - 1.7 / r, (f32(k) + 0.5) / 16.0);
            let p = foot + vec3<f32>(away.x * t, 1.1 * t, away.y * t);
            let q = pixel_of(p, size);
            let kind = textureLoad(g_dab, q, 0).w;
            if kind > 0.5 && kind < 1.5 {
                let there = dab_at(q);
                let g = textureLoad(g_albedo, q, 0);
                let front = dot(there.xyz - p, u.eye.xyz);
                if front > -0.35 && front < 0.8 && g.b < 0.5 && u32(round(g.r * 255.0)) != MAT_SMOKE {
                    clear = 0.0;
                    break;
                }
            }
        }
    }
    return vec4<f32>(fire_wash(col.rgb, amount * mix(0.12, 1.0, clear), jitter), col.a);
}

fn scene_px(px: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    let dab = textureLoad(g_dab, px, 0);
    if dab.w > 2.5 {
        // Ground lit once per dab by the lattice (cdlod.wgsl `cs_light_dab`). Most pixels end
        // here: each read counts.
        let g = textureLoad(g_albedo, px, 0);
        if dab.w > 3.5 || (borders[2] & 2u) == 0u {
            return vec4<f32>(g.rgb, 1.0);
        }
        let centre = dab_unpack(dab, vec2<f32>(px) + 0.5, textureLoad(g_depth, px, 0));
        let lp = clamp(px + vec2<i32>(floor(dab.xy + 0.5)), vec2<i32>(0), size - 1);
        return vec4<f32>(border_overlay(g.rgb, centre, lp, size, g.a * 8.0), 1.0);
    }
    if dab.w > 1.0 {
        return lit_at(px, u32(round((dab.w - 1.0) * 64.0)) - 1u);
    }
    if DIRECT {
        return light_px(px, size);
    }
    return sky_px(px, size);
}

// Things that move by themselves, which are drawn straight into the G-buffer, lit inside the boxes
// they were drawn in (mod.rs). The rest of the picture is `fs_light`'s.
@fragment
fn fs_mover_light(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    if textureLoad(g_dab, px, 0).w != 1.0 {
        discard;
    }
    let size = vec2<i32>(textureDimensions(g_albedo));
    return vec4<f32>(firelight(px, size, light_px(px, size)).rgb, 1.0);
}

fn sky_px(px: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    let t = clamp((f32(px.y) + 0.5) / max(f32(size.y), 1.0), 0.0, 1.0);
    return vec4<f32>(weather_sky(sky_colour(t)), 1.0);
}

// The lit atlas dab over a pixel, from the tile that things.wgsl found it in.
fn lit_at(px: vec2<i32>, tile: u32) -> vec4<f32> {
    let grid = vec2<u32>(tile % tiles.dab, tile / tiles.dab);
    let k = dab_over(tiles, scrolled(tiles, vec2<u32>(px)), grid);
    return textureLoad(things_lit, dab_texel(tiles, k, grid), 0);
}

// Lights the atlas's dabs, those that show on screen.
@fragment
fn fs_things_light(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<u32>(frag.xy);
    let kept = textureLoad(a_depth, at, 0).r;
    if kept >= NO_THING {
        discard;
    }
    let d = kept - tiles.lift;
    let size = vec2<i32>(textureDimensions(g_albedo));
    let n = i32(tiles.dab);
    let grid = at / tiles.side;
    // The ring starts at the dab over the screen's first pixel.
    let k = at - grid * tiles.side;
    let over = select(k, k + tiles.side, k < dab_over(tiles, tiles.scroll, grid));
    let first = vec2<i32>(over) * n - n + vec2<i32>(grid) - vec2<i32>(tiles.scroll);
    var seen = false;
    for (var j = 0; j < n * n && !seen; j++) {
        let px = first + vec2<i32>(j % n, j / n);
        seen = all(px >= vec2<i32>(0)) && all(px < size) && textureLoad(g_depth, px, 0) == d;
    }
    if !seen {
        discard;
    }
    let centre = vec2<f32>(first) + 0.5 * f32(n);
    let dab = dab_unpack(textureLoad(a_dab, at, 0), centre, d);
    return light_thing(textureLoad(a_albedo, at, 0), textureLoad(a_normal, at, 0), dab, clamp(vec2<i32>(floor(centre)), vec2<i32>(0), size - 1), size);
}

// Things standing on the ground (trees, houses, props, smoke), lit per dab against the depth
// buffer. The ground itself arrives lit (ground_light.wgsl).
fn light_px(px: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    let d = textureLoad(g_depth, px, 0);
    if d >= 1.0 {
        return sky_px(px, size);
    }

    // The dab this pixel belongs to: its centre, and the pixel that centre lands on. Every
    // neighbour test starts there, so all pixels of a dab agree.
    let dab = dab_at(px);
    let light_pos = select(local_at(px, size, d), dab.xyz, dab.w > 0.5);
    let lp = select(px, pixel_of(dab.xyz, size), dab.w > 0.5);
    return light_thing(albedo_at(px, size), normal_at(px, size), light_pos, lp, size);
}

fn cold_byte_at(c: vec2<i32>, dim: vec2<i32>) -> u32 {
    let x = ((c.x % dim.x) + dim.x) % dim.x; // worlds wrap east-west
    return textureLoad(land_cover, vec2<i32>(x, clamp(c.y, 0, dim.y - 1)), 0).a >> 8u;
}

// How much snow the season lays at a world point (art/weather.wgsl `winter_snow`).
fn winter_at(xz: vec2<f32>) -> f32 {
    if !is_frosty() {
        return 0.0;
    }
    let dim = vec2<i32>(textureDimensions(land_cover));
    let q = xz / (u.world.y / f32(dim.x)) - 0.5;
    let c = vec2<i32>(floor(q));
    let row0 = vec2<u32>(cold_byte_at(c, dim), cold_byte_at(c + vec2<i32>(1, 0), dim));
    let row1 = vec2<u32>(cold_byte_at(c + vec2<i32>(0, 1), dim), cold_byte_at(c + vec2<i32>(1, 1), dim));
    return winter_snow(cold_between(row0, row1, fract(q)));
}

fn light_thing(g: vec4<f32>, nk: vec4<f32>, light_pos: vec3<f32>, lp: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    var id = u32(round(g.r * 255.0));
    let tone = (g.g - 0.5) * 8.0;
    let surf_class = nk.w;
    if id == 0u {
        return vec4<f32>(1.0, 0.0, 1.0, 1.0); // a writer forgot its material: show it loudly
    }
    if g.b > 0.5 {
        return lit(id, emissive_shade(tone)); // emissive (embers): unlit
    }

    let dl = textureLoad(g_depth, lp, 0);
    let n = normalize(nk.xyz * 2.0 - 1.0);
    let ltone = tone;
    let world = light_pos + u.origin.xyz;
    if id != MAT_SMOKE && snow_covers(n, world.xz, u.eye.w, winter_at(world.xz)) {
        id = MAT_SNOW;
    }
    let contact = clamp(g.a, 0.0, 0.48);

    // Directional sky occlusion from the depth buffer (8 taps at 2 and 9 art pixels): used only
    // to step shade down in gorges, under canopies and at contacts.
    let dirs = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(1, -1), vec2<i32>(-1, -1),
    );
    let reach_near = max(u.eye.w * 5.0, 7.0);
    let reach_far = max(u.eye.w * 20.0, 34.0);
    var occ_near = 0.0;
    var occ_far = 0.0;
    for (var k = 0; k < 8; k++) {
        let q0 = clamp(lp + dirs[k] * 2 * art_px(), vec2<i32>(0), size - 1);
        let d0 = textureLoad(g_depth, q0, 0);
        if d0 < 1.0 {
            let v0 = local_at(q0, size, d0) - light_pos;
            let len0 = length(v0);
            if len0 > 0.15 && len0 < reach_near {
                occ_near += max(dot(n, v0 / len0) - 0.12, 0.0) * (1.0 - len0 / reach_near);
            }
        }
        let q1 = clamp(lp + dirs[k] * 9 * art_px(), vec2<i32>(0), size - 1);
        let d1 = textureLoad(g_depth, q1, 0);
        if d1 < 1.0 {
            let v1 = local_at(q1, size, d1) - light_pos;
            let len1 = length(v1);
            if len1 > 0.5 && len1 < reach_far {
                let q1_class = normal_at(q1, size).w;
                let canopy_boost = select(1.0, 1.45, q1_class > 0.85 && surf_class < 0.85);
                occ_far += max(v1.y / len1, 0.0) * (1.0 - len1 / reach_far) * canopy_boost;
            }
        }
    }
    let sky_vis = clamp(1.0 - (occ_near * 0.16 + occ_far * 0.14), 0.28, 1.0);

    // Light as a scalar, measured in palette steps: the pass measures, art/light.wgsl
    // (`light_level`) decides. Nothing here is a colour: the ramp supplies the colour.
    var li: LightIn;
    li.id = id;
    li.tone = ltone;
    li.sun = sun_level(n, u.sun.xyz);
    // People (class 0.88) take shade from what is about them, not from their own hats and arms,
    // and no dark outline: they are a few dabs across.
    let person = surf_class > 0.86 && surf_class < 0.9;
    li.sun_vis = sunlit(light_pos + select(vec3<f32>(0.0), u.sun.xyz * 2.0, person), n);
    li.sky_vis = sky_vis;
    li.contact = contact;
    li.ground = surf_class < 0.85;
    li.pos = light_pos;
    li.hearth = u.hearth;
    li.half_width_m = u.sun.w;
    li.cloud = cloud_at(world);
    li.lift = weather_lift(id, world.xz, li.cloud, 0.5);
    // The surface's broad light, from the normals of the neighbouring art pixels on the same
    // surface, for the contrast budget.
    {
        let step = art_px() * 2;
        let nb = array<vec2<i32>, 4>(
            vec2<i32>(step, 0), vec2<i32>(-step, 0), vec2<i32>(0, step), vec2<i32>(0, -step),
        );
        var nsum = n;
        for (var k = 0; k < 4; k++) {
            let q = clamp(lp + nb[k], vec2<i32>(0), size - 1);
            let dq = textureLoad(g_depth, q, 0);
            let nq = normal_at(q, size);
            if dq < 1.0 && abs(dq - dl) < 0.004 && abs(nq.w - surf_class) < 0.01 {
                nsum += normalize(nq.xyz * 2.0 - 1.0);
            }
        }
        li.broad = sun_level(normalize(nsum), u.sun.xyz);
    }

    // Silhouette edge on the side turned from the sun, where the thing is at least two
    // pixels thick there (so small crowns are not swallowed by their own outline).
    li.outline = false;
    if surf_class > 0.84 && !person {
        let sun2 = vec2<f32>(dot(u.sun.xyz, u.cam_right.xyz), dot(u.sun.xyz, u.cam_up.xyz));
        let offs = array<vec2<i32>, 4>(
            vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
        );
        for (var k = 0; k < 4; k++) {
            let q = clamp(lp + offs[k] * art_px(), vec2<i32>(0), size - 1);
            let back = clamp(lp - offs[k] * art_px(), vec2<i32>(0), size - 1);
            let dq = textureLoad(g_depth, q, 0);
            let db = textureLoad(g_depth, back, 0);
            let behind = dq - dl > 0.0024;
            let thick = abs(db - dl) < 0.0012 && normal_at(back, size).w > 0.84;
            // Screen offset with y up.
            let o = vec2<f32>(f32(offs[k].x), -f32(offs[k].y));
            if behind && thick && dot(o, sun2) < OUTLINE_SUN_SIDE {
                li.outline = true;
            }
        }
    }

    // Crag lips are ground (ground_light.wgsl); every pixel here is a thing standing on it.
    li.crag_lip = false;

    let level = light_level(li);
    let c = lit(id, i32(floor(level + 0.5))).rgb;
    if surf_class > 0.84 {
        return vec4<f32>(c, 1.0); // standing things are drawn over borders
    }
    return vec4<f32>(border_overlay(c, light_pos, lp, size, level), 1.0);
}
