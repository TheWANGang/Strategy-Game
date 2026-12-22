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
        ("cloudy", Self { cloud: 0.45, wind: 8.0, ..Self::CLEAR }),
        ("overcast", Self { cloud: 0.8, wind: 9.0, ..Self::CLEAR }),
        ("rain", Self { cloud: 0.9, rain: 0.55, wet: 0.7, wind: 8.0, ..Self::CLEAR }),
        ("storm", Self { cloud: 1.0, rain: 1.0, lightning: 1.0, wet: 1.0, wind: 16.0, ..Self::CLEAR }),
        ("snow", Self { cloud: 0.85, snow: 0.8, snow_cover: 0.8, wind: 5.0, ..Self::CLEAR }),
    ];

    pub fn preset(name: &str) -> Option<Self> {
        Self::PRESETS.iter().find(|(n, _)| *n == name).map(|(_, w)| *w)
    }

    /// From VIEWER_WEATHER (a preset's name), else clear.
    pub fn from_env() -> Self {
        std::env::var("VIEWER_WEATHER").ok().and_then(|n| Self::preset(&n)).unwrap_or(Self::CLEAR)
    }

    /// `Frame.weather` and `Frame.weather_ground` (frame.wgsl).
    pub(super) fn uniform(&self) -> [[f32; 4]; 2] {
        [[self.cloud, self.rain, self.snow, self.lightning], [self.wet, self.snow_cover, self.wind, 0.0]]
    }
}

impl Default for Weather {
    fn default() -> Self {
        Self::CLEAR
    }
}
