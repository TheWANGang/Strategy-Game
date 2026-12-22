//! The people of a railway: who waits, boards and gets off (citizens.rs).
//!
//! Everything follows from the timetable. A seat has a rider for each run of the train or has
//! none; whoever has it walks out of the station before the train is in, waits near where
//! their door will stop, climbs in, sits in the window (art/railway.wgsl `coach_paint` draws
//! the same person there) and at the other end walks from that door into that station.

use glam::DVec2;

use super::citizens::{Act, Citizen, Crowd, Dress, Footing, Load, Route, mix, settled, share, stroll, turn, walk_s};
use super::railway::{BOARDING_S, Call, Railways};
use super::settlement::hash_at;

/// Across the line (m), as in art/railway.wgsl: the coach's side, the platform and the front
/// of the station behind it.
const DOOR_Z: f64 = 2.7;
const EDGE_Z: f64 = 4.3;
const BACK_Z: f64 = 9.2;
const STATION_Z: f64 = 10.9;
/// Clear of the posts that carry the canopy.
const LANE_Z: f64 = 8.1;
const PLATFORM_TOP_M: f64 = 1.5;
/// The earliest anybody comes out to wait, and the longest a walk along the platform (s).
const EARLY_S: f64 = 75.0;
const WALK_S: f64 = 60.0;

pub fn people(railways: &Railways, crowd: &mut Crowd) {
    let now = crowd.time_s;
    // A halt that ended a walk ago still has people on its platform.
    railways.calls(now - WALK_S - 30.0, now + EARLY_S, &mut |call| {
        let door = call.line.at(call.exit);
        if !crowd.sees(DVec2::new(door.x, door.z), 160.0) {
            return;
        }
        if let Some(c) = master(call, now) {
            crowd.add(&Citizen { dress: Dress::Railway, load: Load::None, ..place(call, c) });
        }
        for seat in 0..call.seats() {
            let new = call.rider(call.run, seat).and_then(|id| boarding(call, seat, id, now));
            let old = call.rider(call.run_before, seat).and_then(|id| alighting(call, seat, id, now));
            for c in [new, old].into_iter().flatten() {
                crowd.add(&place(call, c));
            }
        }
    });
}

/// Somebody in the line's own frame: along it and across it.
struct OnPlatform {
    id: u32,
    at: DVec2,
    ahead: DVec2,
    act: Act,
    walked: f64,
    pace: f64,
}

fn speed(id: u32) -> f64 {
    2.2 + 0.9 * share(id, 6)
}

/// Whoever keeps the station comes out to see each train in and away.
fn master(call: &Call, now: f64) -> Option<OnPlatform> {
    let id = mix(hash_at(DVec2::new(door_of(call).x, door_of(call).z)), 77);
    let way = Route::new(vec![
        DVec2::new(call.exit, STATION_Z),
        DVec2::new(call.exit, LANE_Z),
        DVec2::new(call.exit + 3.2, LANE_Z - 0.6),
        DVec2::new(call.exit + 3.6, 5.6),
    ]);
    let walk_s = walk_s(way.length(), 2.4);
    let (out_s, in_s) = (call.stops_s - 26.0, call.stops_s + BOARDING_S + 7.0);
    if now < out_s || now > in_s + walk_s {
        return None;
    }
    let t = (now - out_s).min(in_s + walk_s - now);
    let (s, pace) = stroll(t, way.length(), 2.4);
    let (at, ahead) = way.walk(s, 0.0);
    if t < walk_s {
        let ahead = if now > in_s { -ahead } else { ahead };
        return Some(OnPlatform { id, at, ahead, act: Act::Walk, walked: s, pace });
    }
    let pace = settled(now - out_s - walk_s, in_s - now);
    let from = if now * 2.0 < out_s + walk_s + in_s { ahead } else { -ahead };
    Some(OnPlatform { id, at, ahead: turn(from, DVec2::NEG_Y, pace), act: Act::Stand, walked: 0.0, pace })
}

fn door_of(call: &Call) -> glam::DVec3 {
    call.line.at(call.exit)
}

fn boarding(call: &Call, seat: u32, id: u32, now: f64) -> Option<OnPlatform> {
    let door = call.door(seat);
    let spot = DVec2::new(door + (share(id, 31) - 0.5) * 2.4, 4.8 + 1.0 * share(id, 32));
    let way = Route::new(vec![
        DVec2::new(call.exit, STATION_Z),
        DVec2::new(call.exit, LANE_Z),
        DVec2::new(spot.x, LANE_Z),
        spot,
    ]);
    let out_s = call.stops_s - 4.0 - share(id, 33) * (EARLY_S - 30.0) - walk_s(way.length(), speed(id));
    let t = now - out_s;
    if t < 0.0 {
        return None;
    }
    let arrives_s = walk_s(way.length(), speed(id));
    if t < arrives_s {
        let (s, pace) = stroll(t, way.length(), speed(id));
        let (at, ahead) = way.walk(s, 0.0);
        return Some(OnPlatform { id, at, ahead, act: Act::Walk, walked: s, pace });
    }
    let boards = call.boards_s(seat);
    if now < boards {
        // Looking down the line for it, then at the door.
        let came = way.walk(way.length(), 0.0).1;
        let watch = turn(came, DVec2::new(share(id, 34) - 0.5, -0.8).normalize(), settled(t - arrives_s, f64::INFINITY));
        let ahead = turn(watch, DVec2::NEG_Y, settled(now - call.stops_s, f64::INFINITY));
        let act = if share(id, 35) < 0.3 { Act::Talk } else { Act::Stand };
        return Some(OnPlatform { id, at: spot, ahead, act, walked: 0.0, pace: settled(t - arrives_s, boards - now) });
    }
    let way = Route::new(vec![spot, DVec2::new(door, EDGE_Z), DVec2::new(door, DOOR_Z - 1.0)]);
    // Setting off, and not stopping at the door.
    let (s, pace) = stroll(now - boards, way.length() * 2.0, speed(id));
    if s >= way.length() {
        return None;
    }
    let (at, ahead) = way.walk(s, 0.0);
    Some(OnPlatform { id, at, ahead, act: Act::Walk, walked: s, pace })
}

fn alighting(call: &Call, seat: u32, id: u32, now: f64) -> Option<OnPlatform> {
    let door = call.door(seat);
    let lane = LANE_Z + 0.9 * share(id, 36);
    let way = Route::new(vec![
        DVec2::new(door, DOOR_Z - 1.0),
        DVec2::new(door, EDGE_Z),
        DVec2::new(door + 1.5 * (call.exit - door).signum(), lane),
        DVec2::new(call.exit, lane),
        DVec2::new(call.exit, STATION_Z),
    ]);
    let s = (now - call.alights_s(seat)) * speed(id);
    if s < 0.0 || s >= way.length() {
        return None;
    }
    let (at, ahead) = way.walk(s, 0.0);
    Some(OnPlatform { id, at, ahead, act: Act::Walk, walked: s, pace: 1.0 })
}

fn place(call: &Call, c: OnPlatform) -> Citizen {
    let on = call.line.at(c.at.x);
    let along = call.line.at(c.at.x + 1.0) - call.line.at(c.at.x - 1.0);
    let along = DVec2::new(along.x, along.z).normalize_or(DVec2::X);
    let pos = DVec2::new(on.x, on.z) + along.perp() * c.at.y;
    // Up the step from the station's floor to the platform.
    let up = ((STATION_Z - c.at.y) / (STATION_Z - BACK_Z)).clamp(0.0, 1.0);
    let load = match (share(c.id, 37) * 5.0) as u32 {
        0 | 1 => Load::Case,
        2 => Load::Basket,
        _ => Load::None,
    };
    Citizen {
        id: c.id,
        pos,
        ahead: along.rotate(c.ahead),
        footing: Footing::Floor(on.y + 0.2 + (PLATFORM_TOP_M - 0.2) * up),
        act: c.act,
        load,
        dress: Dress::Travel,
        child: false,
        walked: c.walked,
        pace: c.pace,
    }
}
