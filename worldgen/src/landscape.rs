//! Landscape: landforms, surface deposits, soils and natural habitats.
//!
//! Climate sets what *can* grow in a region; within it, the habitat at a place is
//! decided by the site: its landform, the rock and what lies on it, how deep and
//! how acid the soil is, how wet it stays, whether it floods, how exposed or sheltered
//! it is, and how warm its growing season is. This is how ecologists map vegetation
//! (site types, ecological land classification) and it is what gives a real 50 km
//! landscape its patchwork: beech on the chalk scarp, oak on the clay vale, alder along
//! the river, heather on the sandstone edge, bog in the wet hollow.
//!
//! The habitat stored here is the **potential natural habitat**: what the site would
//! carry left alone. The land-cover pass (`cover.rs`) decides what actually stands
//! there after disturbance and stand age, and people change it further in play.

use crate::climate::blur;
use crate::geology::{Rock, Texture};
use crate::grid::{D8_DX, D8_DY, WorldGrid};
use crate::landforms::CHANNEL_CELLS;
use crate::noise::{GradientNoise, Rng};
use crate::types::{BiomeId, ClimateRegime, MaterialId, WorldParams, cell_flags};
use crate::fmath::DetMath;

/// Landform element of a cell (`u8`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landform {
    Water = 0,
    Plain = 1,
    Floodplain = 2,
    ValleyFloor = 3,
    Footslope = 4,
    Slope = 5,
    Shoulder = 6,
    Ridge = 7,
    Summit = 8,
    Plateau = 9,
    Scarp = 10,
    Gorge = 11,
    Hollow = 12,
    Shore = 13,
    SeaCliff = 14,
}

impl Landform {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Plain,
            2 => Self::Floodplain,
            3 => Self::ValleyFloor,
            4 => Self::Footslope,
            5 => Self::Slope,
            6 => Self::Shoulder,
            7 => Self::Ridge,
            8 => Self::Summit,
            9 => Self::Plateau,
            10 => Self::Scarp,
            11 => Self::Gorge,
            12 => Self::Hollow,
            13 => Self::Shore,
            14 => Self::SeaCliff,
            _ => Self::Water,
        }
    }

    pub fn debug_colour(self) -> [u8; 3] {
        match self {
            Self::Water => [60, 110, 170],
            Self::Plain => [200, 210, 150],
            Self::Floodplain => [120, 200, 190],
            Self::ValleyFloor => [150, 200, 120],
            Self::Footslope => [180, 170, 110],
            Self::Slope => [170, 150, 120],
            Self::Shoulder => [200, 160, 120],
            Self::Ridge => [210, 110, 80],
            Self::Summit => [240, 80, 60],
            Self::Plateau => [230, 200, 90],
            Self::Scarp => [90, 60, 60],
            Self::Gorge => [70, 50, 110],
            Self::Hollow => [80, 140, 90],
            Self::Shore => [240, 230, 180],
            Self::SeaCliff => [120, 80, 70],
        }
    }
}

/// What lies on the bedrock (`u8`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deposit {
    /// Soil formed in place on the rock (or bare rock).
    Bedrock = 0,
    Peat = 1,
    /// River silt and gravel.
    Alluvium = 2,
    /// Soil crept down to the foot of slopes.
    Colluvium = 3,
    /// Loose rock fallen from crags.
    Scree = 4,
    /// Glacial boulder clay and moraine.
    Till = 5,
    BeachSand = 6,
    DuneSand = 7,
    /// Estuarine and tidal mud.
    Mud = 8,
    /// Wind-blown silt.
    Loess = 9,
}

/// Potential natural habitat (`u8`). Grouped by kind; the numbers are stable.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Habitat {
    DeepSea = 0,
    ShallowSea = 1,
    Lake = 2,
    Tarn = 3,
    River = 4,
    SeaCliff = 5,
    RockyShore = 6,
    Beach = 7,
    Dunes = 8,
    SaltMarsh = 9,
    Mangrove = 10,
    Reedbed = 11,
    Fen = 12,
    Bog = 13,
    SwampWoodland = 14,
    RiparianWoodland = 15,
    MixedBroadleaf = 16,
    BeechWood = 17,
    OakBirchWood = 18,
    PineWood = 19,
    TemperateRainforest = 20,
    MontaneConifer = 21,
    SubalpineScrub = 22,
    Taiga = 23,
    Sclerophyll = 24,
    Maquis = 25,
    Garrigue = 26,
    DryWoodland = 27,
    SubtropicalForest = 28,
    CalcareousGrassland = 29,
    AcidGrassland = 30,
    Heathland = 31,
    Moorland = 32,
    Steppe = 33,
    SemiDesert = 34,
    SaltFlat = 35,
    Badlands = 36,
    AlpineMeadow = 37,
    AlpineHeath = 38,
    FellField = 39,
    Scree = 40,
    Cliff = 41,
    LimestonePavement = 42,
    Glacier = 43,
    Tundra = 44,
    SeaIce = 45,
}

impl Habitat {
    pub const COUNT: u8 = 46;

    pub fn from_u8(v: u8) -> Self {
        if v < Self::COUNT {
            // SAFETY-free conversion through a table keeps `unsafe` out of the crate.
            ALL_HABITATS[v as usize]
        } else {
            Self::DeepSea
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::DeepSea => "deep sea",
            Self::ShallowSea => "shallow sea",
            Self::Lake => "lake",
            Self::Tarn => "tarn",
            Self::River => "river",
            Self::SeaCliff => "sea cliff",
            Self::RockyShore => "rocky shore",
            Self::Beach => "beach",
            Self::Dunes => "dunes",
            Self::SaltMarsh => "salt marsh",
            Self::Mangrove => "mangrove",
            Self::Reedbed => "reedbed",
            Self::Fen => "fen",
            Self::Bog => "bog",
            Self::SwampWoodland => "swamp woodland (carr)",
            Self::RiparianWoodland => "riparian woodland",
            Self::MixedBroadleaf => "mixed broadleaf (oak-ash)",
            Self::BeechWood => "beech wood",
            Self::OakBirchWood => "oak-birch wood",
            Self::PineWood => "pine wood",
            Self::TemperateRainforest => "temperate rainforest",
            Self::MontaneConifer => "montane conifer",
            Self::SubalpineScrub => "subalpine scrub",
            Self::Taiga => "taiga",
            Self::Sclerophyll => "evergreen oak wood",
            Self::Maquis => "maquis",
            Self::Garrigue => "garrigue",
            Self::DryWoodland => "dry open woodland",
            Self::SubtropicalForest => "subtropical forest",
            Self::CalcareousGrassland => "limestone grassland",
            Self::AcidGrassland => "acid grassland",
            Self::Heathland => "heathland",
            Self::Moorland => "moorland",
            Self::Steppe => "steppe",
            Self::SemiDesert => "semi-desert",
            Self::SaltFlat => "salt flat",
            Self::Badlands => "badlands",
            Self::AlpineMeadow => "alpine meadow",
            Self::AlpineHeath => "alpine heath",
            Self::FellField => "fell field",
            Self::Scree => "scree",
            Self::Cliff => "cliff",
            Self::LimestonePavement => "limestone pavement",
            Self::Glacier => "glacier",
            Self::Tundra => "tundra",
            Self::SeaIce => "sea ice",
        }
    }

    /// True where the potential vegetation is woodland or forest.
    pub fn is_wooded(self) -> bool {
        matches!(
            self,
            Self::SwampWoodland
                | Self::RiparianWoodland
                | Self::MixedBroadleaf
                | Self::BeechWood
                | Self::OakBirchWood
                | Self::PineWood
                | Self::TemperateRainforest
                | Self::MontaneConifer
                | Self::Taiga
                | Self::Sclerophyll
                | Self::DryWoodland
                | Self::SubtropicalForest
                | Self::Mangrove
        )
    }

    /// Diagnostic colour for maps (not the game palette).
    pub fn debug_colour(self) -> [u8; 3] {
        match self {
            Self::DeepSea => [24, 44, 96],
            Self::ShallowSea => [52, 98, 160],
            Self::Lake => [60, 120, 190],
            Self::Tarn => [40, 90, 160],
            Self::River => [70, 140, 220],
            Self::SeaCliff => [110, 80, 70],
            Self::RockyShore => [140, 130, 120],
            Self::Beach => [240, 225, 170],
            Self::Dunes => [225, 205, 140],
            Self::SaltMarsh => [130, 160, 120],
            Self::Mangrove => [40, 100, 70],
            Self::Reedbed => [170, 170, 90],
            Self::Fen => [110, 160, 110],
            Self::Bog => [150, 110, 90],
            Self::SwampWoodland => [60, 100, 80],
            Self::RiparianWoodland => [70, 140, 90],
            Self::MixedBroadleaf => [60, 120, 50],
            Self::BeechWood => [100, 140, 40],
            Self::OakBirchWood => [90, 130, 70],
            Self::PineWood => [40, 90, 60],
            Self::TemperateRainforest => [20, 90, 50],
            Self::MontaneConifer => [30, 75, 60],
            Self::SubalpineScrub => [90, 110, 80],
            Self::Taiga => [40, 80, 70],
            Self::Sclerophyll => [90, 110, 50],
            Self::Maquis => [130, 140, 70],
            Self::Garrigue => [180, 175, 120],
            Self::DryWoodland => [150, 150, 80],
            Self::SubtropicalForest => [30, 110, 40],
            Self::CalcareousGrassland => [180, 210, 110],
            Self::AcidGrassland => [160, 180, 100],
            Self::Heathland => [150, 100, 130],
            Self::Moorland => [130, 90, 100],
            Self::Steppe => [210, 200, 120],
            Self::SemiDesert => [220, 190, 140],
            Self::SaltFlat => [245, 240, 225],
            Self::Badlands => [200, 130, 90],
            Self::AlpineMeadow => [170, 200, 140],
            Self::AlpineHeath => [150, 140, 120],
            Self::FellField => [170, 165, 150],
            Self::Scree => [150, 145, 140],
            Self::Cliff => [100, 95, 95],
            Self::LimestonePavement => [210, 210, 200],
            Self::Glacier => [235, 245, 255],
            Self::Tundra => [160, 160, 130],
            Self::SeaIce => [220, 235, 245],
        }
    }

    /// Coarse biome for older consumers (`BiomeId`).
    pub fn biome(self) -> BiomeId {
        match self {
            Self::DeepSea | Self::ShallowSea => BiomeId::Ocean,
            Self::Lake | Self::Tarn => BiomeId::Lake,
            Self::River
            | Self::SaltMarsh
            | Self::Mangrove
            | Self::Reedbed
            | Self::Fen
            | Self::Bog
            | Self::SwampWoodland => BiomeId::Wetland,
            Self::RiparianWoodland
            | Self::MixedBroadleaf
            | Self::BeechWood
            | Self::OakBirchWood
            | Self::TemperateRainforest
            | Self::Sclerophyll => BiomeId::TemperateForest,
            Self::PineWood | Self::MontaneConifer | Self::Taiga | Self::SubalpineScrub => {
                BiomeId::BorealForest
            }
            Self::SubtropicalForest => BiomeId::TropicalRainforest,
            Self::DryWoodland | Self::Maquis => BiomeId::Savanna,
            Self::CalcareousGrassland
            | Self::AcidGrassland
            | Self::Heathland
            | Self::Moorland
            | Self::Beach
            | Self::Dunes
            | Self::RockyShore
            | Self::SeaCliff => BiomeId::Grassland,
            Self::Steppe | Self::Garrigue => BiomeId::Steppe,
            Self::SemiDesert | Self::SaltFlat | Self::Badlands => BiomeId::Desert,
            Self::AlpineMeadow
            | Self::AlpineHeath
            | Self::FellField
            | Self::Scree
            | Self::Cliff
            | Self::LimestonePavement => BiomeId::Alpine,
            Self::Glacier | Self::SeaIce => BiomeId::PolarIce,
            Self::Tundra => BiomeId::Tundra,
        }
    }
}

const ALL_HABITATS: [Habitat; Habitat::COUNT as usize] = [
    Habitat::DeepSea,
    Habitat::ShallowSea,
    Habitat::Lake,
    Habitat::Tarn,
    Habitat::River,
    Habitat::SeaCliff,
    Habitat::RockyShore,
    Habitat::Beach,
    Habitat::Dunes,
    Habitat::SaltMarsh,
    Habitat::Mangrove,
    Habitat::Reedbed,
    Habitat::Fen,
    Habitat::Bog,
    Habitat::SwampWoodland,
    Habitat::RiparianWoodland,
    Habitat::MixedBroadleaf,
    Habitat::BeechWood,
    Habitat::OakBirchWood,
    Habitat::PineWood,
    Habitat::TemperateRainforest,
    Habitat::MontaneConifer,
    Habitat::SubalpineScrub,
    Habitat::Taiga,
    Habitat::Sclerophyll,
    Habitat::Maquis,
    Habitat::Garrigue,
    Habitat::DryWoodland,
    Habitat::SubtropicalForest,
    Habitat::CalcareousGrassland,
    Habitat::AcidGrassland,
    Habitat::Heathland,
    Habitat::Moorland,
    Habitat::Steppe,
    Habitat::SemiDesert,
    Habitat::SaltFlat,
    Habitat::Badlands,
    Habitat::AlpineMeadow,
    Habitat::AlpineHeath,
    Habitat::FellField,
    Habitat::Scree,
    Habitat::Cliff,
    Habitat::LimestonePavement,
    Habitat::Glacier,
    Habitat::Tundra,
    Habitat::SeaIce,
];

/// Per-cell site factors computed on the way to habitats (not all are stored).
struct Site {
    tan: Vec<f32>,
    twi: Vec<f32>,
    hand: Vec<f32>,
    /// Drainage area (cells) of the channel each cell drains to.
    channel_area: Vec<u32>,
    tpi_s: Vec<f32>,
    tpi_l: Vec<f32>,
    coast: Vec<bool>,
}

/// Run after climate: landforms, deposits, soils, habitats, then biome and material.
pub fn run_landscape(grid: &mut WorldGrid, params: &WorldParams, seed: u64) {
    let site = site_factors(grid, params);
    classify_landforms(grid, &site);
    deposits_and_soils(grid, params, &site, seed);
    classify_habitats(grid, params, &site, seed);
}

fn site_factors(grid: &WorldGrid, params: &WorldParams) -> Site {
    let n = grid.len();
    let w = grid.width;
    let cell_m = params.metres_per_cell.max(1.0);
    let tan: Vec<f32> = grid.slope.iter().map(|s| s / cell_m).collect();
    let twi: Vec<f32> = (0..n)
        .map(|i| {
            let a = grid.flow_accum[i].max(1) as f32 * cell_m;
            (a / tan[i].max(0.008)).dln()
        })
        .collect();

    // Height above nearest drainage, following D8 flow to the first channel cell.
    let mut hand = vec![f32::NAN; n];
    let mut ch_area = vec![0u32; n];
    let mut path = Vec::new();
    for start in 0..n {
        if !hand[start].is_nan() {
            continue;
        }
        path.clear();
        let mut i = start;
        let (base_h, base_a) = loop {
            if !hand[i].is_nan() {
                break (grid.elevation_m[i] - hand[i], ch_area[i]);
            }
            let is_ch = grid.flow_accum[i] >= CHANNEL_CELLS
                || (grid.flags[i] & cell_flags::IS_RIVER) != 0
                || !grid.is_land(i);
            if is_ch {
                hand[i] = 0.0;
                ch_area[i] = grid.flow_accum[i];
                break (grid.elevation_m[i], grid.flow_accum[i]);
            }
            path.push(i);
            let d = grid.flow_dir[i];
            if d > 7 {
                break (grid.elevation_m[i], grid.flow_accum[i]);
            }
            let (x, y) = (i % w, i / w);
            match grid.step(x, y, D8_DX[d as usize], D8_DY[d as usize]) {
                Some((nx, ny)) => i = ny * w + nx,
                None => break (grid.elevation_m[i], grid.flow_accum[i]),
            }
            if path.len() > n {
                break (grid.elevation_m[i], grid.flow_accum[i]);
            }
        };
        for &p in &path {
            hand[p] = (grid.elevation_m[p] - base_h).max(0.0);
            ch_area[p] = base_a;
        }
    }
    for v in &mut hand {
        if v.is_nan() {
            *v = 0.0;
        }
    }

    let e: Vec<f32> = grid.elevation_m.iter().map(|v| v.max(0.0)).collect();
    let ms = blur(grid, &e, 2);
    let ml = blur(grid, &blur(grid, &e, 5), 5);
    let tpi_s: Vec<f32> = (0..n).map(|i| e[i] - ms[i]).collect();
    let tpi_l: Vec<f32> = (0..n).map(|i| e[i] - ml[i]).collect();
    let coast: Vec<bool> = (0..n)
        .map(|i| grid.is_land(i) && (grid.flags[i] & cell_flags::IS_COAST) != 0)
        .collect();
    Site {
        tan,
        twi,
        hand,
        channel_area: ch_area,
        tpi_s,
        tpi_l,
        coast,
    }
}

fn is_water(grid: &WorldGrid, i: usize) -> bool {
    !grid.is_land(i) || grid.bathymetry_m[i] > 0.0
}

fn classify_landforms(grid: &mut WorldGrid, s: &Site) {
    let n = grid.len();
    // Scale thresholds to the map's relief so gentle and rugged worlds both classify.
    let mut land: Vec<f32> = (0..n)
        .filter(|&i| !is_water(grid, i))
        .map(|i| s.tpi_l[i].abs())
        .collect();
    let rel = if land.is_empty() {
        10.0
    } else {
        let k = land.len() * 3 / 4;
        land.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
        land[k].max(4.0)
    };
    let mut hi: Vec<f32> = (0..n)
        .filter(|&i| !is_water(grid, i))
        .map(|i| grid.elevation_m[i])
        .collect();
    let high_e = if hi.is_empty() {
        1e9
    } else {
        let k = hi.len() * 4 / 5;
        hi.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
        hi[k]
    };

    for i in 0..n {
        if is_water(grid, i) {
            grid.landform[i] = Landform::Water as u8;
            grid.flood[i] = 0;
            continue;
        }
        let t = s.tan[i];
        let ca = s.channel_area[i];
        let fp_depth = if ca >= CHANNEL_CELLS * 4 {
            1.5 + (ca as f32 / CHANNEL_CELLS as f32).dlog2() * 0.9
        } else {
            0.0
        };
        let flood = if s.hand[i] < fp_depth * 0.4 && t < 0.03 {
            2
        } else if s.hand[i] < fp_depth && t < 0.05 {
            1
        } else {
            0
        };
        grid.flood[i] = flood;
        let lf = if s.coast[i] {
            if t > 0.35 {
                Landform::SeaCliff
            } else {
                Landform::Shore
            }
        } else if t > 0.95 {
            Landform::Scarp
        } else if flood > 0 {
            Landform::Floodplain
        } else if s.tpi_l[i] < -rel && s.hand[i] < 6.0 && t > 0.25 {
            Landform::Gorge
        } else if s.tpi_l[i] < -0.6 * rel && t < 0.06 {
            Landform::ValleyFloor
        } else if s.tpi_s[i] < -0.35 * rel && t < 0.05 && s.hand[i] > 2.0 {
            Landform::Hollow
        } else if s.tpi_l[i] > 0.6 * rel && t < 0.06 {
            if grid.elevation_m[i] > high_e * 0.8 {
                Landform::Plateau
            } else {
                Landform::Ridge
            }
        } else if s.tpi_l[i] > 1.4 * rel && s.tpi_s[i] > 0.2 * rel && grid.elevation_m[i] > high_e {
            Landform::Summit
        } else if s.tpi_l[i] > 0.6 * rel {
            Landform::Ridge
        } else if t < 0.035 {
            Landform::Plain
        } else if s.tpi_s[i] < -0.15 * rel {
            Landform::Footslope
        } else if s.tpi_s[i] > 0.15 * rel {
            Landform::Shoulder
        } else {
            Landform::Slope
        };
        grid.landform[i] = lf as u8;
    }
}

fn deposits_and_soils(grid: &mut WorldGrid, params: &WorldParams, s: &Site, seed: u64) {
    let n = grid.len();
    let w = grid.width;
    let h = grid.height;
    let aspect = w as f32 / h as f32;
    let mut rng = Rng::from_seed(seed ^ 0x5017_D00D);
    let patch = GradientNoise::new(rng.derive_seed(1));
    let freq = (h as f32 / 20.0).max(2.0);

    // Onshore coasts get dunes: is the wind blowing from the sea onto this cell?
    for i in 0..n {
        let regime = params.regime_cell(&grid.zonal_lat, i);
        let spec = regime.spec();
        let (wx, wy) = spec.wind;
        if is_water(grid, i) {
            grid.deposit[i] = Deposit::Bedrock as u8;
            grid.soil_depth[i] = 0;
            continue;
        }
        let (x, y) = (i % w, i / w);
        let u = (x as f32 + 0.5) / w as f32;
        let v = (y as f32 + 0.5) / h as f32;
        let noise = patch.fbm_map(u, v, freq, aspect, 3, 2.0, 0.5, grid.wrap());
        let rock = Rock::from_u8(grid.rock[i]);
        let t = s.tan[i];
        let lf = Landform::from_u8(grid.landform[i]);
        let upwind_sea = {
            let mut sea = false;
            for k in 1..=3 {
                let dx = (-wx * k as f32).round() as i32;
                let dy = (-wy * k as f32).round() as i32;
                if let Some((nx, ny)) = grid.step(x, y, dx, dy) {
                    let ni = ny * w + nx;
                    if !grid.is_land(ni) {
                        sea = true;
                    }
                }
            }
            sea
        };
        let sheltered_coast = s.coast[i] && (grid.flags[i] & cell_flags::IS_ESTUARY) != 0;

        let dep = if lf == Landform::Shore {
            if sheltered_coast || (grid.flow_accum[i] > CHANNEL_CELLS * 4 && t < 0.02) {
                Deposit::Mud
            } else if rock.erodibility() < 0.6 && t > 0.08 {
                Deposit::Bedrock
            } else {
                Deposit::BeachSand
            }
        } else if upwind_sea && t < 0.08 && grid.elevation_m[i] < 25.0 && noise > -0.25 {
            Deposit::DuneSand
        } else if lf == Landform::Floodplain {
            Deposit::Alluvium
        } else if lf == Landform::Scarp || lf == Landform::SeaCliff {
            Deposit::Bedrock
        } else if t > 0.62 && rock.erodibility() < 0.7 {
            Deposit::Scree
        } else if lf == Landform::Footslope || lf == Landform::ValleyFloor {
            Deposit::Colluvium
        } else if spec.glacial_legacy > 0.3
            && t < 0.2
            && noise < spec.glacial_legacy * 0.7 - 0.2
            && grid.elevation_m[i] < 600.0
        {
            Deposit::Till
        } else if matches!(
            regime,
            ClimateRegime::SemiArid | ClimateRegime::Continental
        ) && t < 0.08
            && noise > 0.15
        {
            Deposit::Loess
        } else {
            Deposit::Bedrock
        };

        // Texture and base status.
        let (tex, mut base) = match dep {
            Deposit::Bedrock => (rock.weathered_texture(), rock.base_richness() as f32),
            Deposit::Alluvium => (Texture::Silt, 160.0),
            Deposit::Colluvium => (
                rock.weathered_texture(),
                rock.base_richness() as f32 * 0.9 + 15.0,
            ),
            Deposit::Scree => (Texture::Stony, rock.base_richness() as f32),
            Deposit::Till => (Texture::Clay, rock.base_richness() as f32 * 0.6 + 50.0),
            Deposit::BeachSand => (Texture::Sand, 150.0), // shell sand
            Deposit::DuneSand => (Texture::Sand, 120.0),
            Deposit::Mud => (Texture::Silt, 170.0),
            Deposit::Loess => (Texture::Silt, 190.0),
            Deposit::Peat => (Texture::Peat, 40.0),
        };
        // Leaching: heavy rain strips bases from free-draining soils.
        let leach = ((grid.precip_mm[i] - 700.0) / 12.0).clamp(-20.0, 90.0);
        let leach = if matches!(tex, Texture::Sand | Texture::Stony) {
            leach * 1.4
        } else {
            leach
        };
        base = (base - leach).clamp(5.0, 250.0);

        // Depth (dm): thin on steep ground and crests, thick at the foot and on deposits.
        let mut depth = match dep {
            Deposit::Bedrock => {
                9.0 * (1.0 - (t * 2.2).min(0.95)) * (0.6 + 0.4 * rock.erodibility().min(1.5))
            }
            Deposit::Scree => 2.0,
            Deposit::Alluvium | Deposit::Mud => 30.0,
            Deposit::Colluvium => 18.0,
            Deposit::Till => 25.0,
            Deposit::BeachSand | Deposit::DuneSand => 40.0,
            Deposit::Loess => 35.0,
            Deposit::Peat => 25.0,
        };
        if matches!(lf, Landform::Ridge | Landform::Summit | Landform::Shoulder) {
            depth *= 0.6;
        }
        if matches!(rock, Rock::Limestone | Rock::Chalk) && dep == Deposit::Bedrock {
            depth *= 0.45; // thin rendzinas
        }
        depth *= 1.0 + noise * 0.35;

        // Drainage class from wetness index, texture, rock permeability and flooding.
        let twi = s.twi[i];
        let mut wet = (twi - 8.5) / 2.5; // ~0 on slopes, 1-2 in hollows and flats
        wet += match tex {
            Texture::Clay => 0.9,
            Texture::Silt => 0.4,
            Texture::Loam => 0.0,
            Texture::Sand | Texture::Stony => -0.9,
            Texture::Peat => 1.2,
        };
        if matches!(rock, Rock::Limestone | Rock::Chalk) && dep == Deposit::Bedrock {
            wet -= 1.2; // water sinks into fissures
        }
        // Wet climates keep soils wetter.
        wet += (grid.moisture[i] - 0.5) * 1.6;
        if grid.flood[i] == 2 {
            wet += 1.0;
        }
        if lf == Landform::Hollow {
            wet += 1.0;
        }
        let drain = if wet < -0.8 {
            0
        } else if wet < 0.5 {
            1
        } else if wet < 1.4 {
            2
        } else if wet < 2.3 {
            3
        } else {
            4
        };

        // Waterlogged, cool and wet: peat builds up (bogs, fens, blanket peat).
        let peat_climate = grid.warm_month_c[i] < 19.0 && grid.moisture[i] > 0.42;
        let blanket =
            grid.precip_mm[i] > 1500.0 && t < 0.12 && grid.warm_month_c[i] < 14.5 && base < 90.0;
        let (dep, tex, drain) = if (drain == 4 && peat_climate && dep != Deposit::Mud)
            || (blanket && drain >= 2 && dep == Deposit::Bedrock)
        {
            // Fen peat keeps the base status of its groundwater; bog peat is acid.
            base = if grid.flood[i] > 0 || base > 150.0 {
                base.max(150.0)
            } else {
                35.0
            };
            depth = 25.0 + noise.max(0.0) * 30.0;
            (Deposit::Peat, Texture::Peat, 4)
        } else {
            (dep, tex, drain)
        };

        grid.deposit[i] = dep as u8;
        grid.soil_texture[i] = tex as u8;
        grid.soil_base[i] = base as u8;
        grid.soil_depth[i] = depth.clamp(0.0, 250.0) as u8;
        grid.drainage[i] = drain;
        if dep == Deposit::Mud && s.coast[i] {
            grid.flood[i] = 3;
        }
    }
}

fn classify_habitats(grid: &mut WorldGrid, params: &WorldParams, s: &Site, seed: u64) {
    let n = grid.len();
    let w = grid.width;
    let h = grid.height;
    let aspect = w as f32 / h as f32;
    let mut rng = Rng::from_seed(seed ^ 0x4AB1_7A75);
    let patch = GradientNoise::new(rng.derive_seed(1));
    let freq = (h as f32 / 14.0).max(2.0);

    let mut habs: Vec<Habitat> = (0..n)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let noise = patch.fbm_map(u, v, freq, aspect, 3, 2.0, 0.5, grid.wrap());
            habitat_at(grid, params, s, i, noise)
        })
        .collect();
    // Habitats form stands and patches, not single cells: a majority filter over areal
    // habitats removes salt-and-pepper speckle while keeping linear features (rivers,
    // cliffs, shores) and water exactly where they are.
    for _ in 0..2 {
        let prev = habs.clone();
        for i in 0..n {
            if !is_areal(prev[i]) {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let mut counts = [0u8; Habitat::COUNT as usize];
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if let Some((nx, ny)) = grid.step(x, y, dx, dy) {
                        let hb = prev[ny * w + nx];
                        if is_areal(hb) {
                            counts[hb as usize] += 1;
                        }
                    }
                }
            }
            let (best, &c) = counts
                .iter()
                .enumerate()
                .max_by_key(|(k, c)| (**c, usize::MAX - *k))
                .unwrap_or((0, &0));
            if c >= 5 && counts[prev[i] as usize] < 3 {
                habs[i] = Habitat::from_u8(best as u8);
            }
        }
    }
    for (i, &hab) in habs.iter().enumerate() {
        grid.habitat[i] = hab as u8;
        grid.biome_id[i] = hab.biome();
        grid.material_id[i] = material_for(grid, i, hab, params.regime_cell(&grid.zonal_lat, i));
        if is_water(grid, i) && grid.cold_month_c[i] < -2.0 {
            grid.flags[i] |= cell_flags::SEASONAL_ICE;
        }
    }
}

fn habitat_at(grid: &WorldGrid, params: &WorldParams, s: &Site, i: usize, noise: f32) -> Habitat {
    use Habitat as H;
    let regime = params.regime_cell(&grid.zonal_lat, i);
    let spec = regime.spec();
    let warm = grid.warm_month_c[i];
    let cold = grid.cold_month_c[i];
    // Sun-facing slopes dry out; shaded ones stay damp.
    let heat = (grid.heat_load[i] as f32 - 128.0) / 127.0;
    let moist = (grid.moisture[i] - heat * 0.12).clamp(0.0, 1.0);
    let precip = grid.precip_mm[i];
    let expo = grid.exposure[i] as f32 / 255.0;
    let base = grid.soil_base[i] as f32;
    let depth = grid.soil_depth[i] as f32;
    let drain = grid.drainage[i];
    let flood = grid.flood[i];
    let t = s.tan[i];
    let rock = Rock::from_u8(grid.rock[i]);
    let lf = Landform::from_u8(grid.landform[i]);
    let dep = grid.deposit[i];

    // --- Water --------------------------------------------------------------
    if !grid.is_land(i) {
        if warm < 0.0 {
            return H::SeaIce;
        }
        return if grid.bathymetry_m[i] > 40.0 {
            H::DeepSea
        } else {
            H::ShallowSea
        };
    }
    if grid.bathymetry_m[i] > 0.0 {
        if moist < 0.18 && grid.bathymetry_m[i] < 8.0 {
            return H::SaltFlat;
        }
        return if grid.elevation_m[i] > 350.0 || warm < 11.0 {
            H::Tarn
        } else {
            H::Lake
        };
    }
    if (grid.flags[i] & cell_flags::IS_RIVER) != 0 {
        return H::River;
    }

    // --- Ice, rock and the high mountains ---------------------------------------
    if warm < 1.5 {
        return if precip > 500.0 {
            H::Glacier
        } else {
            H::FellField
        };
    }
    if lf == Landform::Scarp || (lf == Landform::SeaCliff && t > 0.6) {
        return if s.coast[i] { H::SeaCliff } else { H::Cliff };
    }
    if dep == Deposit::Scree as u8 && warm < 16.0 {
        return H::Scree;
    }

    // --- Coast ---------------------------------------------------------------
    if dep == Deposit::Mud as u8 {
        return if cold > 12.0 {
            H::Mangrove
        } else {
            H::SaltMarsh
        };
    }
    if dep == Deposit::BeachSand as u8 {
        return H::Beach;
    }
    if lf == Landform::SeaCliff {
        return H::SeaCliff;
    }
    if s.coast[i] && dep == Deposit::Bedrock as u8 && rock.erodibility() < 0.6 {
        return H::RockyShore;
    }
    if dep == Deposit::DuneSand as u8 {
        return H::Dunes;
    }

    // Treeline: trees need a warmest month of about 10 °C; exposure pushes it down.
    let tree_warm = warm - expo * 1.5;
    let arctic = matches!(regime, ClimateRegime::Subarctic);
    if tree_warm < 10.0 || (arctic && tree_warm < 12.0) {
        if arctic && grid.elevation_m[i] < 300.0 {
            return if drain >= 3 { H::Bog } else { H::Tundra };
        }
        if warm < 4.0 || (expo > 0.7 && depth < 3.0) {
            return H::FellField;
        }
        if dep == Deposit::Peat as u8 {
            return H::Bog;
        }
        return if base > 140.0 && drain >= 1 {
            H::AlpineMeadow
        } else {
            H::AlpineHeath
        };
    }
    if tree_warm < 11.5 {
        return H::SubalpineScrub;
    }

    // --- Wetlands ------------------------------------------------------------
    if dep == Deposit::Peat as u8 {
        if base >= 140.0 {
            return if flood > 0 && noise > 0.1 {
                H::Reedbed
            } else {
                H::Fen
            };
        }
        // Upland blanket peat reads as moor; lowland domes as raised bog.
        return if grid.elevation_m[i] > 250.0 && regime_is_oceanic(regime) && noise < 0.2 {
            H::Moorland
        } else {
            H::Bog
        };
    }
    if drain == 4 {
        return if flood > 0 && noise > 0.0 {
            H::Reedbed
        } else {
            H::SwampWoodland
        };
    }
    if flood == 2 && moist > 0.2 {
        return if warm > 24.0 {
            H::SubtropicalForest
        } else {
            H::RiparianWoodland
        };
    }

    // --- Bare limestone ---------------------------------------------------------
    if rock == Rock::Limestone
        && dep == Deposit::Bedrock as u8
        && depth < 2.5
        && t < 0.2
        && spec.glacial_legacy > 0.2
    {
        return H::LimestonePavement;
    }

    let ripar = flood > 0 || (s.hand[i] < 3.0 && s.channel_area[i] > CHANNEL_CELLS * 8);

    // --- Mediterranean ------------------------------------------------------------
    // Summer drought is the norm here, so it is judged on its own terms.
    if regime == ClimateRegime::Mediterranean && moist >= 0.08 {
        if ripar {
            return H::RiparianWoodland;
        }
        if warm < 19.0 {
            return if base < 120.0 {
                H::PineWood
            } else {
                H::MontaneConifer
            };
        }
        if matches!(rock, Rock::Limestone | Rock::Chalk) && depth < 4.0 {
            return H::Garrigue;
        }
        if moist < 0.2 || depth < 5.0 || t > 0.35 || expo > 0.65 {
            return if moist < 0.14 { H::Garrigue } else { H::Maquis };
        }
        if base < 70.0 && grid.soil_texture[i] == Texture::Sand as u8 {
            return H::PineWood;
        }
        return H::Sclerophyll;
    }

    // --- Dry lands --------------------------------------------------------------
    if moist < 0.12 {
        if ripar {
            return H::RiparianWoodland;
        }
        if rock == Rock::Shale && t > 0.15 {
            return H::Badlands;
        }
        return H::SemiDesert;
    }
    if moist < 0.26 {
        if ripar {
            return H::RiparianWoodland;
        }
        if rock == Rock::Shale && t > 0.25 {
            return H::Badlands;
        }
        // Dry hills catch a little more rain: open juniper or pine woodland.
        if t > 0.08 && grid.elevation_m[i] > 250.0 && noise > -0.1 {
            return H::DryWoodland;
        }
        return H::Steppe;
    }

    // --- Subtropical ---------------------------------------------------------------
    if regime == ClimateRegime::Subtropical {
        if drain >= 3 {
            return H::SwampWoodland;
        }
        if grid.soil_texture[i] == Texture::Sand as u8 && drain == 0 {
            return H::PineWood;
        }
        if warm < 20.0 {
            return H::MixedBroadleaf;
        }
        return H::SubtropicalForest;
    }

    // --- Boreal --------------------------------------------------------------------
    if matches!(regime, ClimateRegime::Boreal | ClimateRegime::Subarctic)
        || warm < 15.0 && cold < -10.0
    {
        if drain >= 3 {
            return H::Bog;
        }
        if ripar && warm > 13.0 {
            return H::RiparianWoodland;
        }
        if drain == 0 || grid.soil_texture[i] == Texture::Sand as u8 || depth < 3.0 {
            return H::PineWood;
        }
        return H::Taiga;
    }

    // --- Temperate: oceanic, fjordland and continental --------------------------------
    // Montane belt.
    let montane = tree_warm < 13.5;
    if ripar && !montane {
        return H::RiparianWoodland;
    }
    if precip > 1900.0 && warm > 11.0 && cold > -1.0 && drain >= 1 {
        return H::TemperateRainforest;
    }
    if montane {
        if regime == ClimateRegime::Continental || cold < -4.0 {
            return H::MontaneConifer;
        }
        // Oceanic uplands: wind-cut moor and acid grass on poor soils, birch and pine
        // where sheltered.
        if base < 90.0 && (expo > 0.55 || precip > 1400.0) {
            return if drain >= 2 {
                H::Moorland
            } else {
                H::AcidGrassland
            };
        }
        if base > 180.0 && depth < 4.0 {
            return H::CalcareousGrassland;
        }
        return if base < 120.0 {
            H::PineWood
        } else {
            H::OakBirchWood
        };
    }
    // Lime-rich, thin, free-draining: chalk and limestone downs, or beech hangers on the
    // deeper and steeper ground.
    if base > 190.0 && drain <= 1 {
        if depth < 3.0 && (expo > 0.45 || noise > 0.25) {
            return H::CalcareousGrassland;
        }
        return H::BeechWood;
    }
    // Poor acid sands and grits.
    if base < 70.0 && drain <= 1 {
        if grid.soil_texture[i] == Texture::Sand as u8 && (expo > 0.5 || depth < 4.0) {
            return if regime == ClimateRegime::Continental {
                H::PineWood
            } else {
                H::Heathland
            };
        }
        if regime == ClimateRegime::Continental && noise > 0.0 {
            return H::PineWood;
        }
        return H::OakBirchWood;
    }
    if base < 90.0 && expo > 0.75 && depth < 3.0 {
        return H::AcidGrassland;
    }
    if base > 160.0 && drain <= 1 && regime_is_oceanic(regime) && t > 0.12 {
        return H::BeechWood;
    }
    H::MixedBroadleaf
}

/// Habitats that cover areas (as opposed to water, lines and rock edges).
fn is_areal(h: Habitat) -> bool {
    !matches!(
        h,
        Habitat::DeepSea
            | Habitat::ShallowSea
            | Habitat::Lake
            | Habitat::Tarn
            | Habitat::River
            | Habitat::SeaCliff
            | Habitat::RockyShore
            | Habitat::Beach
            | Habitat::Cliff
            | Habitat::SeaIce
            | Habitat::SaltMarsh
            | Habitat::Mangrove
    )
}

fn regime_is_oceanic(r: ClimateRegime) -> bool {
    matches!(r, ClimateRegime::Oceanic | ClimateRegime::Fjordland)
}

/// Pick the closest existing surface material, so renderers that only know
/// `MaterialId` keep working.
fn material_for(grid: &WorldGrid, i: usize, hab: Habitat, _regime: ClimateRegime) -> MaterialId {
    use Habitat as H;
    match hab {
        H::DeepSea => {
            if grid.bathymetry_m[i] > 1650.0 {
                MaterialId::DeepOcean
            } else {
                MaterialId::Ocean
            }
        }
        H::ShallowSea => MaterialId::CoastalShelf,
        H::Lake | H::Tarn => MaterialId::InlandLake,
        H::River => MaterialId::River,
        H::SeaIce => MaterialId::SeaIce,
        H::Glacier => MaterialId::GlacierIce,
        H::Beach | H::Dunes => MaterialId::Sand,
        H::SaltFlat => MaterialId::Desert,
        H::SaltMarsh | H::Mangrove | H::Reedbed | H::Fen | H::Bog | H::SwampWoodland => {
            MaterialId::Marsh
        }
        H::RiparianWoodland => MaterialId::Alluvium,
        H::MixedBroadleaf
        | H::BeechWood
        | H::OakBirchWood
        | H::TemperateRainforest
        | H::Sclerophyll => MaterialId::TemperateForest,
        H::PineWood | H::MontaneConifer | H::Taiga | H::SubalpineScrub => MaterialId::BorealForest,
        H::SubtropicalForest => MaterialId::TropicalRainforest,
        H::DryWoodland | H::Maquis => MaterialId::Savanna,
        H::CalcareousGrassland | H::AcidGrassland => {
            if grid.flood[i] > 0 || grid.drainage[i] >= 2 {
                MaterialId::FarmlandPlain
            } else {
                MaterialId::Grassland
            }
        }
        H::Heathland | H::Moorland | H::Steppe | H::Garrigue => MaterialId::Steppe,
        H::SemiDesert | H::Badlands => MaterialId::Desert,
        H::AlpineMeadow | H::AlpineHeath | H::Tundra => MaterialId::Tundra,
        H::FellField | H::Scree => MaterialId::HighlandRock,
        H::Cliff | H::RockyShore | H::SeaCliff => MaterialId::MountainPeak,
        H::LimestonePavement => MaterialId::HighlandRock,
    }
}
