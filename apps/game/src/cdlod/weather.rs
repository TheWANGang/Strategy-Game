//! The weather the shaders draw (art/weather.wgsl decides how it looks).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Weather {
    /// Share of the sky under cloud, 0..1.
    pub cloud: f32,
    /// Falling rain and snow, 0..1.
    pub rain: f32,
    pub snow: f32,
    /// Lightning strength, 0..1.
    pub lightning: f32,
    /// How wet the ground is, and how much settled snow lies on it, 0..1.
    pub wet: f32,
    pub snow_cover: f32,
    /// Wind near the ground, m/s.
    pub wind: f32,
}

impl Weather {
    pub const CLEAR: Self =
        Self { cloud: 0.0, rain: 0.0, snow: 0.0, lightning: 0.0, wet: 0.0, snow_cover: 0.0, wind: 4.0 };

    pub const PRESETS: [(&'static str, Self); 6] = [
        ("clear", Self::CLEAR),
        ("cloudy", Self { cloud: 0.36, wind: 8.0, ..Self::CLEAR }),
        ("overcast", Self { cloud: 0.5, wind: 9.0, ..Self::CLEAR }),
        ("rain", Self { cloud: 0.45, rain: 0.6, wet: 0.7, wind: 8.0, ..Self::CLEAR }),
        ("storm", Self { cloud: 0.5, rain: 1.0, lightning: 1.0, wet: 1.0, wind: 16.0, ..Self::CLEAR }),
        ("snow", Self { cloud: 0.4, snow: 0.8, snow_cover: 0.8, wind: 5.0, ..Self::CLEAR }),
    ];

    pub fn preset(name: &str) -> Option<Self> {
        Self::PRESETS.iter().find(|(n, _)| *n == name).map(|(_, w)| *w)
    }

    /// From VIEWER_WEATHER (a preset's name), else clear.
    pub fn from_env() -> Self {
        std::env::var("VIEWER_WEATHER").ok().and_then(|n| Self::preset(&n)).unwrap_or(Self::CLEAR)
    }

    /// Whether anything of it hangs in the air of a view this wide (half width, m).
    pub(super) fn in_view(&self, half_width_m: f32) -> bool {
        half_width_m > SKY_GONE_M && [self.cloud, self.rain, self.snow, self.lightning].iter().any(|&x| x > 0.0)
    }

    /// `Frame.weather` and `Frame.weather_ground` (frame.wgsl).
    pub(super) fn uniform(&self) -> [[f32; 4]; 2] {
        [[self.cloud, self.rain, self.snow, self.lightning], [self.wet, self.snow_cover, self.wind, 0.0]]
    }
}

/// Keep in step with `SKY_GONE_M` in art/weather.wgsl.
const SKY_GONE_M: f32 = 480.0;

#[cfg(test)]
#[test]
fn the_sky_parts_where_the_shader_has_it() {
    assert!(super::shaders::LIGHT.contains(&format!("const SKY_GONE_M: f32 = {SKY_GONE_M:.1};")));
}

impl Default for Weather {
    fn default() -> Self {
        Self::CLEAR
    }
}
