//! A second village for the demo (town.rs), in a parcel next to the first one's, and the road
//! between them. The world's own villages lie a region apart, too far to look after two.

use glam::DVec2;

use crate::world::World;

use super::ScaleConfig;
use super::river_sdf::RiverSegment;
use super::roads::{self, Road};
use super::settlement::{self, Settlement};
use super::snap_dry_hearth_site;

/// Villages closer than this (m) would run into each other.
const LEAST_M: f64 = 900.0;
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

/// The land parcels that border on any of `these` and are none of them, in id order.
fn round_about(world: &World, these: &[u32]) -> Vec<u32> {
    let beside = world.manifest.parcel_edges.iter().filter_map(|e| match (these.contains(&e.a), these.contains(&e.b)) {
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

/// The middle of each of `parcels`, in cells, the nearest to `from` first.
fn middles(world: &World, parcels: &[u32], from: DVec2) -> Vec<DVec2> {
    let mut sums = vec![(DVec2::ZERO, 0.0); parcels.len()];
    let t = &world.terrain;
    for (i, id) in t.parcel_id.iter().enumerate() {
        if let Ok(k) = parcels.binary_search(id) {
            sums[k].0 += DVec2::new((i % t.width) as f64 + 0.5, (i / t.width) as f64 + 0.5);
            sums[k].1 += 1.0;
        }
    }
    let mut middles: Vec<DVec2> = sums.iter().filter(|s| s.1 > 0.0).map(|s| s.0 / s.1).collect();
    middles.sort_by(|a, b| a.distance(from).total_cmp(&b.distance(from)));
    middles
}

/// Adds a village beside the first of `towns`, as the last of them, with a road between the
/// two: in the parcel next door, or failing that one further on. `None`, and nothing added, if
/// there is no room for one that can be reached.
pub fn settle(world: &World, scale: &ScaleConfig, rivers: &[RiverSegment], towns: &mut Vec<Settlement>) -> Option<Road> {
    let cell_m = scale.cell_m;
    let home = towns.first()?.hearth;
    let mut known = vec![parcel_at(world, cell_m, home)?];
    for _ in 0..2 {
        let ring = round_about(world, &known);
        for middle in middles(world, &ring, home / cell_m) {
            let site = snap_dry_hearth_site(world, scale, rivers, middle.x as i64, middle.y as i64);
            let hearth = DVec2::new(site.x, site.z);
            // The best place near the middle may be over the border.
            let inside = parcel_at(world, cell_m, hearth).is_some_and(|p| ring.contains(&p));
            if !inside || towns.iter().any(|t| t.hearth.distance(hearth) < LEAST_M) {
                continue;
            }
            let st = settlement::layout(world, cell_m, rivers, hearth, settlement::hash_at(hearth));
            let (plots, fields) = st.room();
            if plots < LEAST_PLOTS || fields < LEAST_FIELDS || towns.iter().any(|t| t.meets(&st)) {
                continue;
            }
            towns.push(st);
            let last = towns.len() - 1;
            if let Some(road) = roads::join(world, cell_m, rivers, towns, [0, last], MOST_ROAD_M) {
                return Some(road);
            }
            towns.pop();
        }
        known.extend(ring);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::river_sdf::extract_river_network;
    use super::super::settlement::tests::towns_of;
    use super::*;

    #[test]
    fn the_second_village_stands_in_a_parcel_close_by() {
        let scale = ScaleConfig::default();
        let (mut found, mut next_door) = (0, 0);
        for seed in [42, 7, 1, 3] {
            let world = crate::world::generate("continents", seed, 6, 1, &crate::world::Shape::default()).unwrap();
            let (rivers, ..) = extract_river_network(&world, &scale, 65_536);
            let mut towns = towns_of(&world, &scale, &rivers);
            let n = towns.len();
            let Some(road) = settle(&world, &scale, &rivers, &mut towns) else {
                assert_eq!(towns.len(), n, "nothing half done");
                eprintln!("{seed}: none");
                continue;
            };
            found += 1;
            assert_eq!((towns.len(), road.towns), (n + 1, [0, n]));
            let parcels = [0, n].map(|k| parcel_at(&world, scale.cell_m, towns[k].hearth).unwrap());
            assert_ne!(parcels[0], parcels[1]);
            next_door += usize::from(round_about(&world, &parcels[..1]).contains(&parcels[1]));
            eprintln!("{seed}: {:?}, road {:.0} m, {} bridges", towns[n].room(), road.length(), road.bridges.len());
            // Played, each has its street worn to the road's end, and to no other road's.
            for (k, end) in [(0, road.points[0]), (n, road.points[road.points.len() - 1])] {
                towns[k].clear_for_game();
                towns[k].show_ways_out(true);
                towns[k].settle();
                let st = &towns[k];
                assert!(st.streets().iter().any(|s| s.points[s.walked()].distance(end) < 1.0), "{seed}: ends at no street");
            }
        }
        assert!(found >= 3 && next_door >= 2, "{found} of 4 worlds, {next_door} next door");
    }
}
