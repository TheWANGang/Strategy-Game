// ART DIRECTION: weather (see art/README.md). Shared by the ground light (ground_light.wgsl)
// and the light pass (cdlod_light.wgsl). The engine hands over how much of each kind there is
// (u.weather, u.weather_ground; weather.rs); this file decides how it looks.
//
// Weather follows the same rules as everything else: it moves the light level or picks another
// palette shade, one whole dab at a time. No haze, no blending. Rain and snow are fixed to the
// world, not the screen, so they pan with the ground.

// Blows the way chimney smoke drifts (prop_fields.wgsl WIND).
const WEATHER_WIND: vec2<f32> = vec2<f32>(0.57, -0.82);

// --- Clouds: seen only by the shadows they cast ---
const CLOUD_SIZE_M: f32 = 1900.0;
const CLOUD_HEIGHT_M: f32 = 1200.0;
// Clouds run this much faster than the wind on the ground, so a view shows them moving.
const CLOUD_PACE: f32 = 3.0;
// Steps the light drops under a cloud. Sun shadows and relief soften there too.
const CLOUD_DROP: f32 = 1.0;
const CLOUD_SHADOW_KEEP: f32 = 0.45;
const CLOUD_FLATTEN: f32 = 0.35;

// 0 in sun, 0.5 on the cloud's rim, 1 under it. `p` in world metres (y: height).
fn cloud_at(p: vec3<f32>) -> f32 {
    let cover = u.weather.x;
    if cover <= 0.0 {
        return 0.0;
    }
    let xz = p.xz + u.sun.xz / max(u.sun.y, 0.2) * (CLOUD_HEIGHT_M - p.y);
    let run = WEATHER_WIND * u.weather_ground.z * CLOUD_PACE * u.focus.w;
    // The small octaves run at their own pace, so clouds change shape as they go.
    let n = 0.58 * vnoise((xz - run) / CLOUD_SIZE_M, 301u)
        + 0.28 * vnoise((xz - run * 1.15) / (CLOUD_SIZE_M * 0.42), 302u)
        + 0.14 * vnoise((xz - run * 0.9) / (CLOUD_SIZE_M * 0.17), 303u);
    let d = (mix(0.12, 0.92, cover) - n) / 0.05;
    return floor(clamp(d + 0.5, 0.0, 1.0) * 2.0 + 0.5) * 0.5;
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

fn splash(xz: vec2<f32>, art: f32) -> f32 {
    if u.weather.y <= 0.0 {
        return 0.0;
    }
    let c = vec2<i32>(floor(xz / art));
    let t = u.focus.w * 4.0 + hash2(c, 331u);
    let hit = hash2(c + vec2<i32>(i32(floor(t)) * 17, 0), 332u) < SPLASH_SHARE * u.weather.y;
    return select(0.0, 1.0, hit && fract(t) < 0.6) * falling_share();
}

// --- What falls through the air ---
// Seen close up; from map height only the clouds and the ground tell the weather.
fn falling_share() -> f32 {
    return 1.0 - smoothstep(2500.0, 6000.0, u.sun.w);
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
// `air`: where the pixel's ray crosses the plane facing the camera, world metres.
fn falling(air: vec2<f32>) -> vec2<u32> {
    let share = falling_share();
    if share <= 0.0 || u.weather.y + u.weather.z <= 0.0 {
        return vec2<u32>(0u);
    }
    // A power of two near the art pixel, so zooming doesn't slide the pattern.
    let q = air / exp2(round(log2(max(u.eye.w, 0.05))));
    let lean = clamp(dot(vec3<f32>(WEATHER_WIND.x, 0.0, WEATHER_WIND.y), u.cam_right.xyz) * u.weather_ground.z * 0.035, -0.6, 0.6);
    let rain = u.weather.y * share;
    if rain_streak(q, lean, 0.22 * rain, 7.0, 95.0, 341u) {
        // Not the lightest shade: that is foam's.
        return vec2<u32>(MAT_WATER, 4u);
    }
    if rain_streak(q + 11.0, lean, 0.32 * rain, 4.0, 62.0, 351u) {
        return vec2<u32>(MAT_WATER, 3u);
    }
    let snow = u.weather.z * share;
    if snow_flake(q, lean * 1.5, 0.8 * snow, 15.0, 361u) || snow_flake(q + 5.0, lean, snow, 9.0, 371u) {
        return vec2<u32>(MAT_SNOW, 5u);
    }
    return vec2<u32>(0u);
}

const SKY_OVERCAST: vec3<f32> = vec3<f32>(0.47, 0.52, 0.58);

fn weather_sky(clear: vec3<f32>) -> vec3<f32> {
    return mix(clear, SKY_OVERCAST, u.weather.x * u.weather.x) + 0.25 * lightning();
}
