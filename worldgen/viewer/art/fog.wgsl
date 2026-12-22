// ART DIRECTION: fog of the unknown, and remembered land (see art/README.md).
//
// Land nobody has seen lies under a bank of cloud: low and torn where it meets known land,
// rising to heaped billows, darker and calmer the further it is from anything known, so the eye
// stays on the lit country. The engine (src/cdlod/fog.wgsl) traces the bank as a height field
// and measures it; this file shapes it and picks its shades. Every shade is from the `fog` ramp.
//
// The fog is thin by known land and closes with distance, so the country just past the edge
// shows through as a hint of where to go. Mountain tops stand out of it for a way further.
//
// Land seen before but out of sight now is drawn from memory: the same shapes with their colour
// drained towards ink.

// The bank's body: its height (m) under the billows, by distance into the unknown (m).
const FOG_RIM_M: f32 = 34.0;
const FOG_DEEP_M: f32 = 130.0;
// The rim reaches this far out over known land before it has sunk into the ground.
const FOG_SPILL_M: f32 = 70.0;

fn fog_body(d: f32) -> f32 {
    return FOG_RIM_M * smoothstep(-FOG_SPILL_M, 60.0, d)
        + (FOG_DEEP_M - FOG_RIM_M) * smoothstep(40.0, 1300.0, d);
}

// Billows: rounded heaps standing on the body, one octave of size each (m), and how tall a heap
// of that size stands (m). Big heaps carry smaller ones, as cumulus does.
const FOG_OCTAVES: i32 = 7;
const FOG_SIZE: array<f32, 7> = array<f32, 7>(4200.0, 1700.0, 700.0, 300.0, 130.0, 58.0, 26.0);
const FOG_TALL: array<f32, 7> = array<f32, 7>(300.0, 200.0, 125.0, 85.0, 44.0, 16.0, 5.0);
// A heap stands only about its own width into the unknown, so the rim is small puffs and the
// great heaps rise behind it.
fn fog_stands(size: f32, d: f32) -> f32 {
    return smoothstep(0.05, 0.9, d / size);
}
// How softly heaps run together (higher: harder creases), and the haze between them (0..1).
const FOG_BLEND: f32 = 12.0;
const FOG_HAZE: f32 = 0.17;
// How the billows travel (m/s): the wind the chimney smoke leans on, big heaps faster.
const FOG_WIND: vec2<f32> = vec2<f32>(0.57, -0.82);
fn fog_speed(size: f32) -> f32 {
    return 4.0 + size * 0.045;
}

// Shades, in ramp steps.
const FOG_FLAT: f32 = 3.3;         // a flat top in sun near known land
const FOG_TURN: f32 = 3.9;         // steps per unit of (n . sun) away from flat
const FOG_SELF_SHADOW: f32 = 0.9;  // in the shade of a bigger heap
const FOG_CREASE: f32 = 0.6;       // down in the folds between heaps
const FOG_FAR_DROP: f32 = 1.9;     // far from known land
const FOG_FAR_CALM: f32 = 0.45;    // and its contrast there

struct FogIn {
    turn: f32,   // n . sun, less what flat ground gets
    height: f32, // 0 in a fold .. 1 on a crown
    lit: f32,    // 0 shaded by the bank itself .. 1 in sun
    d: f32,      // metres into the unknown
}

fn fog_level(f: FogIn) -> f32 {
    let far = smoothstep(300.0, 5200.0, f.d);
    var l = f.turn * FOG_TURN * select(1.0, 0.75, f.turn < 0.0);
    l -= (1.0 - f.lit) * FOG_SELF_SHADOW;
    l -= (1.0 - smoothstep(0.15, 0.6, f.height)) * FOG_CREASE;
    return FOG_FLAT + l * mix(1.0, FOG_FAR_CALM, far) - FOG_FAR_DROP * far;
}

// --- Where weather and fog meet ---
// The player knows the weather over the land they know. Going out from there it dissolves into
// the bank: clouds take the bank's colours, then thin away as the bank closes, rain fades, and
// the bank near the edge is as dark as the sky over it.
fn weather_known(d: f32, fray: f32) -> f32 {
    return 1.0 - smoothstep(-150.0, 1100.0, d + fray * 500.0);
}

// The bank carries the shade of that sky further out than any cloud, so it never glows beside
// a storm.
fn weather_on_fog(d: f32) -> f32 {
    return 1.0 - smoothstep(300.0, 4200.0, d);
}

// Whether a dab of cloud takes the bank's palette: more of them the nearer the edge.
fn cloud_in_fog_ink(d: f32, grain: f32) -> bool {
    return smoothstep(-900.0, 250.0, d) > grain;
}

// Shades the weather overhead takes off the bank.
fn fog_gloom(cloud: f32, storm: f32) -> f32 {
    return 0.7 * cloud + 1.5 * storm;
}

// Remembered land: colour drained towards cool ink, darks lifted a little and lights held
// down. A fixed map of each palette colour, so the picture stays a small palette.
fn remembered(c: vec3<f32>) -> vec3<f32> {
    let l = dot(c, vec3<f32>(0.30, 0.59, 0.11));
    let ink = mix(vec3<f32>(0.13, 0.15, 0.23), vec3<f32>(0.70, 0.72, 0.72), l);
    return mix(ink, c * vec3<f32>(0.72, 0.76, 0.84), 0.34);
}

// Ground in the shade of the bank.
fn under_fog(c: vec3<f32>) -> vec3<f32> {
    return c * vec3<f32>(0.66, 0.69, 0.80);
}

// How thick the fog over a buried place is to the eye, 0 clear .. 1 shut, by distance into the
// unknown (m).
const VEIL_THIN: f32 = 0.3;
const VEIL_SHUT_M: f32 = 1300.0;
fn veil_over(d: f32) -> f32 {
    return mix(VEIL_THIN, 1.0, smoothstep(0.0, VEIL_SHUT_M, d));
}

// The air before a mountain top that stands clear.
fn veil_before(d: f32) -> f32 {
    return mix(0.05, 0.5, smoothstep(0.0, HINT_M, d));
}

// Mist laps at the foot of a top, by its height over the bank (m).
fn veil_lap(stands: f32) -> f32 {
    return 0.55 * (1.0 - smoothstep(0.0, 90.0, stands));
}

// Tops sink into the fog as they near the end of hinting (m), so none is cut off short.
fn hint_sink(d: f32) -> f32 {
    return 1500.0 * smoothstep(0.65 * HINT_M, HINT_M, d);
}

// Land never visited, seen through fog, or clear over it with more of its own colour. Veils come in fifths, so colours stay few and each step
// of the veil has an edge, like every other shade.
const VEIL_STEPS: f32 = 5.0;
fn veiled(c: vec3<f32>, fog: vec3<f32>, thick: f32, fray: f32, buried: bool) -> vec3<f32> {
    let k = clamp(floor(thick * VEIL_STEPS + fray) / VEIL_STEPS, 0.0, 1.0);
    return mix(select(mix(remembered(c), c, 0.55), remembered(c), buried), fog, k);
}
