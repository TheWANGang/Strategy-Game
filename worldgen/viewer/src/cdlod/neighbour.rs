//! New villages for the demo (town.rs), one to a parcel, in the parcels next to one there is, and
//! the roads between them. The world's own villages lie a region apart, too far to look after
//! more than one.

use glam::DVec2;

use crate::world::World;

use super::ScaleConfig;
use super::river_sdf::RiverSegment;
use super::roads::{self, Road};
use super::settlement::{self, Settlement};
use super::hearth_site;

/// How far from other villages to look (m): nearer by than the first of these they would run into
/// each other. Where that finds no room, further off may.
const APART_M: [f64; 3] = [900.0, 1_250.0, 1_600.0];
/// No longer a road than this (m).
const MOST_ROAD_M: f64 = 9_000.0;
/// Fewer plots or fields than these are no village to play.
const LEAST_PLOTS: usize = 14;
const LEAST_FIELDS: usize = 6;

/// The parcel a place lies in.
pub fn parcel_at(world: &World, cell_m: f64, at: DVec2) -> Option<u32> {
    let c = (at / cell_m).floor();
    world.terrain.index(c.x as i64, c.y as i64).map(|i| world.terrain.parcel_id[i])
}

/// The land parcels that border on `parcel`, in id order.
fn round_about(world: &World, parcel: u32) -> Vec<u32> {
    let beside = world.manifest.parcel_edges.iter().filter_map(|e| match (e.a == parcel, e.b == parcel) {
        (true, false) => Some(e.b),
        (false, true) => Some(e.a),
        _ => None,
    });
    let land = |id: &u32| world.manifest.parcels.iter().any(|p| p.id == *id && !p.water);
    let mut out: Vec<u32> = beside.filter(land).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Each of `parcels` (in id order) with its middle, in cells.
fn middles(world: &World, parcels: &[u32]) -> Vec<(u32, DVec2)> {
    let mut sums = vec![(DVec2::ZERO, 0.0); parcels.len()];
    let t = &world.terrain;
    for (i, id) in t.parcel_id.iter().enumerate() {
        if let Ok(k) = parcels.binary_search(id) {
            sums[k].0 += DVec2::new((i % t.width) as f64 + 0.5, (i / t.width) as f64 + 0.5);
            sums[k].1 += 1.0;
        }
    }
    parcels.iter().zip(sums).filter(|(_, s)| s.1 > 0.0).map(|(id, s)| (*id, s.0 / s.1)).collect()
}

/// A village that could be founded, laid out and with its road, but not there yet.
pub struct Offer {
    pub settlement: Settlement,
    /// From the village it would be founded from, to it.
    pub road: Road,
    /// The streets of the two that the road joins.
    pub streets: [usize; 2],
}

/// Where in a parcel people would settle: the best place that is far enough from other
/// villages, and by the water if that is in the parcel too.
fn site(
    world: &World,
    scale: &ScaleConfig,
    rivers: &[RiverSegment],
    towns: &[Settlement],
    (parcel, middle): (u32, DVec2),
    apart_m: f64,
) -> Option<DVec2> {
    let good = |at: DVec2| {
        parcel_at(world, scale.cell_m, at) == Some(parcel) && towns.iter().all(|t| t.hearth.distance(at) >= apart_m)
    };
    let (x, y) = (middle.x as i64, middle.y as i64);
    let here = settlement::water_pull(world.manifest.chosen_seed, x, y);
    [here, 0.0].into_iter().find_map(|pull| {
        let cell = |x: i64, y: i64| good(DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * scale.cell_m);
        let at = hearth_site(world, scale, rivers, x, y, pull, cell);
        Some(DVec2::new(at.x, at.z)).filter(|at| good(*at))
    })
}

/// The parcels that a village could be founded in from `from`: those that border on its own and
/// have no village yet. Each comes with its middle, in cells.
pub fn next_door(world: &World, cell_m: f64, towns: &[Settlement], from: usize) -> Vec<(u32, DVec2)> {
    let parcel = |t: &Settlement| parcel_at(world, cell_m, t.hearth);
    let Some(own) = towns.get(from).and_then(parcel) else { return Vec::new() };
    let mut free = round_about(world, own);
    free.retain(|p| !towns.iter().any(|t| parcel(t) == Some(*p)));
    middles(world, &free)
}

/// The village that could be founded in a parcel from `from`, clear of all others and of `kept`
/// roads, with a road between the two. `towns` is left as it was.
pub fn offer(
    world: &World,
    scale: &ScaleConfig,
    rivers: &[RiverSegment],
    towns: &mut Vec<Settlement>,
    kept: &[&Road],
    from: usize,
    parcel: (u32, DVec2),
) -> Option<Offer> {
    let map = roads::Map::new(world, scale.cell_m, rivers);
    let mut last = None;
    for apart_m in APART_M {
        let hearth = site(world, scale, rivers, towns, parcel, apart_m)?;
        // The same place as before fails for the same reason.
        if last.replace(hearth) == Some(hearth) {
            continue;
        }
        let st = settlement::layout(world, scale.cell_m, rivers, hearth, settlement::hash_at(hearth));
        let (plots, fields) = st.room();
        let in_the_way = kept.iter().any(|r| r.points.iter().any(|p| st.covers(*p)));
        if plots < LEAST_PLOTS || fields < LEAST_FIELDS || in_the_way || towns.iter().any(|t| t.meets(&st)) {
            continue;
        }
        // It is there only while the road is looked for.
        towns.push(st);
        let road = map.road(rivers, towns, [from, towns.len() - 1]);
        let settlement = towns.pop()?;
        if let Some((road, streets)) = road.filter(|(r, _)| r.length() <= MOST_ROAD_M) {
            return Some(Offer { settlement, road, streets });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::river_sdf::extract_river_network;
    use super::super::settlement::tests::towns_of;
    use super::*;

    #[test]
    fn villages_can_be_founded_next_door_in_world_42() {
        found_three(42);
    }

    #[test]
    fn villages_can_be_founded_next_door_in_world_7() {
        found_three(7);
    }

    #[test]
    fn villages_can_be_founded_next_door_in_world_1() {
        found_three(1);
    }

    /// Founds one from the first village, then one from that, and so on.
    fn found_three(seed: u64) {
        let scale = ScaleConfig::default();
        let world = crate::world::generate("continents", seed, 6, 1, &crate::world::Shape::default()).unwrap();
        let (rivers, ..) = extract_river_network(&world, &scale, 65_536);
        let mut towns = towns_of(&world, &scale, &rivers);
        let mut roads: Vec<Road> = Vec::new();
        let mut from = 0;
        for step in 0..3 {
            let n = towns.len();
            let kept: Vec<&Road> = roads.iter().collect();
            let parcels = next_door(&world, scale.cell_m, &towns, from);
            let look = |p| offer(&world, &scale, &rivers, &mut towns, &kept, from, p);
            let mut all: Vec<Offer> = parcels.into_iter().filter_map(look).collect();
            assert_eq!(towns.len(), n, "offers leave the villages as they were");
            assert!(step > 0 || !all.is_empty(), "{seed}: nowhere to go from the first");
            if all.is_empty() {
                break;
            }
            let parcel = |t: &Settlement| parcel_at(&world, scale.cell_m, t.hearth).unwrap();
            let beside = round_about(&world, parcel(&towns[from]));
            for o in &all {
                let p = parcel(&o.settlement);
                assert!(beside.contains(&p), "{seed}: not next door");
                assert!(towns.iter().all(|t| parcel(t) != p), "{seed}: that parcel has a village");
                assert_eq!(o.road.towns, [from, n]);
            }
            let o = all.swap_remove(0);
            let ends = [o.road.points[0], o.road.points[o.road.points.len() - 1]];
            towns.push(o.settlement);
            for (k, street) in [from, n].into_iter().zip(o.streets) {
                towns[k].open_street(street);
            }
            for (k, end) in [from, n].into_iter().zip(ends) {
                towns[k].clear_for_game();
                towns[k].show_ways_out(true);
                towns[k].settle();
                let worn = towns[k].streets().iter().any(|s| s.points[s.walked()].distance(end) < 1.0);
                assert!(worn, "{seed}: the road ends at no street");
            }
            roads.push(o.road);
            from = n;
        }
    }
}
