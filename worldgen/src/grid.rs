//! Flat 2D raster grid holding every generated layer, with wrap-aware indexing.

use crate::types::{BasinInfo, BiomeId, MaterialId, PlateInfo};

/// Complete generated raster state before export.
#[derive(Debug, Clone)]
pub struct WorldGrid {
    pub width: usize,
    pub height: usize,
    pub wrap_x: bool,
    /// The world also wraps top to bottom (a torus).
    pub wrap_y: bool,
    /// On a world that wraps in y: each cell's latitude (0 equator .. 1 pole), with the
    /// climate belts' edges wandering so no boundary is a straight row. Empty otherwise.
    pub zonal_lat: Vec<f32>,
    /// Places made on purpose for play (coast.rs).
    pub places: Vec<crate::coast::Place>,
    pub sea_level_m: f32,

    /// Physical terrain height in metres (roughly -5000..+5500).
    pub elevation_m: Vec<f32>,
    /// Water surface height in metres (sea level on ocean, raised on inland lakes).
    pub water_level_m: Vec<f32>,
    /// Distance below water surface (positive metres in water, 0 on land).
    pub bathymetry_m: Vec<f32>,
    /// Local slope magnitude in metres per pixel (for hillshade / pass / harbour checks).
    pub slope: Vec<f32>,
    /// Temperature in degrees Celsius.
    pub temperature_c: Vec<f32>,
    /// Normalized annual moisture / precipitation in [0, 1].
    pub moisture: Vec<f32>,
    /// Prevailing wind vector (x = east, y = south).
    pub wind_x: Vec<f32>,
    pub wind_y: Vec<f32>,

    /// D8 flow direction (0..7 clockwise from E; 255 = sink / ocean).
    pub flow_dir: Vec<u8>,
    /// Upstream drainage cell count.
    pub flow_accum: Vec<u32>,

    pub plate_id: Vec<u16>,
    pub basin_id: Vec<u32>,
    pub material_id: Vec<MaterialId>,
    pub biome_id: Vec<BiomeId>,
    pub resource_mask: Vec<u8>,
    pub flags: Vec<u8>,
    pub shade_seed: Vec<u8>,
    /// Parcel each cell belongs to (see `parcels.rs`).
    pub parcel_id: Vec<u32>,
    /// What grows on each cell (see `cover.rs`).
    pub land_cover: crate::cover::LandCover,
    /// Bedrock at the surface (`geology::Rock`).
    pub rock: Vec<u8>,
    /// Annual precipitation (mm).
    pub precip_mm: Vec<f32>,
    /// Mean temperature of the warmest month (°C), with aspect.
    pub warm_month_c: Vec<f32>,
    /// Mean temperature of the coldest month (°C), with frost pockets and exposure.
    pub cold_month_c: Vec<f32>,
    /// Sun exposure from aspect and slope: 0 shaded, 128 flat, 255 sun-facing.
    pub heat_load: Vec<u8>,
    /// Wind exposure: 0 sheltered hollow, 255 bare summit.
    pub exposure: Vec<u8>,
    /// Cold-air pooling (frost pocket strength), 0..255.
    pub cold_pool: Vec<u8>,
    /// Surficial deposit over bedrock (`landscape::Deposit`).
    pub deposit: Vec<u8>,
    /// Soil texture (`geology::Texture`).
    pub soil_texture: Vec<u8>,
    /// Soil base status: 0 strongly acid .. 255 lime-rich.
    pub soil_base: Vec<u8>,
    /// Soil depth in decimetres (0 = bare rock).
    pub soil_depth: Vec<u8>,
    /// Soil drainage: 0 excessive, 1 free, 2 moderate, 3 poor, 4 waterlogged.
    pub drainage: Vec<u8>,
    /// Flooding: 0 never, 1 occasional, 2 frequent, 3 tidal.
    pub flood: Vec<u8>,
    /// Landform element (`landscape::Landform`).
    pub landform: Vec<u8>,
    /// Potential natural habitat (`landscape::Habitat`).
    pub habitat: Vec<u8>,

    pub plates: Vec<PlateInfo>,
    pub basins: Vec<BasinInfo>,
}

/// D8 offsets: E, SE, S, SW, W, NW, N, NE.
pub const D8_DX: [i32; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
pub const D8_DY: [i32; 8] = [0, 1, 1, 1, 0, -1, -1, -1];
pub const D8_DIST: [f32; 8] = [
    1.0,
    std::f32::consts::SQRT_2,
    1.0,
    std::f32::consts::SQRT_2,
    1.0,
    std::f32::consts::SQRT_2,
    1.0,
    std::f32::consts::SQRT_2,
];

/// Where in its cell the land at (x, y) drains from: anywhere, as an offset from the middle
/// (-0.5..0.5 cells). Water runs between
/// these scattered points, not between cell middles: on a perfect grid the steepest of the eight
/// ways down an even slope is the same one in every cell, so valleys ran dead straight along the
/// grid and met at square corners. (Integer hash, so it is the same on every platform.)
fn drain_point(x: usize, y: usize) -> [f32; 2] {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    [h & 0xFFFF, h >> 16].map(|v| v as f32 / 65_535.0 - 0.5)
}

/// How far water runs from cell (x, y) to its neighbour (nx, ny), `d` steps of D8 away (cells).
pub fn drain_dist(x: usize, y: usize, d: usize, nx: usize, ny: usize) -> f32 {
    let (a, b) = (drain_point(x, y), drain_point(nx, ny));
    let dx = D8_DX[d] as f32 + b[0] - a[0];
    let dy = D8_DY[d] as f32 + b[1] - a[1];
    (dx * dx + dy * dy).sqrt()
}

/// 4-connected cardinal offsets: E, S, W, N.
pub const D4_DX: [i32; 4] = [1, 0, -1, 0];
pub const D4_DY: [i32; 4] = [0, 1, 0, -1];

impl WorldGrid {
    pub fn new(width: usize, height: usize, wrap_x: bool, wrap_y: bool) -> Self {
        let len = width * height;
        Self {
            width,
            height,
            wrap_x,
            wrap_y,
            zonal_lat: Vec::new(),
            places: Vec::new(),
            sea_level_m: 0.0,
            elevation_m: vec![0.0; len],
            water_level_m: vec![0.0; len],
            bathymetry_m: vec![0.0; len],
            slope: vec![0.0; len],
            temperature_c: vec![0.0; len],
            moisture: vec![0.0; len],
            wind_x: vec![0.0; len],
            wind_y: vec![0.0; len],
            flow_dir: vec![255; len],
            flow_accum: vec![1; len],
            plate_id: vec![0; len],
            basin_id: vec![0; len],
            material_id: vec![MaterialId::Ocean; len],
            biome_id: vec![BiomeId::Ocean; len],
            resource_mask: vec![0; len],
            flags: vec![0; len],
            shade_seed: vec![0; len],
            parcel_id: vec![0; len],
            land_cover: crate::cover::LandCover::new(len),
            rock: vec![0; len],
            precip_mm: vec![0.0; len],
            warm_month_c: vec![0.0; len],
            cold_month_c: vec![0.0; len],
            heat_load: vec![128; len],
            exposure: vec![0; len],
            cold_pool: vec![0; len],
            deposit: vec![0; len],
            soil_texture: vec![0; len],
            soil_base: vec![0; len],
            soil_depth: vec![0; len],
            drainage: vec![0; len],
            flood: vec![0; len],
            landform: vec![0; len],
            habitat: vec![0; len],
            plates: Vec::new(),
            basins: Vec::new(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.width * self.height
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn idx(&self, x: usize, y: usize) -> usize {
        y * self.width + x
    }

    #[inline]
    pub fn coords(&self, i: usize) -> (usize, usize) {
        (i % self.width, i / self.width)
    }

    #[inline]
    pub fn step(&self, x: usize, y: usize, dx: i32, dy: i32) -> Option<(usize, usize)> {
        let mut ny = y as i32 + dy;
        if self.wrap_y {
            ny = ny.rem_euclid(self.height as i32);
        } else if ny < 0 || ny >= self.height as i32 {
            return None;
        }
        let mut nx = x as i32 + dx;
        if self.wrap_x {
            nx = nx.rem_euclid(self.width as i32);
        } else if nx < 0 || nx >= self.width as i32 {
            return None;
        }
        Some((nx as usize, ny as usize))
    }

    /// Shortest horizontal signed delta from `x0` to `x1` (respecting `wrap_x`).
    #[inline]
    pub fn delta_x(&self, x0: f32, x1: f32) -> f32 {
        let mut dx = x1 - x0;
        if self.wrap_x {
            let w = self.width as f32;
            if dx > w * 0.5 {
                dx -= w;
            } else if dx < -w * 0.5 {
                dx += w;
            }
        }
        dx
    }

    /// Shortest vertical signed delta from `y0` to `y1` (respecting `wrap_y`).
    #[inline]
    pub fn delta_y(&self, y0: f32, y1: f32) -> f32 {
        let mut dy = y1 - y0;
        if self.wrap_y {
            let h = self.height as f32;
            if dy > h * 0.5 {
                dy -= h;
            } else if dy < -h * 0.5 {
                dy += h;
            }
        }
        dy
    }

    /// Whether `(x, y)` is on a map edge that does not wrap (water drains off it).
    #[inline]
    pub fn on_open_edge(&self, x: usize, y: usize) -> bool {
        (!self.wrap_y && (y == 0 || y == self.height - 1))
            || (!self.wrap_x && (x == 0 || x == self.width - 1))
    }

    /// The wrapped axes, for noise.
    #[inline]
    pub fn wrap(&self) -> crate::noise::Wrap {
        crate::noise::Wrap {
            x: self.wrap_x,
            y: self.wrap_y,
        }
    }

    #[inline]
    pub fn dist_sq(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
        let dx = self.delta_x(x0, x1);
        let dy = self.delta_y(y0, y1);
        dx * dx + dy * dy
    }

    #[inline]
    pub fn is_land(&self, i: usize) -> bool {
        self.elevation_m[i] >= self.sea_level_m
    }

    /// Sample elevation bilinearly for smooth hydraulic erosion droplets.
    pub fn sample_elevation_bilinear(&self, x: f32, y: f32) -> f32 {
        let w = self.width as i32;
        let h = self.height as i32;
        let fy = if self.wrap_y {
            y.rem_euclid(h as f32)
        } else {
            y.clamp(0.0, (h - 1) as f32)
        };
        let fx = if self.wrap_x {
            x.rem_euclid(w as f32)
        } else {
            x.clamp(0.0, (w - 1) as f32)
        };
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let x1 = if self.wrap_x {
            (x0 + 1).rem_euclid(w)
        } else {
            (x0 + 1).min(w - 1)
        };
        let y1 = if self.wrap_y {
            (y0 + 1).rem_euclid(h)
        } else {
            (y0 + 1).min(h - 1)
        };

        let e00 = self.elevation_m[y0 as usize * self.width + x0 as usize];
        let e10 = self.elevation_m[y0 as usize * self.width + x1 as usize];
        let e01 = self.elevation_m[y1 as usize * self.width + x0 as usize];
        let e11 = self.elevation_m[y1 as usize * self.width + x1 as usize];

        let top = e00 + (e10 - e00) * tx;
        let bot = e01 + (e11 - e01) * tx;
        top + (bot - top) * ty
    }

    /// Recompute slope magnitude using central differences.
    pub fn compute_slope(&mut self) {
        let w = self.width;
        let h = self.height;
        for y in 0..h {
            for x in 0..w {
                let xl = if self.wrap_x {
                    (x + w - 1) % w
                } else {
                    x.saturating_sub(1)
                };
                let xr = if self.wrap_x {
                    (x + 1) % w
                } else {
                    (x + 1).min(w - 1)
                };
                let yu = if self.wrap_y { (y + h - 1) % h } else { y.saturating_sub(1) };
                let yd = if self.wrap_y { (y + 1) % h } else { (y + 1).min(h - 1) };
                let dx = (self.elevation_m[y * w + xr] - self.elevation_m[y * w + xl]) * 0.5;
                let dy = (self.elevation_m[yd * w + x] - self.elevation_m[yu * w + x]) * 0.5;
                self.slope[y * w + x] = (dx * dx + dy * dy).sqrt();
            }
        }
    }
}
