//! Which resources each map parcel has for the village demo (town.rs). This is the demo's own
//! list, apart from the deposits that world generation marks in the ground: every resource here
//! has a rule of its own for where it is found.
//!
//! To add one: put it in `sim::town::Resource`, and its rule in `is_found`.

use sim::town::{Resource, Resources};

use crate::world::World;

/// What a parcel has.
pub fn of_parcel(world: &World, parcel: u32) -> Resources {
    let all = Resource::ALL.into_iter().filter(|r| is_found(*r, world, parcel));
    all.fold(Resources::default(), Resources::and)
}

/// The rule for where a resource is found.
fn is_found(r: Resource, world: &World, parcel: u32) -> bool {
    match r {
        Resource::Fish => is_by_sea(world, parcel),
    }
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
