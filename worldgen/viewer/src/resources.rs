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
/// There is stone where the land rises by this much within a parcel (m): some 2 in 3 of them.
const HILLS_M: f32 = 80.0;
/// And this much is mountains, where there may be iron (m): some 1 in 5.
const MOUNTAINS_M: f32 = 400.0;

/// What a parcel has when the world is made. What is used up since then is the village's own
/// (`sim::town::Town::hunt`).
pub fn of_parcel(world: &World, parcel: u32) -> Resources {
    of_all(world).get(parcel as usize).copied().unwrap_or_default()
}

/// What each parcel has, in the order of their numbers.
pub fn of_all(world: &World) -> Vec<Resources> {
    let parcels: Vec<Parcel> = measured(world);
    let iron = with_iron(world, &parcels);
    let is_found = |r: Resource, n: usize| {
        let p = &parcels[n];
        match r {
            Resource::Fish => p.by_sea,
            Resource::Hunt => p.forest_ha >= HUNT_FOREST_HA,
            Resource::Fruit => p.summer_c >= FRUIT_SUMMER_C,
            Resource::Stone => p.relief_m >= HILLS_M,
            Resource::Iron => iron[n],
        }
    };
    let of = |n: usize| Resource::ALL.into_iter().filter(|r| is_found(*r, n)).fold(Resources::default(), Resources::and);
    (0..parcels.len()).map(of).collect()
}

/// What the rules go by.
#[derive(Clone, Copy)]
struct Parcel {
    /// How far its highest land lies above its lowest (m).
    relief_m: f32,
    /// How warm the warmest month is, on average over its land (°C).
    summer_c: f64,
    /// How much of it is forest for the rules (ha).
    forest_ha: f64,
    /// Whether any of its land touches the sea. Lakes do not count.
    by_sea: bool,
}

fn measured(world: &World) -> Vec<Parcel> {
    let t = &world.terrain;
    let count = t.parcel_id.iter().max().map_or(0, |p| *p as usize + 1);
    let cell_m = ScaleConfig::default().cell_m;
    let mut all = vec![Parcel { relief_m: 0.0, summer_c: 0.0, forest_ha: 0.0, by_sea: false }; count];
    let mut land = vec![(0.0_f64, f32::INFINITY, f32::NEG_INFINITY); count];
    for i in 0..t.parcel_id.len() {
        let n = t.parcel_id[i] as usize;
        let p = &mut all[n];
        if t.canopy[i] >= 128 {
            p.forest_ha += cell_m * cell_m / 10_000.0;
        }
        if !t.is_land(i) {
            continue;
        }
        let (cells, lo, hi) = &mut land[n];
        (*cells, *lo, *hi) = (*cells + 1.0, lo.min(t.elevation_m[i]), hi.max(t.elevation_m[i]));
        p.summer_c += f64::from(t.warm_month_c[i]);
        let (x, y) = ((i % t.width) as i64, (i / t.width) as i64);
        let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        p.by_sea |= beside.iter().filter_map(|(dx, dy)| t.index(x + dx, y + dy)).any(|j| !t.is_land(j));
    }
    for (p, (cells, lo, hi)) in all.iter_mut().zip(land).filter(|(_, l)| l.0 > 0.0) {
        p.summer_c /= cells;
        p.relief_m = hi - lo;
    }
    all
}

/// Every other parcel in the mountains has iron, and so does the one nearest to each place where
/// a player may start.
fn with_iron(world: &World, parcels: &[Parcel]) -> Vec<bool> {
    let is_mountain = |n: usize| parcels[n].relief_m >= MOUNTAINS_M;
    // Neighbours have numbers close to each other: this mixes them.
    let mut has: Vec<bool> = (0..parcels.len()).map(|n| is_mountain(n) && (n as u32).wrapping_mul(0x9E37_79B1) >> 31 == 0).collect();
    let t = &world.terrain;
    for s in &world.manifest.starts {
        let away = |i: usize| {
            let x = (i % t.width).abs_diff(usize::from(s.x));
            let x = if t.wrap_x { x.min(t.width - x) } else { x };
            let y = (i / t.width).abs_diff(usize::from(s.y));
            x * x + y * y
        };
        let cells = (0..t.parcel_id.len()).filter(|i| t.is_land(*i) && is_mountain(t.parcel_id[*i] as usize));
        if let Some(i) = cells.min_by_key(|i| (away(*i), t.parcel_id[*i])) {
            has[t.parcel_id[i] as usize] = true;
        }
    }
    has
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
            let relief = measured(&world);
            for (p, has) in &has {
                assert!(!has.has(Resource::Iron) || relief[*p as usize].relief_m >= MOUNTAINS_M && has.has(Resource::Stone), "{p}");
            }
            // The nearest cell of any mountain to a start is in a parcel with iron.
            let t = &world.terrain;
            for s in &world.manifest.starts {
                let away = |i: &usize| (i % t.width).abs_diff(usize::from(s.x)).pow(2) + (i / t.width).abs_diff(usize::from(s.y)).pow(2);
                let high = (0..t.parcel_id.len()).filter(|i| t.is_land(*i) && relief[t.parcel_id[*i] as usize].relief_m >= MOUNTAINS_M);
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
