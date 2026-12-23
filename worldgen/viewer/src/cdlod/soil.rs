//! The land as it is drawn, before anything was built on it, for planning by hand. Read back from
//! the GPU in squares as they are needed, and kept.

use std::collections::{HashMap, HashSet};

use glam::DVec2;

use super::river_level::Pending;

const STEP_M: f64 = 16.0;
const SIDE: i64 = 16;

type Square = (i64, i64);

#[derive(Default)]
pub struct Soil {
    /// Bed and water level at each place of a square.
    squares: HashMap<Square, Vec<[f32; 2]>>,
    asked: Option<(Vec<Square>, Pending)>,
}

impl Soil {
    /// The places still to be read before the land within `aside_m` of `line` is known.
    pub fn missing(&self, line: &[DVec2], aside_m: f64) -> Vec<Square> {
        let size = STEP_M * SIDE as f64;
        let mut out = HashSet::new();
        for w in line.windows(2) {
            let n = (w[0].distance(w[1]) / (size * 0.5)).ceil().max(1.0) as usize;
            for i in 0..=n {
                let p = w[0].lerp(w[1], i as f64 / n as f64);
                let reach = aside_m + STEP_M * 2.0;
                let (lo, hi) = (((p - reach) / size).floor(), ((p + reach) / size).floor());
                for y in lo.y as i64..=hi.y as i64 {
                    out.extend((lo.x as i64..=hi.x as i64).map(|x| (x, y)).filter(|s| !self.squares.contains_key(s)));
                }
            }
        }
        let mut out: Vec<Square> = out.into_iter().collect();
        out.sort_unstable();
        out
    }

    pub fn is_waiting(&self) -> bool {
        self.asked.is_some()
    }

    pub fn probes(squares: &[Square]) -> Vec<[f32; 2]> {
        let at = |s: i64, k: i64| ((s * SIDE + k) as f64 * STEP_M) as f32;
        squares.iter().flat_map(|s| (0..SIDE * SIDE).map(|k| [at(s.0, k % SIDE), at(s.1, k / SIDE)])).collect()
    }

    pub(super) fn ask(&mut self, squares: Vec<Square>, read: Pending) {
        self.asked = Some((squares, read));
    }

    /// Takes in what was asked for, once it is back (`wait`: blocks until it is).
    pub fn take(&mut self, device: &wgpu::Device, wait: bool) {
        let Some(res) = self.asked.as_ref().and_then(|(_, p)| p.take(device, wait)) else { return };
        let Some((squares, _)) = self.asked.take() else { return };
        match res {
            Ok(v) => {
                let each = (SIDE * SIDE * 4) as usize;
                for (s, v) in squares.into_iter().zip(v.chunks_exact(each)) {
                    self.squares.insert(s, v.chunks_exact(4).map(|g| [g[0], g[1]]).collect());
                }
            }
            Err(e) => log::warn!("cdlod soil: the ground read failed ({e})"),
        }
    }

    fn get(&self, x: i64, y: i64) -> Option<[f32; 2]> {
        let s = self.squares.get(&(x.div_euclid(SIDE), y.div_euclid(SIDE)))?;
        Some(s[(y.rem_euclid(SIDE) * SIDE + x.rem_euclid(SIDE)) as usize])
    }

    /// The bed at a place, and the water over it if any.
    pub fn at(&self, p: DVec2) -> Option<(f64, Option<f64>)> {
        let q = p / STEP_M;
        let (c, f) = (q.floor(), q - q.floor());
        let g = |dx: i64, dy: i64| self.get(c.x as i64 + dx, c.y as i64 + dy);
        let four = [g(0, 0)?, g(1, 0)?, g(0, 1)?, g(1, 1)?];
        let mix = |k: usize| {
            let v = four.map(|g| f64::from(g[k]));
            (v[0] * (1.0 - f.x) + v[1] * f.x) * (1.0 - f.y) + (v[2] * (1.0 - f.x) + v[3] * f.x) * f.y
        };
        let near = four[usize::from(f.x > 0.5) + 2 * usize::from(f.y > 0.5)];
        let wet = near[1] > near[0] && near[1] > -1.0e4;
        Some((mix(0), wet.then(|| f64::from(near[1]))))
    }
}
