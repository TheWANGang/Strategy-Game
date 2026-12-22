//! One index of everything built that the ground must know of (ADR 0039): the railways, the
//! canals and the roads, each a list of stretches, in one coarse grid.
//!
//! A shader asks once for a point and has every layer's answer (`works_find` in works.wgsl).
//! Where nothing is built that is one read. A new layer adds its stretches to the list and its
//! case to the shader's loop; no other lookup changes.

/// Keep in step with `WORKS_*` in works_layout.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Rail = 0,
    Canal = 1,
    Road = 2,
}

const BIN_M: f64 = 128.0;
const HEAD: usize = 8;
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
    let before: u32 = items.iter().filter(|i| i.layer != Layer::Road).map(|i| i.words.len() as u32).sum();
    let roads = items.iter().filter(|i| i.layer == Layer::Road).count() as u32;
    let mut out = vec![nx as u32, nz as u32, first, items.len() as u32, first + before, roads, first + at, 0];
    let mut first = lists as u32;
    for b in &bins {
        out.push(first);
        first += b.len() as u32;
    }
    out.push(first);
    bins.iter().for_each(|b| out.extend_from_slice(b));
    items.iter().for_each(|i| out.extend(i.words.iter().map(|v| v.to_bits())));
    if roads > 0 {
        out.resize(out.len() + super::crossings::MOST as usize * CROSS_WORDS, 0);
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
        assert_eq!(found(1510.0, 510.0), [(2, 1500.0)]);
        assert!(found(1000.0, 900.0).is_empty());
        assert_eq!(index(&[], (2048.0, 1024.0)), [0; HEAD]);
    }
}
