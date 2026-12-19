//! The world field: ground height, water and ground cover anywhere in the world, at any
//! zoom. The coarse grid (one value per cell) is smoothed with a cubic B-spline, then
//! given fine relief by noise anchored to the world: stronger on rugged land, fading near
//! water. `field.wgsl` computes exactly the same on the GPU; this copy places things on
//! the ground. Positions here are absolute world metres.

use worldgen::detail::{base_material, mat};

use crate::world::{World, flags};

/// No water in a cell.
pub const DRY: f32 = -1.0e5;
/// Wavelengths of the fine relief, longest first (metres).
pub const OCTAVES: usize = 10;
pub const LONGEST_M: f32 = 1600.0;

pub struct WorldField {
    pub width: usize,
    pub height: usize,
    pub mpc: f32,
    /// Per cell: ground (m), water surface (m, or `DRY`), temperature (°C), slope
    /// (metres of rise per cell).
    pub coarse: Vec<[f32; 4]>,
    /// Per cell: ground material, second material, blend (255 = all first), forest
    /// density (0 to 255).
    pub mats: Vec<[u8; 4]>,
    pub min_m: f32,
    pub max_m: f32,
}

impl WorldField {
    pub fn new(w: &World) -> Self {
        let t = &w.terrain;
        let n = t.width * t.height;
        let mut coarse = Vec::with_capacity(n);
        let mut mats = Vec::with_capacity(n);
        for i in 0..n {
            let water = t.flags[i] & flags::IS_LAND == 0;
            coarse.push([
                t.elevation_m[i],
                if water { t.water_level_m[i] } else { DRY },
                t.temperature_c[i],
                t.slope[i],
            ]);
            let (m, forest) = base_material(t.material_id[i]);
            // High, cold ground is bare: rock, then snow.
            let m = if t.temperature_c[i] < -6.0 {
                mat::SNOW
            } else if t.temperature_c[i] < -1.0 && m != mat::SNOW {
                mat::ROCK
            } else {
                m
            };
            mats.push([m, m, 255, (forest * 255.0) as u8]);
        }
        let (min_m, max_m) = t
            .elevation_m
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &e| (lo.min(e), hi.max(e)));
        Self {
            width: t.width,
            height: t.height,
            mpc: w.manifest.params.metres_per_cell,
            coarse,
            mats,
            min_m: min_m - 200.0,
            max_m: max_m + 200.0,
        }
    }

    fn cell(&self, x: i64, z: i64) -> usize {
        let x = x.clamp(0, self.width as i64 - 1) as usize;
        let z = z.clamp(0, self.height as i64 - 1) as usize;
        z * self.width + x
    }

    /// Smoothed coarse values at `(x, z)`: ground, water share, water level (or `DRY`),
    /// slope.
    fn smooth(&self, x: f32, z: f32) -> [f32; 4] {
        let u = x / self.mpc - 0.5;
        let v = z / self.mpc - 0.5;
        let (iu, iv) = (u.floor(), v.floor());
        let (wu, wv) = (bspline(u - iu), bspline(v - iv));
        let (mut g, mut share, mut level, mut lw, mut slope) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (b, wb) in wv.iter().enumerate() {
            for (a, wa) in wu.iter().enumerate() {
                let c = self.coarse[self.cell(iu as i64 - 1 + a as i64, iv as i64 - 1 + b as i64)];
                let w = wa * wb;
                g += c[0] * w;
                slope += c[3] * w;
                if c[1] > DRY * 0.5 {
                    share += w;
                    level += c[1] * w;
                    lw += w;
                }
            }
        }
        let level = if lw > 1e-4 { level / lw } else { DRY };
        [g, share, level, slope]
    }

    /// Ground height at absolute world metres.
    pub fn ground(&self, x: f32, z: f32) -> f32 {
        let [g, share, level, slope] = self.smooth(x, z);
        let mut h = g + relief(x, z, slope / self.mpc, share, 0.0);
        if share > 0.0 {
            let shore = share - 0.5 + (vnoise(x / 60.0, z / 60.0, 95) * 2.0 - 1.0) * 0.12;
            if shore > 0.0 {
                h = h.min(level - shore * 8.0 - 0.3);
            }
        }
        h
    }

    /// Water surface at absolute world metres, if any water is near.
    pub fn water(&self, x: f32, z: f32) -> Option<f32> {
        let s = self.smooth(x, z);
        (s[1] > 0.0).then_some(s[2])
    }

    /// Forest density (0 to 1) of the cell at absolute world metres.
    pub fn forest(&self, x: f32, z: f32) -> f32 {
        let c = self.cell((x / self.mpc).floor() as i64, (z / self.mpc).floor() as i64);
        f32::from(self.mats[c][3]) / 255.0
    }

    /// Ground material of the cell at absolute world metres.
    pub fn material(&self, x: f32, z: f32) -> u8 {
        let c = self.cell((x / self.mpc).floor() as i64, (z / self.mpc).floor() as i64);
        self.mats[c][0]
    }

    pub fn size_m(&self) -> [f32; 2] {
        [self.width as f32 * self.mpc, self.height as f32 * self.mpc]
    }
}

/// Fine relief (metres) at absolute world metres, for land of grade `grade` (rise per
/// metre) and `share` of water nearby, leaving out wavelengths below `shortest`.
pub fn relief(x: f32, z: f32, grade: f32, share: f32, shortest: f32) -> f32 {
    let rugged = smoothstep(0.06, 0.6, grade);
    let k = (0.004 + 0.076 * rugged) * (1.0 - smoothstep(0.15, 0.5, share));
    let mut sum = 0.0;
    let mut wl = LONGEST_M;
    for o in 0..OCTAVES {
        if wl < shortest {
            break;
        }
        let n = vnoise(x / wl, z / wl, 90 + o as u32) * 2.0 - 1.0;
        let ridge = 1.0 - 2.0 * n.abs();
        sum += (n + (ridge - n) * rugged * 0.7) * wl * k * 0.5;
        wl *= 0.5;
    }
    sum
}

pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Cubic B-spline weights for fraction `t`.
pub fn bspline(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        (1.0 - t) * (1.0 - t) * (1.0 - t) / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    ]
}

/// The shaders' hash (common.wgsl), bit for bit.
pub fn hash3(x: i32, y: i32, z: i32, salt: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ (z as u32).wrapping_mul(0xC2B2_AE3D)
        ^ salt.wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0
}

/// The shaders' value noise (common.wgsl).
pub fn vnoise(x: f32, z: f32, salt: u32) -> f32 {
    let (ix, iz) = (x.floor(), z.floor());
    let (fx, fz) = (x - ix, z - iz);
    let (sx, sz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let (i, j) = (ix as i32, iz as i32);
    let a = hash3(i, j, 0, salt);
    let b = hash3(i.wrapping_add(1), j, 0, salt);
    let c = hash3(i, j.wrapping_add(1), 0, salt);
    let d = hash3(i.wrapping_add(1), j.wrapping_add(1), 0, salt);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sz
}
