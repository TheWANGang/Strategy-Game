// ART DIRECTION: light (see art/README.md). Prepended to the light pass
// (src/cdlod/cdlod_light.wgsl).
//
// The engine measures; this file decides. The light pass measures each dab in physical
// terms (normal, sun visibility, sky visibility, contact, whether it sits on a silhouette or
// a crag rim) and hands the measurements to `light_level`, which turns them into a level in
// palette steps: 0 = the ramp's darkest shade, 5 = its highlight. Nothing here is a colour,
// except the sky; the palette supplies every colour.

// Sky, top of the screen to the horizon.
const SKY_TOP: vec3<f32> = vec3<f32>(0.36, 0.54, 0.80);
const SKY_HORIZON: vec3<f32> = vec3<f32>(0.75, 0.83, 0.89);

fn sky_colour(t: f32) -> vec3<f32> {
    return mix(SKY_TOP, SKY_HORIZON, pow(t, 0.85));
}

// Flat open ground in sun sits on this level (shade 3, a little towards 4).
const LIGHT_FLAT: f32 = 3.3;
// Palette steps per unit of (n . sun) away from flat ground: about one step per 12 degrees.
const LIGHT_STEPS_PER_TURN: f32 = 5.0;
// Slopes turned away from the sun darken at this share of the rate, so big shaded hillsides
// at middle zooms stay a readable mid-dark instead of pooling into the darkest shade.
const LIGHT_AWAY_RATE: f32 = 0.5;
// Contrast budget: texture (tone marks, bumps, small relief) moves the light at most this
// many steps from the surface's broad light. Shape (shadow, sky shade, outlines) may go further.
const LIGHT_TEXTURE_BUDGET: f32 = 1.0;
// A cast shadow drops this many steps, crisply; foliage lets light through and drops less.
const SHADOW_DROP: f32 = 2.0;
const SHADOW_DROP_FOLIAGE: f32 = 1.0;
// Rock's darkest shades read black, so its shadow stops a half step higher; earth and paving
// likewise, or the stones and their joints would fall into one shade.
const SHADOW_DROP_ROCK: f32 = 1.5;
// Sky occlusion (gorges, under canopies) and contact shade, in steps at full strength.
const SKY_SHADE: f32 = 2.2;
const SKY_SHADE_FOLIAGE: f32 = 1.0;
const CONTACT_SHADE: f32 = 4.0;
// Open ground never drops below this: the bottom shade is kept for crevices under objects,
// so terrain shadow reads as shadow and not as a hole.
const GROUND_FLOOR_LEVEL: f32 = 0.75;
// Selective outline (pixel-art rule): a standing thing's silhouette pixels on the side turned
// from the sun step down to a dark shade of its own ramp; the sunlit side keeps no line. The
// engine reports a silhouette edge where (edge direction . sun on screen) is under
// OUTLINE_SUN_SIDE and the thing is at least two pixels thick there.
const OUTLINE_SUN_SIDE: f32 = 0.1;
const OUTLINE_DROP: f32 = 1.6;
const OUTLINE_MAX_LEVEL: f32 = 1.0;
// Crag lip (pixel-art rule): a sunlit rim one dab thick where rock breaks over an edge. The
// engine reports a lip where the normals either side differ by more than this cosine.
const CRAG_LIP_COS: f32 = 0.86;
const CRAG_LIP_LIFT: f32 = 0.6;
// Hearth glow: a warm lift round a settlement's fire, only at close zooms.
const FIRE_GLOW: f32 = 0.25; // (what flickers and throws shadows is `fire_wash`)
const FIRE_GLOW_FALLOFF_M2: f32 = 420.0;
const FIRE_FLAME_HEIGHT_M: f32 = 3.5;
const FIRE_GLOW_MAX_HALF_WIDTH_M: f32 = 3200.0;

// The level the sun alone gives a surface with normal `n`. `sun` is the sun direction; its
// height (`sun.y`) is what flat ground receives.
fn sun_level(n: vec3<f32>, sun: vec3<f32>) -> f32 {
    let turn = (dot(n, sun) - sun.y) * LIGHT_STEPS_PER_TURN;
    return LIGHT_FLAT + select(turn, turn * LIGHT_AWAY_RATE, turn < 0.0);
}

// What the light pass measured at one dab.
struct LightIn {
    id: u32,          // material
    tone: f32,        // the surface's tone offset, in steps (from the G-buffer)
    sun: f32,         // sun_level of the dab's own normal
    broad: f32,       // sun_level of the surface's normal averaged over neighbouring dabs
    sun_vis: f32,     // 0 in cast shadow, 1 in sun
    sky_vis: f32,     // 0.28 (deep gorge) .. 1 (open sky)
    contact: f32,     // 0 .. 0.48, contact shade written by the surface
    ground: bool,     // open ground (not a standing thing)
    outline: bool,    // silhouette edge on the side turned from the sun
    crag_lip: bool,   // rock rim breaking over an edge
    pos: vec3<f32>,   // dab centre (local m)
    hearth: vec4<f32>, // xyz: nearest hearth (local m), w: active
    half_width_m: f32, // zoom: half the view's width
    cloud: f32,       // 0 in sun .. 1 under a cloud (art/weather.wgsl)
    lift: f32,        // steps the weather adds (lightning, splashes) or takes (wet ground)
}

fn light_level(l: LightIn) -> f32 {
    var level = l.sun + l.tone;
    level = l.broad + clamp(level - l.broad, -LIGHT_TEXTURE_BUDGET, LIGHT_TEXTURE_BUDGET);
    level = mix(level, LIGHT_FLAT, CLOUD_FLATTEN * l.cloud);
    let foliage = is_foliage(l.id);
    // Shadow and a closed-in sky don't stack: in a gorge the walls that hide the sky are
    // themselves lit and throw light back in. The deeper of the two shades counts in full,
    // the other only a third.
    var shadow = 0.0;
    if l.sun_vis < 0.5 {
        level = min(level, LIGHT_FLAT);
        shadow = select(select(SHADOW_DROP, SHADOW_DROP_ROCK, l.id == MAT_ROCK || l.id == MAT_SOIL || l.id == MAT_RUBBLE), SHADOW_DROP_FOLIAGE, foliage);
        shadow *= mix(1.0, CLOUD_SHADOW_KEEP, l.cloud);
    }
    let sky = (1.0 - l.sky_vis) * select(SKY_SHADE, SKY_SHADE_FOLIAGE, foliage);
    level -= max(shadow, sky) + 0.35 * min(shadow, sky) + l.contact * CONTACT_SHADE;
    level += l.lift - CLOUD_DROP * l.cloud;
    if l.ground {
        level = max(level, GROUND_FLOOR_LEVEL);
    }
    if l.outline {
        level = min(level - OUTLINE_DROP, OUTLINE_MAX_LEVEL);
    }
    if l.crag_lip {
        level += CRAG_LIP_LIFT;
    }
    if l.hearth.w > 0.5 && l.half_width_m < FIRE_GLOW_MAX_HALF_WIDTH_M {
        let to_fire = vec3<f32>(l.hearth.x, l.pos.y + FIRE_FLAME_HEIGHT_M, l.hearth.z) - l.pos;
        level += FIRE_GLOW / (1.0 + dot(to_fire, to_fire) / FIRE_GLOW_FALLOFF_M2);
    }
    return level;
}

// Emissive materials (embers) are unlit: shade 3 moved by their tone.
fn emissive_shade(tone: f32) -> i32 {
    return i32(round(3.0 + tone));
}

// Water is drawn in flat depth bands (art/ground.wgsl `water_look`) and ignores cast shadow:
// shade on the bands broke rivers into dark blotches, and the references keep water a calm
// flat colour under trees. The band is the shade.
fn water_shade(band: i32) -> i32 {
    return max(band, 0);
}

// --- Firelight ---------------------------------------------------------------------------
// The fire's own light on what stands and lies about it, over the finished picture, so it can
// flicker without the ground being lit again. The one light that adds colour: a wash of the
// fire's, in a few flat steps, strong on dark things and faint on what the sun already lights.

const FIRE_REACH_M: f32 = 15.0;
const FIRE_WASH_STEPS: f32 = 6.0;

// How bright the fire is just now, `heat` being how well it burns.
fn fire_flicker(heat: f32, t: f32) -> f32 {
    let f = floor(t * 14.0) / 14.0;
    return heat * (0.93 + 0.09 * sin(f * 11.0) * sin(f * 4.3) + 0.06 * sin(f * 23.0));
}

// `amount`: light that reaches a dab, 0..1 or so; `jitter`: 0..1, fixed to the dab.
fn fire_steps(amount: f32, jitter: f32) -> f32 {
    return floor(amount * FIRE_WASH_STEPS + 0.25 + 0.5 * jitter);
}

fn fire_wash(col: vec3<f32>, amount: f32, jitter: f32) -> vec3<f32> {
    let a = fire_steps(amount, jitter) / FIRE_WASH_STEPS;
    let lum = dot(col, vec3<f32>(0.3, 0.6, 0.1));
    let k = a * mix(1.0, 0.10, smoothstep(0.22, 0.6, lum));
    return col * (1.0 + k * vec3<f32>(1.15, 0.45, -0.12)) + k * vec3<f32>(0.10, 0.035, 0.0);
}
