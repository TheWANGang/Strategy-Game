use super::super::roads::{CART_ROAD_CARRIES, TRACK_CARRIES};
use super::super::transport::tests::towns;
use super::super::{Building, PlotId};
use super::*;

fn dock(t: &mut Town) {
    let kind = BuildingKind::Dock;
    let plot = t.plot(PlotId(20)).expect("there").0;
    let (b, work) = (t.spawn(), kind.labour());
    t.buildings.insert(b, Building { kind, plot, work });
}

/// Two towns with docks, 6 km of track and 3 km of water apart.
fn ports() -> County {
    let mut c = towns(2);
    c.join(0, 1, 6_000);
    c.towns.iter_mut().for_each(dock);
    c.add_lane(0, 1, 3_000);
    c
}

fn with_boats(n: u32) -> County {
    let mut c = ports();
    for _ in 0..n {
        c.build_boat(0, 1).expect("wood enough");
        (0..BOAT_DAYS).for_each(|_| _ = c.step());
    }
    c
}

#[test]
fn a_lane_needs_docks_and_a_boat() {
    let mut c = ports();
    assert_eq!(c.days(0, 1), Some(30), "by track: there is no boat yet");
    let had = c.towns[0].stock().get(Good::Wood);
    assert_eq!(c.build_boat(0, 1), Ok(()));
    assert_eq!(c.towns[0].stock().get(Good::Wood), had - BOAT_WOOD);
    assert_eq!(c.build_boat(0, 1), Err(BoatError::Busy));
    let mut news = Vec::new();
    (0..BOAT_DAYS).for_each(|_| news.extend(c.step().roads));
    assert_eq!(news, [(RoadKind::Lane, [0, 1])]);
    assert_eq!(c.days(0, 1), Some(5), "3 km at 600 m a day");
    let docks = c.towns[1].buildings.iter();
    let docks: Vec<_> = docks
        .filter(|(_, b)| b.kind == BuildingKind::Dock)
        .map(|(e, _)| e)
        .collect();
    for e in docks {
        c.towns[1].buildings.remove(e);
    }
    c.step();
    assert_eq!(c.days(0, 1), Some(30), "the dock is gone");
    assert_eq!(c.can_build_boat(0, 1), Err(BoatError::NoDock));
}

#[test]
fn more_boats_carry_more_and_there_is_a_most() {
    let one = with_boats(1).lane(0, 1).expect("a lane").carries();
    assert_eq!(one, BOAT_CARRIES / 10, "five days there and five back");
    let mut c = with_boats(MOST_BOATS);
    assert_eq!(c.lane(0, 1).expect("a lane").carries(), one * MOST_BOATS);
    assert!(one * MOST_BOATS >= CART_ROAD_CARRIES);
    assert_eq!(c.build_boat(0, 1), Err(BoatError::Enough));
    c.add_lane(1, 0, 10);
    assert_eq!(c.roads().len(), 2, "one is enough");
}

#[test]
fn what_boats_cannot_take_goes_by_road_unless_that_is_far_longer() {
    let mut c = with_boats(1);
    c.send(0, 1, Good::Grain, 100).expect("it trades");
    assert_eq!(c.shipments().len(), 1);
    assert_eq!(c.waiting()[0].amount, 70, "30 days on foot is no use");
    let mut c = with_boats(1);
    c.roads[0].metres = 1_800;
    c.send(0, 1, Good::Grain, 100).expect("it trades");
    let went: Vec<_> = c
        .shipments()
        .iter()
        .map(|s| (s.way.clone(), s.days))
        .collect();
    assert_eq!(went, [(vec![1], 5), (vec![0], 9)]);
    assert_eq!(c.carries(0, 1), Some(30 + TRACK_CARRIES));
    assert_eq!(c.waiting()[0].amount, 40);
    assert_eq!(c.days_for(0, 1, 1), Some(10), "after those that wait");
}

#[test]
fn water_brings_a_town_closer_and_can_be_the_only_way() {
    let mut c = towns(2);
    assert_eq!(c.away(0, 1), None);
    c.add_lane(0, 1, 3_000);
    assert_eq!(c.can_build_boat(0, 1), Err(BoatError::NoDock));
    c.towns.iter_mut().for_each(dock);
    c.build_boat(0, 1).expect("a boat");
    (0..BOAT_DAYS).for_each(|_| _ = c.step());
    assert_eq!(c.away(0, 1), Some(1_000));
    assert_eq!(c.road(0, 1), None, "it is no road");
    c.send(0, 1, Good::Grain, 30).expect("by boat");
    let came: u32 = (0..6)
        .flat_map(|_| c.step().delivered)
        .map(|s| s.amount)
        .sum();
    assert_eq!(came, 30);
}
