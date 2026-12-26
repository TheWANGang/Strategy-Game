// ART DIRECTION: land that nobody has seen (see art/README.md).
//
// It lies under a bank of cloud, seen from above: small loose puffs where it meets known land,
// great heaps further in, darker and calmer the further it is from anything known, so that the eye
// stays on the lit country. The engine (src/cdlod/unknown.wgsl) says how far into the unknown a
// place is and which way the bank slopes there; this file shapes the bank and picks its shades.

// Heaps: how wide those of each size are (m), and how tall one stands (m).
const BANK_SIZES: i32 = 5;
const BANK_WIDE: array<f32, 5> = array<f32, 5>(2600.0, 1000.0, 420.0, 170.0, 70.0);
const BANK_TALL: array<f32, 5> = array<f32, 5>(420.0, 230.0, 130.0, 62.0, 24.0);
// The wind they travel on (m/s): slow, or the eye would follow it.
const BANK_WIND: vec2<f32> = vec2<f32>(2.6, -3.7);

// How much of the bank there is, 0 to 1, this far into the unknown (m). Known land is clear.
const BANK_CLOSES_M: f32 = 420.0;
fn bank_cover(d: f32) -> f32 {
    return smoothstep(-40.0, BANK_CLOSES_M, d);
}

// A heap stands only so far into the unknown as it is wide, or nearly.
fn bank_stands(wide: f32, d: f32) -> f32 {
    return smoothstep(-0.1, 0.8, d / wide);
}

// The shade (0 to 5) where the bank slopes by `turn` towards the sun, on a crown (`high` 1) or in
// a fold (0), this far into the unknown (m).
fn bank_shade(turn: f32, high: f32, d: f32) -> f32 {
    let far = smoothstep(300.0, 6000.0, d);
    let shape = turn * 3.4 - (1.0 - smoothstep(0.1, 0.55, high)) * 0.9;
    return 3.5 + shape * mix(1.0, 0.45, far) - 1.7 * far;
}

// The bank's own shadow on the land beside it: how dark, this far out over known land (m).
const BANK_SHADOW_M: f32 = 130.0;
fn bank_shadow(d: f32) -> f32 {
    return 0.34 * smoothstep(-BANK_SHADOW_M, 0.0, d);
}
const BANK_SHADOW: vec3<f32> = vec3<f32>(0.09, 0.11, 0.22);
