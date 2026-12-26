//! Which resources each map parcel has for the game of the villages (town.rs). This is its own
//! list, apart from the deposits that world generation marks in the ground: every resource here
//! has a rule of its own for where it is found. How good the soil is (`sim::town::Soil`) does follow
//! from what world generation puts in the ground ([`grows`]).
//!
//! To add one: put it in `sim::town::Resource`, and its rule in `is_found`.

use sim::town::{Resource, Resources, Soil};
use worldgen::geology::Texture;

use crate::cdlod::config::ScaleConfig;
use crate::world::{Terrain, World};

/// Game lives in parcels with at least this much forest (ha): some 2 in 5 of them.
const HUNT_FOREST_HA: f64 = 60.0;
/// Fruit grows in parcels whose warmest month is at least this warm on average (°C): some half of
/// them, in the lowlands and the south.
const FRUIT_SUMMER_C: f64 = 15.0;
/// There is stone where the land rises by this much within a parcel (m): some 2 in 3 of them.
const HILLS_M: f32 = 80.0;
/// And this much is mountains, where there may be iron (m): some 1 in 5.
const MOUNTAINS_M: f32 = 400.0;
/// Below the first of these the soil of a parcel is poor, and from the second on it is rich, of what
/// ground at its best gives ([`grows`]). Some 1 in 4 parcels is poor, and as many are rich.
const SOILS: [f64; 2] = [0.2, 0.4];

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
    let of = |n: usize| {
        let found = Resource::ALL.into_iter().filter(|r| is_found(*r, n));
        found.fold(Resources::default(), Resources::and).on(soil(parcels[n].grows))
    };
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
    /// What its land gives on average, of what ground at its best does ([`grows`]).
    grows: f64,
    /// Whether any of its land touches the sea. Lakes do not count.
    by_sea: bool,
}

fn measured(world: &World) -> Vec<Parcel> {
    let t = &world.terrain;
    let count = t.parcel_id.iter().max().map_or(0, |p| *p as usize + 1);
    let cell_m = ScaleConfig::default().cell_m;
    let mut all = vec![Parcel { relief_m: 0.0, summer_c: 0.0, forest_ha: 0.0, grows: 0.0, by_sea: false }; count];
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
        p.grows += grows(t, i);
        let (x, y) = ((i % t.width) as i64, (i / t.width) as i64);
        let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        p.by_sea |= beside.iter().filter_map(|(dx, dy)| t.index(x + dx, y + dy)).any(|j| !t.is_land(j));
    }
    for (p, (cells, lo, hi)) in all.iter_mut().zip(land).filter(|(_, l)| l.0 > 0.0) {
        p.summer_c /= cells;
        p.grows /= cells;
        p.relief_m = hi - lo;
    }
    all
}

const fn soil(grows: f64) -> Soil {
    match grows {
        g if g < SOILS[0] => Soil::Poor,
        g if g < SOILS[1] => Soil::Fair,
        _ => Soil::Rich,
    }
}

/// How well grain does on a cell of land, from 0 to 1: whatever it lacks most, it lacks for all. It
/// wants deep ground that is neither sour, nor soaked, nor bone dry, loam or silt rather than sand,
/// and a warm summer.
fn grows(t: &Terrain, i: usize) -> f64 {
    let part = |n: f64, none: f64, all: f64| ((n - none) / (all - none)).clamp(0.0, 1.0);
    let depth = part(f64::from(t.soil_depth[i]), 0.0, 12.0);
    let lime = 0.3 + 0.7 * part(f64::from(t.soil_base[i]), 40.0, 140.0);
    let summer = part(f64::from(t.warm_month_c[i]), 8.0, 16.0);
    let wet = [0.6, 1.0, 0.9, 0.6, 0.2][usize::from(t.drainage[i]).min(4)];
    let kind = match t.soil_texture[i] {
        k if k == Texture::Loam as u8 || k == Texture::Silt as u8 => 1.0,
        k if k == Texture::Clay as u8 => 0.85,
        k if k == Texture::Peat as u8 => 0.5,
        _ => 0.6,
    };
    depth.min(lime).min(summer) * wet * kind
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
    fn a_world_has_a_fair_share_of_every_soil() {
        for seed in [42, 7] {
            let world = crate::world::generate("continents", seed, 6, 1, &crate::world::Shape::default()).unwrap();
            let all = of_all(&world);
            let land = world.manifest.parcels.iter().filter(|p| !p.water).map(|p| all[p.id as usize].soil());
            let land: Vec<Soil> = land.collect();
            for soil in Soil::ALL {
                let with = land.iter().filter(|s| **s == soil).count();
                assert!((land.len() / 8..land.len() * 3 / 5).contains(&with), "{seed}: {with} of {} {soil:?}", land.len());
            }
        }
    }

    #[test]
    fn grain_does_best_on_deep_ground_that_is_neither_sour_nor_soaked() {
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let mut t = world.terrain;
        t.soil_texture[0] = Texture::Loam as u8;
        (t.soil_depth[0], t.soil_base[0], t.drainage[0], t.warm_month_c[0]) = (30, 200, 1, 20.0);
        let good = grows(&t, 0);
        assert!((good - 1.0).abs() < 1e-9, "{good}");
        let spoilt: [fn(&mut Terrain); 5] =
            [|t| t.soil_depth[0] = 3, |t| t.soil_base[0] = 30, |t| t.drainage[0] = 4, |t| t.warm_month_c[0] = 10.0, |t| t.soil_texture[0] = Texture::Sand as u8];
        for spoil in spoilt {
            let mut worse = t.clone();
            spoil(&mut worse);
            assert!(grows(&worse, 0) < 0.7, "{}", grows(&worse, 0));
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
