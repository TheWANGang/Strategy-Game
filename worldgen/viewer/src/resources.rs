//! Which resources each map parcel has for the village demo (town.rs). This is the demo's own
//! list, apart from the deposits that world generation marks in the ground: every resource here
//! has a rule of its own for where it is found.
//!
//! To add one: put it in `sim::town::Resource`, and its rule in `is_found`.

use sim::town::{Resource, Resources};

use crate::cdlod::config::ScaleConfig;
use crate::world::World;

/// Game lives in parcels with at least this much forest (ha): some 2 in 5 of them.
const HUNT_FOREST_HA: f64 = 60.0;
/// Fruit grows in parcels whose warmest month is at least this warm on average (°C): some half of
/// them, in the lowlands and the south.
const FRUIT_SUMMER_C: f64 = 15.0;

/// What a parcel has when the world is made. What is used up since then is the village's own
/// (`sim::town::Town::hunt`).
pub fn of_parcel(world: &World, parcel: u32) -> Resources {
    let all = Resource::ALL.into_iter().filter(|r| is_found(*r, world, parcel));
    all.fold(Resources::default(), Resources::and)
}

/// The rule for where a resource is found.
fn is_found(r: Resource, world: &World, parcel: u32) -> bool {
    match r {
        Resource::Fish => is_by_sea(world, parcel),
        Resource::Hunt => forest_ha(world, parcel) >= HUNT_FOREST_HA,
        Resource::Fruit => summer_c(world, parcel) >= FRUIT_SUMMER_C,
    }
}

/// How warm the warmest month is, on average over a parcel's land (°C).
fn summer_c(world: &World, parcel: u32) -> f64 {
    let t = &world.terrain;
    let own = (0..t.parcel_id.len()).filter(|i| t.parcel_id[*i] == parcel && t.is_land(*i));
    let (sum, n) = own.fold((0.0, 0.0), |(sum, n), i| (sum + f64::from(t.warm_month_c[i]), n + 1.0));
    sum / f64::max(n, 1.0)
}

/// How much of a parcel is forest for the rules (ha).
fn forest_ha(world: &World, parcel: u32) -> f64 {
    let t = &world.terrain;
    let cells = (0..t.parcel_id.len()).filter(|i| t.parcel_id[*i] == parcel && t.canopy[*i] >= 128);
    let cell_m = ScaleConfig::default().cell_m;
    cells.count() as f64 * cell_m * cell_m / 10_000.0
}

/// Whether any land of a parcel touches the sea. Lakes do not count.
fn is_by_sea(world: &World, parcel: u32) -> bool {
    let t = &world.terrain;
    let own = (0..t.parcel_id.len()).filter(|i| t.parcel_id[*i] == parcel && t.is_land(*i));
    own.into_iter().any(|i| {
        let (x, y) = ((i % t.width) as i64, (i / t.width) as i64);
        let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        beside.iter().filter_map(|(dx, dy)| t.index(x + dx, y + dy)).any(|j| !t.is_land(j))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_lives_in_some_parcels_and_not_in_most() {
        for seed in [42, 7] {
            let world = crate::world::generate("continents", seed, 6, 1, &crate::world::Shape::default()).unwrap();
            let land: Vec<u32> = world.manifest.parcels.iter().filter(|p| !p.water).map(|p| p.id).collect();
            let with = land.iter().filter(|p| of_parcel(&world, **p).has(Resource::Hunt)).count();
            assert!((land.len() / 5..land.len() / 2).contains(&with), "{seed}: {with} of {}", land.len());
        }
    }

    #[test]
    fn fruit_grows_in_about_half_of_the_parcels() {
        for seed in [42, 7] {
            let world = crate::world::generate("continents", seed, 6, 1, &crate::world::Shape::default()).unwrap();
            let land: Vec<u32> = world.manifest.parcels.iter().filter(|p| !p.water).map(|p| p.id).collect();
            let with = land.iter().filter(|p| of_parcel(&world, **p).has(Resource::Fruit)).count();
            assert!((land.len() / 4..land.len() * 3 / 4).contains(&with), "{seed}: {with} of {}", land.len());
        }
    }

    #[test]
    fn parcels_have_fish_where_they_border_on_the_sea() {
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let parcels = || world.manifest.parcels.iter();
        let is_sea = |id: u32| parcels().any(|p| p.id == id && p.water);
        let fish = |id: u32| of_parcel(&world, id).has(Resource::Fish);
        let land: Vec<u32> = parcels().filter(|p| !p.water).map(|p| p.id).collect();
        let with = land.iter().filter(|p| fish(**p)).count();
        assert!(with > 0 && with < land.len(), "{with} of {}", land.len());
        for p in land {
            let edges = world.manifest.parcel_edges.iter();
            let beside_sea = edges.filter(|e| e.a == p || e.b == p).any(|e| is_sea(e.a) || is_sea(e.b));
            assert!(!fish(p) || beside_sea, "parcel {p} has fish and no sea");
        }
    }
}
