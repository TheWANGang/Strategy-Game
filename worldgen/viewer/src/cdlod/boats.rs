//! Fishing boats off the villages of the game that have a fishery: a few small sailing boats, each
//! going slowly round a circle of open sea near the village. Like a warship (ships.rs, whose layer
//! they are drawn in), a boat is a pure function of time.
//!
//! PLACEHOLDER: the boat is the sailing barge of the canals branch (`fishing_boat_sdf` in
//! art/ships.wgsl), drawn smaller.

use std::f64::consts::{FRAC_PI_2, TAU};

use glam::{DVec2, DVec3};

use super::config::FloatingOrigin;
use super::settlement::Land;
use super::ships::{Kind, ShipInst};
use crate::world::World;

/// Drawn size over the shape's own, which is 34 m long.
const SIZE: f64 = 0.6;
const SPEED: f64 = 1.6;
/// The circle sailed, and the open water kept outside it (m).
const TRACK_M: f64 = 45.0;
const CLEAR_M: f64 = 22.0;
/// At least this much water under it (m).
const DEPTH_M: f64 = 0.8;
/// No further from the village than this (m).
const REACH_M: f64 = 2_600.0;
/// The most boats off one village.
pub const MOST: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Boat {
    centre: DVec3,
    seed: u32,
}

/// The boats of one settlement.
#[derive(Debug)]
struct Fleet {
    settlement: usize,
    /// Where there is room, the nearest first.
    boats: Vec<Boat>,
    /// How many of them are out.
    out: usize,
}

#[derive(Debug, Default)]
pub struct Boats {
    fleets: Vec<Fleet>,
}

impl Boats {
    /// Says how many are out off each settlement. Room for them is looked for once.
    pub fn set(&mut self, world: &World, cell_m: f64, relief: f64, out: &[(usize, usize)], hearth: impl Fn(usize) -> Option<DVec2>) {
        for f in &mut self.fleets {
            f.out = 0;
        }
        for (settlement, n) in out {
            if let Some(f) = self.fleets.iter_mut().find(|f| f.settlement == *settlement) {
                f.out = *n;
            } else if let Some(at) = hearth(*settlement).filter(|_| *n > 0) {
                let y = f64::from(world.terrain.sea_level_m) * relief;
                let boat = |c: DVec2| Boat { centre: DVec3::new(c.x, y, c.y), seed: (c.x * 7.0 + c.y * 13.0) as u32 };
                let boats = room(world, cell_m, at).into_iter().map(boat).collect();
                self.fleets.push(Fleet { settlement: *settlement, boats, out: *n });
            }
        }
    }

    /// Adds those within `reach_m` of `target`.
    pub fn draw(&self, target: DVec3, reach_m: f64, time_s: f64, origin: &FloatingOrigin, to: &mut Vec<ShipInst>) {
        for b in self.fleets.iter().flat_map(|f| f.boats.iter().take(f.out)) {
            if (b.centre.x - target.x).hypot(b.centre.z - target.z) < reach_m + TRACK_M + 30.0 {
                to.push(b.draw(time_s, origin));
            }
        }
    }
}

impl Boat {
    /// Place and heading.
    fn at(&self, time_s: f64) -> (DVec3, f64) {
        let start = f64::from(self.seed % 628) / 100.0;
        let a = (start + time_s * SPEED / TRACK_M).rem_euclid(TAU);
        (self.centre + DVec3::new(a.cos(), 0.0, a.sin()) * TRACK_M, a + FRAC_PI_2)
    }

    fn draw(&self, time_s: f64, origin: &FloatingOrigin) -> ShipInst {
        let (at, yaw) = self.at(time_s);
        let l = origin.to_local(at);
        let own = f64::from(self.seed % 100);
        let pitch = 0.03 * ((time_s + own) * TAU / 4.3).sin();
        let roll = 0.05 + 0.04 * ((time_s + own) * TAU / 5.9).sin();
        ShipInst {
            pos_yaw: [l.x, l.y, l.z, yaw as f32],
            sway: [pitch as f32, roll as f32, SIZE as f32, 0.0],
            place: [0.0; 4],
            anchor: [l.x, l.y, l.z, SPEED as f32],
            look: [Kind::Boat as u32, 0, self.seed, 0],
        }
    }
}

/// The middles of circles of open sea about a place, the nearest first.
fn room(world: &World, cell_m: f64, near: DVec2) -> Vec<DVec2> {
    let t = &world.terrain;
    let land = Land::within(world, cell_m, &[], DVec2::ZERO, DVec2::ZERO);
    let is_sea = |p: DVec2| {
        let c = (p / cell_m).floor();
        t.index(c.x as i64, c.y as i64).is_some_and(|i| !t.is_land(i)) && land.freeboard(p) < -DEPTH_M
    };
    let ring = |c: DVec2, r: f64| (0..10).map(move |k| c + DVec2::from_angle(f64::from(k) * TAU / 10.0) * r);
    let mut found: Vec<DVec2> = Vec::new();
    let mut d = 60.0;
    while d < REACH_M {
        let n = (d * TAU / 60.0) as u32;
        for k in 0..n {
            let c = near + DVec2::from_angle(f64::from(k) * TAU / f64::from(n)) * d;
            let apart = 2.0 * (TRACK_M + CLEAR_M);
            if found.iter().all(|f| f.distance(c) > apart) && is_sea(c) && ring(c, TRACK_M + CLEAR_M).all(is_sea) {
                found.push(c);
                if found.len() == MOST {
                    return found;
                }
            }
        }
        d += 40.0;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::super::config::ScaleConfig;
    use super::*;

    #[test]
    fn boats_keep_to_the_sea_and_clear_of_each_other() {
        let scale = ScaleConfig::default();
        let world = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default()).unwrap();
        let t = &world.terrain;
        // A place on the coast.
        let sea = |x: i64, y: i64| t.index(x, y).is_some_and(|i| !t.is_land(i));
        let coast = (0..t.parcel_id.len()).filter(|i| t.is_land(*i)).find_map(|i| {
            let (x, y) = ((i % t.width as usize) as i64, (i / t.width as usize) as i64);
            sea(x + 4, y).then_some(DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * scale.cell_m)
        });
        let coast = coast.unwrap();
        let mut boats = Boats::default();
        let place = |k| (k == 3).then_some(coast);
        boats.set(&world, scale.cell_m, 1.0, &[(3, 2), (9, 2)], place);
        assert_eq!(boats.fleets.len(), 1, "no village, no boats");
        let fleet = &boats.fleets[0];
        assert!((2..=MOST).contains(&fleet.boats.len()) && fleet.out == 2);
        let land = Land::within(&world, scale.cell_m, &[], DVec2::ZERO, DVec2::ZERO);
        for s in 0..200 {
            let at: Vec<DVec3> = fleet.boats.iter().map(|b| b.at(f64::from(s)).0).collect();
            for (k, p) in at.iter().enumerate() {
                assert!(land.freeboard(DVec2::new(p.x, p.z)) < 0.0, "aground");
                assert!(at[..k].iter().all(|o| o.distance(*p) > 40.0), "too close");
            }
        }
        boats.set(&world, scale.cell_m, 1.0, &[], place);
        assert_eq!(boats.fleets[0].out, 0);
    }
}
