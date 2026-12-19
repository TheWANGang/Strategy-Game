//! The detail field (ADR 0028): about 1 m ground, materials, rivers and plants for a chunk
//! of the world, generated from the coarse grid and the seed. The same inputs always give
//! the same chunk, and neighbouring chunks agree where they meet because everything is
//! computed from absolute positions in the world.

use crate::grid::{D8_DX, D8_DY};
use crate::noise::GradientNoise;
use crate::types::cell_flags as flags;

/// The coarse world the detail is generated from (one value per 100 m cell, or whatever
/// `metres_per_cell` says).
#[derive(Debug, Clone, Copy)]
pub struct Coarse<'a> {
    pub width: usize,
    pub height: usize,
    pub metres_per_cell: f32,
    pub seed: u64,
    pub elevation_m: &'a [f32],
    pub water_level_m: &'a [f32],
    pub material_id: &'a [u8],
    pub moisture: &'a [f32],
    pub temperature_c: &'a [f32],
    pub flow_accum: &'a [u32],
    pub flow_dir: &'a [u8],
    pub flags: &'a [u8],
}

/// Ground materials of the detail field.
pub mod mat {
    pub const GRASS: u8 = 0;
    pub const MEADOW: u8 = 1;
    pub const SOIL: u8 = 2;
    pub const MUD: u8 = 3;
    pub const SAND: u8 = 4;
    pub const GRAVEL: u8 = 5;
    pub const ROCK: u8 = 6;
    pub const FOREST_FLOOR: u8 = 7;
    pub const SNOW: u8 = 8;
    pub const PATH: u8 = 9;
    pub const TILLED: u8 = 10;
    pub const RIVERBED: u8 = 11;
    pub const DRY_GRASS: u8 = 12;
    pub const MOSS: u8 = 13;
    pub const COUNT: usize = 14;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlantKind {
    Broadleaf,
    Conifer,
    Bush,
    Rock,
}

/// A tree, bush or boulder, at a position in world metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plant {
    pub kind: PlantKind,
    pub x: f32,
    pub z: f32,
    /// Height (or, for rocks, width) in metres.
    pub size: f32,
    pub seed: u32,
}

/// A square of the detail field. Texel `(i, j)` covers world metres
/// `origin + (i, j) * texel_m` to one texel further.
#[derive(Debug, Clone)]
pub struct DetailChunk {
    pub origin_m: [f32; 2],
    pub size: usize,
    pub texel_m: f32,
    /// Ground height in metres.
    pub ground_m: Vec<f32>,
    /// Water surface in metres, or `f32::NEG_INFINITY` where there is none.
    pub water_m: Vec<f32>,
    /// The two materials present, and how much of the first (0 to 255).
    pub mat_a: Vec<u8>,
    pub mat_b: Vec<u8>,
    pub blend: Vec<u8>,
    /// How wet the ground is (0 to 255).
    pub wet: Vec<u8>,
    pub plants: Vec<Plant>,
}

impl DetailChunk {
    pub fn index(&self, i: usize, j: usize) -> usize {
        j * self.size + i
    }

    /// Texel containing a world position, if it is in the chunk.
    pub fn texel_at(&self, x: f32, z: f32) -> Option<(usize, usize)> {
        let i = ((x - self.origin_m[0]) / self.texel_m).floor();
        let j = ((z - self.origin_m[1]) / self.texel_m).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.size && (j as usize) < self.size)
            .then_some((i as usize, j as usize))
    }

    /// Ground height at a world position (bilinear), clamped to the chunk.
    pub fn ground_at(&self, x: f32, z: f32) -> f32 {
        let fx = ((x - self.origin_m[0]) / self.texel_m - 0.5).clamp(0.0, (self.size - 1) as f32);
        let fz = ((z - self.origin_m[1]) / self.texel_m - 0.5).clamp(0.0, (self.size - 1) as f32);
        let (i0, j0) = (fx.floor() as usize, fz.floor() as usize);
        let (i1, j1) = ((i0 + 1).min(self.size - 1), (j0 + 1).min(self.size - 1));
        let (tx, tz) = (fx - i0 as f32, fz - j0 as f32);
        let h = |i, j| self.ground_m[self.index(i, j)];
        (h(i0, j0) * (1.0 - tx) + h(i1, j0) * tx) * (1.0 - tz)
            + (h(i0, j1) * (1.0 - tx) + h(i1, j1) * tx) * tz
    }

    /// Whether a world position is under water.
    pub fn is_water(&self, x: f32, z: f32) -> bool {
        self.texel_at(x, z).is_some_and(|(i, j)| {
            let k = self.index(i, j);
            self.water_m[k] > self.ground_m[k]
        })
    }

    /// Set a texel's materials.
    pub fn paint(&mut self, i: usize, j: usize, a: u8, b: u8, blend: u8) {
        let k = self.index(i, j);
        self.mat_a[k] = a;
        self.mat_b[k] = b;
        self.blend[k] = blend;
    }
}

/// Small deterministic hash to [0, 1).
pub fn hash01(a: u32, b: u32, salt: u32) -> f32 {
    let mut h =
        a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0
}

struct Noises {
    a: GradientNoise,
    b: GradientNoise,
    c: GradientNoise,
}

impl Noises {
    /// Fractal noise in about [-1, 1] at world position (metres) with base wavelength `wl`.
    fn fbm(n: &GradientNoise, x: f32, z: f32, wl: f32, octaves: u32) -> f32 {
        let (mut sum, mut amp, mut norm, mut f) = (0.0, 1.0, 0.0, 1.0 / wl);
        for o in 0..octaves {
            let off = o as f32 * 37.7;
            sum += n.sample3(x * f + off, z * f - off, off * 0.5) * amp;
            norm += amp;
            amp *= 0.5;
            f *= 2.03;
        }
        sum / norm
    }
}

/// Cubic B-spline weights for fraction `t`.
fn bspline(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        (1.0 - t).powi(3) / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    ]
}

impl Coarse<'_> {
    fn cell(&self, cx: i64, cy: i64) -> usize {
        let x = cx.clamp(0, self.width as i64 - 1) as usize;
        let y = cy.clamp(0, self.height as i64 - 1) as usize;
        y * self.width + x
    }

    fn is_water_cell(&self, i: usize) -> bool {
        self.flags[i] & flags::IS_LAND == 0
    }

    /// Smooth coarse field at world metres, with an optional mask of which cells count.
    fn smooth(
        &self,
        field: &[f32],
        x: f32,
        z: f32,
        only: Option<&dyn Fn(usize) -> bool>,
    ) -> Option<f32> {
        let u = x / self.metres_per_cell - 0.5;
        let v = z / self.metres_per_cell - 0.5;
        let (iu, iv) = (u.floor(), v.floor());
        let (wu, wv) = (bspline(u - iu), bspline(v - iv));
        let (mut sum, mut wsum) = (0.0, 0.0);
        for (b, wb) in wv.iter().enumerate() {
            for (a, wa) in wu.iter().enumerate() {
                let i = self.cell(iu as i64 - 1 + a as i64, iv as i64 - 1 + b as i64);
                if only.is_some_and(|f| !f(i)) {
                    continue;
                }
                let w = wa * wb;
                sum += field[i] * w;
                wsum += w;
            }
        }
        (wsum > 1e-4).then(|| sum / wsum)
    }

    /// Share of nearby water cells at world metres (0 = all land, 1 = all water).
    fn water_share(&self, x: f32, z: f32) -> f32 {
        let u = x / self.metres_per_cell - 0.5;
        let v = z / self.metres_per_cell - 0.5;
        let (iu, iv) = (u.floor(), v.floor());
        let (wu, wv) = (bspline(u - iu), bspline(v - iv));
        let mut s = 0.0;
        for (b, wb) in wv.iter().enumerate() {
            for (a, wa) in wu.iter().enumerate() {
                let i = self.cell(iu as i64 - 1 + a as i64, iv as i64 - 1 + b as i64);
                if self.is_water_cell(i) {
                    s += wa * wb;
                }
            }
        }
        s
    }

    fn cell_at(&self, x: f32, z: f32) -> usize {
        self.cell(
            (x / self.metres_per_cell).floor() as i64,
            (z / self.metres_per_cell).floor() as i64,
        )
    }
}

/// What the ground is like from the coarse material: (base, forest density, dryness).
pub fn base_material(coarse_mat: u8) -> (u8, f32) {
    use mat::*;
    match coarse_mat {
        6 | 13 => (SAND, 0.0),
        7 => (MEADOW, 0.05),
        8 => (MUD, 0.15),
        9 | 10 => (GRASS, 0.04),
        11 | 12 => (DRY_GRASS, 0.03),
        14 => (FOREST_FLOOR, 0.75),
        15 => (FOREST_FLOOR, 0.85),
        16 => (FOREST_FLOOR, 0.7),
        17 => (MOSS, 0.05),
        18 => (GRAVEL, 0.03),
        19 => (ROCK, 0.0),
        20 | 21 => (SNOW, 0.0),
        _ => (SAND, 0.0),
    }
}

/// A piece of river between two points (world metres), with its water surface at each end.
#[derive(Debug, Clone, Copy)]
struct Reach {
    a: [f32; 2],
    b: [f32; 2],
    surface: [f32; 2],
    width: f32,
}

/// Generate the detail chunk of `size` texels of 1 m centred on `centre_m`.
#[must_use]
pub fn generate(c: &Coarse<'_>, centre_m: [f32; 2], size: usize) -> DetailChunk {
    let texel_m = 1.0;
    let half = size as f32 * texel_m / 2.0;
    let origin_m = [(centre_m[0] - half).floor(), (centre_m[1] - half).floor()];
    let n = size * size;
    let noises = Noises {
        a: GradientNoise::new(c.seed ^ 0xDE7A_11A0),
        b: GradientNoise::new(c.seed ^ 0xDE7A_11A1),
        c: GradientNoise::new(c.seed ^ 0xDE7A_11A2),
    };
    let pos = |i: usize, j: usize| {
        (
            origin_m[0] + (i as f32 + 0.5) * texel_m,
            origin_m[1] + (j as f32 + 0.5) * texel_m,
        )
    };

    // 1. Ground: smooth coarse relief plus micro-relief that is stronger on rough land.
    let mut ground = vec![0.0_f32; n];
    let mut water = vec![f32::NEG_INFINITY; n];
    let mut share = vec![0.0_f32; n];
    for j in 0..size {
        for i in 0..size {
            let (x, z) = pos(i, j);
            let k = j * size + i;
            let base = c.smooth(c.elevation_m, x, z, None).unwrap_or(0.0);
            let rough = (base / 300.0).clamp(0.3, 2.5);
            let micro = Noises::fbm(&noises.a, x, z, 90.0, 4) * 2.2 * rough
                + Noises::fbm(&noises.b, x, z, 9.0, 3) * 0.35;
            ground[k] = base + micro;
            let ws = c.water_share(x, z);
            share[k] = ws;
            if ws > 0.0 {
                let is_water = |i: usize| c.is_water_cell(i);
                if let Some(level) = c.smooth(c.water_level_m, x, z, Some(&is_water)) {
                    // The shore lies where the water share crosses a half, wobbled by noise.
                    let shore = ws - 0.5 + Noises::fbm(&noises.c, x, z, 60.0, 3) * 0.12;
                    if shore > 0.0 {
                        ground[k] = ground[k].min(level - shore * 8.0 - 0.3);
                    }
                    water[k] = level;
                }
            }
        }
    }

    // 2. Rivers: from each river cell to the cell it drains into, meandering, as wide as
    // the water they carry needs.
    let mpc = c.metres_per_cell;
    let margin = 3;
    let (cx0, cz0) = (
        ((origin_m[0] / mpc).floor() as i64) - margin,
        ((origin_m[1] / mpc).floor() as i64) - margin,
    );
    let span = (size as f32 * texel_m / mpc).ceil() as i64 + 2 * margin;
    let mut reaches = Vec::new();
    for cz in cz0..cz0 + span {
        for cx in cx0..cx0 + span {
            if cx < 0 || cz < 0 || cx >= c.width as i64 || cz >= c.height as i64 {
                continue;
            }
            let i = c.cell(cx, cz);
            if c.flags[i] & flags::IS_RIVER == 0 || c.flow_dir[i] == 255 {
                continue;
            }
            let d = c.flow_dir[i] as usize;
            let (nx, nz) = (cx + i64::from(D8_DX[d]), cz + i64::from(D8_DY[d]));
            let ni = c.cell(nx, nz);
            let area_km2 = c.flow_accum[i] as f32 * (mpc / 1000.0).powi(2);
            let width = (1.8 * area_km2.sqrt()).clamp(2.5, 45.0);
            let ea = c.elevation_m[i].max(c.water_level_m[i]);
            let eb = if c.is_water_cell(ni) {
                c.water_level_m[ni]
            } else {
                c.elevation_m[ni]
            };
            let a = [(cx as f32 + 0.5) * mpc, (cz as f32 + 0.5) * mpc];
            let b = [(nx as f32 + 0.5) * mpc, (nz as f32 + 0.5) * mpc];
            // Meander: split into steps, each pushed sideways by noise of its position.
            let steps = 6;
            let wobble = |p: [f32; 2]| {
                Noises::fbm(&noises.b, p[0], p[1], 260.0, 2) * (mpc * 0.28).min(width * 3.0 + 12.0)
            };
            let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
            let len = (dx * dx + dz * dz).sqrt().max(1e-3);
            let (px, pz) = (-dz / len, dx / len);
            let point = |t: f32| {
                let base = [a[0] + dx * t, a[1] + dz * t];
                let w = wobble(base);
                [base[0] + px * w, base[1] + pz * w]
            };
            for s in 0..steps {
                let (t0, t1) = (s as f32 / steps as f32, (s + 1) as f32 / steps as f32);
                let s0 = ea + (eb - ea) * t0 - 0.6;
                let s1 = ea + (eb - ea) * t1 - 0.6;
                reaches.push(Reach {
                    a: point(t0),
                    b: point(t1),
                    surface: [s0, s1],
                    width,
                });
            }
        }
    }
    let mut river_dist = vec![f32::INFINITY; n];
    for r in &reaches {
        let reach_m = r.width * 0.5 + r.width * 0.8 + 4.0;
        let lo = [r.a[0].min(r.b[0]) - reach_m, r.a[1].min(r.b[1]) - reach_m];
        let hi = [r.a[0].max(r.b[0]) + reach_m, r.a[1].max(r.b[1]) + reach_m];
        let i0 = (((lo[0] - origin_m[0]) / texel_m).floor().max(0.0)) as usize;
        let j0 = (((lo[1] - origin_m[1]) / texel_m).floor().max(0.0)) as usize;
        let i1 = (((hi[0] - origin_m[0]) / texel_m).ceil().max(0.0) as usize).min(size);
        let j1 = (((hi[1] - origin_m[1]) / texel_m).ceil().max(0.0) as usize).min(size);
        let (dx, dz) = (r.b[0] - r.a[0], r.b[1] - r.a[1]);
        let len2 = (dx * dx + dz * dz).max(1e-6);
        let half_w = r.width * 0.5;
        let depth = 0.5 + r.width * 0.06;
        for j in j0..j1 {
            for i in i0..i1 {
                let (x, z) = pos(i, j);
                let t = (((x - r.a[0]) * dx + (z - r.a[1]) * dz) / len2).clamp(0.0, 1.0);
                let (qx, qz) = (r.a[0] + dx * t - x, r.a[1] + dz * t - z);
                let d = (qx * qx + qz * qz).sqrt();
                let k = j * size + i;
                if d >= reach_m {
                    continue;
                }
                river_dist[k] = river_dist[k].min(d / half_w.max(0.1));
                let surface = r.surface[0] + (r.surface[1] - r.surface[0]) * t;
                let bed = if d < half_w {
                    surface - depth * (1.0 - (d / half_w).powi(2)).max(0.15)
                } else {
                    // Banks rise gently from the water's edge.
                    surface + 0.1 + (d - half_w) * 0.35
                };
                if bed < ground[k] {
                    ground[k] = bed;
                }
                if d < half_w {
                    water[k] = water[k].max(surface);
                }
            }
        }
    }

    // 3. Materials: classify each texel three times with differently jittered thresholds;
    // agreement gives a solid material, disagreement a blend of two.
    let slope_at = |g: &[f32], i: usize, j: usize| {
        let h = |i: usize, j: usize| g[j * size + i];
        let (il, ir) = (i.saturating_sub(1), (i + 1).min(size - 1));
        let (jl, jr) = (j.saturating_sub(1), (j + 1).min(size - 1));
        let gx = (h(ir, j) - h(il, j)) / ((ir - il).max(1) as f32 * texel_m);
        let gz = (h(i, jr) - h(i, jl)) / ((jr - jl).max(1) as f32 * texel_m);
        (gx * gx + gz * gz).sqrt()
    };
    let mut mat_a = vec![0u8; n];
    let mut mat_b = vec![0u8; n];
    let mut blend = vec![255u8; n];
    let mut wet = vec![0u8; n];
    let mut forest = vec![0.0_f32; n];
    for j in 0..size {
        for i in 0..size {
            let (x, z) = pos(i, j);
            let k = j * size + i;
            let slope = slope_at(&ground, i, j);
            let underwater = water[k] > ground[k];
            let above_water = if water[k].is_finite() {
                ground[k] - water[k]
            } else {
                99.0
            };
            let cell = c.cell_at(
                x + Noises::fbm(&noises.a, x + 300.0, z, 70.0, 3) * mpc * 0.45,
                z + Noises::fbm(&noises.a, x, z + 300.0, 70.0, 3) * mpc * 0.45,
            );
            let (base, forest_density) = base_material(c.material_id[cell]);
            let moist = c.moisture[cell];
            let temp = c.temperature_c[cell] - (ground[k] - c.elevation_m[cell]).max(0.0) * 0.0065;
            let rd = river_dist[k];
            let patches = Noises::fbm(&noises.c, x, z, 35.0, 3);
            let classify = |jit: f32| -> u8 {
                use mat::*;
                if underwater {
                    return if rd < 1.0 {
                        if patches + jit > 0.2 {
                            GRAVEL
                        } else {
                            RIVERBED
                        }
                    } else if above_water > -1.5 {
                        SAND
                    } else {
                        RIVERBED
                    };
                }
                if temp + jit * 3.0 < -3.0 && slope < 0.9 {
                    return SNOW;
                }
                if slope > 0.75 + jit * 0.15 {
                    return ROCK;
                }
                if slope > 0.45 + jit * 0.12 {
                    return GRAVEL;
                }
                if rd < 1.6 + jit * 0.5 {
                    return if patches + jit > 0.25 { GRAVEL } else { MUD };
                }
                if above_water < 1.4 + jit && share[k] > 0.05 && rd > 3.0 {
                    return SAND;
                }
                if rd < 3.5 + jit * 1.5 {
                    return if moist > 0.4 { MEADOW } else { GRASS };
                }
                match base {
                    GRASS | DRY_GRASS => {
                        if patches + jit * 0.25 > 0.32 {
                            MEADOW
                        } else if patches + jit * 0.25 < -0.42 {
                            if base == GRASS { DRY_GRASS } else { SOIL }
                        } else {
                            base
                        }
                    }
                    FOREST_FLOOR => {
                        if patches + jit * 0.3 > 0.45 {
                            MOSS
                        } else {
                            FOREST_FLOOR
                        }
                    }
                    other => other,
                }
            };
            let votes = [classify(-0.18), classify(0.0), classify(0.18)];
            let a = votes[1];
            let b = votes.iter().copied().find(|&m| m != a).unwrap_or(a);
            let agree = votes.iter().filter(|&&m| m == a).count();
            mat_a[k] = a;
            mat_b[k] = b;
            blend[k] = match agree {
                3 => 255,
                2 => 170,
                _ => 128,
            };
            let wetness = (1.0 - (rd - 1.0) / 6.0).clamp(0.0, 1.0).max(moist * 0.5)
                + if a == mat::MUD { 0.3 } else { 0.0 };
            wet[k] = (wetness.clamp(0.0, 1.0) * 255.0) as u8;
            let clump = Noises::fbm(&noises.b, x, z, 120.0, 3);
            forest[k] = if underwater || rd < 2.0 {
                0.0
            } else {
                (forest_density + clump * 0.35).clamp(0.0, 1.0)
            };
        }
    }

    // 4. Plants: trees on a jittered grid where the forest is dense enough, bushes at the
    // edges, boulders on stony ground.
    let mut plants = Vec::new();
    let grid_m = 6.0;
    let cells = (size as f32 * texel_m / grid_m) as i64;
    let gx0 = (origin_m[0] / grid_m).floor() as i64;
    let gz0 = (origin_m[1] / grid_m).floor() as i64;
    for gz in gz0..gz0 + cells + 1 {
        for gx in gx0..gx0 + cells + 1 {
            let (hx, hz) = (gx as u32, gz as u32);
            let x = (gx as f32 + hash01(hx, hz, 1)) * grid_m;
            let z = (gz as f32 + hash01(hx, hz, 2)) * grid_m;
            let i = ((x - origin_m[0]) / texel_m).floor();
            let j = ((z - origin_m[1]) / texel_m).floor();
            if i < 0.0 || j < 0.0 || i as usize >= size || j as usize >= size {
                continue;
            }
            let k = j as usize * size + i as usize;
            if water[k] > ground[k] - 0.2 {
                continue;
            }
            let slope = slope_at(&ground, i as usize, j as usize);
            let r = hash01(hx, hz, 3);
            let temp = c.temperature_c[c.cell_at(x, z)];
            let seed = hx.wrapping_mul(73_856_093) ^ hz.wrapping_mul(19_349_663);
            if r < forest[k] && slope < 0.8 {
                let kind = if temp < 5.0 || (temp < 9.0 && hash01(hx, hz, 4) < 0.5) {
                    PlantKind::Conifer
                } else {
                    PlantKind::Broadleaf
                };
                let size = 9.0 + hash01(hx, hz, 5) * 12.0;
                plants.push(Plant {
                    kind,
                    x,
                    z,
                    size,
                    seed,
                });
            } else if r < forest[k] + 0.06 && slope < 0.8 && mat_a[k] != mat::SAND {
                plants.push(Plant {
                    kind: PlantKind::Bush,
                    x,
                    z,
                    size: 1.2 + hash01(hx, hz, 6) * 1.8,
                    seed,
                });
            } else if (mat_a[k] == mat::GRAVEL || mat_a[k] == mat::ROCK) && hash01(hx, hz, 7) < 0.25
            {
                plants.push(Plant {
                    kind: PlantKind::Rock,
                    x,
                    z,
                    size: 0.8 + hash01(hx, hz, 8) * 2.5,
                    seed,
                });
            }
        }
    }

    DetailChunk {
        origin_m,
        size,
        texel_m,
        ground_m: ground,
        water_m: water,
        mat_a,
        mat_b,
        blend,
        wet,
        plants,
    }
}
