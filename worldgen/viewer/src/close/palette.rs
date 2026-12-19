//! The close view's master palette: every pixel ends up as one of these colours.
//!
//! Ramps of a few hues, each running from dark to light with the hue shifted as a pixel
//! artist would shift it: shadows lean towards violet, lights towards warm yellow, and
//! colour is strongest in the middle tones. Built in OKLCh so steps look even.

/// Hue (OKLCh degrees) and peak chroma of each ramp.
const RAMPS: [(f32, f32); 12] = [
    (138.0, 0.11), // grass
    (118.0, 0.09), // dry grass, olive
    (88.0, 0.08),  // straw, thatch
    (62.0, 0.06),  // wood, earth
    (34.0, 0.12),  // madder red, clay
    (55.0, 0.07),  // skin
    (98.0, 0.12),  // weld yellow, gold
    (48.0, 0.15),  // fire, embers
    (248.0, 0.08), // sky, woad blue
    (212.0, 0.06), // water
    (300.0, 0.06), // lavender, shadow
    (275.0, 0.02), // stone, cool grey
];
const STEPS: usize = 7;

/// Each colour as OKLab in xyz and its 0xRRGGBB value in w.
pub fn palette() -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    for &(hue, chroma) in &RAMPS {
        for k in 0..STEPS {
            let t = k as f32 / (STEPS - 1) as f32;
            let l = 0.2 + 0.74 * t;
            // Darks turn towards violet, lights towards warm yellow.
            let h = if t < 0.5 {
                turn(hue, 285.0, 0.35 * (1.0 - 2.0 * t))
            } else {
                turn(hue, 95.0, 0.3 * (2.0 * t - 1.0))
            };
            let c = chroma * (0.55 + 0.45 * (std::f32::consts::PI * t).sin());
            out.push(colour(l, c, h));
        }
    }
    out.push(colour(0.14, 0.03, 295.0));
    out.push(colour(0.97, 0.015, 95.0));
    out
}

/// Turn hue `from` a fraction `by` of the way to `to`, the short way round.
fn turn(from: f32, to: f32, by: f32) -> f32 {
    let d = (to - from + 540.0).rem_euclid(360.0) - 180.0;
    from + d * by
}

/// An OKLCh colour, its chroma reduced until it fits in sRGB.
fn colour(l: f32, c: f32, h: f32) -> [f32; 4] {
    let (s, co) = h.to_radians().sin_cos();
    let mut c = c;
    loop {
        let (a, b) = (c * co, c * s);
        let rgb = oklab_to_linear(l, a, b);
        if rgb.iter().all(|&v| (-0.001..=1.001).contains(&v)) || c < 0.002 {
            let hex = rgb.iter().fold(0u32, |acc, &v| {
                let e = if v <= 0.003_130_8 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                };
                (acc << 8) | (e.clamp(0.0, 1.0) * 255.0).round() as u32
            });
            return [l, a, b, hex as f32];
        }
        c *= 0.95;
    }
}

fn oklab_to_linear(l: f32, a: f32, b: f32) -> [f32; 3] {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
}
