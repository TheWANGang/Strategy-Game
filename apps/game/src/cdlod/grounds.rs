//! Where the boats of a village could fish: one ground to each stretch of sea on the map that they
//! can get to in time. The player chooses between them (`sim::town::fishing`).

use std::collections::BTreeMap;

use glam::DVec2;

use super::settlement::SEA_LEVEL_SLACK_M;
use crate::waters::Waters;
use crate::world::World;

/// Boats go at least this far out (m), clear of the shore they came from.
const LEAST_M: f64 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fishing {
    /// The parcel of the map.
    pub parcel: u32,
    pub at: DVec2,
    /// How far boats go to it.
    pub metres: f64,
}

/// The grounds that boats from any of these landing stages get to, the nearest first.
pub fn within_reach(world: &World, waters: &Waters, cell_m: f64, stages: &[DVec2]) -> Vec<Fishing> {
    let t = &world.terrain;
    let mut best: BTreeMap<u32, Fishing> = BTreeMap::new();
    for (at, metres) in stages.iter().flat_map(|s| waters.within(*s, f64::from(sim::town::fishing::FAR_M))) {
        let c = (at / cell_m).floor();
        // Fish are in the sea, not in lakes.
        let Some(i) = t.index(c.x as i64, c.y as i64).filter(|i| t.water_level_m[*i] <= t.sea_level_m + SEA_LEVEL_SLACK_M) else { continue };
        let parcel = t.parcel_id[i];
        // Far enough out if there is such a place, and then as near as can be.
        let worth = |m: f64| if m < LEAST_M { 1e9 - m } else { m };
        if best.get(&parcel).is_none_or(|b| worth(metres) < worth(b.metres)) {
            best.insert(parcel, Fishing { parcel, at, metres });
        }
    }
    let mut all: Vec<Fishing> = best.into_values().collect();
    all.sort_by(|a, b| a.metres.total_cmp(&b.metres).then(a.parcel.cmp(&b.parcel)));
    all
}
