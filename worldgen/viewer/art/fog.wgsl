// ART DIRECTION: fog of the unknown, and remembered land (see art/README.md).
//
// Land nobody has seen lies under a bank of cloud: low and torn where it meets known land,
// rising to heaped billows, darker and calmer the further it is from anything known, so the eye
// stays on the lit country. The engine (src/cdlod/fog.wgsl) traces the bank as a height field
// and measures it; this file shapes it and picks its shades. Every shade is from the `fog` ramp.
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
const FOG_TALL: array<f32, 7> = array<f32, 7>(330.0, 260.0, 210.0, 120.0, 50.0, 15.0, 4.0);
// A heap needs a body this share of its own height to stand on, so the rim is small puffs and
// the great heaps rise behind it.
fn fog_stands(tall: f32, body: f32) -> f32 {
    return smoothstep(0.25, 1.1, body / tall);
}
// How softly heaps run together (higher: harder creases), and the haze between them (0..1).
const FOG_BLEND: f32 = 12.0;
const FOG_HAZE: f32 = 0.17;
// How the billows travel (m/s): the wind the chimney smoke leans on, big heaps faster.
const FOG_WIND: vec2<f32> = vec2<f32>(0.57, -0.82);
fn fog_speed(size: f32) -> f32 {
    return 4.0 + size * 0.03;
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
