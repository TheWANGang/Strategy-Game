//! Warships: a stand-in for the game's modern-age fleets (ADR 0020), as a layer of its own over
//! the generated world. For now one aircraft carrier, steaming a wide circle in open water.
//!
//! A ship is a pure function of time, so a frame can be drawn again from its clock. Its parts
//! (hull, island, each aircraft, the wake) are separate instances with a box each, traced in
//! ship_fields.wgsl; what they look like is art/ships.wgsl.

use std::f64::consts::{FRAC_PI_2, TAU};

use glam::DVec3;

use super::config::FloatingOrigin;
use super::railway::Puff;
use crate::world::World;

/// Drawn size over true size. Houses are drawn at twice theirs; a carrier is 333 m long as it
/// is, over three cells, so ships keep their own.
const SHIP_SIZE: f64 = 1.0;
/// About 30 knots.
const SPEED: f64 = 15.4;
/// The widest circle steamed, and the clear water kept outside it (m).
const TRACK_M: f64 = 1_500.0;
const CLEAR_M: f64 = 450.0;
const MIN_TRACK_M: f64 = 500.0;
/// The flight deck over the water. `DECK_Y` in art/ships.wgsl.
const DECK_M: f32 = 23.0;
const NUMBER: u32 = 92;
/// A jet is launched this often, stands on the catapult this long, and is followed this long.
const LAUNCH_EVERY_S: f64 = 50.0;
const ON_CATAPULT_S: f64 = 32.0;
const FLIGHT_S: f64 = 14.0;

/// What an instance is. Keep in step with `SHIP_*` in art/ships.wgsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Hull = 0,
    Island = 1,
    Jet = 2,
    Dome = 3,
    Wake = 4,
    Helo = 5,
    Hawk = 6,
    Tractor = 7,
    Crew = 8,
    Blast = 9,
    /// A fishing boat (boats.rs).
    Boat = 10,
}

/// One part of a ship. Keep in step with `ShipF` in ship_fields.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ShipInst {
    pub pos_yaw: [f32; 4],
    /// Rise per metre forward and to starboard; drawn size; the track's curvature (1/m).
    pub sway: [f32; 4],
    /// The part in the ship's frame (true m: forward, up, to starboard), and its heading there.
    pub place: [f32; 4],
    /// Where its dab grid is anchored; the ship's speed (true m/s).
    pub anchor: [f32; 4],
    /// Kind, variant (of the wake: metres run, as f32 bits), seed, the ship's number.
    pub look: [u32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Carrier {
    centre: DVec3,
    radius: f64,
}

#[derive(Debug, Default)]
pub struct Ships {
    carrier: Option<Carrier>,
}

impl Ships {
    /// Puts the carrier in the open water nearest `home` that has room for it; none if no sea has.
    pub fn new(world: &World, cell_m: f64, relief: f64, home: DVec3) -> Self {
        let t = &world.terrain;
        let (w, h) = (t.width as usize, t.height as usize);
        let sea = |i: usize| t.bathymetry_m[i] > 4.0 && t.water_level_m[i] <= t.sea_level_m + 0.05;
        let room = distance_to(w, h, |i| !sea(i));
        let need = (MIN_TRACK_M + CLEAR_M) / cell_m;
        let want = (TRACK_M + CLEAR_M) / cell_m;
        let best = (0..w * h).filter(|&i| f64::from(room[i]) >= need).min_by(|&a, &b| {
            let cost = |i: usize| {
                let (x, z) = (((i % w) as f64 + 0.5) * cell_m, ((i / w) as f64 + 0.5) * cell_m);
                let short = (want - f64::from(room[i])).max(0.0) * cell_m;
                (x - home.x).hypot(z - home.z) + short * 8.0
            };
            cost(a).total_cmp(&cost(b))
        });
        let carrier = best.map(|i| Carrier {
            centre: DVec3::new(
                ((i % w) as f64 + 0.5) * cell_m,
                f64::from(t.sea_level_m) * relief,
                ((i / w) as f64 + 0.5) * cell_m,
            ),
            radius: (f64::from(room[i]) * cell_m - CLEAR_M).min(TRACK_M),
        });
        Self { carrier }
    }

    /// Where the carrier is at `time_s`, for the headless tools.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn site(&self, time_s: f64) -> Option<DVec3> {
        self.carrier.map(|c| c.at(time_s).0)
    }

    /// The parts in view: within `reach_m` of `target`. `px`: an art pixel (m).
    pub fn draw(&self, target: DVec3, reach_m: f64, px: f32, time_s: f64, origin: &FloatingOrigin) -> (Vec<ShipInst>, Vec<Puff>) {
        let (mut out, mut steam) = (Vec::new(), Vec::new());
        if let Some(c) = &self.carrier {
            let (at, _) = c.at(time_s);
            if (at.x - target.x).hypot(at.z - target.z) < reach_m + 1_500.0 * SHIP_SIZE {
                c.draw(px / SHIP_SIZE as f32, time_s, origin, &mut out);
                c.steam(time_s, origin, &mut steam);
            }
        }
        (out, steam)
    }
}

impl Carrier {
    /// Place and heading. The circle is steamed turning to starboard.
    fn at(&self, time_s: f64) -> (DVec3, f64) {
        let a = (time_s * SPEED * SHIP_SIZE / self.radius).rem_euclid(TAU);
        (self.centre + DVec3::new(a.cos(), 0.0, a.sin()) * self.radius, a + FRAC_PI_2)
    }

    fn draw(&self, px: f32, time_s: f64, origin: &FloatingOrigin, out: &mut Vec<ShipInst>) {
        let (at, yaw) = self.at(time_s);
        let l = origin.to_local(at);
        // So long a ship hardly stirs: a slow pitch and roll, and a lean out of the turn.
        let pitch = 0.0022 * (time_s * TAU / 11.0).sin();
        let roll = 0.007 + 0.004 * (time_s * TAU / 17.0).sin();
        let ship = ShipInst {
            pos_yaw: [l.x, l.y, l.z, yaw as f32],
            sway: [pitch as f32, roll as f32, SHIP_SIZE as f32, (1.0 / self.radius) as f32],
            place: [0.0; 4],
            anchor: [l.x, l.y, l.z, SPEED as f32],
            look: [Kind::Hull as u32, 0, 0, NUMBER],
        };
        let mut part = |kind: Kind, variant: u32, seed: u32, place: [f32; 4]| {
            out.push(ShipInst { place, look: [kind as u32, variant, seed, NUMBER], ..ship });
        };
        part(Kind::Hull, 0, 0, [0.0; 4]);
        part(Kind::Island, 0, 0, [ISLAND_AT.0, DECK_M, ISLAND_AT.1, 0.0]);
        if px < 6.0 {
            for (k, (x, z)) in [(-162.0, 23.0), (-162.0, -23.0), (100.0, 25.0), (96.0, -22.5)].into_iter().enumerate() {
                part(Kind::Dome, 0, k as u32, [x, DECK_M - 2.5, z, 0.0]);
            }
        }
        for (k, (kind, squadron, place)) in parked().into_iter().enumerate() {
            // Past a few metres to the dab they go one at a time, not all at once.
            if px < 3.5 + 3.0 * ((k * 7 % 16) as f32 / 16.0) {
                part(kind, 1, squadron, place);
            }
        }
        if px < 1.2 {
            for (k, place) in TRACTORS.into_iter().enumerate() {
                part(Kind::Tractor, 0, k as u32, [place[0], DECK_M, place[1], place[2]]);
            }
        }
        if px < 0.8 {
            for (k, [x, z]) in crew(time_s).into_iter().enumerate() {
                part(Kind::Crew, 0, k as u32, [x, DECK_M, z, 0.0]);
            }
        }
        if px < 5.0
            && let Some(place) = launched(time_s)
        {
            part(Kind::Jet, 0, 1, place);
        }
        if px < 2.0 && time_s.rem_euclid(LAUNCH_EVERY_S) < ON_CATAPULT_S + 3.0 {
            part(Kind::Blast, 0, 0, [50.0, DECK_M, -8.0, 0.0]);
        }
        // The wake's dabs keep to a grid fixed in the world: its foam stays where it was made.
        let fixed = origin.to_local(DVec3::new(self.centre.x, at.y, self.centre.z));
        out.push(ShipInst {
            sway: [0.0, 0.0, ship.sway[2], ship.sway[3]],
            anchor: [fixed.x, fixed.y, fixed.z, SPEED as f32],
            look: [Kind::Wake as u32, ((time_s * SPEED).rem_euclid(65_536.0) as f32).to_bits(), 0, NUMBER],
            ..ship
        });
    }

    /// Steam from the catapult's slot after a shot, left hanging where it rose as the ship goes on.
    fn steam(&self, time_s: f64, origin: &FloatingOrigin, out: &mut Vec<Puff>) {
        let since = time_s.rem_euclid(LAUNCH_EVERY_S) - ON_CATAPULT_S;
        for k in 0..60 {
            let along = k as f64 / 59.0;
            // The piston passes ever faster, and steam follows it out.
            let age = (since - 2.3 * along.sqrt()) / (4.0 + (k * 5 % 7) as f64 * 0.35);
            if !(0.0..1.0).contains(&age) {
                continue;
            }
            let born = time_s - age * 4.0;
            let (at, yaw) = self.at(born);
            let (x, z) = (68.0 + 92.0 * along, -8.0 + 3.0 * along + ((k * 29) % 11) as f64 * 0.32 - 1.6);
            let ahead = DVec3::new(yaw.cos(), 0.0, yaw.sin());
            let across = DVec3::new(-yaw.sin(), 0.0, yaw.cos());
            // Drawn along with the ship at first by the air over its deck.
            let carried = ahead * (SPEED * age * 4.0 * 0.7);
            let up = DVec3::Y * (f64::from(DECK_M) + 0.2 + (3.0 + (k * 3 % 5) as f64) * age);
            let l = origin.to_local(at + carried + (ahead * x + across * z + up) * SHIP_SIZE);
            let r = (0.7 + (1.6 + (k * 13 % 9) as f64 * 0.25) * age) * SHIP_SIZE;
            out.push(Puff { centre: [l.x, l.y, l.z, r as f32], age: [age as f32, k as f32 / 60.0, 0.0, 0.0] });
        }
    }
}

const ISLAND_AT: (f32, f32) = (-34.0, 28.5);
/// Tow tractors: x, z, heading.
const TRACTORS: [[f32; 3]; 6] =
    [[56.0, 3.0, 0.4], [33.0, 4.0, -1.2], [-12.0, 14.0, 0.2], [-58.0, 13.0, 1.9], [-60.0, 17.0, 1.7], [112.0, 1.5, 0.1]];

/// Aircraft on the deck, wings folded: kind, squadron, place. They stand herringbone along the
/// starboard edge, tails over the side, squadron by squadron, clear of the landing strip and of
/// the port bow catapult; no two quite square to each other.
fn parked() -> Vec<(Kind, u32, [f32; 4])> {
    let inboard = -std::f32::consts::FRAC_PI_2;
    let mut out = Vec::new();
    let mut row = |kind: Kind, squadron: u32, n: usize, x: f32, step: f32, z: f32, yaw: f32| {
        for k in 0..n {
            let wobble = ((k * 37 + squadron as usize * 11) % 7) as f32 / 7.0 - 0.43;
            out.push((kind, squadron, [x + step * k as f32, DECK_M, z + wobble * 1.6, yaw + wobble * 0.12]));
        }
    };
    // The bow, over the starboard catapult.
    row(Kind::Jet, 1, 5, 80.0, 11.8, 12.0, inboard - 0.55);
    // Forward of the island.
    row(Kind::Jet, 2, 3, 33.0, 11.8, 23.5, inboard - 0.4);
    row(Kind::Hawk, 2, 2, 6.0, 13.0, 23.5, inboard - 0.3);
    // Aft of it: helicopters near, then more jets round the quarter.
    row(Kind::Helo, 0, 1, -66.0, 0.0, 26.0, 0.25);
    row(Kind::Jet, 3, 5, -128.0, 11.8, 21.5, inboard + 0.4);
    out
}

/// Deck crew: about the parked aircraft and tractors, and round the jet on the catapult, from
/// which they stand back as it goes.
fn crew(time_s: f64) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for (k, (_, _, [x, _, z, yaw])) in parked().into_iter().enumerate() {
        // Off its nose, a pace to one side.
        let d = 14.5 + (k % 3) as f32 * 1.3;
        let a = yaw + (k % 5) as f32 * 0.07 - 0.14;
        out.push([x + d * a.cos(), z + d * a.sin()]);
        if k % 3 == 0 {
            out.push([x + (d + 1.7) * (a + 0.1).cos(), z + (d + 1.7) * (a + 0.1).sin()]);
        }
    }
    let t = time_s.rem_euclid(LAUNCH_EVERY_S);
    let back = if t < ON_CATAPULT_S - 4.0 { 0.0 } else { ((t - ON_CATAPULT_S + 4.0) / 3.0).min(1.0) as f32 };
    for (x, z) in [(83.0, -2.5), (76.0, -1.0), (66.0, 2.5), (62.0, 3.6), (72.0, 2.0)] {
        out.push([x, z + back * 2.5]);
    }
    out
}

/// The jet on the second bow catapult: standing, shot off, climbing away.
fn launched(time_s: f64) -> Option<[f32; 4]> {
    let t = time_s.rem_euclid(LAUNCH_EVERY_S);
    let go = (t - ON_CATAPULT_S).max(0.0);
    if go > FLIGHT_S {
        return None;
    }
    // 92 m of track in 2.3 s; then it flies on, gaining on the ship.
    let shot = go.min(2.3);
    let after = go - shot;
    let x = 68.0 + 0.5 * 34.8 * shot * shot + 80.0 * after + 3.0 * after * after;
    let climb = 1.1 * (after - 0.4).max(0.0).powi(2);
    let z = -8.0 + 3.0 * (shot / 2.3);
    Some([x as f32, DECK_M + climb as f32, z as f32, 0.03])
}

/// Cells from each cell to the nearest one that `is`, or to the map's edge (chamfer distance).
fn distance_to(w: usize, h: usize, is: impl Fn(usize) -> bool) -> Vec<f32> {
    const D: f32 = std::f32::consts::SQRT_2;
    let mut d: Vec<f32> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let edge = x.min(y).min(w - 1 - x).min(h - 1 - y) as f32;
            if is(i) { 0.0 } else { edge }
        })
        .collect();
    for y in 1..h {
        for x in 1..w - 1 {
            let i = y * w + x;
            d[i] = d[i].min(d[i - 1] + 1.0).min(d[i - w] + 1.0).min(d[i - w - 1] + D).min(d[i - w + 1] + D);
        }
    }
    for y in (0..h - 1).rev() {
        for x in (1..w - 1).rev() {
            let i = y * w + x;
            d[i] = d[i].min(d[i + 1] + 1.0).min(d[i + w] + 1.0).min(d[i + w + 1] + D).min(d[i + w - 1] + D);
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_counts_from_land_and_edge() {
        let d = distance_to(21, 21, |i| i == 10 * 21 + 4);
        assert_eq!(d[10 * 21 + 4], 0.0);
        assert_eq!(d[10 * 21 + 7], 3.0);
        assert_eq!(d[10 * 21 + 18], 2.0);
    }

    #[test]
    fn the_carrier_keeps_its_speed_and_faces_its_way() {
        let c = Carrier { centre: DVec3::ZERO, radius: 1_000.0 };
        let ((p, yaw), (q, _)) = (c.at(100.0), c.at(100.1));
        let v = (q - p) / 0.1;
        assert!((v.length() - SPEED * SHIP_SIZE).abs() < 0.01);
        assert!((v.normalize() - DVec3::new(yaw.cos(), 0.0, yaw.sin())).length() < 0.01);
        // To starboard is towards the middle of the circle (the shader's curvature is positive).
        assert!(DVec3::new(-yaw.sin(), 0.0, yaw.cos()).dot(-p) > 0.0);
    }

    #[test]
    fn parked_jets_do_not_overlap() {
        let all: Vec<_> = parked().into_iter().map(|p| p.2).collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!((a[0] - b[0]).hypot(a[2] - b[2]) > 9.0, "{a:?} {b:?}");
            }
        }
    }
}
