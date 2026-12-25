//! Which resources each map parcel has for the village demo (town.rs). This is the demo's own
//! list, apart from the deposits that world generation marks in the ground: every resource here
//! has a rule of its own for where it is found.
//!
//! To add one: put it in `sim::town::Resource`, and its rule in `is_found`.

use std::collections::BTreeMap;

use sim::town::{Resource, Resources};

use crate::cdlod::config::ScaleConfig;
use crate::world::World;

/// Game lives in parcels with at least this much forest (ha): some 2 in 5 of them.
const HUNT_FOREST_HA: f64 = 60.0;
/// Fruit grows in parcels whose warmest month is at least this warm on average (°C): some half of
/// them, in the lowlands and the south.
const FRUIT_SUMMER_C: f64 = 15.0;
/// There is stone where the land rises by this much within a parcel (m): some 2 in 3 of them.
const HILLS_M: f32 = 80.0;
/// And this much is mountains, where there may be iron (m): some 1 in 5.
const MOUNTAINS_M: f32 = 400.0;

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
        Resource::Stone => reliefs(world).get(&parcel).is_some_and(|m| *m >= HILLS_M),
        Resource::Iron => has_iron(world, parcel),
    }
}

/// How far the highest land of each parcel lies above its lowest (m).
fn reliefs(world: &World) -> BTreeMap<u32, f32> {
    let t = &world.terrain;
    let mut ends: BTreeMap<u32, (f32, f32)> = BTreeMap::new();
    for i in (0..t.parcel_id.len()).filter(|i| t.is_land(*i)) {
        let h = t.elevation_m[i];
        let (lo, hi) = ends.entry(t.parcel_id[i]).or_insert((h, h));
        (*lo, *hi) = (lo.min(h), hi.max(h));
    }
    ends.into_iter().map(|(p, (lo, hi))| (p, hi - lo)).collect()
}

/// Every other parcel in the mountains has iron, and so does the one nearest to each place where
/// a player may start.
fn has_iron(world: &World, parcel: u32) -> bool {
    let mut mountains = reliefs(world);
    mountains.retain(|_, m| *m >= MOUNTAINS_M);
    if !mountains.contains_key(&parcel) {
        return false;
    }
    // Neighbours have numbers close to each other: this mixes them.
    if parcel.wrapping_mul(0x9E37_79B1) >> 31 == 0 {
        return true;
    }
    let t = &world.terrain;
    world.manifest.starts.iter().any(|s| {
        let away = |i: usize| {
            let x = (i % t.width).abs_diff(usize::from(s.x));
            let x = if t.wrap_x { x.min(t.width - x) } else { x };
            let y = (i / t.width).abs_diff(usize::from(s.y));
            x * x + y * y
        };
        let cells = (0..t.parcel_id.len()).filter(|i| t.is_land(*i) && mountains.contains_key(&t.parcel_id[*i]));
        let nearest = cells.min_by_key(|i| (away(*i), t.parcel_id[*i]));
        nearest.is_some_and(|i| t.parcel_id[i] == parcel)
    })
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
    fn hills_have_stone_and_some_mountains_iron_one_of_them_near_every_start() {
        for seed in [42, 7] {
            let world = crate::world::generate("continents", seed, 6, 1, &crate::world::Shape::default()).unwrap();
            let land: Vec<u32> = world.manifest.parcels.iter().filter(|p| !p.water).map(|p| p.id).collect();
            let has: Vec<(u32, Resources)> = land.iter().map(|p| (*p, of_parcel(&world, *p))).collect();
            let with = |r| has.iter().filter(|h| h.1.has(r)).count();
            let (stone, iron) = (with(Resource::Stone), with(Resource::Iron));
            assert!((land.len() / 2..land.len() * 4 / 5).contains(&stone), "{seed}: {stone} of {}", land.len());
            assert!(iron > 0 && iron < land.len() / 5, "{seed}: {iron} of {}", land.len());
            let relief = reliefs(&world);
            for (p, has) in &has {
                assert!(!has.has(Resource::Iron) || relief[p] >= MOUNTAINS_M && has.has(Resource::Stone), "{p}");
            }
            // The nearest cell of any mountain to a start is in a parcel with iron.
            let t = &world.terrain;
            for s in &world.manifest.starts {
                let away = |i: &usize| (i % t.width).abs_diff(usize::from(s.x)).pow(2) + (i / t.width).abs_diff(usize::from(s.y)).pow(2);
                let high = (0..t.parcel_id.len()).filter(|i| t.is_land(*i) && relief[&t.parcel_id[*i]] >= MOUNTAINS_M);
                let least = high.clone().map(|i| away(&i)).min().expect("mountains");
                let mut nearest = high.filter(|i| away(i) == least).map(|i| t.parcel_id[i]);
                assert!(t.wrap_x || nearest.any(|p| has.iter().any(|h| h.0 == p && h.1.has(Resource::Iron))));
            }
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
