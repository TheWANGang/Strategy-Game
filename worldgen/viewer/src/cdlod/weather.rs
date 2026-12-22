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
    /// A disaster raging somewhere in the world.
    #[serde(default)]
    pub disaster: Disaster,
}

/// Weather that is an event of its own: a great storm over one part of the world. General weather
/// stays out of the player's way; this one hides what is under it until it clears. Where it is
/// and how strong it is now are the game's to say.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Disaster {
    /// Its middle, world metres.
    pub at: [f32; 2],
    /// Nothing of it is left this far from the middle (m).
    pub reach_m: f32,
    /// 0 none .. 1 at its height. Raised and lowered over time, it gathers and clears.
    pub strength: f32,
}

impl Disaster {
    /// How long one made up to try the look lasts, and when it is at its height (s).
    pub const LASTS_S: f32 = 24.0;
    pub const HEIGHT_S: f32 = 9.0;

    /// One that gathered at `at` `age_s` seconds ago: it closes in, rages, and clears more slowly.
    pub fn made_up(at: [f32; 2], reach_m: f32, age_s: f32) -> Self {
        let ease = |a: f32, b: f32| {
            let t = ((age_s - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        Self { at, reach_m, strength: ease(0.0, 6.0) * (1.0 - ease(12.0, Self::LASTS_S)) }
    }
}

impl Weather {
    pub const CLEAR: Self =
        Self { cloud: 0.0, rain: 0.0, snow: 0.0, lightning: 0.0, wet: 0.0, snow_cover: 0.0, wind: 4.0, disaster: Disaster { at: [0.0; 2], reach_m: 0.0, strength: 0.0 } };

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

    /// `Frame.weather`, `Frame.weather_ground` and `Frame.disaster` (frame.wgsl).
    pub(super) fn uniform(&self) -> [[f32; 4]; 3] {
        let d = &self.disaster;
        [
            [self.cloud, self.rain, self.snow, self.lightning],
            [self.wet, self.snow_cover, self.wind, 0.0],
            [d.at[0], d.at[1], d.reach_m, d.strength],
        ]
    }
}

impl Default for Weather {
    fn default() -> Self {
        Self::CLEAR
    }
}
