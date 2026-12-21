//! Deterministic PRNG (SplitMix64 + Xoshiro256++) and cylindrical 2D/3D noise.
//!
//! Uses cylindrical projection along X when `wrap_x` is enabled so maps wrap
//! seamlessly around the globe without a vertical seam.

use std::f32::consts::TAU;
use crate::fmath::DetMath;

/// Fast, deterministic, reproducible 64-bit PRNG (Xoshiro256** seeded via SplitMix64).
#[derive(Debug, Clone)]
pub struct Rng {
    state: [u64; 4],
}

impl Rng {
    pub fn from_seed(seed: u64) -> Self {
        let mut sm = seed;
        let mut next_sm = || {
            sm = sm.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = sm;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        Self {
            state: [next_sm(), next_sm(), next_sm(), next_sm()],
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let result = (self.state[1].wrapping_mul(5))
            .rotate_left(7)
            .wrapping_mul(9);
        let t = self.state[1] << 17;
        self.state[2] ^= self.state[0];
        self.state[3] ^= self.state[1];
        self.state[1] ^= self.state[2];
        self.state[0] ^= self.state[3];
        self.state[2] ^= t;
        self.state[3] = self.state[3].rotate_left(45);
        result
    }

    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    pub fn range_f32(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }

    pub fn range_usize(&mut self, lo: usize, hi: usize) -> usize {
        if hi <= lo {
            return lo;
        }
        // The low 32 bits of the draw on every platform: `as usize` alone kept 32 in the
        // browser and 64 natively, so the same draw picked another index (another permutation,
        // another world). 32 keeps the worlds the browser has always made.
        lo + (self.next_u64() as u32 as usize) % (hi - lo)
    }

    pub fn derive_seed(&mut self, salt: u64) -> u64 {
        let mut z = self.next_u64() ^ salt;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// Deterministic 3D gradient noise (Perlin-style improved fade/hash), used directly
/// or evaluated on a cylinder for horizontally wrapping worlds.
/// Which axes a map wraps on. A bool means x only (a cylinder), as before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wrap {
    pub x: bool,
    pub y: bool,
}

impl From<bool> for Wrap {
    fn from(x: bool) -> Self {
        Wrap { x, y: false }
    }
}

/// Cross-fade a sample over a period in v so a map wraps in y: at v=0 and v=1 it gives the
/// same value. The weights are renormalised so the variance stays even across the map.
#[inline]
fn wrap_v(v: f32, wrap_y: bool, f: impl Fn(f32) -> f32) -> f32 {
    if !wrap_y {
        return f(v);
    }
    let t = v.rem_euclid(1.0);
    let (a, b) = (f(t), f(t - 1.0));
    (a * (1.0 - t) + b * t) / ((1.0 - t) * (1.0 - t) + t * t).sqrt()
}

#[derive(Debug, Clone)]
pub struct GradientNoise {
    perm: [u8; 512],
}

impl GradientNoise {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng::from_seed(seed);
        let mut p = [0u8; 256];
        for (i, slot) in p.iter_mut().enumerate() {
            *slot = i as u8;
        }
        for i in (1..256).rev() {
            let j = rng.range_usize(0, i + 1);
            p.swap(i, j);
        }
        let mut perm = [0u8; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
        }
        Self { perm }
    }

    #[inline]
    fn fade(t: f32) -> f32 {
        t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
    }

    #[inline]
    fn lerp(a: f32, b: f32, t: f32) -> f32 {
        a + t * (b - a)
    }

    #[inline]
    fn grad(hash: u8, x: f32, y: f32, z: f32) -> f32 {
        let h = hash & 15;
        let u = if h < 8 { x } else { y };
        let v = if h < 4 {
            y
        } else if h == 12 || h == 14 {
            x
        } else {
            z
        };
        (if (h & 1) == 0 { u } else { -u }) + (if (h & 2) == 0 { v } else { -v })
    }

    /// Returns roughly [-1.0, 1.0].
    pub fn sample3(&self, x: f32, y: f32, z: f32) -> f32 {
        let xi = (x.floor() as i32) & 255;
        let yi = (y.floor() as i32) & 255;
        let zi = (z.floor() as i32) & 255;

        let xf = x - x.floor();
        let yf = y - y.floor();
        let zf = z - z.floor();

        let u = Self::fade(xf);
        let v = Self::fade(yf);
        let w = Self::fade(zf);

        let p = &self.perm;
        let aa = p[(p[(p[xi as usize] as usize) + yi as usize] as usize) + zi as usize];
        let ab = p[(p[(p[xi as usize] as usize) + yi as usize] as usize) + zi as usize + 1];
        let ba = p[(p[(p[xi as usize + 1] as usize) + yi as usize] as usize) + zi as usize];
        let bb = p[(p[(p[xi as usize + 1] as usize) + yi as usize] as usize) + zi as usize + 1];
        let aaa = p[(p[(p[xi as usize] as usize) + yi as usize + 1] as usize) + zi as usize];
        let aab = p[(p[(p[xi as usize] as usize) + yi as usize + 1] as usize) + zi as usize + 1];
        let baa = p[(p[(p[xi as usize + 1] as usize) + yi as usize + 1] as usize) + zi as usize];
        let bab =
            p[(p[(p[xi as usize + 1] as usize) + yi as usize + 1] as usize) + zi as usize + 1];

        let x1 = Self::lerp(
            Self::grad(aa, xf, yf, zf),
            Self::grad(ba, xf - 1.0, yf, zf),
            u,
        );
        let x2 = Self::lerp(
            Self::grad(aaa, xf, yf - 1.0, zf),
            Self::grad(baa, xf - 1.0, yf - 1.0, zf),
            u,
        );
        let y1 = Self::lerp(x1, x2, v);

        let x3 = Self::lerp(
            Self::grad(ab, xf, yf, zf - 1.0),
            Self::grad(bb, xf - 1.0, yf, zf - 1.0),
            u,
        );
        let x4 = Self::lerp(
            Self::grad(aab, xf, yf - 1.0, zf - 1.0),
            Self::grad(bab, xf - 1.0, yf - 1.0, zf - 1.0),
            u,
        );
        let y2 = Self::lerp(x3, x4, v);

        Self::lerp(y1, y2, w)
    }

    /// One sample of the map at (u, v): `u` wraps onto a cylinder when `wrap.x`, and `v` is
    /// cross-faded over its period when `wrap.y`, so the map tiles as a torus.
    #[inline]
    fn map3(&self, u: f32, v: f32, freq: f32, aspect: f32, off: [f32; 3], wrap: Wrap) -> f32 {
        wrap_v(v, wrap.y, |v| {
            if wrap.x {
                let radius = freq * aspect / TAU;
                let angle = u * TAU;
                self.sample3(
                    angle.dcos() * radius + off[0],
                    angle.dsin() * radius + off[1],
                    v * freq + off[2],
                )
            } else {
                self.sample3(u * freq * aspect + off[0], v * freq + off[1], off[2])
            }
        })
    }

    pub fn sample_map(&self, u: f32, v: f32, freq: f32, aspect: f32, wrap: impl Into<Wrap>) -> f32 {
        let wrap = wrap.into();
        let off = if wrap.x { [0.0; 3] } else { [0.0, 0.0, 0.37] };
        self.map3(u, v, freq, aspect, off, wrap)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fbm_map(
        &self,
        u: f32,
        v: f32,
        base_freq: f32,
        aspect: f32,
        octaves: u32,
        lacunarity: f32,
        gain: f32,
        wrap: impl Into<Wrap>,
    ) -> f32 {
        let wrap = wrap.into();
        let mut amp = 1.0_f32;
        let mut freq = base_freq;
        let mut sum = 0.0_f32;
        let mut norm = 0.0_f32;
        for i in 0..octaves {
            let o = i as f32 * 13.71;
            let off = if wrap.x {
                [o, o * 0.5, o * 0.25]
            } else {
                [o, o * 0.5, o * 0.25 + 0.37]
            };
            sum += self.map3(u, v, freq, aspect, off, wrap) * amp;
            norm += amp;
            freq *= lacunarity;
            amp *= gain;
        }
        if norm > 0.0 { sum / norm } else { 0.0 }
    }

    /// Ridged multifractal noise in [0, 1] for crisp mountain chains and ridges.
    pub fn ridged_map(
        &self,
        u: f32,
        v: f32,
        base_freq: f32,
        aspect: f32,
        octaves: u32,
        wrap: impl Into<Wrap>,
    ) -> f32 {
        let wrap = wrap.into();
        let mut amp = 0.5_f32;
        let mut freq = base_freq;
        let mut sum = 0.0_f32;
        let mut weight = 1.0_f32;
        let mut norm = 0.0_f32;
        for i in 0..octaves {
            let o = i as f32 * 19.37 + 5.1;
            let off = if wrap.x { [o, o * 0.3, o * 0.7] } else { [o, o * 0.3, o * 0.7] };
            let n = self.map3(u, v, freq, aspect, off, wrap);
            let mut ridge = 1.0 - n.abs();
            ridge *= ridge;
            ridge *= weight;
            weight = (ridge * 1.8).clamp(0.2, 1.0);
            sum += ridge * amp;
            norm += amp;
            freq *= 2.05;
            amp *= 0.5;
        }
        if norm > 0.0 {
            (sum / norm).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// Hash a pixel coordinate deterministically into `0..=255` for Noita-style painted shade jitter.
#[inline]
pub fn shade_hash(seed: u64, x: u32, y: u32) -> u8 {
    let mut z = seed
        ^ ((x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        ^ ((y as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    z = (z ^ (z >> 30)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 27;
    (z & 0xFF) as u8
}
