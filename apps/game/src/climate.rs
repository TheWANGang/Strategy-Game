//! What climate a town lies in: the one of the world generator's regimes (`ClimateRegime`) that
//! the weather of its parcel is most like. The world's own regime is not in the format, and a
//! valley can be milder than the mountains beside it.

use crate::world::World;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Climate {
    #[default]
    Oceanic,
    Fjord,
    Continental,
    Boreal,
    Mediterranean,
    SemiArid,
    Subtropical,
    Subarctic,
}

impl Climate {
    /// With how warm the warmest and the coldest month are at sea level (°C), and the rain in a
    /// year (mm), as in worldgen's `ClimateRegime::spec`.
    const ALL: [(Self, [f64; 3]); 8] = [
        (Self::Oceanic, [15.5, 5.5, 1100.0]),
        (Self::Fjord, [13.0, 3.0, 2200.0]),
        (Self::Continental, [19.5, -2.5, 700.0]),
        (Self::Boreal, [17.0, -13.0, 550.0]),
        (Self::Mediterranean, [23.0, 8.0, 650.0]),
        (Self::SemiArid, [24.0, -2.0, 380.0]),
        (Self::Subtropical, [24.5, 12.5, 1500.0]),
        (Self::Subarctic, [8.0, -14.0, 420.0]),
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Oceanic => "Oceanic",
            Self::Fjord => "Fjord",
            Self::Continental => "Continental",
            Self::Boreal => "Boreal",
            Self::Mediterranean => "Mediterranean",
            Self::SemiArid => "Semi-arid",
            Self::Subtropical => "Subtropical",
            Self::Subarctic => "Subarctic",
        }
    }

    /// The one with the nearest weather: 5 °C count as much as half as much rain again.
    fn most_like(warm_c: f64, cold_c: f64, rain_mm: f64) -> Self {
        let away = |[warm, cold, rain]: &[f64; 3]| {
            let parts = [(warm - warm_c) / 5.0, (cold - cold_c) / 5.0, (rain / rain_mm.max(1.0)).ln() / 1.5_f64.ln()];
            parts.iter().map(|p| p * p).sum::<f64>()
        };
        let nearest = Self::ALL.iter().min_by(|a, b| away(&a.1).total_cmp(&away(&b.1)));
        nearest.map_or_else(Self::default, |c| c.0)
    }

    /// On average over a parcel's land.
    pub fn of_parcel(world: &World, parcel: u32) -> Self {
        let t = &world.terrain;
        let own = (0..t.parcel_id.len()).filter(|i| t.parcel_id[*i] == parcel && t.is_land(*i));
        let (sum, n) = own.fold(([0.0; 3], 0.0), |(sum, n), i| {
            let here = [t.warm_month_c[i], t.cold_month_c[i], t.precip_mm[i]];
            ([0, 1, 2].map(|k: usize| sum[k] + f64::from(here[k])), n + 1.0)
        });
        let [warm, cold, rain] = sum.map(|s| s / f64::max(n, 1.0));
        if n > 0.0 { Self::most_like(warm, cold, rain) } else { Self::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worldgen::types::ClimateRegime;

    #[test]
    fn each_of_the_generators_climates_is_known_by_its_weather() {
        for regime in ClimateRegime::ALL {
            let s = regime.spec();
            let (warm, cold) = (f64::from(s.mean_c + s.range_c / 2.0), f64::from(s.mean_c - s.range_c / 2.0));
            let is = Climate::most_like(warm, cold, f64::from(s.precip_mm));
            assert!(regime.as_str().starts_with(&is.name().to_lowercase()), "{regime:?} is {is:?}");
            let row = Climate::ALL.iter().find(|c| c.0 == is).expect("it is one of them").1;
            assert_eq!(row.map(|v| v as f32), [warm as f32, cold as f32, s.precip_mm], "{regime:?}");
        }
    }
}
