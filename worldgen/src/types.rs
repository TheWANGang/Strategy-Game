//! Public types, presets, parameters, materials, biomes, resources, and graph schemas
//! matching ADR 0019, ADR 0020, ADR 0022, and ADR 0023.

use serde::{Deserialize, Serialize};

/// Incremented whenever the generation algorithm or output schema changes materially.
pub const GENERATOR_VERSION: u32 = 3;

/// Magic bytes at the start of `terrain.bin`.
pub const TERRAIN_BIN_MAGIC: &[u8; 8] = b"SGWTERR1";

/// Magic bytes at the start of `terrain_summary.bin`.
pub const SUMMARY_BIN_MAGIC: &[u8; 8] = b"SGWSUMM1";

/// Named world archetypes from ADR 0019.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorldPreset {
    Archipelago,
    Continents,
    InlandSea,
    Frontier,
}

impl WorldPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Archipelago => "archipelago",
            Self::Continents => "continents",
            Self::InlandSea => "inland-sea",
            Self::Frontier => "frontier",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "archipelago" => Some(Self::Archipelago),
            "continents" => Some(Self::Continents),
            "inland-sea" | "inland_sea" | "inlandsea" => Some(Self::InlandSea),
            "frontier" => Some(Self::Frontier),
            _ => None,
        }
    }

    pub fn all() -> [Self; 4] {
        [
            Self::Archipelago,
            Self::Continents,
            Self::InlandSea,
            Self::Frontier,
        ]
    }
}

/// Tunable world characteristics (0.0..=1.0 normalized sliders) from ADR 0019.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldParams {
    pub preset: WorldPreset,
    pub seed: u64,
    pub width: u32,
    pub height: u32,
    /// Scale factor for `terrain_summary.bin` (2 means 256×128 from a 512×256 raster).
    pub summary_divisor: u32,
    /// Horizontal globe wrapping.
    pub wrap_x: bool,
    /// Vertical wrapping too: a torus, with latitude a periodic function of y.
    #[serde(default)]
    pub wrap_y: bool,
    /// Expected number of starting nations for fairness checks.
    pub players: u32,
    /// Target share of land cells (roughly 0.18..0.68).
    pub land_fraction: f32,
    /// 0.0 = one main landmass, 1.0 = many scattered islands.
    pub fragmentation: f32,
    /// 0.0 = gentle rolling plains, 1.0 = tall dramatic mountain ranges.
    pub ruggedness: f32,
    /// 0.0 = smooth coastlines, 1.0 = deeply indented bays/fjords/peninsulas.
    pub coastline_detail: f32,
    /// 0.0 = narrow temperate band, 1.0 = full pole-to-tropics span.
    pub climate_span: f32,
    /// 0.0 = few rivers, 1.0 = dense navigable river networks.
    pub river_density: f32,
    /// 0.0 = concentrated strategic deposits, 1.0 = evenly spread deposits.
    pub resource_spread: f32,
    /// Number of tectonic plates.
    pub plate_count: u32,
    /// Hydraulic erosion droplets per run (light, fast pass).
    pub erosion_droplets: u32,
    /// Maximum retry attempts when searching for a valid, fair world.
    pub max_attempts: u32,
    /// Ground distance covered by one cell, in metres (ADR 0026).
    #[serde(default = "default_metres_per_cell")]
    pub metres_per_cell: f32,
    /// How many hills and valleys fit across the map: 1.0 is the original
    /// layout, 2.0 halves the spacing between landforms.
    #[serde(default = "one")]
    pub landform_scale: f32,
    /// Multiplies every height and depth: 1.0 gives land up to about
    /// 3,600–5,400 m and seas down to about 4,400 m.
    #[serde(default = "one")]
    pub relief: f32,
    /// Latitude at the middle of the map, from 0.0 (equator) to 1.0 (pole), in
    /// the same units as `climate_span`. A small regional map wants a narrow
    /// span around a temperate centre.
    #[serde(default)]
    pub latitude_centre: f32,
    /// Regional climate the map sits in (see `ClimateRegime`).
    #[serde(default)]
    pub climate: ClimateRegime,
}

/// The regional climate a map sits in. A 50 km map lies inside one climate, so the
/// regime sets the baseline (warmth, seasons, rainfall, wind, ice-age legacy) and local
/// variety comes from the land itself: height, aspect, shelter, rock, soil and water.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClimateRegime {
    /// Mild, wet, windy; westerly rain. Atlantic Europe. Oak, ash, beech, moor and bog.
    #[default]
    Oceanic,
    /// Cool and very wet; glaciated fjords and rainforest. Pacific north-west, Norway.
    Fjordland,
    /// Warm summers, cold winters, moderate rain. Central Europe, Great Lakes.
    Continental,
    /// Long cold winters, short summers, glacial lakes. Taiga.
    Boreal,
    /// Mild wet winters, hot dry summers. Maquis, holm oak, pine, terraces.
    Mediterranean,
    /// Dry grassland and scrub with cold winters. Steppe, prairie edge.
    SemiArid,
    /// Hot, humid, rainy summers. Evergreen broadleaf, swamps.
    Subtropical,
    /// Cold, treeless lowlands, permafrost bogs and ice.
    Subarctic,
}

/// Baseline numbers for a `ClimateRegime`.
#[derive(Debug, Clone, Copy)]
pub struct RegimeSpec {
    /// Mean annual temperature at sea level (°C).
    pub mean_c: f32,
    /// Warmest month minus coldest month (°C) on the coast.
    pub range_c: f32,
    /// Annual precipitation at sea level on open ground (mm).
    pub precip_mm: f32,
    /// 0 = rain all year, 1 = summers bone dry.
    pub summer_drought: f32,
    /// How strongly ice-age glaciers shaped the land (0..1): troughs, tarns, till.
    pub glacial_legacy: f32,
    /// Direction the prevailing wind blows *towards* (unit vector, y = south).
    pub wind: (f32, f32),
}

impl ClimateRegime {
    pub const ALL: [Self; 8] = [
        Self::Oceanic,
        Self::Fjordland,
        Self::Continental,
        Self::Boreal,
        Self::Mediterranean,
        Self::SemiArid,
        Self::Subtropical,
        Self::Subarctic,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Oceanic => "oceanic",
            Self::Fjordland => "fjordland",
            Self::Continental => "continental",
            Self::Boreal => "boreal",
            Self::Mediterranean => "mediterranean",
            Self::SemiArid => "semi-arid",
            Self::Subtropical => "subtropical",
            Self::Subarctic => "subarctic",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.to_ascii_lowercase().replace('_', "-");
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }

    pub fn spec(self) -> RegimeSpec {
        let w = (1.0, 0.12); // westerly, a little south of east
        match self {
            Self::Oceanic => RegimeSpec {
                mean_c: 10.5,
                range_c: 10.0,
                precip_mm: 1100.0,
                summer_drought: 0.1,
                glacial_legacy: 0.4,
                wind: w,
            },
            Self::Fjordland => RegimeSpec {
                mean_c: 8.0,
                range_c: 10.0,
                precip_mm: 2200.0,
                summer_drought: 0.0,
                glacial_legacy: 1.0,
                wind: w,
            },
            Self::Continental => RegimeSpec {
                mean_c: 8.5,
                range_c: 22.0,
                precip_mm: 700.0,
                summer_drought: 0.0,
                glacial_legacy: 0.3,
                wind: w,
            },
            Self::Boreal => RegimeSpec {
                mean_c: 2.0,
                range_c: 30.0,
                precip_mm: 550.0,
                summer_drought: 0.0,
                glacial_legacy: 1.0,
                wind: w,
            },
            Self::Mediterranean => RegimeSpec {
                mean_c: 15.5,
                range_c: 15.0,
                precip_mm: 650.0,
                summer_drought: 0.85,
                glacial_legacy: 0.0,
                wind: w,
            },
            Self::SemiArid => RegimeSpec {
                mean_c: 11.0,
                range_c: 26.0,
                precip_mm: 380.0,
                summer_drought: 0.4,
                glacial_legacy: 0.0,
                wind: w,
            },
            Self::Subtropical => RegimeSpec {
                mean_c: 18.5,
                range_c: 12.0,
                precip_mm: 1500.0,
                summer_drought: 0.0,
                glacial_legacy: 0.0,
                wind: (0.3, -1.0),
            },
            Self::Subarctic => RegimeSpec {
                mean_c: -3.0,
                range_c: 22.0,
                precip_mm: 420.0,
                summer_drought: 0.0,
                glacial_legacy: 1.0,
                wind: w,
            },
        }
    }
}

/// Latitude of row `y` as a fraction of the way from equator (0) to pole (1) on a world that
/// wraps in y: one equator band and one polar band per cycle, so the climate is continuous
/// across the wrap.
pub fn zonal_latitude(y: usize, h: usize) -> f32 {
    let v = (y as f32 + 0.5) / h as f32;
    (v * std::f32::consts::TAU).sin().abs()
}

/// The zonal ladder from equator to pole: the baseline climate at each latitude, as the
/// planet's circulation cells give it (wet tropics, dry subtropical belt, wet westerly
/// mid-latitudes, cold dry poles).
fn zonal_ladder() -> [(f32, RegimeSpec); 8] {
    let sp = |m, r, p, d, g, wind| RegimeSpec {
        mean_c: m,
        range_c: r,
        precip_mm: p,
        summer_drought: d,
        glacial_legacy: g,
        wind,
    };
    [
        (0.00, sp(26.5, 4.0, 2400.0, 0.0, 0.0, (-1.0, 0.0))),
        (0.15, sp(25.0, 6.0, 1700.0, 0.1, 0.0, (-1.0, 0.1))),
        (0.30, sp(21.0, 13.0, 300.0, 0.7, 0.0, (0.0, 0.0))),
        (0.42, ClimateRegime::Mediterranean.spec()),
        (0.55, ClimateRegime::Oceanic.spec()),
        (0.68, ClimateRegime::Boreal.spec()),
        (0.85, ClimateRegime::Subarctic.spec()),
        (1.00, sp(-14.0, 26.0, 220.0, 0.0, 0.6, (-1.0, 0.0))),
    ]
}

fn lerp_spec(a: &RegimeSpec, b: &RegimeSpec, t: f32) -> RegimeSpec {
    let l = |x: f32, y: f32| x + (y - x) * t;
    RegimeSpec {
        mean_c: l(a.mean_c, b.mean_c),
        range_c: l(a.range_c, b.range_c),
        precip_mm: l(a.precip_mm, b.precip_mm),
        summer_drought: l(a.summer_drought, b.summer_drought),
        glacial_legacy: l(a.glacial_legacy, b.glacial_legacy),
        wind: (l(a.wind.0, b.wind.0), l(a.wind.1, b.wind.1)),
    }
}

/// Baseline climate at a latitude (0 equator .. 1 pole) on a planet-like world.
pub fn zonal_spec(lat: f32) -> RegimeSpec {
    let ladder = zonal_ladder();
    let lat = lat.clamp(0.0, 1.0);
    for k in 1..ladder.len() {
        if lat <= ladder[k].0 {
            let (l0, a) = &ladder[k - 1];
            let (l1, b) = &ladder[k];
            return lerp_spec(a, b, (lat - l0) / (l1 - l0));
        }
    }
    ladder[ladder.len() - 1].1
}

/// The regime nearest a latitude, for the tables (habitats, soils) keyed on regimes.
pub fn zonal_regime(lat: f32) -> ClimateRegime {
    match lat {
        l if l < 0.22 => ClimateRegime::Subtropical,
        l if l < 0.36 => ClimateRegime::SemiArid,
        l if l < 0.48 => ClimateRegime::Mediterranean,
        l if l < 0.62 => ClimateRegime::Oceanic,
        l if l < 0.76 => ClimateRegime::Boreal,
        _ => ClimateRegime::Subarctic,
    }
}

impl WorldParams {
    /// The climate regime at row `y`: the chosen regime on a regional map, the zonal one on
    /// a world that wraps in y.
    pub fn regime_at(&self, y: usize, h: usize) -> ClimateRegime {
        if self.wrap_y {
            zonal_regime(zonal_latitude(y, h))
        } else {
            self.climate
        }
    }

    /// Glacial legacy averaged over the map, for passes that take one number.
    pub fn glacial_legacy(&self, h: usize) -> f32 {
        if self.wrap_y {
            (0..h).map(|y| self.spec_at(y, h).glacial_legacy).sum::<f32>() / h as f32
        } else {
            self.climate.spec().glacial_legacy
        }
    }

    /// The climate regime at cell `i`, from its wandering latitude on a world that wraps in y.
    pub fn regime_cell(&self, zonal_lat: &[f32], i: usize) -> ClimateRegime {
        match zonal_lat.get(i) {
            Some(&lat) if self.wrap_y => zonal_regime(lat),
            _ => self.climate,
        }
    }

    pub fn spec_cell(&self, zonal_lat: &[f32], i: usize) -> RegimeSpec {
        match zonal_lat.get(i) {
            Some(&lat) if self.wrap_y => zonal_spec(lat),
            _ => self.climate.spec(),
        }
    }

    pub fn spec_at(&self, y: usize, h: usize) -> RegimeSpec {
        if self.wrap_y {
            zonal_spec(zonal_latitude(y, h))
        } else {
            self.climate.spec()
        }
    }
}

/// Scale for the first stage of play (ADR 0026, 0027): a band of people working a
/// valley region. 100 m cells; about a kilometre of relief; hills and valleys a few
/// kilometres apart on a 512-cell (about 50 km) map; one temperate climate.
pub mod band {
    pub const METRES_PER_CELL: f32 = 100.0;
    pub const LANDFORM_SCALE: f32 = 4.0;
    pub const RELIEF: f32 = 0.22;
    pub const LATITUDE_CENTRE: f32 = 0.5;
    pub const CLIMATE_SPAN: f32 = 0.06;
}

fn default_metres_per_cell() -> f32 {
    100.0
}

fn one() -> f32 {
    1.0
}

impl WorldParams {
    pub fn from_preset(preset: WorldPreset, seed: u64, players: u32) -> Self {
        match preset {
            WorldPreset::Archipelago => Self {
                preset,
                seed,
                width: 512,
                height: 256,
                summary_divisor: 2,
                wrap_x: true,
                wrap_y: false,
                players,
                land_fraction: 0.27,
                fragmentation: 0.88,
                ruggedness: 0.58,
                coastline_detail: 0.85,
                river_density: 0.35,
                resource_spread: 0.45,
                plate_count: 18,
                erosion_droplets: 35_000,
                max_attempts: 8,
                metres_per_cell: band::METRES_PER_CELL,
                landform_scale: band::LANDFORM_SCALE,
                relief: band::RELIEF,
                latitude_centre: band::LATITUDE_CENTRE,
                climate_span: band::CLIMATE_SPAN,
                climate: ClimateRegime::default(),
            },
            WorldPreset::Continents => Self {
                preset,
                seed,
                width: 512,
                height: 256,
                summary_divisor: 2,
                wrap_x: true,
                wrap_y: false,
                players,
                land_fraction: 0.42,
                fragmentation: 0.32,
                ruggedness: 0.62,
                coastline_detail: 0.68,
                river_density: 0.78,
                resource_spread: 0.55,
                plate_count: 16,
                erosion_droplets: 55_000,
                max_attempts: 8,
                metres_per_cell: band::METRES_PER_CELL,
                landform_scale: band::LANDFORM_SCALE,
                relief: band::RELIEF,
                latitude_centre: band::LATITUDE_CENTRE,
                climate_span: band::CLIMATE_SPAN,
                climate: ClimateRegime::default(),
            },
            WorldPreset::InlandSea => Self {
                preset,
                seed,
                width: 512,
                height: 256,
                summary_divisor: 2,
                wrap_x: false,
                wrap_y: false,
                players,
                land_fraction: 0.56,
                fragmentation: 0.22,
                ruggedness: 0.60,
                coastline_detail: 0.74,
                river_density: 0.72,
                resource_spread: 0.50,
                plate_count: 14,
                erosion_droplets: 55_000,
                max_attempts: 8,
                metres_per_cell: band::METRES_PER_CELL,
                landform_scale: band::LANDFORM_SCALE,
                relief: band::RELIEF,
                latitude_centre: band::LATITUDE_CENTRE,
                climate_span: band::CLIMATE_SPAN,
                climate: ClimateRegime::default(),
            },
            WorldPreset::Frontier => Self {
                preset,
                seed,
                width: 512,
                height: 256,
                summary_divisor: 2,
                wrap_x: true,
                wrap_y: false,
                players,
                land_fraction: 0.46,
                fragmentation: 0.48,
                ruggedness: 0.68,
                coastline_detail: 0.70,
                river_density: 0.65,
                resource_spread: 0.25,
                plate_count: 16,
                erosion_droplets: 50_000,
                max_attempts: 8,
                metres_per_cell: band::METRES_PER_CELL,
                landform_scale: band::LANDFORM_SCALE,
                relief: band::RELIEF,
                latitude_centre: band::LATITUDE_CENTRE,
                climate_span: band::CLIMATE_SPAN,
                climate: ClimateRegime::default(),
            },
        }
    }
}

/// Primary painterly surface material ID per pixel (*Noita*-style canvas).
/// Stored as `u8` in `terrain.bin`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialId {
    DeepOcean = 0,
    Ocean = 1,
    CoastalShelf = 2,
    InlandLake = 3,
    River = 4,
    SeaIce = 5,
    Sand = 6,
    Alluvium = 7,
    Marsh = 8,
    Grassland = 9,
    FarmlandPlain = 10,
    Savanna = 11,
    Steppe = 12,
    Desert = 13,
    TemperateForest = 14,
    TropicalRainforest = 15,
    BorealForest = 16,
    Tundra = 17,
    HighlandRock = 18,
    MountainPeak = 19,
    AlpineSnow = 20,
    GlacierIce = 21,
}

impl MaterialId {
    pub fn is_water(self) -> bool {
        matches!(
            self,
            Self::DeepOcean
                | Self::Ocean
                | Self::CoastalShelf
                | Self::InlandLake
                | Self::River
                | Self::SeaIce
        )
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::DeepOcean,
            1 => Self::Ocean,
            2 => Self::CoastalShelf,
            3 => Self::InlandLake,
            4 => Self::River,
            5 => Self::SeaIce,
            6 => Self::Sand,
            7 => Self::Alluvium,
            8 => Self::Marsh,
            9 => Self::Grassland,
            10 => Self::FarmlandPlain,
            11 => Self::Savanna,
            12 => Self::Steppe,
            13 => Self::Desert,
            14 => Self::TemperateForest,
            15 => Self::TropicalRainforest,
            16 => Self::BorealForest,
            17 => Self::Tundra,
            18 => Self::HighlandRock,
            19 => Self::MountainPeak,
            20 => Self::AlpineSnow,
            _ => Self::GlacierIce,
        }
    }
}

/// Coarser biome classification for gameplay/climate inspection (`u8`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BiomeId {
    Ocean = 0,
    Lake = 1,
    PolarIce = 2,
    Tundra = 3,
    BorealForest = 4,
    TemperateForest = 5,
    Grassland = 6,
    Steppe = 7,
    Desert = 8,
    Savanna = 9,
    TropicalRainforest = 10,
    Wetland = 11,
    Alpine = 12,
}

/// Compact terrain class for `sim`'s immutable `TerrainSummary` (`u8`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerrainClass {
    DeepWater = 0,
    CoastalWater = 1,
    InlandWater = 2,
    Plains = 3,
    Forest = 4,
    Marsh = 5,
    Desert = 6,
    Hills = 7,
    Mountains = 8,
    Ice = 9,
}

/// Resource bitmask stored per pixel in `terrain.bin` (`u8`).
pub mod resource_bits {
    pub const FOOD: u8 = 1 << 0;
    pub const TIMBER: u8 = 1 << 1;
    pub const STONE: u8 = 1 << 2;
    pub const IRON: u8 = 1 << 3;
    /// Industrial-era deposit present from turn 1 (ADR 0020).
    pub const COAL: u8 = 1 << 4;
    /// Modern-era deposit present from turn 1 (ADR 0020).
    pub const OIL: u8 = 1 << 5;
}

/// Pixel diagnostic/gameplay flags stored in `terrain.bin` (`u8`).
pub mod cell_flags {
    pub const IS_LAND: u8 = 1 << 0;
    pub const IS_COAST: u8 = 1 << 1;
    pub const IS_RIVER: u8 = 1 << 2;
    pub const IS_ESTUARY: u8 = 1 << 3;
    pub const IS_HARBOUR_SITE: u8 = 1 << 4;
    pub const IS_STRAIT: u8 = 1 << 5;
    pub const IS_PASS: u8 = 1 << 6;
    pub const SEASONAL_ICE: u8 = 1 << 7;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaceKind {
    Harbour,
    RiverMouth,
    InlandHub,
    Strait,
    Pass,
    SeaZone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RouteKind {
    SeaLane,
    CoastalLane,
    River,
    LandRoad,
    MountainPass,
    /// Diagnostic candidate canal recognized from narrow low isthmuses.
    CandidateCanal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResourceKind {
    Food,
    Timber,
    Stone,
    Iron,
    Coal,
    Oil,
}

/// Tectonic plate summary exported for diagnostics and rendering overlays.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlateInfo {
    pub id: u16,
    pub oceanic: bool,
    pub center_x: f32,
    pub center_y: f32,
    pub vel_x: f32,
    pub vel_y: f32,
    pub base_elevation: f32,
    pub cell_count: u32,
}

/// Water basin summary (ocean, inland sea, or lake).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BasinInfo {
    pub id: u32,
    pub is_ocean: bool,
    pub is_inland_sea: bool,
    pub water_level_m: f32,
    pub cell_count: u32,
    pub touch_border: bool,
}

/// Extracted place node in `SimWorld` paired with pixel anchor in `WorldGeometry`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Place {
    pub id: u32,
    pub kind: PlaceKind,
    pub x: u16,
    pub y: u16,
    pub elevation_m: f32,
    /// Primary water basin if coastal/sea/river mouth.
    pub basin_id: u32,
    /// Integer harbour/logistics capacity (0 for non-port passes/sea zones if unbuilt).
    pub capacity: u16,
    /// Quality/shelter score (0..=100) for harbours, straits, passes.
    pub score: u16,
    /// Aggregate resource richness reachable near this place.
    pub resources: ResourceSummary,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ResourceSummary {
    pub food: u16,
    pub timber: u16,
    pub stone: u16,
    pub iron: u16,
    pub coal: u16,
    pub oil: u16,
}

/// Extracted route edge in `SimWorld`, linked to its exact pixel polyline in `WorldGeometry`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Route {
    pub id: u32,
    pub kind: RouteKind,
    pub a: u32,
    pub b: u32,
    /// Logical travel length in integer turns/cost units.
    pub length: u16,
    /// Route throughput capacity (integer units).
    pub capacity: u16,
    /// Risk score (0..=100, higher in open sea or rugged mountain passes).
    pub risk: u16,
    /// True if northern ice closes the route seasonally.
    pub seasonal_closure: bool,
    /// Estimated integer construction cost (for canals / upgrades).
    pub build_cost: u32,
    /// Peak elevation along the polyline (metres).
    pub max_elevation_m: f32,
    /// Pixel path along the terrain raster: `[[x, y], ...]`.
    pub path: Vec<[u16; 2]>,
}

/// Diagnostic detail for a recognized candidate canal isthmus.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateCanal {
    pub id: u32,
    pub start: [u16; 2],
    pub end: [u16; 2],
    pub basin_a: u32,
    pub basin_b: u32,
    pub length_px: u32,
    pub max_elevation_m: f32,
    pub estimated_cost: u32,
    /// Sea detour length divided by canal length (`> 1.0`, higher = better shortcut).
    pub shortcut_ratio: f32,
    /// Suggested lock steps if crossing hills above sea level.
    pub estimated_locks: u8,
    pub path: Vec<[u16; 2]>,
    pub elevation_profile_m: Vec<f32>,
}

/// What separates two neighbouring parcels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParcelEdgeKind {
    /// Open land: nothing in the way.
    Open,
    /// A river runs along the edge (a barrier until bridges, ADR 0020).
    River,
    /// The edge follows high ground between the two parcels.
    Ridge,
    /// Land meets water.
    Coast,
    /// Between two water parcels.
    Sea,
}

/// A parcel: a small natural area of land or water (a few dozen cells of land, more of
/// water), bounded where possible by rivers, ridges and coasts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParcelInfo {
    pub id: u32,
    pub water: bool,
    pub cells: u32,
    /// A cell inside the parcel (its seed).
    pub x: u16,
    pub y: u16,
    pub mean_elevation_m: f32,
}

/// Two parcels that share a border, with the border's length in cell sides.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParcelEdge {
    pub a: u32,
    pub b: u32,
    pub kind: ParcelEdgeKind,
    pub length: u32,
}

/// Candidate nation starting location with multi-era fairness metrics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartSite {
    pub player_slot: u32,
    pub place_id: u32,
    pub x: u16,
    pub y: u16,
    pub early_score: f32,
    pub industrial_score: f32,
    pub modern_score: f32,
    pub overall_score: f32,
    pub nearby_resources: ResourceSummary,
}

/// Validation checks from ADR 0019.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationReport {
    pub passed: bool,
    pub attempt: u32,
    pub land_fraction_actual: f32,
    pub viable_starts: bool,
    pub all_starts_connected: bool,
    pub has_choke_points: bool,
    pub fairness_spread: f32,
    pub fairness_tolerance: f32,
    pub warnings: Vec<String>,
}

/// Aggregate world statistics for quick inspection and regression tests.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldStats {
    pub land_cells: u32,
    pub water_cells: u32,
    pub river_cells: u32,
    pub estuary_cells: u32,
    pub lake_count: u32,
    pub harbour_count: u32,
    pub river_mouth_count: u32,
    pub inland_hub_count: u32,
    pub strait_count: u32,
    pub pass_count: u32,
    pub sea_zone_count: u32,
    pub route_count: u32,
    pub canal_candidate_count: u32,
    pub elevation_min_m: f32,
    pub elevation_max_m: f32,
    pub river_drains_to_ocean_pct: f32,
    pub biome_counts: Vec<(String, u32)>,
    pub resource_cell_counts: ResourceSummary,
}

/// Top-level JSON manifest written to `world.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldManifest {
    pub generator_version: u32,
    pub params: WorldParams,
    pub chosen_seed: u64,
    pub sea_level_m: f32,
    pub terrain_bin: String,
    pub terrain_summary_bin: String,
    pub terrain_bin_fields: Vec<String>,
    pub summary_width: u32,
    pub summary_height: u32,
    pub validation: ValidationReport,
    pub stats: WorldStats,
    pub plates: Vec<PlateInfo>,
    pub basins: Vec<BasinInfo>,
    pub places: Vec<Place>,
    pub routes: Vec<Route>,
    pub candidate_canals: Vec<CandidateCanal>,
    pub starts: Vec<StartSite>,
    pub parcels: Vec<ParcelInfo>,
    pub parcel_edges: Vec<ParcelEdge>,
    /// Rock forms smaller than a cell (sea stacks, tors), drawn as solids (`landmarks.rs`).
    #[serde(default)]
    pub rock_forms: Vec<crate::landmarks::RockForm>,
}
