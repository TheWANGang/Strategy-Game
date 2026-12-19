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
    /// Per cell: the map's colour (sRGB, as the far view draws it); the kind of tree that
    /// grows there (low 4 bits: 0 conifer, 1 broadleaf, 2 rainforest, 3 acacia) and 16
    /// for farmland.
    pub albedo: Vec<[u8; 4]>,
    /// River courses: from each river cell to the next downstream (p1 to p2), with the
    /// course either side (p0, p3) to curve through, in world metres; then (width m, ...).
    pub rivers: Vec<[[f32; 4]; 3]>,
    pub min_m: f32,
    pub max_m: f32,
    /// Water cells summed over every rectangle from the origin (`(width + 1) × (height + 1)`),
    /// so any area can be asked whether it holds water.
    water_sum: Vec<u32>,
}

impl WorldField {
    pub fn new(w: &World) -> Self {
        let t = &w.terrain;
        let n = t.width * t.height;
        let mut coarse = Vec::with_capacity(n);
        let mut mats = Vec::with_capacity(n);
        let mut albedo = Vec::with_capacity(n);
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
            let _ = forest;
            // Trees as the map draws them, so the forest is the same at every zoom.
            let (trees, kind) = trees_for(w, i);
            mats.push([m, m, 255, (trees * 255.0) as u8]);
            // Snow above a line that is lower where it is colder (as the map draws it).
            let line = 633.0 + 23.0 * t.temperature_c[i];
            let snow = if t.material_id[i] >= 20 || t.temperature_c[i] < -6.0 {
                1.0
            } else if water {
                0.0
            } else {
                smoothstep(line, line + 67.0, t.elevation_m[i])
            };
            let base = material_albedo(t.material_id[i]);
            let a = [0.93, 0.95, 0.98];
            let a = [0, 1, 2].map(|k| a[k] * snow + base[k] * (1.0 - snow));
            let u8c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let farm = u8::from(t.material_id[i] == 10 && snow < 0.5);
            albedo.push([u8c(a[0]), u8c(a[1]), u8c(a[2]), kind as u8 | farm << 4]);
        }
        // Rivers run between points near cell centres, nudged so they meander rather than
        // follow the grid; width grows with the land they drain.
        let mpc = w.manifest.params.metres_per_cell;
        let point = |i: usize| {
            let (x, z) = ((i % t.width) as f32 + 0.5, (i / t.width) as f32 + 0.5);
            [
                (x + (hash3(i as i32, 31, 0, 3) - 0.5) * 0.5) * mpc,
                (z + (hash3(i as i32, 37, 0, 3) - 0.5) * 0.5) * mpc,
            ]
        };
        const D8: [(i64, i64); 8] = [
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
        ];
        let down = |i: usize| -> Option<usize> {
            if t.flags[i] & flags::IS_RIVER == 0 || t.flow_dir[i] > 7 {
                return None;
            }
            let (dx, dz) = D8[t.flow_dir[i] as usize];
            let (x, z) = ((i % t.width) as i64 + dx, (i / t.width) as i64 + dz);
            (x >= 0 && z >= 0 && x < t.width as i64 && z < t.height as i64)
                .then(|| z as usize * t.width + x as usize)
        };
        // The main river flowing into each river cell: the one draining the most.
        let mut up: Vec<Option<usize>> = vec![None; n];
        for i in 0..n {
            if let Some(d) = down(i) {
                if up[d].is_none_or(|u| t.flow_accum[u] < t.flow_accum[i]) {
                    up[d] = Some(i);
                }
            }
        }
        let mut rivers = Vec::new();
        for (i, &upstream) in up.iter().enumerate() {
            let Some(d) = down(i) else { continue };
            let (p1, p2) = (point(i), point(d));
            // Neighbours on the course either side, so the river can curve through them.
            let p0 = upstream.map_or([2.0 * p1[0] - p2[0], 2.0 * p1[1] - p2[1]], point);
            let p3 = down(d).map_or([2.0 * p2[0] - p1[0], 2.0 * p2[1] - p1[1]], point);
            let width = (1.2 * (t.flow_accum[i] as f32).sqrt()).clamp(3.0, 60.0);
            rivers.push([
                [p0[0], p0[1], p1[0], p1[1]],
                [p2[0], p2[1], p3[0], p3[1]],
                [width, 0.0, 0.0, 0.0],
            ]);
        }
        let (min_m, max_m) = t
            .elevation_m
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &e| (lo.min(e), hi.max(e)));
        let (sw, sh) = (t.width + 1, t.height + 1);
        let mut water_sum = vec![0u32; sw * sh];
        for z in 0..t.height {
            for x in 0..t.width {
                let wet = u32::from(coarse[z * t.width + x][1] > DRY * 0.5);
                water_sum[(z + 1) * sw + x + 1] =
                    wet + water_sum[z * sw + x + 1] + water_sum[(z + 1) * sw + x]
                        - water_sum[z * sw + x];
            }
        }
        Self {
            water_sum,
            width: t.width,
            height: t.height,
            mpc: w.manifest.params.metres_per_cell,
            coarse,
            mats,
            albedo,
            rivers,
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

    /// Whether any water lies within the square `lo..hi` of absolute world metres (or a
    /// couple of cells beyond, where shores are smoothed).
    pub fn any_water(&self, lo: [f32; 2], hi: [f32; 2]) -> bool {
        let c = |v: f32, n: usize| ((v / self.mpc).floor() as i64).clamp(0, n as i64) as usize;
        let (x0, z0) = (
            c(lo[0] - 2.0 * self.mpc, self.width),
            c(lo[1] - 2.0 * self.mpc, self.height),
        );
        let (x1, z1) = (
            c(hi[0] + 3.0 * self.mpc, self.width),
            c(hi[1] + 3.0 * self.mpc, self.height),
        );
        let sw = self.width + 1;
        let s = |x: usize, z: usize| self.water_sum[z * sw + x];
        s(x1, z1) + s(x0, z0) > s(x0, z1) + s(x1, z0)
    }

    /// How much of the land around absolute world metres is water, 0 to 1.
    pub fn water_share(&self, x: f32, z: f32) -> f32 {
        self.smooth(x, z)[1]
    }

    /// The cell at absolute world metres.
    pub fn cell_at(&self, x: f32, z: f32) -> usize {
        self.cell((x / self.mpc).floor() as i64, (z / self.mpc).floor() as i64)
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

fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

/// Base colour of a material (the middle of its light ramp).
pub fn material_albedo(m: u8) -> [f32; 3] {
    match m {
        0..=2 | 5 => rgb(188, 176, 132),
        3 => rgb(150, 140, 110),
        4 | 7 => rgb(138, 148, 78),
        6 => rgb(226, 206, 152),
        8 => rgb(92, 116, 74),
        9 => rgb(118, 160, 70),
        10 => rgb(160, 164, 82),
        11 => rgb(196, 174, 98),
        12 => rgb(172, 162, 106),
        13 => rgb(222, 182, 122),
        14 => rgb(84, 118, 58),
        15 => rgb(70, 116, 54),
        16 => rgb(82, 104, 70),
        17 => rgb(148, 148, 122),
        18 => rgb(150, 136, 118),
        19 => rgb(140, 130, 122),
        _ => rgb(236, 240, 246),
    }
}

/// Tree density (0..1) and kind (0 conifer, 1 broadleaf, 2 rainforest, 3 acacia) of a cell.
pub fn trees_for(world: &World, i: usize) -> (f32, u32) {
    let t = &world.terrain;
    if t.flags[i] & flags::IS_LAND == 0 || t.flags[i] & flags::IS_RIVER != 0 {
        return (0.0, 0);
    }
    let (temp, moist) = (t.temperature_c[i], t.moisture[i]);
    match t.material_id[i] {
        16 => (0.85, 0),
        14 => (0.8, 1),
        15 => (0.95, 2),
        11 => (0.12, 3),
        8 => (0.25, 1),
        9 | 17 if moist > 0.55 => (0.12, if temp < 6.0 { 0 } else { 1 }),
        18 if temp > -2.0 && moist > 0.5 => (0.2, 0),
        _ => (0.0, 0),
    }
}
