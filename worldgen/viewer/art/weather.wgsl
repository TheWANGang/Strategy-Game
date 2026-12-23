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
const CLOUD_HEIGHT_M: f32 = 600.0;
// Clouds run this much faster than the wind on the ground, so a view shows them moving.
const CLOUD_PACE: f32 = 3.0;
// Steps the light drops under a cloud. Sun shadows and relief soften there too.
const CLOUD_DROP: f32 = 1.2;
const CLOUD_SHADOW_KEEP: f32 = 0.45;
const CLOUD_FLATTEN: f32 = 0.35;
// The sky parts as the camera comes down to the land: half-widths of the view (m) where the
// weather is gone and where it is whole. Clouds shrink back from the middle of the view and break
// into puffs on the far side of it, and a storm's gloom lifts a little. Their shadows stay, and
// rain falls all over the view, so close by they tell the weather.
const SKY_GONE_M: f32 = 420.0;
const SKY_WHOLE_M: f32 = 2000.0;
// Depth (as in `cloud_depth`) that clouds lose as they part, and that takes a whole shadow.
const CLOUD_PARTS: f32 = 0.2;
const SHADOW_PARTS: f32 = 0.42;

// --- How much weather may hide ---
// Clouds are solid, small and few: the land stays playable because most of it is open sky, not
// because clouds are faded over it. Rain is a soft curtain below its cloud. A disaster hides more:
// broken cloud from afar, and close to the land deep gloom and a downpour that can still be seen
// through.
const CLOSE_FILL: f32 = 0.55;      // more of it close by, so some always shows round the view
const SKY_FILL: f32 = 0.72;       // how much of the cover named by the weather is drawn as cloud
const RAIN_THICK: f32 = 0.55;     // the thickest curtain of general rain
const DISASTER_RAIN: f32 = 0.6;
const AIR_STEPS: f32 = 10.0;
// Its clouds part between these half-widths (m); its gloom and rain stay.
const DISASTER_GONE_M: f32 = 600.0;
const DISASTER_WHOLE_M: f32 = 2200.0;
const DISASTER_COVER: f32 = 0.66;
const DISASTER_PARTS: f32 = 0.45; // depth its clouds lose in the middle of the view
const DISASTER_GLOOM: f32 = 2.0;

// The disaster over a place, 0..1. Its rim is ragged.
fn disaster_at(xz: vec2<f32>) -> f32 {
    if u.disaster.w <= 0.0 {
        return 0.0;
    }
    let far = distance(xz, u.disaster.xy) / max(u.disaster.z, 1.0) + (vnoise(xz / 900.0, 306u) - 0.5) * 0.3;
    return u.disaster.w * (1.0 - smoothstep(0.5, 0.95, far));
}

// Weather at a place: the general weather, or the disaster where that is more.
fn sky_cover_at(xz: vec2<f32>) -> f32 {
    let close = 1.0 - smoothstep(log2(500.0), log2(2200.0), log2(max(u.sun.w, 1.0)));
    return max(SKY_FILL * u.weather.x + CLOSE_FILL * close * min(u.weather.x, 0.45), DISASTER_COVER * disaster_at(xz));
}
fn rain_at(xz: vec2<f32>) -> f32 {
    return max(u.weather.y, disaster_at(xz));
}
fn storm_at(xz: vec2<f32>) -> f32 {
    return max(u.weather.w, disaster_at(xz));
}
fn sky_at(xz: vec2<f32>) -> f32 {
    let d = disaster_at(xz);
    if d <= 0.0 {
        return sky_share();
    }
    return max(sky_share(), min(d * 2.0, 1.0) * smoothstep(log2(DISASTER_GONE_M), log2(DISASTER_WHOLE_M), log2(max(u.sun.w, 1.0))));
}

fn any_weather() -> bool {
    return max(u.weather.x, max(u.weather.z, u.weather.w)) * max(sky_share(), 0.1) > 0.0 || max(u.weather.y, u.disaster.w) > 0.0;
}

// How much of the general weather is left at this zoom: 0 close to the land .. 1.
fn sky_share() -> f32 {
    return smoothstep(log2(SKY_GONE_M), log2(SKY_WHOLE_M), log2(max(u.sun.w, 1.0))); // even over a zoom
}

// How deep inside a cloud a point of the layer is: under 0 outside, about 0.3 at the heart.
fn cloud_depth(xz: vec2<f32>) -> f32 {
    return cloud_depth_then(xz, u.focus.w);
}

fn cloud_depth_then(xz: vec2<f32>, time: f32) -> f32 {
    let run = WEATHER_WIND * u.weather_ground.z * CLOUD_PACE * time;
    // The small octaves run at their own pace, so clouds change shape as they go.
    let n = 0.56 * vnoise((xz - run) / CLOUD_SIZE_M, 301u)
        + 0.27 * vnoise((xz - run * 1.15) / (CLOUD_SIZE_M * 0.42), 302u)
        + 0.12 * vnoise((xz - run * 0.9) / (CLOUD_SIZE_M * 0.17), 303u)
        + 0.05 * vnoise((xz - run * 1.05) / (CLOUD_SIZE_M * 0.06), 304u);
    return mix(0.12, 0.92, sky_cover_at(xz)) - n;
}

// The cloud between `p` (world metres, y: height) and the sun: 0 in sun, 0.5 on the shadow's
// rim, 1 inside it.
fn cloud_at(p: vec3<f32>) -> f32 {
    let sky = sky_at(p.xz);
    if !any_weather() || p.y >= CLOUD_HEIGHT_M {
        return 0.0;
    }
    let d = cloud_depth(p.xz + u.sun.xz / max(u.sun.y, 0.2) * (CLOUD_HEIGHT_M - p.y)) - 0.12 * SHADOW_PARTS * pow(1.0 - sky, 1.6);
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
const CLOUD_TALLEST_M: f32 = 560.0;

struct Puff {
    t: f32,        // distance down the ray, 1e9: none
    n: vec3<f32>,
}

// Where the middle of the view crosses the layer (world m): the sky opens there first.
fn sky_middle() -> vec2<f32> {
    return u.focus.xz + u.eye.xz / max(u.eye.y, 0.1) * (CLOUD_HEIGHT_M - u.focus.y) + u.origin.xz
        + normalize(u.eye.xz + vec2<f32>(1e-4, 0.0)) * 0.6 * u.sun.w; // nearer us: clouds stay on the far side
}

// Depth a cloud has lost at this zoom. `own`: 0..1, a puff goes a little before or after others.
fn cloud_parted(xz: vec2<f32>, middle: vec2<f32>, own: f32) -> f32 {
    let way = distance(xz, middle) / u.sun.w;
    let general = CLOUD_PARTS * clamp((1.0 - sky_at(xz)) * (1.4 + 0.4 * own) - 0.9 * min(way / 1.3, 1.0), 0.0, 1.0);
    // A disaster's clouds stand round what the player looks at, never over all of it.
    let look = distance(xz, middle - normalize(u.eye.xz + vec2<f32>(1e-4, 0.0)) * 0.55 * u.sun.w) / u.sun.w;
    let eye = (1.0 - smoothstep(0.55, 1.25, look + 0.25 * own)) * (1.0 - smoothstep(2500.0, 5000.0, u.sun.w));
    return max(general, DISASTER_PARTS * disaster_at(xz) * eye);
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
    let middle = sky_middle();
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
            let tallest = select(80.0, 40.0 + 300.0 * hash2(i, salt + 3u), small);
            let over = o.y + dir.y * t_mid - CLOUD_HEIGHT_M;
            if (over - tallest) * flat > widest || -over * flat > widest || t_mid - widest * (1.0 - dir.y / flat) > best.t {
                continue;
            }
            let d = cloud_depth(at) - cloud_parted(at, middle, h);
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

// Round bumps, lit from above left: bright on their tops and upper sides.
fn cloud_billow(at: vec2<f32>, salt: u32) -> f32 {
    let c = vec2<i32>(floor(at));
    var best = vec2<f32>(0.0);
    var close = 9.0;
    for (var k = 0; k < 9; k++) {
        let i = c + vec2<i32>(k % 3 - 1, k / 3 - 1);
        let to = at - (vec2<f32>(i) + 0.15 + 0.7 * vec2<f32>(hash2(i, salt), hash2(i, salt + 1u)));
        let d = dot(to, to);
        if d < close {
            close = d;
            best = to;
        }
    }
    return clamp(0.32 - close, -0.2, 0.32) + 0.65 * dot(best, vec2<f32>(-0.55, 0.8));
}

// The cloud a pixel shows: its shade (`cloud_ink`), its share (0: no cloud) and how much of a
// storm it is.
// `air`: the pixel's place across the view (world metres along the camera's right and up);
// `ground_y`: height of what lies behind.
fn cloud_seen(air: vec2<f32>, ground_y: f32) -> vec3<f32> {
    if !any_weather() {
        return vec3<f32>(0.0);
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
    let near = smoothstep(0.0, 0.25, sky_at(p.xz)); // what is left thins to nothing
    if hit.t > 1e8 || p.y < ground_y || near <= 0.0 {
        return vec3<f32>(0.0);
    }
    // Light falls from the sun and the sky above it. The puff's own roundness, how high it
    // sits, and which side of the whole cloud it is on each move the shade.
    let light = normalize(u.sun.xyz + vec3<f32>(0.0, 0.55, 0.0));
    let high = (p.y - CLOUD_HEIGHT_M) / CLOUD_TALLEST_M;
    let depth = cloud_depth(p.xz);
    let open = depth - cloud_depth(p.xz + normalize(u.sun.xz) * 420.0);
    // Seen from close by a puff is itself made of smaller billows: they turn its face to and from
    // the light, so no shade lies flat over a wide patch.
    let near_by = 1.0 - smoothstep(1100.0, 3200.0, u.sun.w);
    let q = p - vec3<f32>(run.x, 0.0, run.y);
    let face = vec2<f32>(dot(q, u.cam_right.xyz), dot(q, u.cam_up.xyz));
    let billow = 1.2 * cloud_billow(face / 105.0, 351u) + 0.6 * cloud_billow(face / 44.0, 353u);
    var level = 1.55 + 1.15 * dot(hit.n, light) + 3.3 * sqrt(clamp(high, 0.0, 1.0)) * (0.55 + 0.45 * high)
        + clamp(open * 9.0, -1.0, 0.8);
    level += (vnoise(w / 60.0, 329u) - 0.5) * 0.8; // brushed edges between the shades
    // The more a cloud carries, and the more closed the sky, the heavier it looks.
    let storm = storm_at(p.xz);
    level -= 0.5 * rain_at(p.xz) + 1.3 * storm + 0.8 * u.weather.z + 5.0 * clamp(sky_cover_at(p.xz) - 0.38, 0.0, 0.14);
    level = max(level, 0.45) + near_by * 1.3 * billow;
    level += 1.8 * lightning_at(p.xz); // lit from within by its own strikes
    let share = near;
    return vec3<f32>(clamp(floor(level + 0.5), select(1.0, 0.0, storm > 0.5), 5.0), floor(share * AIR_STEPS + 0.5) / AIR_STEPS,
        max(storm, smoothstep(0.1, 0.4, rain_at(p.xz)))); // rain clouds are grey, storm clouds darker still
}

// The palette entry of a cloud shade: white through lavender, or in a storm slate over violet
// black.
fn cloud_ink(level: f32, storm: f32) -> vec2<u32> {
    if storm > 0.5 && level >= 2.0 {
        return vec2<u32>(MAT_SMOKE, u32(level) - 1u);
    }
    return vec2<u32>(MAT_SNOW, u32(level));
}

// --- Lightning: strikes that belong to a cloud ---
// The world is cut into squares, each with its own clock. When a square's turn comes, the
// best cloud in it strikes the ground below: a double blink and an afterglow. The bolt runs
// from the cloud's base to the ground, and its light falls off with distance.
const STRIKE_SQUARE_M: f32 = 3600.0;
const STRIKE_EVERY_S: f32 = 7.0;
// How far a strike lights cloud and land to half its strength.
const STRIKE_REACH_M: f32 = 1050.0;
const LIGHTNING_LIFT: f32 = 2.1;
// Steps a storm darkens the whole land by, sunlit gaps included.
const STORM_GLOOM: f32 = 0.9;

struct Strike {
    xz: vec2<f32>,
    power: f32, // 0: none now
    seed: i32,
}

fn strike_in(cell: vec2<i32>) -> Strike {
    var s = Strike(vec2<f32>(0.0), 0.0, 0);
    let clock = u.focus.w / STRIKE_EVERY_S + hash2(cell, 311u);
    let d = fract(clock) * STRIKE_EVERY_S;
    if d < 0.10 || (d >= 0.20 && d < 0.36) {
        s.power = 1.0;
    } else if d >= 0.36 && d < 0.65 {
        s.power = 0.4;
    } else {
        return s;
    }
    s.seed = i32(floor(clock)) * 7 + cell.x * 131 + cell.y * 977;
    // The best of a few tries, as the sky stood when the strike began: under a cloud, with open
    // sky towards the camera, or the cloud would hide its own bolt.
    let e = normalize(u.eye.xz);
    let then = u.focus.w - d;
    var best = -0.12;
    var found = false;
    for (var k = 0; k < 14; k++) {
        let at = vec2<f32>(hash2(vec2<i32>(s.seed, k), 312u), hash2(vec2<i32>(s.seed, k), 313u));
        let xz = (vec2<f32>(cell) + at) * STRIKE_SQUARE_M;
        let depth = cloud_depth_then(xz, then);
        if depth < 0.05 {
            continue;
        }
        let score = min(depth, 0.12) - cloud_depth_then(xz + e * 750.0, then) - cloud_depth_then(xz + e * 1400.0, then);
        if score > best {
            best = score;
            s.xz = xz;
            found = true;
        }
    }
    s.power = select(0.0, s.power * storm_at(s.xz), found);
    return s;
}

// The light of the strikes round a place, 0 .. 1.
fn lightning_at(xz: vec2<f32>) -> f32 {
    let sky = sky_at(xz);
    if max(u.weather.w, u.disaster.w) <= 0.0 || sky <= 0.0 {
        return 0.0;
    }
    let c = vec2<i32>(floor(xz / STRIKE_SQUARE_M));
    var light = 0.0;
    for (var k = 0; k < 9; k++) {
        let s = strike_in(c + vec2<i32>(k % 3 - 1, k / 3 - 1));
        if s.power > 0.0 {
            let far = distance(s.xz, xz) / STRIKE_REACH_M;
            // Gone by one square away, where the next squares stop being looked at.
            light += s.power / (1.0 + far * far) * (1.0 - smoothstep(0.7, 1.0, far * STRIKE_REACH_M / STRIKE_SQUARE_M));
        }
    }
    return min(light, 1.0) * sky;
}

// A crooked line: straight runs between random elbows `step` metres apart.
fn elbows(y: f32, step: f32, seed: i32, salt: u32) -> f32 {
    let i = floor(y / step);
    return mix(hash2(vec2<i32>(i32(i), seed), salt), hash2(vec2<i32>(i32(i) + 1, seed), salt), y / step - i) - 0.5;
}

fn bolt_path(y: f32, seed: i32) -> f32 {
    return elbows(y, 230.0, seed, 314u) * 210.0 + elbows(y, 75.0, seed, 315u) * 80.0;
}

// The bolt over a pixel: 1 on its core, less in its glow, 0 elsewhere. `air` as for
// `cloud_seen`; `ground`: what the pixel shows. A bolt stands upright and faces the camera, so
// hills in front of it hide its foot.
fn bolt_seen(air: vec2<f32>, ground: vec3<f32>) -> f32 {
    let sky = sky_at(ground.xz);
    if max(u.weather.w, u.disaster.w) <= 0.0 || sky <= 0.0 || ground.y >= CLOUD_HEIGHT_M {
        return 0.0;
    }
    let unit = air_unit();
    let a = (floor(air / unit) + 0.5) * unit;
    let e = normalize(u.eye.xz);
    // Half way along the pixel's ray between the ground and the clouds.
    let mid = ground.xz + e * (CLOUD_HEIGHT_M - ground.y) * 0.5 * length(u.eye.xz) / max(u.eye.y, 0.1);
    let c = vec2<i32>(floor(mid / STRIKE_SQUARE_M));
    var seen = 0.0;
    for (var k = 0; k < 9; k++) {
        let s = strike_in(c + vec2<i32>(k % 3 - 1, k / 3 - 1));
        if s.power <= 0.0 || dot(s.xz - ground.xz, e) < 0.0 {
            continue;
        }
        let y = (a.y - dot(s.xz, u.cam_up.xz)) / max(u.cam_up.y, 0.1);
        if y > CLOUD_HEIGHT_M + 60.0 {
            continue;
        }
        let x = a.x - dot(s.xz, u.cam_right.xz);
        // The trunk, thicker than its forks.
        var off = abs(x - bolt_path(y, s.seed)) / unit;
        // Forks leave it at three heights and thin out as they go.
        for (var f = 1; f <= 3; f++) {
            let fs = vec2<i32>(s.seed, f + 20);
            let top = CLOUD_HEIGHT_M * (0.3 + 0.6 * hash2(fs, 316u));
            let drop = top - y;
            let long = 180.0 + 330.0 * hash2(fs, 317u);
            if drop > 0.0 && drop < long {
                let side = select(-0.75, 0.75, hash2(fs, 318u) > 0.5);
                let at = bolt_path(top, s.seed) + side * drop + elbows(drop, 60.0, s.seed + f, 319u) * 70.0 * min(drop / 60.0, 1.0);
                off = min(off, abs(x - at) / unit + 0.35 + 0.5 * drop / long);
            }
        }
        let full = s.power >= 0.9;
        if off < select(0.6, 1.05, full) {
            seen = max(seen, select(0.6, 1.0, full));
        } else if off < 4.0 && full {
            seen = max(seen, select(0.16, 0.36, off < 2.2));
        }
    }
    return seen * sky;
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
    let flash = LIGHTNING_LIFT * lightning_at(xz);
    if id == MAT_SNOW {
        let roll = 0.65 * vnoise(xz / 34.0, 323u) + 0.35 * vnoise(xz / 9.0, 324u);
        return flash + CLOUD_DROP * cloud + (roll - 0.4) * 2.4;
    }
    return flash - storm_gloom(xz) - WET_DROP * wet_share * max(u.weather_ground.x, disaster_at(xz));
}

// Steps the storm takes off the light on the land.
fn storm_gloom(xz: vec2<f32>) -> f32 {
    return max(STORM_GLOOM * u.weather.w * max(sky_share(), 0.4), DISASTER_GLOOM * disaster_at(xz));
}

// A drop landing on this dab: one dab flashes a shade lighter for a moment.
const SPLASH_SHARE: f32 = 0.022;
// Close to the land, where the clouds have parted, a few still tell that it rains.
const SPLASH_CLOSE: f32 = 0.45;

fn splash(xz: vec2<f32>, ground_y: f32, art: f32) -> f32 {
    let rain = rain_at(xz);
    if rain <= 0.0 || ground_y >= CLOUD_HEIGHT_M {
        return 0.0;
    }
    let c = vec2<i32>(floor(xz / art));
    let t = u.focus.w * 4.0 + hash2(c, 331u);
    let hit = hash2(c + vec2<i32>(i32(floor(t)) * 17, 0), 332u) < SPLASH_SHARE * rain * mix(SPLASH_CLOSE, 1.0, sky_at(xz));
    if !hit || fract(t) >= 0.6 || !cloud_rains(xz) {
        return 0.0;
    }
    return 1.0 - smoothstep(3000.0, 8000.0, u.sun.w);
}

// --- What falls through the air ---
// Rain and snow hang between the clouds and the ground in upright sheets, each fixed to the
// world. A pixel looks through every sheet between the ground it shows and the cloud layer,
// so rain falls in shafts below its own cloud, behind hills and in front of them.
const SHEET_GAP_M: f32 = 330.0;

// Drops stay readable up to here; from higher up the clouds and the ground tell the weather.
fn falling_share(xz: vec2<f32>) -> f32 {
    return (1.0 - smoothstep(3000.0, 8000.0, u.sun.w)) * sky_at(xz);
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

// What hangs in the air over a pixel. `wash`: share of the rain curtain (MAT_SMOKE, or MAT_SNOW
// for snowfall) over what lies behind; `drop`: share of a streak or flake on top of it.
struct Fall {
    wash: f32,
    wash_shade: i32,
    drop: f32,
    drop_shade: i32,
}

// How thick a curtain gets, per sheet, and the flat steps it is drawn in.
const CURTAIN_THICK: f32 = 0.62;
const CURTAIN_STEPS: f32 = 14.0;
// General rain is a trail under its cloud: it hangs from the base and thins out on the way down,
// so all rain in view hangs from a cloud in view, and the land under it stays clear. How far
// down it shows, as a share of the view's half-width and in metres. Splashes and wet ground tell
// the rest. A disaster's rain falls all the way.
const TRAIL_SHARE: f32 = 0.3;
const TRAIL_LEAST_M: f32 = 260.0;
const STREAK_SHADE: f32 = 0.24;
// Rain meeting the ground throws up mist, in a disaster.
const CLOSE_RAIN: f32 = 0.85;    // how much of it falls on the land seen from close by
const RAIN_MIST: f32 = 0.25;

// `air` as for `cloud_seen`; `ground`: what the pixel shows, world metres.
fn falling(air: vec2<f32>, ground: vec3<f32>) -> Fall {
    var out = Fall(0.0, 1, 0.0, 3);
    let rain = rain_at(ground.xz);
    let wet = max(rain, u.weather.z);
    let severe = disaster_at(ground.xz);
    let sky = max(sky_at(ground.xz), severe);
    if wet <= 0.0 || ground.y >= CLOUD_HEIGHT_M {
        return out;
    }
    let snowing = u.weather.z > rain;
    let q = floor(air / air_unit());
    let t = u.focus.w;
    // Rain always leans a little: dead upright lines read as a pattern, not as weather.
    let wind = dot(vec3<f32>(WEATHER_WIND.x, 0.0, WEATHER_WIND.y), u.cam_right.xyz) * u.weather_ground.z * 0.035;
    let lean = clamp(wind + select(-0.16, 0.16, wind >= 0.0), -0.6, 0.6);
    let near = max(falling_share(ground.xz), severe * (1.0 - smoothstep(3000.0, 8000.0, u.sun.w)));
    // From the ground up the ray, towards the camera, sheet by sheet to the cloud layer.
    let flat = max(length(u.eye.xz), 0.05);
    let e = u.eye.xz / flat;
    let climb = u.eye.y / flat;
    let s0 = dot(ground.xz, e);
    // Mist drifts over the ground where the rain lands.
    let core0 = severe * smoothstep(0.03, 0.14, cloud_depth(ground.xz));
    let trail = clamp(TRAIL_SHARE * u.sun.w, TRAIL_LEAST_M, 0.95 * CLOUD_HEIGHT_M);
    let middle = sky_middle();
    let drift = ground.xz + WEATHER_WIND * t * -9.0;
    var thick = RAIN_MIST * core0 * (0.4 + 1.2 * vnoise(drift / 210.0, 344u) * vnoise(drift / 70.0, 345u) * 2.0);
    for (var i = 0; i < 9; i++) {
        let k = ceil(s0 / SHEET_GAP_M) + f32(i);
        let run = k * SHEET_GAP_M - s0;
        let y = ground.y + run * climb;
        if y >= CLOUD_HEIGHT_M {
            break;
        }
        // The drop left its cloud upwind of here.
        let from_x = u.cam_right.xz * (-lean) * (CLOUD_HEIGHT_M - y);
        let source = ground.xz + e * run + from_x;
        var core = smoothstep(0.02, 0.13, cloud_depth(source) - cloud_parted(source, middle, 0.5));
        // Each thread of the trail ends at its own height.
        let thread = 0.6 + 0.8 * vnoise(vec2<f32>((q.x + q.y * lean) / 6.0, k), 346u);
        let hangs = 1.0 - smoothstep(0.15, 1.0, (CLOUD_HEIGHT_M - y) / (trail * thread));
        core *= mix(hangs, 1.0, severe);
        // Close to the land rain reaches the ground, gently, its clouds overhead: all
        // over the view, and more in a cloud's shadow.
        let close = 1.0 - smoothstep(500.0, 1300.0, u.sun.w);
        core = max(core, CLOSE_RAIN * close * mix(0.6, 1.0, smoothstep(0.0, 0.1, cloud_depth(source))));
        // Close to the land a disaster is one downpour: its clouds are overhead, out of view.
        core = max(core, 0.8 * severe * (1.0 - smoothstep(DISASTER_GONE_M, DISASTER_WHOLE_M, u.sun.w)));
        if core <= 0.0 {
            continue;
        }
        let ki = i32(k);
        let salt = 341u + (bitcast<u32>(ki) & 255u) * 8u;
        let s = q + hash2(vec2<i32>(ki, 5), 340u) * 64.0;
        // Folds: long soft bands along the fall, sliding down at two paces. They eat into the
        // thin edge of the shaft, so it frays, and barely touch the core.
        let x = s.x + s.y * lean;
        let fold = 0.6 * vnoise(vec2<f32>(x / 13.0, (s.y + t * 38.0) / 110.0), salt)
            + 0.4 * vnoise(vec2<f32>(x / 4.5, (s.y + t * 64.0) / 60.0), salt + 1u);
        // A sheet comes in from nothing at the ground and at the clouds, so its ends don't show.
        let ends = min(run / SHEET_GAP_M, 1.0) * clamp((CLOUD_HEIGHT_M - y) / (0.25 * SHEET_GAP_M * climb), 0.0, 1.0);
        let band = select(smoothstep(0.3, 0.72, fold), 0.5, snowing); // snow hangs even, not in folds
        thick += ends * clamp(core * 1.6 - (1.0 - band) * 0.75, 0.0, 1.0) * (0.35 + 1.0 * band);
        if snowing {
            if snow_flake(s, lean * 1.5, 0.6 * u.weather.z * core * near, 13.0, salt + 2u) {
                out.drop = 1.0;
                out.drop_shade = 5;
            }
        } else if rain_streak(s, lean, 0.20 * sqrt(rain) * core * mix(near, max(0.55, severe), close), 9.0 + 6.0 * core, 120.0, salt + 2u) {
            // Nearer sheets are later in the walk and brighter.
            out.drop = max(out.drop, mix((STREAK_SHADE + 0.14 * close) * (0.4 + 0.6 * core), 0.18 + 0.04 * f32(min(i, 4)), severe));
        }
    }
    let share = 1.0 - exp(-thick * max(sky, 0.5 * (1.0 - smoothstep(500.0, 1300.0, u.sun.w))) * CURTAIN_THICK * wet * select(1.0, 0.5, snowing));
    out.wash = floor(share * CURTAIN_STEPS + 0.5) / CURTAIN_STEPS * mix(RAIN_THICK, DISASTER_RAIN, severe);
    out.drop *= max(smoothstep(0.0, 0.6, sky), 1.0 - smoothstep(500.0, 1300.0, u.sun.w));
    out.wash_shade = select(select(2, 1, storm_at(ground.xz) > 0.5), 4, snowing || lightning_at(ground.xz) > 0.35);
    return out;
}

const SKY_OVERCAST: vec3<f32> = vec3<f32>(0.47, 0.52, 0.58);

fn weather_sky(clear: vec3<f32>) -> vec3<f32> {
    return mix(clear, SKY_OVERCAST, u.weather.x * u.weather.x);
}
