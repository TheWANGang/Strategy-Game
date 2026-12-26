//! The time of year the world shows (cover.wgsl `season`; art/weather.wgsl decides how snow looks).
//!
//! It goes by thirds of a season, so a year is twelve looks: a new one draws the trees and the
//! ground again, and in between a still view costs nothing.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Season {
    /// 0 summer, 1 autumn, 2 winter, 3 spring.
    pub of: i32,
    /// How far into it: 0 early, 1 the middle, 2 late.
    pub third: i32,
}

/// View dumps from before the thirds show the middle of their season.
pub(super) const fn middle() -> i32 {
    1
}

/// Warmer than any frost: no snow lies.
const NO_FROST: f32 = 99.0;

impl Season {
    /// What a world shows that no game gives a calendar.
    pub const SUMMER: Self = Self { of: 0, third: 1 };

    /// The third of a season `day` falls in, counted from 0. A year begins with spring.
    pub fn of_day(day: u64, season_days: u64) -> Self {
        let thirds = day * 3 / season_days.max(1) % 12;
        Self { of: (thirds as i32 / 3 + 3) % 4, third: thirds as i32 % 3 }
    }

    /// From TREE_SEASON (`winter`, or `early winter`, `late winter`), else summer.
    pub fn from_env() -> Self {
        std::env::var("TREE_SEASON").ok().and_then(|s| Self::named(&s)).unwrap_or(Self::SUMMER)
    }

    fn named(name: &str) -> Option<Self> {
        let (third, name) = match name.split_once(' ') {
            Some(("early", n)) => (0, n),
            Some(("late", n)) => (2, n),
            _ => (1, name),
        };
        let of = ["summer", "autumn", "winter", "spring"].iter().position(|n| *n == name)?;
        Some(Self { of: of as i32, third })
    }

    /// How much warmer it is than in the coldest month (°C), while snow can lie.
    fn above_coldest_c(self) -> f32 {
        match (self.of, self.third) {
            (1, 2) => 6.0,
            (2, 0) => 2.0,
            (2, 1) => 0.0,
            (2, _) => 1.0,
            (3, 0) => 5.0,
            _ => NO_FROST,
        }
    }

    /// `Frame.origin.w`, and `Frame.screen.zw` (frame.wgsl).
    pub(super) fn uniform(self) -> (f32, [f32; 2]) {
        (self.of as f32, [self.third as f32, self.above_coldest_c()])
    }

    /// For the keys of what is kept until it changes.
    pub(super) fn key(self) -> f32 {
        (self.of * 3 + self.third) as f32
    }
}

/// A cell's coldest month as the shaders read it (art/weather.wgsl `cold_c`): quarters of a
/// degree from -32 °C.
pub(super) fn cold_byte(cold_c: f32) -> u8 {
    ((cold_c + 32.0) * 4.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_year_goes_through_every_third_of_every_season() {
        let year: Vec<Season> = (0..48).map(|d| Season::of_day(d, 12)).collect();
        assert_eq!(year[0], Season { of: 3, third: 0 }, "a game begins in early spring");
        assert_eq!(year[12 + 5], Season { of: 0, third: 1 }, "high summer");
        assert_eq!(year[47], Season { of: 2, third: 2 }, "a year ends in late winter");
        let mut looks = year.clone();
        looks.dedup();
        assert_eq!(looks.len(), 12, "each look holds until the next");
        assert_eq!(Season::of_day(48, 12), year[0], "and the next year is as the last");
    }

    #[test]
    fn snow_can_lie_only_round_the_winter() {
        let lies = |d| Season::of_day(d, 12).above_coldest_c() < NO_FROST;
        let days: Vec<u64> = (0..48).filter(|d| lies(*d)).collect();
        assert_eq!(days, (0..4).chain(32..48).collect::<Vec<_>>());
    }

    #[test]
    fn seasons_go_by_name() {
        assert_eq!(Season::named("winter"), Some(Season { of: 2, third: 1 }));
        assert_eq!(Season::named("late autumn"), Some(Season { of: 1, third: 2 }));
        assert_eq!(Season::named("monsoon"), None);
    }

    #[test]
    fn the_shader_reads_the_cold_as_it_is_written() {
        assert!(super::super::shaders::LIGHT.contains("return f32(byte) * 0.25 - 32.0;"));
        for c in [-32.0, -4.5, 0.0, 5.5, 30.0_f32] {
            assert_eq!(f32::from(cold_byte(c)) * 0.25 - 32.0, c);
        }
    }
}
