//! Where each player's band starts: all within a few days' walk of each other, and each on land of
//! another kind. Every player's computer works them all out for itself from the world alone.

use std::collections::HashMap;

use glam::DVec2;
use sim::town::Resources;

use crate::net::client::SEATS;
use crate::walk::{How, Land};

/// How far the starts lie apart at least, in the first try and where there is less land (m). Two
/// villages have room beside each other from 900 on, and good land from about 1,300 (neighbour.rs).
const APART_M: [f64; 4] = [1_600.0, 1_250.0, 900.0, 250.0];
/// None is further from the first than this (m).
const FAR_M: f64 = 4_000.0;
/// They are looked for this often (m).
const STEP_M: f64 = 250.0;

/// The starts by seat, with the first where it is given. `has` tells what the land has at a place,
/// if it is land, and `fits` whether a village would have room there. There are fewer than seats
/// where people cannot get far.
pub fn starts(land: &Land, first: DVec2, has: impl Fn(DVec2) -> Option<(u32, Resources)>, fits: impl Fn(DVec2) -> bool) -> Vec<DVec2> {
    let n = (FAR_M / STEP_M) as i32;
    let around = (-n..=n).flat_map(|y| (-n..=n).map(move |x| DVec2::new(f64::from(x), f64::from(y)) * STEP_M));
    let mut places: Vec<(DVec2, u32, Resources)> = around.filter(|d| *d != DVec2::ZERO && d.length() <= FAR_M).filter_map(|d| has(first + d).map(|(parcel, has)| (first + d, parcel, has))).collect();
    // The nearest first, and always in the same order.
    places.sort_by_key(|p| ((p.0.distance(first)) as u32, p.0.x as i64, p.0.y as i64));
    let mut out = vec![first];
    let mut tried: HashMap<(i64, i64), bool> = HashMap::new();
    let mut taken: Vec<(u32, Resources)> = has(first).into_iter().collect();
    for apart in APART_M {
        while out.len() < SEATS {
            let free = |p: &&(DVec2, u32, Resources)| out.iter().all(|o| o.distance(p.0) >= apart);
            let mut open: Vec<&(DVec2, u32, Resources)> = places.iter().filter(free).collect();
            // Land that nobody has yet, then land like nobody's, then what is near.
            open.sort_by_key(|p| (taken.iter().filter(|t| t.0 == p.1).count(), taken.iter().filter(|t| t.1 == p.2).count()));
            let mut good = |at: DVec2| *tried.entry((at.x as i64, at.y as i64)).or_insert_with(|| land.way(first, at, How::Quickest).is_ok() && fits(at));
            let Some(p) = open.into_iter().find(|p| good(p.0)).copied() else { break };
            out.push(p.0);
            taken.push((p.1, p.2));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdlod::{borders, config::ScaleConfig};
    use crate::walk::tests::{land, land_of};
    use crate::world;

    #[test]
    fn everybody_starts_near_the_others_on_land_of_their_own() {
        for seed in [7, 42] {
            let w = world::generate("continents", seed, 4, 1, &world::Shape::default()).expect("a world");
            let (cell, all, land) = (ScaleConfig::default().cell_m, crate::resources::of_all(&w), land_of(&w));
            let s = &w.manifest.starts[0];
            let first = DVec2::new(f64::from(s.x) + 0.5, f64::from(s.y) + 0.5) * cell;
            let has = |at: DVec2| borders::smooth_parcel(&w, cell as f32, at.x as f32, at.y as f32).map(|p| (p.0, all[p.0 as usize]));
            let out = starts(&land, first, has, |_| true);
            assert_eq!((out.len(), out[0]), (SEATS, first), "{seed}");
            for (n, a) in out.iter().enumerate() {
                assert!(a.distance(first) <= FAR_M && land.way(first, *a, How::Quickest).is_ok());
                assert!(out[..n].iter().all(|b| a.distance(*b) >= APART_M[2]), "{seed}: {out:?}");
            }
            // The first few are what most games have.
            let kinds: Vec<Resources> = out[..4].iter().filter_map(|p| has(*p)).map(|p| p.1).collect();
            assert!((1..4).any(|k| kinds[k] != kinds[0]), "{seed}: {kinds:?}");
            assert_eq!(out, starts(&land, first, has, |_| true));
            let north = starts(&land, first, has, |p| p.y < first.y);
            assert!(north.len() > 1 && north[1..].iter().all(|p| p.y < first.y), "only where there is room");
        }
    }

    #[test]
    fn nobody_starts_where_the_others_cannot_get_to() {
        // An island 600 m across.
        let first = DVec2::splat(2_050.0);
        let island = land(|p| if p.distance(first) < 300.0 { 10.0 } else { -10.0 }, &[]);
        let out = starts(&island, first, |p| (p.distance(first) < 300.0).then(|| (0, Resources::default())), |_| true);
        assert!(!out.is_empty() && out.iter().all(|p| p.distance(first) < 300.0), "{out:?}");
    }
}
