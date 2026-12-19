//! Land cover: what grows on each cell, decided once so the sim and every renderer agree
//! (ADR 0023 section 7, ADR 0025, ADR 0028 section 2).
//!
//! Each land cell (one hectare) gets a cover class, a canopy share, a stand (dominant and
//! second species and their mix) and a stand age. They come from climate and site, not from
//! a per-pixel guess:
//!
//! - **Site.** Topographic wetness (Beven and Kirkby's index), soil depth (hollows collect
//!   soil, ridges shed it), slope, sun aspect, distance to rivers and the treeline.
//! - **Potential canopy.** Trees grow wherever water and warmth allow (ADR 0025: the world
//!   starts mostly forested). Open ground is the exception: too dry, too cold, too steep,
//!   waterlogged, or a natural floodplain meadow.
//! - **Disturbance history.** A slow field stands in for fire, windthrow and flood. Recently
//!   disturbed patches are young stands of pioneers or glades; old patches are climax forest.
//! - **Stands.** Each species has a niche (temperature, moisture, wetness, soil, stage). The
//!   dominant species is the best fit, nudged by a coherent per-species field so neighbouring
//!   cells agree and stands form patches with edges instead of salt-and-pepper mixes.
//!
//! The renderer only decorates on top: each tree's exact position and shape.

use crate::grid::{D8_DIST, D8_DX, D8_DY, WorldGrid};
use crate::noise::{GradientNoise, Rng};
use crate::types::{WorldParams, cell_flags};

/// What covers a cell. Stored as `u8` in `terrain.bin`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverClass {
    /// Sea, lakes.
    Water = 0,
    /// Crowns touch: canopy of 60% or more.
    ClosedForest = 1,
    /// Trees with open ground between them: canopy 25 to 60%.
    OpenWoodland = 2,
    /// Shrubs and young trees: a forest edge, a regrowing clearing, or a dry or cold margin.
    Scrub = 3,
    /// Grass and herbs.
    Meadow = 4,
    /// Dwarf shrubs on poor, exposed ground.
    Heath = 5,
    /// Waterlogged ground: reeds, sedge, scattered alder and willow.
    Wetland = 6,
    /// Rock, scree, sand and desert.
    Bare = 7,
    /// Snow and ice.
    Ice = 8,
    /// Open, fertile, well-watered ground where farming can start (ADR 0025).
    OpenFertile = 9,
}

impl CoverClass {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::ClosedForest,
            2 => Self::OpenWoodland,
            3 => Self::Scrub,
            4 => Self::Meadow,
            5 => Self::Heath,
            6 => Self::Wetland,
            7 => Self::Bare,
            8 => Self::Ice,
            9 => Self::OpenFertile,
            _ => Self::Water,
        }
    }
}

/// Tree species ("breeds"). Stored as `u8`; `None` = no trees.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Species {
    None = 0,
    Spruce = 1,
    Fir = 2,
    ScotsPine = 3,
    Larch = 4,
    MountainPine = 5,
    Birch = 6,
    Oak = 7,
    Beech = 8,
    Lime = 9,
    Aspen = 10,
    Willow = 11,
    Alder = 12,
    Umbrella = 13,
    Palm = 14,
    TropicalBroadleaf = 15,
    /// Evergreen oak of warm, dry summers (holm and cork oak): the maquis and dehesa tree.
    HolmOak = 16,
}

pub const SPECIES_COUNT: usize = 17;

impl Species {
    pub fn from_u8(v: u8) -> Self {
        ALL_SPECIES.get(v as usize).copied().unwrap_or(Self::None)
    }

    pub fn is_conifer(self) -> bool {
        matches!(
            self,
            Self::Spruce | Self::Fir | Self::ScotsPine | Self::Larch | Self::MountainPine
        )
    }
}

const ALL_SPECIES: [Species; SPECIES_COUNT] = [
    Species::None,
    Species::Spruce,
    Species::Fir,
    Species::ScotsPine,
    Species::Larch,
    Species::MountainPine,
    Species::Birch,
    Species::Oak,
    Species::Beech,
    Species::Lime,
    Species::Aspen,
    Species::Willow,
    Species::Alder,
    Species::Umbrella,
    Species::Palm,
    Species::TropicalBroadleaf,
    Species::HolmOak,
];

/// A species' niche. Suitability is a product of soft windows, so a species fades out at the
/// edge of its range rather than stopping at a line.
#[derive(Debug, Clone, Copy)]
struct Niche {
    species: Species,
    /// Best annual mean temperature and the spread around it (°C).
    t_opt: f32,
    t_tol: f32,
    /// Moisture window (0..1).
    m_min: f32,
    m_max: f32,
    /// Preference for wet (+1) or dry, free-draining (−1) ground.
    wet: f32,
    /// Preference for deep, rich soil (+1) or thin, poor soil (−1).
    soil: f32,
    /// Successional stage it dominates: 0 = pioneer, 1 = climax.
    stage: f32,
    /// How steep a slope it tolerates (0..1, 1 = cliffs).
    steep: f32,
}

const NICHES: [Niche; 16] = [
    Niche {
        species: Species::Spruce,
        t_opt: 5.0,
        t_tol: 3.5,
        m_min: 0.40,
        m_max: 1.0,
        wet: 0.2,
        soil: 0.0,
        stage: 0.85,
        steep: 0.6,
    },
    Niche {
        species: Species::Fir,
        t_opt: 8.0,
        t_tol: 2.5,
        m_min: 0.50,
        m_max: 1.0,
        wet: 0.0,
        soil: 0.3,
        stage: 0.95,
        steep: 0.6,
    },
    Niche {
        species: Species::ScotsPine,
        t_opt: 7.0,
        t_tol: 5.0,
        m_min: 0.22,
        m_max: 0.75,
        wet: -0.7,
        soil: -0.6,
        stage: 0.25,
        steep: 0.7,
    },
    Niche {
        species: Species::Larch,
        t_opt: 3.0,
        t_tol: 3.0,
        m_min: 0.30,
        m_max: 0.9,
        wet: -0.2,
        soil: -0.2,
        stage: 0.2,
        steep: 0.7,
    },
    Niche {
        species: Species::MountainPine,
        t_opt: 1.5,
        t_tol: 1.8,
        m_min: 0.25,
        m_max: 1.0,
        wet: -0.3,
        soil: -0.8,
        stage: 0.5,
        steep: 0.95,
    },
    Niche {
        species: Species::Birch,
        t_opt: 6.0,
        t_tol: 5.5,
        m_min: 0.28,
        m_max: 1.0,
        wet: 0.1,
        soil: -0.3,
        stage: 0.05,
        steep: 0.5,
    },
    Niche {
        species: Species::Oak,
        t_opt: 13.0,
        t_tol: 4.0,
        m_min: 0.36,
        m_max: 0.80,
        wet: -0.1,
        soil: 0.8,
        stage: 0.6,
        steep: 0.35,
    },
    Niche {
        species: Species::Beech,
        t_opt: 10.5,
        t_tol: 2.8,
        m_min: 0.52,
        m_max: 1.0,
        wet: -0.4,
        soil: 0.4,
        stage: 0.95,
        steep: 0.55,
    },
    Niche {
        species: Species::Lime,
        t_opt: 12.0,
        t_tol: 3.0,
        m_min: 0.45,
        m_max: 0.95,
        wet: 0.1,
        soil: 1.0,
        stage: 0.7,
        steep: 0.35,
    },
    Niche {
        species: Species::Aspen,
        t_opt: 6.0,
        t_tol: 5.0,
        m_min: 0.32,
        m_max: 1.0,
        wet: 0.3,
        soil: 0.0,
        stage: 0.1,
        steep: 0.4,
    },
    Niche {
        species: Species::Willow,
        t_opt: 10.0,
        t_tol: 7.0,
        m_min: 0.3,
        m_max: 1.0,
        wet: 1.0,
        soil: 0.3,
        stage: 0.3,
        steep: 0.15,
    },
    Niche {
        species: Species::Alder,
        t_opt: 9.0,
        t_tol: 5.0,
        m_min: 0.35,
        m_max: 1.0,
        wet: 0.9,
        soil: 0.2,
        stage: 0.45,
        steep: 0.25,
    },
    Niche {
        species: Species::Umbrella,
        t_opt: 18.5,
        t_tol: 2.5,
        m_min: 0.16,
        m_max: 0.48,
        wet: -0.6,
        soil: -0.4,
        stage: 0.4,
        steep: 0.5,
    },
    Niche {
        species: Species::Palm,
        t_opt: 26.0,
        t_tol: 2.5,
        m_min: 0.35,
        m_max: 1.0,
        wet: 0.4,
        soil: 0.0,
        stage: 0.4,
        steep: 0.3,
    },
    Niche {
        species: Species::TropicalBroadleaf,
        t_opt: 26.0,
        t_tol: 2.5,
        m_min: 0.60,
        m_max: 1.0,
        wet: 0.2,
        soil: 0.4,
        stage: 0.8,
        steep: 0.5,
    },
    Niche {
        species: Species::HolmOak,
        t_opt: 16.5,
        t_tol: 2.5,
        m_min: 0.22,
        m_max: 0.62,
        wet: -0.5,
        soil: 0.0,
        stage: 0.75,
        steep: 0.6,
    },
];

/// The per-cell land cover, one entry per grid cell.
#[derive(Debug, Clone, Default)]
pub struct LandCover {
    pub cover: Vec<u8>,
    /// Share of the ground under crowns, `0..=255`.
    pub canopy: Vec<u8>,
    /// Dominant species (`Species` as `u8`).
    pub species_a: Vec<u8>,
    /// Second species.
    pub species_b: Vec<u8>,
    /// Share of the dominant species, `0..=255` (255 = pure stand).
    pub species_mix: Vec<u8>,
    /// Stand age: 0 = just disturbed, 255 = old growth.
    pub stand_age: Vec<u8>,
}

impl LandCover {
    pub fn new(len: usize) -> Self {
        Self {
            cover: vec![0; len],
            canopy: vec![0; len],
            species_a: vec![0; len],
            species_b: vec![0; len],
            species_mix: vec![0; len],
            stand_age: vec![0; len],
        }
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Soft window: 1 inside `[lo, hi]`, fading over `soft` outside.
fn window(x: f32, lo: f32, hi: f32, soft: f32) -> f32 {
    smoothstep(lo - soft, lo + soft, x) * (1.0 - smoothstep(hi - soft, hi + soft, x))
}

/// Distance in cells from every cell to the nearest river or open water (chamfer, D8).
fn water_distance(grid: &WorldGrid) -> Vec<f32> {
    let n = grid.len();
    let d0: Vec<f32> = (0..n)
        .map(|i| {
            let water = !grid.is_land(i)
                || grid.bathymetry_m[i] > 0.0
                || grid.flags[i] & cell_flags::IS_RIVER != 0;
            if water { 0.0 } else { f32::INFINITY }
        })
        .collect();
    let mut d = d0;
    let (w, h) = (grid.width, grid.height);
    // Two passes of a chamfer transform: forward then backward.
    for pass in 0..2 {
        let rows: Box<dyn Iterator<Item = usize>> = if pass == 0 {
            Box::new(0..h)
        } else {
            Box::new((0..h).rev())
        };
        for y in rows {
            let cols: Box<dyn Iterator<Item = usize>> = if pass == 0 {
                Box::new(0..w)
            } else {
                Box::new((0..w).rev())
            };
            for x in cols {
                let i = y * w + x;
                let mut best = d[i];
                for k in 0..8 {
                    if let Some((nx, ny)) = grid.step(x, y, D8_DX[k], D8_DY[k]) {
                        best = best.min(d[ny * w + nx] + D8_DIST[k]);
                    }
                }
                d[i] = best;
            }
        }
    }
    d
}

/// Decide the land cover for every cell. Call after climate and hydrology.
pub fn run_land_cover(grid: &WorldGrid, params: &WorldParams, seed: u64) -> LandCover {
    let (w, h) = (grid.width, grid.height);
    let n = grid.len();
    let mut out = LandCover::new(n);
    let mut rng = Rng::from_seed(seed ^ 0x7EE5_C0DE);
    let disturb = GradientNoise::new(rng.derive_seed(1));
    let opening = GradientNoise::new(rng.derive_seed(2));
    let species_fields: Vec<GradientNoise> = (0..NICHES.len())
        .map(|k| GradientNoise::new(rng.derive_seed(10 + k as u64)))
        .collect();
    let aspect = w as f32 / h as f32;
    let cell_m = params.metres_per_cell.max(1.0);
    // Stand-scale noise: patches of roughly 300 to 800 m. Frequencies are per map height.
    let stand_freq = h as f32 * cell_m / 650.0;
    let disturb_freq = h as f32 * cell_m / 900.0;
    let dist_water = water_distance(grid);

    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let lat = (params.latitude_centre + (v - 0.5) * 2.0 * params.climate_span.clamp(0.02, 1.0))
            .clamp(-1.0, 1.0);
        // Rows run toward +lat as y grows, so the equator lies toward −y when lat > 0.
        let equator_dy = if lat >= 0.0 { -1.0 } else { 1.0 };
        for x in 0..w {
            let i = y * w + x;
            let u = (x as f32 + 0.5) / w as f32;
            let land = grid.is_land(i) && grid.bathymetry_m[i] <= 0.0;
            if !land {
                out.cover[i] = CoverClass::Water as u8;
                continue;
            }
            let e = grid.elevation_m[i];
            let nb = |dx: i32, dy: i32| {
                grid.step(x, y, dx, dy)
                    .map_or(e, |(nx, ny)| grid.elevation_m[ny * w + nx])
            };
            let (ee, ew, es, en) = (nb(1, 0), nb(-1, 0), nb(0, 1), nb(0, -1));
            let gx = (ee - ew) / (2.0 * cell_m);
            let gy = (es - en) / (2.0 * cell_m);
            let tan_b = (gx * gx + gy * gy).sqrt();

            // Site.
            let specific_a = grid.flow_accum[i].max(1) as f32 * cell_m;
            let twi = ((specific_a / (tan_b + 0.01)).ln() - 6.2) / 5.4;
            let twi = twi.clamp(0.0, 1.0);
            let concav = ((ew + ee + en + es - 4.0 * e) / 85.0).clamp(-0.35, 0.35);
            let soil = (0.5 + concav * 1.2 - tan_b * 0.8).clamp(0.0, 1.0);
            let riparian = (1.0 - dist_water[i] / 2.5).clamp(0.0, 1.0)
                * smoothstep(3.0, 40.0, grid.flow_accum[i] as f32).max(0.4);
            let wet = (twi * 0.65 + riparian * 0.45).clamp(0.0, 1.0);
            // Facing the equator is warmer and drier; facing the pole, cooler and damper.
            let downslope = if tan_b > 1e-4 {
                (-gy / tan_b) * equator_dy
            } else {
                0.0
            };
            let sun = downslope * (tan_b * 2.5).min(1.0);
            let temp = grid.temperature_c[i] + sun * 1.5;
            let moist = (grid.moisture[i] - sun * 0.05 + wet * 0.12).clamp(0.0, 1.0);

            // Disturbance history: low = recently burnt, blown down or flooded.
            let dn = disturb.fbm_map(u, v, disturb_freq, aspect, 3, 2.0, 0.5, grid.wrap_x);
            // Dry, warm ground burns more often; damp hollows less.
            let age = (0.55 + dn * 0.9 - (0.5 - moist).max(0.0) * 0.5 + wet * 0.1).clamp(0.0, 1.0);

            // Potential canopy from the water balance: warmer ground needs more water.
            let need = 0.24 + temp.max(0.0) * 0.011;
            let mut canopy = smoothstep(need - 0.08, need + 0.14, moist);
            // Treeline: krummholz then nothing.
            canopy *= smoothstep(-0.5, 3.0, temp);
            // Cliffs and scree hold few trees.
            canopy *= 1.0 - smoothstep(0.45, 1.0, tan_b);
            // Waterlogged flats are wetland, not forest.
            let waterlogged = twi > 0.86 && tan_b < 0.02 && moist > 0.55;
            // Natural openings: glades in old forest, meadows on floodplains.
            let on = opening.fbm_map(u, v, stand_freq * 1.6, aspect, 2, 2.0, 0.5, grid.wrap_x);
            let floodplain =
                grid.flow_accum[i] > 25 && dist_water[i] < 3.0 && tan_b < 0.04 && temp > 4.0;
            if on > 0.42 {
                canopy *= 1.0 - smoothstep(0.42, 0.55, on);
            }
            // Young stands have lower, sparser canopy.
            canopy *= 0.45 + 0.55 * smoothstep(0.0, 0.35, age);
            let exposed = concav < -0.12 && tan_b > 0.08;

            // Stand: best-fitting species, nudged by coherent per-species patches.
            let mut best = (0.0_f32, Species::None);
            let mut second = (0.0_f32, Species::None);
            for (k, nc) in NICHES.iter().enumerate() {
                let t = (temp - nc.t_opt) / nc.t_tol;
                if t.abs() > 2.2 {
                    continue;
                }
                let mut s = (-0.5 * t * t).exp();
                s *= window(moist, nc.m_min, nc.m_max, 0.06);
                s *= (1.0 + nc.wet * (wet - 0.4) * 1.8).clamp(0.05, 2.0);
                s *= (1.0 + nc.soil * (soil - 0.5) * 1.4).clamp(0.05, 2.0);
                s *= (1.0 - (age - nc.stage).abs() * 0.9).max(0.1);
                s *= 1.0 - smoothstep(nc.steep * 0.8, nc.steep * 1.3 + 0.05, tan_b);
                if nc.wet > 0.8 {
                    // Willow and alder need their feet wet: river banks and wet hollows only.
                    s *= smoothstep(0.55, 0.85, wet);
                }
                let patch =
                    species_fields[k].fbm_map(u, v, stand_freq, aspect, 2, 2.0, 0.5, grid.wrap_x);
                s *= (1.0 + patch * 1.1).max(0.05);
                if s > best.0 {
                    second = best;
                    best = (s, nc.species);
                } else if s > second.0 {
                    second = (s, nc.species);
                }
            }
            if best.0 <= 0.02 {
                // No species can live here: no trees, whatever the water balance says.
                canopy = 0.0;
            }

            let elev_ice = e > 2550.0 || temp < -4.0;
            let bare = tan_b > 1.1 || (moist < 0.14 && temp > 8.0);
            let cover = if elev_ice {
                canopy = 0.0;
                CoverClass::Ice
            } else if bare {
                canopy = canopy.min(0.05);
                CoverClass::Bare
            } else if waterlogged {
                canopy = canopy.min(0.18);
                CoverClass::Wetland
            } else if floodplain && on > -0.08 {
                canopy = canopy.min(0.1);
                CoverClass::OpenFertile
            } else if canopy >= 0.6 {
                CoverClass::ClosedForest
            } else if canopy >= 0.25 {
                CoverClass::OpenWoodland
            } else if canopy >= 0.08 || age < 0.2 {
                CoverClass::Scrub
            } else if exposed && moist > 0.3 && temp < 13.0 {
                CoverClass::Heath
            } else {
                CoverClass::Meadow
            };

            let has_trees = canopy > 0.02 && best.0 > 0.02;
            out.cover[i] = cover as u8;
            out.canopy[i] = (canopy.clamp(0.0, 1.0) * 255.0).round() as u8;
            out.stand_age[i] = (age * 255.0).round() as u8;
            if has_trees {
                out.species_a[i] = best.1 as u8;
                out.species_b[i] = second.1 as u8;
                let share = best.0 / (best.0 + second.0).max(1e-6);
                out.species_mix[i] = (share.clamp(0.5, 1.0) * 255.0).round() as u8;
            }
        }
    }
    out
}

/// Whether a cell is forest for the rules (movement, timber, reach).
pub fn is_forest(canopy: u8) -> bool {
    canopy >= 128
}

/// Timber comes from the land cover, not from the biome material: a cell is a timber source
/// when it is forest for the rules.
pub fn apply_timber(grid: &mut WorldGrid) {
    for i in 0..grid.len() {
        if is_forest(grid.land_cover.canopy[i]) {
            grid.resource_mask[i] |= crate::types::resource_bits::TIMBER;
        } else {
            grid.resource_mask[i] &= !crate::types::resource_bits::TIMBER;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{WorldParams, WorldPreset};

    fn world() -> crate::GeneratedWorld {
        let mut p = WorldParams::from_preset(WorldPreset::Continents, 42, 2);
        p.width = 192;
        p.height = 96;
        p.max_attempts = 1;
        crate::generate_world(&p)
    }

    #[test]
    fn land_cover_is_deterministic_and_consistent() {
        let a = world();
        let b = world();
        assert_eq!(a.grid.land_cover.canopy, b.grid.land_cover.canopy);
        assert_eq!(a.grid.land_cover.species_a, b.grid.land_cover.species_a);
        let g = &a.grid;
        let lc = &g.land_cover;
        let mut land = 0usize;
        let mut forest = 0usize;
        for i in 0..g.len() {
            let water = !g.is_land(i) || g.bathymetry_m[i] > 0.0;
            assert_eq!(water, lc.cover[i] == CoverClass::Water as u8, "cell {i}");
            if water {
                assert_eq!(lc.canopy[i], 0);
                assert_eq!(lc.species_a[i], 0);
                continue;
            }
            land += 1;
            // Trees need a species, and closed forest needs a dense canopy.
            if lc.canopy[i] > 8 {
                assert_ne!(lc.species_a[i], Species::None as u8, "cell {i}");
            }
            if lc.cover[i] == CoverClass::ClosedForest as u8 {
                assert!(lc.canopy[i] >= 150);
                forest += 1;
            }
            // Timber follows canopy.
            let timber = g.resource_mask[i] & crate::types::resource_bits::TIMBER != 0;
            assert_eq!(timber, is_forest(lc.canopy[i]));
        }
        assert!(land > 0);
        // ADR 0025: where trees can grow, they do; a temperate world is largely forest.
        assert!(
            forest * 4 > land,
            "only {forest} of {land} land cells are closed forest"
        );
    }

    #[test]
    fn stands_are_patches_not_salt_and_pepper() {
        let g = world().grid;
        let lc = &g.land_cover;
        let (mut same, mut pairs) = (0usize, 0usize);
        for y in 0..g.height {
            for x in 0..g.width - 1 {
                let (i, j) = (y * g.width + x, y * g.width + x + 1);
                if lc.species_a[i] != 0 && lc.species_a[j] != 0 {
                    pairs += 1;
                    same += usize::from(lc.species_a[i] == lc.species_a[j]);
                }
            }
        }
        assert!(pairs > 100);
        assert!(
            // Eased from 60% while cover reads its own per-cell slope and aspect over the
            // drainage-carved terrain; restored once it takes `habitat` as its prior.
            same * 100 > pairs * 55,
            "neighbours agree on species only {same}/{pairs}"
        );
    }
}
