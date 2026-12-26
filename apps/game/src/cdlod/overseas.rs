//! Where a village lies that no road leads to: on the coast of other land than the player's, as
//! near by water as there is room for one with a dock. Many a world has only one land. There it is
//! on a far shore that is a good deal further on foot than by boat, or else well down the coast.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use glam::DVec2;

use super::neighbour::{self, Ground, Lies};
use super::Passage;
use super::settlement::{self, Settlement};
use crate::waters::Waters;
use crate::world::World;

/// Boats would not go further than this (m).
const FAR_M: f64 = 12_000.0;
/// Settlers go no further than this by water (m).
const SETTLERS_M: f64 = 9_000.0;
/// From the water boats go out by to the hearth (m), not to build in the surf nor out of its reach.
const INLAND_M: [f64; 2] = [200.0, 600.0];
/// How far from the first village to look for water if it has no shore (m).
const TO_WATER_M: f64 = 4_000.0;
/// On the same land it is no nearer by water than this (m), and so many times as far on foot.
const LEAST_M: f64 = 3_000.0;
const LONGER_ON_FOOT: f64 = 1.5;
/// Or, where there is no such shore, just so far along the coast by water (m).
const DOWN_THE_COAST_M: f64 = 5_000.0;
/// How many parcels are looked at, and places tried, which are so far apart (m).
const PARCELS: usize = 40;
const TRIED: usize = 12;
const APART_M: f64 = 300.0;
/// So many shores are worth a closer look for settlers, so far apart (m).
const LIKELY: usize = 12;
const LIKELY_APART_M: f64 = 900.0;

/// How far it is to each cell on dry land from a place (m), infinite where nobody can walk to.
fn on_foot(world: &World, cell_m: f64, from: usize) -> Vec<f64> {
    let t = &world.terrain;
    let mut far = vec![f64::INFINITY; t.width * t.height];
    far[from] = 0.0;
    let mut open = BinaryHeap::from([Reverse((0_u64, from))]);
    while let Some(Reverse((bits, i))) = open.pop() {
        let here = f64::from_bits(bits);
        if here > far[i] {
            continue;
        }
        let (x, y) = ((i % t.width) as i64, (i / t.width) as i64);
        for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
            let Some(j) = t.index(x + dx, y + dy).filter(|j| t.is_land(*j)) else { continue };
            let to = here + cell_m * ((dx * dx + dy * dy) as f64).sqrt();
            if to < far[j] {
                far[j] = to;
                open.push(Reverse((to.to_bits(), j)));
            }
        }
    }
    far
}

/// A village like that, seen from `home`, one of `towns` by its number: the nearest with `plots` plots by its
/// streets, or else the one with the most. `on.rivers`: all there are.
pub fn village(on: &Ground, towns: &[Settlement], home: usize, waters: &Waters, plots: usize) -> Option<Settlement> {
    let (world, cell_m) = (on.world, on.scale.cell_m);
    let t = &world.terrain;
    let home = towns.get(home)?;
    let cell = |at: DVec2| ((at.x / cell_m).floor() as i64, (at.y / cell_m).floor() as i64);
    let index = |at: DVec2| { let c = cell(at); t.index(c.0, c.1) };
    let walk = on_foot(world, cell_m, index(home.hearth)?);
    let stage = home.parcels().iter().find_map(|p| p.dock).map(|d| d.0);
    // Without a dock for boats it is still there, for a town on wider water to trade with.
    let near = |at: DVec2, far_m: f64| waters.haven(at, far_m, super::TURNS_M).map(|p| p.at);
    let from = stage.and_then(|at| near(at, super::DOCK_WATER_M)).or_else(|| near(home.hearth, TO_WATER_M))?;
    let mut sea = waters.within(from, FAR_M);
    sea.sort_by(|a, b| a.1.total_cmp(&b.1));

    let other = |i: usize, _: f64| walk[i].is_infinite();
    let far_shore = |i: usize, metres: f64| metres >= LEAST_M && walk[i] >= metres * LONGER_ON_FOOT;
    let look = |across: &dyn Fn(usize, f64) -> bool| look(on, towns, waters, plots, from, &sea, across);
    let down_the_coast = |_: usize, metres: f64| metres >= DOWN_THE_COAST_M;
    look(&other).or_else(|| look(&far_shore)).or_else(|| look(&down_the_coast))
}

/// The nearest `most` parcels by water that have land by it, of those cells that `across` takes
/// (by their number, and how far off by water they are), and how far it is by water to each such cell:
/// infinite if it is too near the surf.
fn coast(on: &Ground, sea: &[(DVec2, f64)], most: usize, across: &dyn Fn(usize, f64) -> bool) -> (Vec<u32>, HashMap<usize, f64>) {
    let cell_m = on.scale.cell_m;
    let t = &on.world.terrain;
    let cell = |at: DVec2| ((at.x / cell_m).floor() as i64, (at.y / cell_m).floor() as i64);
    let reach = (INLAND_M[1] / cell_m).ceil() as i64;
    let mut parcels: Vec<u32> = Vec::new();
    let mut by_water: HashMap<usize, f64> = HashMap::new();
    for (at, metres) in sea {
        let c = cell(*at);
        for (x, y) in (-reach..=reach).flat_map(|dy| (-reach..=reach).map(move |dx| (c.0 + dx, c.1 + dy))) {
            let away = DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * cell_m - *at;
            let Some(i) = t.index(x, y).filter(|i| t.is_land(*i) && across(*i, *metres) && away.length() <= INLAND_M[1]) else { continue };
            let parcel = t.parcel_id[i];
            if !parcels.contains(&parcel) {
                if parcels.len() == most {
                    continue;
                }
                parcels.push(parcel);
            }
            // Too near the surf for good, from whichever side.
            let to = if away.length() < INLAND_M[0] { f64::INFINITY } else { *metres };
            let known = by_water.entry(i).or_insert(to);
            if to == f64::INFINITY {
                *known = to;
            }
        }
    }
    (parcels, by_water)
}

/// Shores that settlers could sail to.
#[derive(Default)]
pub struct Shores {
    pub parcels: Vec<u32>,
    /// How a village would lie at each cell near the water.
    pub ratings: Vec<(DVec2, Lies)>,
    /// Where there is most likely a good place, the nearest by water first.
    pub likely: Vec<DVec2>,
}

/// The shores that settlers could sail to from the water by `from`, in none of the parcels `not` and
/// none with a village.
pub fn shores(on: &Ground, towns: &[Settlement], waters: &Waters, from: DVec2, not: &[u32]) -> Shores {
    let (world, cell_m) = (on.world, on.scale.cell_m);
    let t = &world.terrain;
    let Some(dock) = waters.haven(from, super::DOCK_WATER_M, super::TURNS_M) else { return Default::default() };
    let mut sea = waters.within(dock.at, SETTLERS_M);
    sea.sort_by(|a, b| a.1.total_cmp(&b.1));
    let taken: Vec<u32> = towns.iter().filter_map(|t| neighbour::parcel_at(world, cell_m, t.hearth)).chain(not.iter().copied()).collect();
    let (parcels, by_water) = coast(on, &sea, usize::MAX, &|i, _| !taken.contains(&t.parcel_id[i]));
    let ids: Vec<(u32, DVec2)> = parcels.iter().map(|p| (*p, DVec2::ZERO)).collect();
    let by_shore = |at: DVec2| t.index((at.x / cell_m).floor() as i64, (at.y / cell_m).floor() as i64).is_some_and(|i| by_water.contains_key(&i));
    let ratings: Vec<(DVec2, Lies)> = neighbour::ratings(world, cell_m, towns, &ids).into_iter().filter(|(at, _)| by_shore(*at)).collect();

    let metres = |at: DVec2| t.index((at.x / cell_m).floor() as i64, (at.y / cell_m).floor() as i64).and_then(|i| by_water.get(&i)).copied();
    let mut good: Vec<(DVec2, f64)> = ratings.iter().filter(|r| r.1 == Lies::Well).filter_map(|r| Some((r.0, metres(r.0).filter(|m| m.is_finite())?))).collect();
    good.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut likely: Vec<DVec2> = Vec::new();
    for (at, _) in good {
        if likely.len() < LIKELY && likely.iter().all(|o| o.distance(at) > LIKELY_APART_M) && settlement::docks::has_landing(world, cell_m, at) {
            likely.push(at);
        }
    }
    Shores { parcels, ratings, likely }
}

/// How settlers would sail from a dock to a village as it is laid out: to its first place for a
/// dock, as that is where its boats will lie. None if boats do not get there.
pub fn passage(world: &World, cell_m: f64, waters: &Waters, from: DVec2, to: &Settlement) -> Option<Passage> {
    let (at, yaw) = to.dock_sites(world, cell_m, waters).first()?.stage();
    let lane = waters.lane([from, at], super::DOCK_WATER_M, super::TURNS_M)?;
    Some(Passage { metres: lane.metres, at, yaw })
}

/// The same on those cells of land that count as across the water, by how far boats go to them.
#[allow(clippy::too_many_arguments)]
fn look(on: &Ground, towns: &[Settlement], waters: &Waters, plots: usize, from: DVec2, sea: &[(DVec2, f64)], across: &dyn Fn(usize, f64) -> bool) -> Option<Settlement> {
    let (world, cell_m) = (on.world, on.scale.cell_m);
    let index = |at: DVec2| world.terrain.index((at.x / cell_m).floor() as i64, (at.y / cell_m).floor() as i64);
    let (mut parcels, by_water) = coast(on, sea, PARCELS, across);
    parcels.retain(|p| !towns.iter().any(|t| neighbour::parcel_at(world, cell_m, t.hearth) == Some(*p)));

    let ids: Vec<(u32, DVec2)> = parcels.iter().map(|p| (*p, DVec2::ZERO)).collect();
    let mut places: Vec<(f64, DVec2)> = neighbour::ratings(world, cell_m, towns, &ids)
        .into_iter()
        .filter(|(_, lies)| *lies != Lies::Badly)
        .filter_map(|(at, lies)| {
            let metres = by_water.get(&index(at)?).filter(|m| m.is_finite())?;
            // Good ground is worth going further for.
            Some((metres + if lies == Lies::Well { 0.0 } else { 3_000.0 }, at))
        })
        .collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut tried: Vec<DVec2> = Vec::new();
    let mut best: Option<(usize, Settlement)> = None;
    for (_, at) in places {
        if tried.len() == TRIED {
            break;
        }
        if tried.iter().any(|o| o.distance(at) < APART_M) {
            continue;
        }
        if !settlement::docks::has_landing(world, cell_m, at) {
            continue;
        }
        tried.push(at);
        let rivers = neighbour::rivers_near(on.rivers, cell_m, at, &[]);
        let near = Ground { rivers: &rivers, ..*on };
        let (Some(st), None) = neighbour::lay_at(&near, towns, &parcels, at) else { continue };
        let room = st.room().0.min(plots);
        if best.as_ref().is_some_and(|b| b.0 >= room) {
            continue;
        }
        let docks = st.dock_sites(world, cell_m, waters);
        if !docks.iter().any(|d| waters.lane([from, d.middle()], super::DOCK_WATER_M, super::TURNS_M).is_some()) {
            continue;
        }
        best = Some((room, *st));
        if room == plots {
            break;
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::super::river_sdf::extract_river_network;
    use super::super::settlement::tests::towns_of;
    use super::super::{DOCK_WATER_M, ScaleConfig, TURNS_M};
    use super::*;

    #[test]
    fn it_lies_across_the_water_with_a_dock_that_boats_get_to() {
        let mut found = 0;
        for (preset, seed) in [("continents", 42), ("archipelago", 42), ("archipelago", 7)] {
            let scale = ScaleConfig::default();
            let world = crate::world::generate(preset, seed, 6, 1, &crate::world::Shape::default()).unwrap();
            let (rivers, ..) = extract_river_network(&world, &scale, 65_536);
            let ways = crate::waterways::of_world(&world, scale.cell_m, &rivers);
            let towns = towns_of(&world, &scale, &rivers);
            let on = Ground { world: &world, scale: &scale, rivers: &rivers, kept: &[], found: &[] };
            let began = std::time::Instant::now();
            let st = village(&on, &towns, 0, &ways.waters, 20);
            println!("{preset} {seed}: {} in {:?}", st.is_some(), began.elapsed());
            let Some(st) = st else { continue };
            found += 1;
            // A saved game has only the hearth to lay it out by.
            let again = super::super::settlement::layout(&world, scale.cell_m, &rivers, st.hearth, super::super::settlement::hash_at(st.hearth));
            assert!(again == st, "{preset} {seed}: laid out differently a second time");
            let cell = |at: DVec2| world.terrain.index((at.x / scale.cell_m) as i64, (at.y / scale.cell_m) as i64).unwrap();
            let walk = on_foot(&world, scale.cell_m, cell(towns[0].hearth))[cell(st.hearth)];
            let home = ways.waters.haven(towns[0].hearth, TO_WATER_M, TURNS_M).unwrap().at;
            let docks = st.dock_sites(&world, scale.cell_m, &ways.waters);
            let lanes = docks.iter().filter_map(|d| ways.waters.lane([home, d.middle()], DOCK_WATER_M, TURNS_M));
            let metres = lanes.map(|l| l.metres).fold(f64::INFINITY, f64::min);
            println!("  {:?} plots, {:.1} km by water", st.room(), metres / 1000.0);
            assert!(metres < FAR_M * 1.6 && walk > LEAST_M, "{preset} {seed}: {metres} m by water, {walk} on foot");
        }
        assert!(found > 1, "hardly anywhere");
    }

    #[test]
    fn settlers_can_sail_to_shores_with_room_for_a_village() {
        let scale = ScaleConfig::default();
        let world = crate::world::generate("continents", 7, 6, 1, &crate::world::Shape::default()).unwrap();
        let (rivers, ..) = extract_river_network(&world, &scale, 65_536);
        let ways = crate::waterways::of_world(&world, scale.cell_m, &rivers);
        let towns = towns_of(&world, &scale, &rivers);
        let on = Ground { world: &world, scale: &scale, rivers: &rivers, kept: &[], found: &[] };
        let from = towns[0].dock_sites(&world, scale.cell_m, &ways.waters)[0].middle();
        let own = neighbour::parcel_at(&world, scale.cell_m, towns[0].hearth).unwrap();
        let next_door: Vec<u32> = neighbour::next_door(&world, scale.cell_m, &towns, 0).iter().map(|p| p.0).collect();
        let began = std::time::Instant::now();
        let Shores { parcels, ratings, likely } = shores(&on, &towns, &ways.waters, from, &next_door);
        println!("{} parcels, {} cells in {:?}", parcels.len(), ratings.len(), began.elapsed());
        assert!(!parcels.contains(&own) && !parcels.iter().any(|p| next_door.contains(p)));
        let good: Vec<DVec2> = ratings.iter().filter(|r| r.1 == Lies::Well).map(|r| r.0).collect();
        assert!(good.len() > 50, "{}", good.len());
        let sail = |at: &DVec2| {
            let rivers = neighbour::rivers_near(&rivers, scale.cell_m, *at, &[]);
            let (Some(st), None) = neighbour::lay_at(&Ground { rivers: &rivers, ..on }, &towns, &parcels, *at) else { return None };
            Some(passage(&world, scale.cell_m, &ways.waters, from, &st).map(|p| (p.metres, p.at.distance(st.hearth))))
        };
        let of_likely = likely.iter().filter_map(|at| sail(at).flatten()).count();
        println!("{of_likely} of {} likely ones", likely.len());
        assert!(of_likely >= 3 && of_likely * 2 > likely.len(), "{of_likely} of {likely:?}");
        let tried = good.iter().step_by(good.len() / 12).filter_map(sail);
        let tried: Vec<_> = tried.collect();
        println!("{tried:?}");
        let sails = tried.iter().flatten().count();
        assert!(sails * 2 > tried.len() && sails > 3, "{tried:?}");
        assert!(tried.iter().flatten().all(|(m, walk)| *m < SETTLERS_M * 1.6 && *walk < 800.0), "{tried:?}");
    }
}
