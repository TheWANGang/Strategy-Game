//! Reads generated worlds through the exported format (`worldgen/FORMAT.md`), never through
//! `worldgen`'s internal types, so the format stays the contract (ADR 0024).

use serde::Deserialize;

/// Cell flag bits from `FORMAT.md`.
pub mod flags {
    pub const IS_LAND: u8 = 1 << 0;
    pub const IS_COAST: u8 = 1 << 1;
    pub const IS_RIVER: u8 = 1 << 2;
    pub const IS_ESTUARY: u8 = 1 << 3;
    pub const IS_HARBOUR_SITE: u8 = 1 << 4;
    pub const IS_STRAIT: u8 = 1 << 5;
    pub const IS_PASS: u8 = 1 << 6;
    pub const SEASONAL_ICE: u8 = 1 << 7;
}

pub const MATERIAL_NAMES: [&str; 22] = [
    "Deep ocean",
    "Ocean",
    "Coastal shelf",
    "Inland lake",
    "River",
    "Sea ice",
    "Sand",
    "Alluvium",
    "Marsh",
    "Grassland",
    "Farmland plain",
    "Savanna",
    "Steppe",
    "Desert",
    "Temperate forest",
    "Tropical rainforest",
    "Boreal forest",
    "Tundra",
    "Highland rock",
    "Mountain peak",
    "Alpine snow",
    "Glacier ice",
];

pub const BIOME_NAMES: [&str; 13] = [
    "Ocean",
    "Lake",
    "Polar ice",
    "Tundra",
    "Boreal forest",
    "Temperate forest",
    "Grassland",
    "Steppe",
    "Desert",
    "Savanna",
    "Tropical rainforest",
    "Wetland",
    "Alpine",
];

pub const RESOURCE_NAMES: [&str; 6] = ["food", "timber", "stone", "iron", "coal", "oil"];

/// The full-resolution raster from `terrain.bin`.
#[derive(Debug, Clone)]
pub struct Terrain {
    pub width: usize,
    pub height: usize,
    pub wrap_x: bool,
    pub sea_level_m: f32,
    pub elevation_m: Vec<f32>,
    pub water_level_m: Vec<f32>,
    pub bathymetry_m: Vec<f32>,
    pub slope: Vec<f32>,
    pub temperature_c: Vec<f32>,
    pub moisture: Vec<f32>,
    pub wind_x: Vec<f32>,
    pub wind_y: Vec<f32>,
    pub flow_accum: Vec<u32>,
    pub basin_id: Vec<u32>,
    pub plate_id: Vec<u16>,
    pub flow_dir: Vec<u8>,
    pub material_id: Vec<u8>,
    pub biome_id: Vec<u8>,
    pub resource_mask: Vec<u8>,
    pub flags: Vec<u8>,
    pub shade_seed: Vec<u8>,
    pub parcel_id: Vec<u32>,
    /// Land cover (worldgen `cover.rs`): what grows on each cell.
    pub cover: Vec<u8>,
    pub canopy: Vec<u8>,
    pub species_a: Vec<u8>,
    pub species_b: Vec<u8>,
    pub species_mix: Vec<u8>,
    pub stand_age: Vec<u8>,
    /// Landscape (worldgen `geology.rs`, `climate.rs`, `landscape.rs`): the site under
    /// the cover. See `worldgen/FORMAT.md` for the enums.
    pub precip_mm: Vec<f32>,
    pub warm_month_c: Vec<f32>,
    pub cold_month_c: Vec<f32>,
    pub rock: Vec<u8>,
    pub deposit: Vec<u8>,
    pub soil_texture: Vec<u8>,
    pub soil_base: Vec<u8>,
    pub soil_depth: Vec<u8>,
    pub drainage: Vec<u8>,
    pub flood: Vec<u8>,
    pub landform: Vec<u8>,
    pub habitat: Vec<u8>,
    pub heat_load: Vec<u8>,
    pub exposure: Vec<u8>,
    pub cold_pool: Vec<u8>,
}

impl Terrain {
    pub fn index(&self, x: i64, y: i64) -> Option<usize> {
        if y < 0 || y >= self.height as i64 {
            return None;
        }
        let x = if self.wrap_x {
            x.rem_euclid(self.width as i64)
        } else if x < 0 || x >= self.width as i64 {
            return None;
        } else {
            x
        };
        Some(y as usize * self.width + x as usize)
    }

    pub fn is_land(&self, i: usize) -> bool {
        self.flags[i] & flags::IS_LAND != 0
    }

    /// Height of the visible surface in metres: water surface for water, ground for land.
    pub fn surface_m(&self, i: usize) -> f32 {
        if self.is_land(i) {
            self.elevation_m[i]
        } else {
            self.water_level_m[i]
        }
    }
}

#[derive(Debug)]
pub struct FormatError(pub String);

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.bytes.len())
            .ok_or_else(|| FormatError("terrain.bin is truncated".into()))?;
        let s = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, FormatError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f32(&mut self) -> Result<f32, FormatError> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn f32s(&mut self, n: usize) -> Result<Vec<f32>, FormatError> {
        Ok(self
            .take(n * 4)?
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect())
    }
    fn u32s(&mut self, n: usize) -> Result<Vec<u32>, FormatError> {
        Ok(self
            .take(n * 4)?
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect())
    }
    fn u16s(&mut self, n: usize) -> Result<Vec<u16>, FormatError> {
        Ok(self
            .take(n * 2)?
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect())
    }
    fn u8s(&mut self, n: usize) -> Result<Vec<u8>, FormatError> {
        Ok(self.take(n)?.to_vec())
    }
}

/// Parse `terrain.bin` (`SGWTERR1`).
pub fn parse_terrain_bin(bytes: &[u8]) -> Result<Terrain, FormatError> {
    let mut r = Reader { bytes, pos: 0 };
    if r.take(8)? != b"SGWTERR1" {
        return Err(FormatError(
            "terrain.bin: bad magic (expected SGWTERR1)".into(),
        ));
    }
    let version = r.u32()?;
    if version != 3 {
        return Err(FormatError(format!(
            "terrain.bin: unsupported generator_version {version}"
        )));
    }
    let width = r.u32()? as usize;
    let height = r.u32()? as usize;
    let header_flags = r.u32()?;
    let sea_level_m = r.f32()?;
    let _reserved = r.u32()?;
    let n = width
        .checked_mul(height)
        .ok_or_else(|| FormatError("terrain.bin: size overflow".into()))?;
    let expected = 32 + 82 * n;
    if bytes.len() != expected {
        return Err(FormatError(format!(
            "terrain.bin: expected {expected} bytes for {width}x{height}, got {}",
            bytes.len()
        )));
    }
    Ok(Terrain {
        width,
        height,
        wrap_x: header_flags & 1 != 0,
        sea_level_m,
        elevation_m: r.f32s(n)?,
        water_level_m: r.f32s(n)?,
        bathymetry_m: r.f32s(n)?,
        slope: r.f32s(n)?,
        temperature_c: r.f32s(n)?,
        moisture: r.f32s(n)?,
        wind_x: r.f32s(n)?,
        wind_y: r.f32s(n)?,
        flow_accum: r.u32s(n)?,
        basin_id: r.u32s(n)?,
        plate_id: r.u16s(n)?,
        flow_dir: r.u8s(n)?,
        material_id: r.u8s(n)?,
        biome_id: r.u8s(n)?,
        resource_mask: r.u8s(n)?,
        flags: r.u8s(n)?,
        shade_seed: r.u8s(n)?,
        parcel_id: r.u32s(n)?,
        cover: r.u8s(n)?,
        canopy: r.u8s(n)?,
        species_a: r.u8s(n)?,
        species_b: r.u8s(n)?,
        species_mix: r.u8s(n)?,
        stand_age: r.u8s(n)?,
        precip_mm: r.f32s(n)?,
        warm_month_c: r.f32s(n)?,
        cold_month_c: r.f32s(n)?,
        rock: r.u8s(n)?,
        deposit: r.u8s(n)?,
        soil_texture: r.u8s(n)?,
        soil_base: r.u8s(n)?,
        soil_depth: r.u8s(n)?,
        drainage: r.u8s(n)?,
        flood: r.u8s(n)?,
        landform: r.u8s(n)?,
        habitat: r.u8s(n)?,
        heat_load: r.u8s(n)?,
        exposure: r.u8s(n)?,
        cold_pool: r.u8s(n)?,
    })
}

// --- world.json: only the parts the viewer uses. Unknown fields are ignored. ---

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub generator_version: u32,
    pub chosen_seed: u64,
    pub params: Params,
    pub validation: Validation,
    pub stats: Stats,
    #[serde(default)]
    pub plates: Vec<Plate>,
    #[serde(default)]
    pub places: Vec<Place>,
    #[serde(default)]
    pub routes: Vec<Route>,
    #[serde(default)]
    pub candidate_canals: Vec<Canal>,
    #[serde(default)]
    pub starts: Vec<Start>,
    #[serde(default)]
    pub parcels: Vec<Parcel>,
    #[serde(default)]
    pub parcel_edges: Vec<ParcelEdge>,
    #[serde(default)]
    pub rock_forms: Vec<RockForm>,
}

/// A rock form smaller than a cell (worldgen landmarks.rs): a sea stack or a tor.
#[derive(Debug, Clone, Deserialize)]
pub struct RockForm {
    pub kind: RockKind,
    /// Position in cells (fractional).
    pub x: f32,
    pub y: f32,
    pub radius_m: f32,
    /// Top above sea level (stack) or above its ground (tor).
    pub height_m: f32,
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RockKind {
    Stack,
    Tor,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Parcel {
    pub id: u32,
    pub water: bool,
    pub cells: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum ParcelEdgeKind {
    Open,
    River,
    Ridge,
    Coast,
    Sea,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ParcelEdge {
    pub a: u32,
    pub b: u32,
    pub kind: ParcelEdgeKind,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Params {
    pub preset: String,
    pub width: u32,
    pub height: u32,
    pub players: u32,
    #[serde(default = "default_metres_per_cell")]
    pub metres_per_cell: f32,
}

fn default_metres_per_cell() -> f32 {
    100.0
}

/// The scale a world is generated at (ADR 0026). Defaults suit the first stage of play.
#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
pub struct Shape {
    pub metres_per_cell: f32,
    /// Hills and valleys across the map (1.0 = one continent's worth).
    pub landform: f32,
    /// Multiplies all heights and depths (1.0 = land up to about 5 km).
    pub relief: f32,
    /// 0 = gentle, 1 = dramatic; `None` keeps the preset's.
    pub ruggedness: Option<f32>,
    /// Latitude at the middle of the map (0 = equator, 1 = pole).
    pub latitude: f32,
    /// How far the climate changes from top to bottom of the map.
    pub climate_span: f32,
}

impl Default for Shape {
    fn default() -> Self {
        use worldgen::types::band;
        Self {
            metres_per_cell: band::METRES_PER_CELL,
            landform: band::LANDFORM_SCALE,
            relief: band::RELIEF,
            ruggedness: None,
            latitude: band::LATITUDE_CENTRE,
            climate_span: band::CLIMATE_SPAN,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Validation {
    pub passed: bool,
    pub attempt: u32,
    pub land_fraction_actual: f32,
    pub fairness_spread: f32,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Stats {
    pub land_cells: u32,
    pub water_cells: u32,
    pub lake_count: u32,
    pub harbour_count: u32,
    pub strait_count: u32,
    pub pass_count: u32,
    pub route_count: u32,
    pub canal_candidate_count: u32,
    pub elevation_min_m: f32,
    pub elevation_max_m: f32,
    pub river_drains_to_ocean_pct: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Plate {
    pub id: u16,
    pub oceanic: bool,
    pub center_x: f32,
    pub center_y: f32,
    pub vel_x: f32,
    pub vel_y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum PlaceKind {
    Harbour,
    RiverMouth,
    InlandHub,
    Strait,
    Pass,
    SeaZone,
}

impl PlaceKind {
    pub const ALL: [Self; 6] = [
        Self::Harbour,
        Self::RiverMouth,
        Self::InlandHub,
        Self::Strait,
        Self::Pass,
        Self::SeaZone,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Harbour => "Harbour",
            Self::RiverMouth => "River mouth",
            Self::InlandHub => "Inland hub",
            Self::Strait => "Strait",
            Self::Pass => "Pass",
            Self::SeaZone => "Sea zone",
        }
    }
    pub fn color(self) -> [u8; 3] {
        match self {
            Self::Harbour => [255, 214, 92],
            Self::RiverMouth => [120, 220, 255],
            Self::InlandHub => [255, 140, 90],
            Self::Strait => [255, 90, 200],
            Self::Pass => [230, 230, 230],
            Self::SeaZone => [90, 150, 255],
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Place {
    pub id: u32,
    pub kind: PlaceKind,
    pub x: u16,
    pub y: u16,
    pub elevation_m: f32,
    pub capacity: u16,
    pub score: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum RouteKind {
    SeaLane,
    CoastalLane,
    River,
    LandRoad,
    MountainPass,
    CandidateCanal,
}

impl RouteKind {
    pub const ALL: [Self; 6] = [
        Self::SeaLane,
        Self::CoastalLane,
        Self::River,
        Self::LandRoad,
        Self::MountainPass,
        Self::CandidateCanal,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::SeaLane => "Sea lane",
            Self::CoastalLane => "Coastal lane",
            Self::River => "River",
            Self::LandRoad => "Land road",
            Self::MountainPass => "Mountain pass",
            Self::CandidateCanal => "Candidate canal",
        }
    }
    pub fn color(self) -> [u8; 3] {
        match self {
            Self::SeaLane => [200, 235, 255],
            Self::CoastalLane => [130, 255, 230],
            Self::River => [90, 200, 255],
            Self::LandRoad => [255, 220, 150],
            Self::MountainPass => [255, 120, 80],
            Self::CandidateCanal => [255, 80, 255],
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Route {
    pub id: u32,
    pub kind: RouteKind,
    pub a: u32,
    pub b: u32,
    pub length: u16,
    pub capacity: u16,
    pub risk: u16,
    pub seasonal_closure: bool,
    pub path: Vec<[u16; 2]>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Canal {
    pub id: u32,
    pub length_px: u32,
    pub max_elevation_m: f32,
    pub estimated_locks: u8,
    pub shortcut_ratio: f32,
    pub path: Vec<[u16; 2]>,
    pub elevation_profile_m: Vec<f32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Start {
    pub player_slot: u32,
    pub x: u16,
    pub y: u16,
    pub early_score: f32,
    pub industrial_score: f32,
    pub modern_score: f32,
    pub overall_score: f32,
}

pub fn parse_world_json(s: &str) -> Result<Manifest, FormatError> {
    serde_json::from_str(s).map_err(|e| FormatError(format!("world.json: {e}")))
}

/// A world as the viewer sees it: the raster plus the manifest.
#[derive(Debug, Clone)]
pub struct World {
    pub terrain: Terrain,
    pub manifest: Manifest,
}

impl World {
    pub fn parse(terrain_bin: &[u8], world_json: &str) -> Result<Self, FormatError> {
        let terrain = parse_terrain_bin(terrain_bin)?;
        let manifest = parse_world_json(world_json)?;
        Ok(Self { terrain, manifest })
    }
}

/// How much room a world gives its players: its land grows with them.
pub const ROOMS: [&str; 3] = ["Snug", "Normal", "Roomy"];

/// Land per player at "Normal" room, in cells (70 km² at 100 m cells): a home valley
/// within about 4 km of the settlement, plus as much again to contest.
const LAND_PER_PLAYER: f64 = 7_000.0;

/// The world's size (square, in cells) for its land share and number of players.
pub fn world_size(land_fraction: f32, players: u32, room: usize) -> (u32, u32) {
    let share = [0.6, 1.0, 1.6][room.min(ROOMS.len() - 1)];
    let cells =
        f64::from(players.max(2)) * LAND_PER_PLAYER * share / f64::from(land_fraction.max(0.1));
    let side = ((cells.sqrt() / 16.0).round() as u32 * 16).clamp(160, 640);
    (side, side)
}

/// Generate a world in-process and read it back through the exported format.
pub fn generate(
    preset: &str,
    seed: u64,
    players: u32,
    room: usize,
    shape: &Shape,
) -> Result<World, FormatError> {
    use worldgen::types::{WorldParams, WorldPreset};
    let preset = WorldPreset::parse(preset)
        .ok_or_else(|| FormatError(format!("unknown preset {preset}")))?;
    let mut params = WorldParams::from_preset(preset, seed, players);
    let size = world_size(params.land_fraction, players, room);
    let area_scale = (size.0 as f64 * size.1 as f64) / (params.width as f64 * params.height as f64);
    params.width = size.0;
    params.height = size.1;
    params.metres_per_cell = shape.metres_per_cell;
    params.landform_scale = shape.landform;
    params.relief = shape.relief;
    params.latitude_centre = shape.latitude;
    params.climate_span = shape.climate_span;
    if let Some(r) = shape.ruggedness {
        params.ruggedness = r;
    }
    // Worlds don't wrap east to west: they are bounded regions, not globes.
    params.wrap_x = false;
    // Keep erosion density per cell roughly constant as the world grows.
    params.erosion_droplets = (params.erosion_droplets as f64 * area_scale) as u32;
    let generated = worldgen::generate_world(&params);
    let encoded = worldgen::export::encode_world(&generated.grid, &generated.manifest)
        .map_err(|e| FormatError(format!("encode: {e}")))?;
    World::parse(&encoded.terrain_bin, &encoded.world_json)
}

pub const PRESETS: [&str; 4] = ["archipelago", "continents", "inland-sea", "frontier"];
