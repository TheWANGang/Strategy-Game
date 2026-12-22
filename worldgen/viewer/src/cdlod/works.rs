//! One index of everything built that the ground must know of (ADR 0039): the railways, the
//! canals and the roads, each a list of stretches, in one coarse grid.
//!
//! A shader asks once for a point and has every layer's answer (`works_find` in works.wgsl).
//! Where nothing is built that is one read. A new layer adds its stretches to the list and its
//! case to the shader's loop; no other lookup changes.

use std::collections::HashMap;

use glam::DVec2;

use super::river_sdf::RiverSegment;

/// Keep in step with `WORKS_*` in works_layout.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Rail = 0,
    Canal = 1,
    /// Only near what is built: elsewhere nobody asks.
    River = 2,
    Road = 3,
}

const BIN_M: f64 = 128.0;
const HEAD: usize = 10;
/// `CROSS_WORDS` in works_layout.wgsl.
pub const CROSS_WORDS: usize = 28;

/// A stretch of one layer.
pub struct Item {
    pub layer: Layer,
    /// How far beside its line it is looked for (m).
    pub reach_m: f64,
    /// Its ends (x, z, x, z), then what the layer's own shader reads.
    pub words: Vec<f32>,
}

/// The index as works_layout.wgsl has it, with room for the crossings. `items`: the roads' last.
pub fn index(items: &[Item], world_m: (f64, f64)) -> Vec<u32> {
    if items.is_empty() {
        return vec![0; HEAD];
    }
    debug_assert!(items.is_sorted_by_key(|i| i.layer as u32));
    let nx = (world_m.0 / BIN_M).ceil().max(1.0) as usize;
    let nz = (world_m.1 / BIN_M).ceil().max(1.0) as usize;
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nx * nz];
    let mut at = 0u32;
    for i in items {
        let cell = |v: f64, n: usize| ((v / BIN_M).floor().max(0.0) as usize).min(n - 1);
        let w = |k: usize| f64::from(i.words[k]);
        for z in cell(w(1).min(w(3)) - i.reach_m, nz)..=cell(w(1).max(w(3)) + i.reach_m, nz) {
            for x in cell(w(0).min(w(2)) - i.reach_m, nx)..=cell(w(0).max(w(2)) + i.reach_m, nx) {
                bins[z * nx + x].push(at | (i.layer as u32) << 28);
            }
        }
        at += i.words.len() as u32;
    }
    let lists = HEAD + nx * nz + 1;
    let listed: usize = bins.iter().map(Vec::len).sum();
    let first = (lists + listed) as u32;
    let before = |l: Layer| items.iter().filter(|i| (i.layer as u32) < l as u32).map(|i| i.words.len() as u32).sum::<u32>();
    let count = |l: Layer| items.iter().filter(|i| i.layer == l).count() as u32;
    let (roads, rivers) = (count(Layer::Road), count(Layer::River));
    let mut out = vec![nx as u32, nz as u32, first, items.len() as u32, first + before(Layer::Road), roads, first + at, 0, first + before(Layer::River), rivers];
    let mut first = lists as u32;
    for b in &bins {
        out.push(first);
        first += b.len() as u32;
    }
    out.push(first);
    bins.iter().for_each(|b| out.extend_from_slice(b));
    items.iter().for_each(|i| out.extend(i.words.iter().map(|v| v.to_bits())));
    if roads + rivers > 0 {
        out.resize(out.len() + super::crossings::MOST as usize * CROSS_WORDS, 0);
    }
    out
}

/// The rivers' stretches among `built`: those within reach of any of it. `walled`: whether
/// people have built up the banks at a place.
pub fn rivers(segs: &[RiverSegment], built: &[Item], walled: impl Fn(DVec2) -> bool) -> Vec<Item> {
    const NEAR_M: f64 = 30.0;
    let cell = |x: f64, z: f64| ((x / BIN_M).floor() as i64, (z / BIN_M).floor() as i64);
    let mut bins: HashMap<(i64, i64), Vec<(DVec2, DVec2)>> = HashMap::new();
    for i in built {
        let w = |k: usize| f64::from(i.words[k]);
        let (a, b) = (DVec2::new(w(0), w(1)), DVec2::new(w(2), w(3)));
        let (lo, hi) = (a.min(b) - NEAR_M, a.max(b) + NEAR_M);
        let (lo, hi) = (cell(lo.x, lo.y), cell(hi.x, hi.y));
        for z in lo.1..=hi.1 {
            (lo.0..=hi.0).for_each(|x| bins.entry((x, z)).or_default().push((a, b)));
        }
    }
    let from = |p: DVec2, (a, b): (DVec2, DVec2)| {
        let d = b - a;
        p.distance(a + d * ((p - a).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0))
    };
    let mut out = Vec::new();
    for r in segs.iter().filter(|r| r.half_width_m[0].max(r.half_width_m[1]) > 0.6) {
        let [a, b] = [r.p0, r.p1].map(super::river_sdf::drawn_at);
        let [p, q] = [a, b].map(|e| DVec2::new(f64::from(e[0]), f64::from(e[1])));
        let reach = p.distance(q) * 0.5 + NEAR_M;
        let mid = p.lerp(q, 0.5);
        if bins.get(&cell(mid.x, mid.y)).is_some_and(|l| l.iter().any(|s| from(mid, *s) < reach)) {
            // Hard rock is grey, softer buff (`STONE_*` in art/canal.wgsl).
            let stone = if r.meta[0] > 0.5 { 3.0 } else { 2.0 };
            let words = vec![a[0], a[1], b[0], b[1], r.water_y_m[0], r.water_y_m[1], r.half_width_m[0], r.half_width_m[1], stone, f32::from(u8::from(walled(mid)))];
            out.push(Item { layer: Layer::River, reach_m: 1.0, words });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_finds_every_stretch_in_reach_and_open_country_none() {
        let item = |layer, x: f32, reach_m| Item { layer, reach_m, words: vec![x, 500.0, x + 40.0, 500.0, 7.0] };
        let items = [item(Layer::Rail, 480.0, 64.0), item(Layer::Canal, 500.0, 60.0), item(Layer::Road, 1500.0, 30.0)];
        let w = index(&items, (2048.0, 1024.0));
        let found = |x: f64, z: f64| {
            let b = HEAD + (z / BIN_M) as usize * w[0] as usize + (x / BIN_M) as usize;
            let list = &w[w[b] as usize..w[b + 1] as usize];
            list.iter().map(|e| (e >> 28, f32::from_bits(w[(w[2] + (e & 0x0fff_ffff)) as usize]))).collect::<Vec<_>>()
        };
        assert_eq!(found(505.0, 520.0), [(0, 480.0), (1, 500.0)]);
        assert_eq!(found(1510.0, 510.0), [(3, 1500.0)]);
        assert!(found(1000.0, 900.0).is_empty());
        assert_eq!(index(&[], (2048.0, 1024.0)), [0; HEAD]);
    }
}
