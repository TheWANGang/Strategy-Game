// ART DIRECTION: weather (see art/README.md). Shared by the ground light (ground_light.wgsl)
// and the light pass (cdlod_light.wgsl). The engine hands over how much of each kind there is
// (u.weather, u.weather_ground; weather.rs); this file decides how it looks.
//
// Weather follows the same rules as everything else: it moves the light level or picks another
// palette shade, one whole dab at a time. Only the rain curtain is a wash. All of it is fixed to
// the world, not the screen, so it pans with the ground.

// Blows the way chimney smoke drifts (prop_fields.wgsl WIND).
const WEATHER_WIND: vec2<f32> = vec2<f32>(0.57, -0.82);

// --- Clouds: one layer at a fixed height over the world ---
// The same field is drawn as clouds, casts the shadows and drops the rain, so the three
// always belong together. Ground above the layer stands clear of all of them.
const CLOUD_SIZE_M: f32 = 1900.0;
const CLOUD_HEIGHT_M: f32 = 1200.0;
// Clouds run this much faster than the wind on the ground, so a view shows them moving.
const CLOUD_PACE: f32 = 3.0;
// Steps the light drops under a cloud. Sun shadows and relief soften there too.
const CLOUD_DROP: f32 = 1.6;
const CLOUD_SHADOW_KEEP: f32 = 0.45;
const CLOUD_FLATTEN: f32 = 0.35;
// How deep inside a cloud a point of the layer is: under 0 outside, about 0.3 at the heart.
fn cloud_depth(xz: vec2<f32>) -> f32 {
    let run = WEATHER_WIND * u.weather_ground.z * CLOUD_PACE * u.focus.w;
    // The small octaves run at their own pace, so clouds change shape as they go.
    let n = 0.56 * vnoise((xz - run) / CLOUD_SIZE_M, 301u)
        + 0.27 * vnoise((xz - run * 1.15) / (CLOUD_SIZE_M * 0.42), 302u)
        + 0.12 * vnoise((xz - run * 0.9) / (CLOUD_SIZE_M * 0.17), 303u)
        + 0.05 * vnoise((xz - run * 1.05) / (CLOUD_SIZE_M * 0.06), 304u);
    return mix(0.12, 0.92, u.weather.x) - n;
}

// The cloud between `p` (world metres, y: height) and the sun: 0 in sun, 0.5 on the shadow's
// rim, 1 inside it.
fn cloud_at(p: vec3<f32>) -> f32 {
    if u.weather.x <= 0.0 || p.y >= CLOUD_HEIGHT_M {
        return 0.0;
    }
    let d = cloud_depth(p.xz + u.sun.xz / max(u.sun.y, 0.2) * (CLOUD_HEIGHT_M - p.y));
    return floor(clamp(d / 0.05 + 0.5, 0.0, 1.0) * 2.0 + 0.5) * 0.5;
}

// Whether the cloud straight above drops rain or snow: all but its rim.
fn cloud_rains(xz: vec2<f32>) -> bool {
    return cloud_depth(xz) > 0.035;
}

// Clouds are heaps of round puffs standing on the layer: big ones for the body, small
// and fine ones climbing over them. Puffs drift with the wind, and each swells and shrinks
// with the depth of the cloud at its own place, so clouds billow as they go.
const PUFF_BIG_M: f32 = 400.0;
const PUFF_SMALL_M: f32 = 210.0;
const PUFF_FINE_M: f32 = 105.0;
const CLOUD_TALLEST_M: f32 = 760.0;
// The camera sinks through the layer as it zooms in: half-widths (m) where the clouds are
// gone and where they are whole. Their shadows and rain stay.
const CLOUD_NEAR_M: f32 = 450.0;
const CLOUD_FULL_M: f32 = 1500.0;

struct Puff {
    t: f32,        // distance down the ray, 1e9: none
    n: vec3<f32>,
}

// The first puff of one size the ray meets, in closed form. `o`: on the plane over the tallest
// cloud; `dir`: down the camera's ray. Walks the puff grid along the ray's longer axis.
fn first_puff(o: vec3<f32>, dir: vec3<f32>, cell: f32, small: bool, before: Puff) -> Puff {
    let salt = 305u + u32(cell);
    let run = WEATHER_WIND * u.weather_ground.z * CLOUD_PACE * u.focus.w;
    let begin = (o.xz - run) / cell;
    let way = dir.xz / -dir.y * (CLOUD_TALLEST_M / cell);
    let x_major = abs(way.x) > abs(way.y);
    let m0 = select(begin.y, begin.x, x_major);
    let m1 = m0 + select(way.y, way.x, x_major);
    let lo = i32(floor(min(m0, m1))) - 1;
    let hi = i32(floor(max(m0, m1))) + 1;
    let tilt = select(way.x / way.y, way.y / way.x, x_major);
    let c0 = select(begin.x, begin.y, x_major);
    var best = before;
    let flat = max(length(dir.xz), 0.05);
    let ahead = dir.xz / flat;
    // Nearest first, so a hit rules out the puffs behind it.
    for (var j = 0; j <= min(hi - lo, 15); j++) {
        let m = select(hi - j, lo + j, m1 > m0);
        let side = i32(floor(c0 + (f32(m) + 0.5 - m0) * tilt));
        for (var k = -2; k <= 2; k++) {
            let i = select(vec2<i32>(side + k, m), vec2<i32>(m, side + k), x_major);
            let at = (vec2<f32>(i) + 0.25 + 0.5 * vec2<f32>(hash2(i, salt), hash2(i, salt + 1u))) * cell + run;
            let h = hash2(i, salt + 2u);
            let widest = cell * (0.52 + 0.26 * h);
            // Could the ray touch this puff at its widest and tallest, before the hit it has?
            // Most can't, and the cloud's depth is the costly part.
            let to = at - o.xz;
            if abs(dot(to, vec2<f32>(-ahead.y, ahead.x))) > widest {
                continue;
            }
            let t_mid = dot(to, ahead) / flat;
            let tallest = select(110.0, 60.0 + 440.0 * hash2(i, salt + 3u), small);
            let over = o.y + dir.y * t_mid - CLOUD_HEIGHT_M;
            if (over - tallest) * flat > widest || -over * flat > widest || t_mid - widest * (1.0 - dir.y / flat) > best.t {
                continue;
            }
            let d = cloud_depth(at);
            if d <= 0.03 { // no stray puffs on their own
                continue;
            }
            let rise = sqrt(clamp((d - 0.02) / 0.2, 0.0, 1.0));
            let r = widest * mix(0.35, 1.0, rise);
            let y = CLOUD_HEIGHT_M + tallest * select(rise, rise * rise, small);
            let oc = o - vec3<f32>(at.x, y, at.y);
            let b = dot(oc, dir);
            let disc = b * b - dot(oc, oc) + r * r;
            if disc <= 0.0 {
                continue;
            }
            let t = -b - sqrt(disc);
            let p = o + dir * t;
            if t > 0.0 && t < best.t && p.y > CLOUD_HEIGHT_M {
                best.t = t;
                best.n = (oc + dir * t) / r;
            }
        }
    }
    return best;
}

// The cloud a pixel shows: the MAT_SNOW shade and its share (0: no cloud).
// `air`: the pixel's place across the view (world metres along the camera's right and up);
// `ground_y`: height of what lies behind.
fn cloud_seen(air: vec2<f32>, ground_y: f32) -> vec2<f32> {
    let near = smoothstep(CLOUD_NEAR_M, CLOUD_FULL_M, u.sun.w);
    if u.weather.x <= 0.0 || near <= 0.0 {
        return vec2<f32>(0.0);
    }
    // Whole art pixels, so a cloud is drawn in the same squares as the land.
    let unit = air_unit();
    var a = (floor(air / unit) + 0.5) * unit;
    // Ragged, cauliflower outlines: the view of the puffs is warped a little, by noise that
    // travels with the cloud.
    let run = WEATHER_WIND * u.weather_ground.z * CLOUD_PACE * u.focus.w;
    let w = a - vec2<f32>(dot(run, u.cam_right.xz), dot(run, u.cam_up.xz));
    a += (vec2<f32>(vnoise(w / 85.0, 325u), vnoise(w / 85.0, 326u)) - 0.5) * 60.0
        + (vec2<f32>(vnoise(w / 34.0, 327u), vnoise(w / 34.0, 328u)) - 0.5) * 34.0;
    let from_y = CLOUD_HEIGHT_M + CLOUD_TALLEST_M;
    let along = (from_y - a.y * u.cam_up.y) / max(u.eye.y, 0.1);
    let o = u.cam_right.xyz * a.x + u.cam_up.xyz * a.y + u.eye.xyz * along;
    var hit = Puff(1e9, vec3<f32>(0.0, 1.0, 0.0));
    hit = first_puff(o, -u.eye.xyz, PUFF_BIG_M, false, hit);
    hit = first_puff(o, -u.eye.xyz, PUFF_SMALL_M, true, hit);
    hit = first_puff(o, -u.eye.xyz, PUFF_FINE_M, true, hit);
    let p = o - u.eye.xyz * hit.t;
    if hit.t > 1e8 || p.y < ground_y {
        return vec2<f32>(0.0);
    }
    // Light falls from the sun and the sky above it. The puff's own roundness, how high it
    // sits, and which side of the whole cloud it is on each move the shade.
    let light = normalize(u.sun.xyz + vec3<f32>(0.0, 0.55, 0.0));
    let high = (p.y - CLOUD_HEIGHT_M) / CLOUD_TALLEST_M;
    let open = cloud_depth(p.xz) - cloud_depth(p.xz + normalize(u.sun.xz) * 420.0);
    var level = 1.55 + 1.15 * dot(hit.n, light) + 3.3 * sqrt(clamp(high, 0.0, 1.0)) * (0.55 + 0.45 * high)
        + clamp(open * 9.0, -1.0, 0.8);
    level += (vnoise(w / 60.0, 329u) - 0.5) * 0.8; // brushed edges between the shades
    // The more a cloud carries, and the more closed the sky, the heavier it looks.
    level -= 0.5 * u.weather.y + 0.6 * u.weather.w + 0.8 * u.weather.z + 5.0 * max(u.weather.x - 0.38, 0.0);
    level += 2.0 * lightning();
    return vec2<f32>(clamp(floor(level + 0.5), 1.0, 5.0), near);
}

// --- Lightning: a double blink every few seconds, lifting the whole view's light ---
const LIGHTNING_EVERY_S: f32 = 6.0;
const LIGHTNING_LIFT: f32 = 1.7;

fn lightning() -> f32 {
    if u.weather.w <= 0.0 {
        return 0.0;
    }
    let slot = floor(u.focus.w / LIGHTNING_EVERY_S);
    let d = u.focus.w - slot * LIGHTNING_EVERY_S - hash2(vec2<i32>(i32(slot), 7), 311u) * 4.5;
    if (d >= 0.0 && d < 0.10) || (d >= 0.22 && d < 0.36) {
        return u.weather.w;
    }
    return select(0.0, 0.4 * u.weather.w, d >= 0.36 && d < 0.6);
}

// --- Wet ground and settled snow ---
const WET_DROP: f32 = 0.6;

// Whether settled snow covers this spot: flat ground first, in world-fixed drifts.
fn snow_covers(n: vec3<f32>, xz: vec2<f32>, art: f32) -> bool {
    let amount = u.weather_ground.y;
    if amount <= 0.0 {
        return false;
    }
    let drift = 0.7 * vnoise(xz / 22.0, 321u) + 0.3 * hash2(vec2<i32>(floor(xz / max(art, 1.0))), 322u);
    return drift < amount * 1.15 * smoothstep(0.55, 0.95, n.y);
}

// What the weather adds to a surface's light, in steps. Snow stays bright under cloud (its
// lower shades are violet and read as shadow) and rolls gently in drifts.
fn weather_lift(id: u32, xz: vec2<f32>, cloud: f32, wet_share: f32) -> f32 {
    let flash = LIGHTNING_LIFT * lightning();
    if id == MAT_SNOW {
        let roll = 0.65 * vnoise(xz / 34.0, 323u) + 0.35 * vnoise(xz / 9.0, 324u);
        return flash + CLOUD_DROP * cloud + (roll - 0.4) * 2.4;
    }
    return flash - WET_DROP * wet_share * u.weather_ground.x;
}

// A drop landing on this dab: one dab flashes a shade lighter for a moment.
const SPLASH_SHARE: f32 = 0.022;

fn splash(xz: vec2<f32>, ground_y: f32, art: f32) -> f32 {
    if u.weather.y <= 0.0 || ground_y >= CLOUD_HEIGHT_M {
        return 0.0;
    }
    let c = vec2<i32>(floor(xz / art));
    let t = u.focus.w * 4.0 + hash2(c, 331u);
    let hit = hash2(c + vec2<i32>(i32(floor(t)) * 17, 0), 332u) < SPLASH_SHARE * u.weather.y;
    if !hit || fract(t) >= 0.6 || !cloud_rains(xz) {
        return 0.0;
    }
    return falling_share();
}

// --- What falls through the air ---
// Rain and snow hang between the clouds and the ground in upright sheets, each fixed to the
// world. A pixel looks through every sheet between the ground it shows and the cloud layer,
// so rain falls in shafts below its own cloud, behind hills and in front of them.
const SHEET_GAP_M: f32 = 330.0;

// Drops stay readable up to here; from higher up the clouds and the ground tell the weather.
fn falling_share() -> f32 {
    return 1.0 - smoothstep(3000.0, 8000.0, u.sun.w);
}

// A power of two near the art pixel, so zooming doesn't slide the pattern.
fn air_unit() -> f32 {
    return exp2(round(log2(max(u.eye.w, 0.05))));
}

// `q`: the pixel in rain units, right and up. Columns lean with the wind and step sideways a
// whole unit at a time.
fn rain_streak(q: vec2<f32>, lean: f32, share: f32, len: f32, speed: f32, salt: u32) -> bool {
    let col = floor(q.x + q.y * lean);
    let y = q.y + u.focus.w * speed * (0.85 + 0.3 * hash2(vec2<i32>(i32(col), 3), salt));
    let row = floor(y / 30.0);
    let h = hash2(vec2<i32>(i32(col), i32(row)), salt + 1u);
    let at = hash2(vec2<i32>(i32(col), i32(row)), salt + 2u) * (30.0 - len);
    let f = y - row * 30.0 - at;
    return h < share && f >= 0.0 && f < len;
}

fn snow_flake(q: vec2<f32>, lean: f32, share: f32, speed: f32, salt: u32) -> bool {
    let sway = sin(u.focus.w * 1.3 + floor(q.y / 9.0)) * 0.8;
    let p = vec2<f32>(q.x - u.focus.w * speed * lean + sway, q.y + u.focus.w * speed);
    let c = floor(p / 9.0);
    let at = floor(vec2<f32>(hash2(vec2<i32>(c), salt), hash2(vec2<i32>(c), salt + 1u)) * 8.0);
    return hash2(vec2<i32>(c), salt + 2u) < share && all(floor(p - c * 9.0) == at);
}

// The palette entry (material, shade) of the drop or flake over this pixel; material 0: none.
// `air` as for `cloud_seen`; `ground`: what the pixel shows, world metres.
fn falling(air: vec2<f32>, ground: vec3<f32>) -> vec2<u32> {
    let share = falling_share();
    if share <= 0.0 || u.weather.y + u.weather.z <= 0.0 || ground.y >= CLOUD_HEIGHT_M {
        return vec2<u32>(0u);
    }
    let q = air / air_unit();
    let wind = dot(vec3<f32>(WEATHER_WIND.x, 0.0, WEATHER_WIND.y), u.cam_right.xyz) * u.weather_ground.z;
    let lean = clamp(wind * 0.035, -0.6, 0.6);
    let rain = u.weather.y * share;
    let snow = u.weather.z * share;
    // From the ground up the ray, towards the camera, sheet by sheet to the cloud layer.
    let flat = max(length(u.eye.xz), 0.05);
    let e = u.eye.xz / flat;
    let climb = u.eye.y / flat;
    let s0 = dot(ground.xz, e);
    var hit = vec2<u32>(0u);
    for (var i = 0; i < 9; i++) {
        let k = ceil(s0 / SHEET_GAP_M) + f32(i);
        let run = k * SHEET_GAP_M - s0;
        let y = ground.y + run * climb;
        if y >= CLOUD_HEIGHT_M {
            break;
        }
        let salt = 341u + (bitcast<u32>(i32(k)) & 255u) * 8u;
        let shift = hash2(vec2<i32>(i32(k), 5), 340u) * 64.0;
        var drop = vec2<u32>(0u);
        if rain > 0.0 && rain_streak(q + shift, lean, 0.30 * rain, 7.0, 85.0, salt) {
            // Not the lightest shade: that is foam's. Every other sheet is dimmer.
            drop = vec2<u32>(MAT_WATER, select(3u, 4u, (i32(k) & 1) == 0));
        } else if snow > 0.0 && snow_flake(q + shift, lean * 1.5, 0.5 * snow, 13.0, salt) {
            drop = vec2<u32>(MAT_SNOW, 5u);
        }
        if drop.x != 0u {
            // The drop left its cloud upwind of here.
            let from_x = u.cam_right.xz * (-lean) * (CLOUD_HEIGHT_M - y);
            if cloud_rains(ground.xz + e * run + from_x) {
                hit = drop; // the nearest sheet wins
            }
        }
    }
    return hit;
}

// The rain curtain below a cloud, seen as a wash over what is behind it: its share, in whole
// steps, from how many sheets of rain the pixel looks through.
const CURTAIN_PER_SHEET: f32 = 0.12;

fn curtain(ground: vec3<f32>) -> f32 {
    let wet = max(u.weather.y, 0.6 * u.weather.z);
    if wet <= 0.0 || ground.y >= CLOUD_HEIGHT_M {
        return 0.0;
    }
    let run = u.eye.xz / max(u.eye.y, 0.1) * (CLOUD_HEIGHT_M - ground.y) * 0.25;
    var sheets = 0.0;
    for (var i = 0; i < 4; i++) {
        sheets += select(0.0, 1.0, cloud_rains(ground.xz + run * (f32(i) + 0.5)));
    }
    return sheets * CURTAIN_PER_SHEET * wet;
}

const SKY_OVERCAST: vec3<f32> = vec3<f32>(0.47, 0.52, 0.58);

fn weather_sky(clear: vec3<f32>) -> vec3<f32> {
    return mix(clear, SKY_OVERCAST, u.weather.x * u.weather.x) + 0.25 * lightning();
}
