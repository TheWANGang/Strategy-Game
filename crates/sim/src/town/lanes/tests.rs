use super::super::roads::{CART_ROAD_CARRIES, TRACK_CARRIES};
use super::super::transport::tests::towns;
use super::super::{Building, PlotId};
use super::*;

pub(in crate::town) fn dock(t: &mut Town) {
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

pub(in crate::town) fn with_boats(n: u32) -> County {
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
    assert_eq!(
        c.days(0, 1),
        Some(6),
        "a day to load, and 3 km at 600 m a day"
    );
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
    assert_eq!(one, BOAT_CARRIES / 12, "six days there and six back");
    let mut c = with_boats(MOST_BOATS);
    let all = c.lane(0, 1).expect("a lane").carries();
    assert_eq!(all, MOST_BOATS * BOAT_CARRIES / 12);
    assert!(all >= CART_ROAD_CARRIES);
    assert_eq!(c.build_boat(0, 1), Err(BoatError::Enough));
    c.add_lane(1, 0, 10);
    assert_eq!(c.roads().len(), 2, "one is enough");
}

#[test]
fn what_boats_cannot_take_goes_by_road_unless_that_is_far_longer() {
    let mut c = with_boats(1);
    c.send(0, 1, Good::Grain, 500).expect("it trades");
    assert_eq!(c.shipments().len(), 1);
    assert_eq!(c.waiting()[0].amount, 100, "30 days on foot is no use");
    let mut c = with_boats(1);
    c.roads[0].metres = 1_800;
    c.send(0, 1, Good::Grain, 500).expect("it trades");
    let went: Vec<_> = c
        .shipments()
        .iter()
        .map(|s| (s.way.clone(), s.days))
        .collect();
    assert_eq!(went, [(vec![1], 6), (vec![0], 9)]);
    assert_eq!(c.carries(0, 1), Some(BOAT_CARRIES / 12 + TRACK_CARRIES));
    assert_eq!(c.waiting()[0].amount, 70);
    assert_eq!(
        c.days_for(0, 1, 1),
        Some(12),
        "on foot, after those that wait"
    );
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
    assert_eq!(c.away(0, 1), Some(1_200));
    assert_eq!(c.road(0, 1), None, "it is no road");
    c.send(0, 1, Good::Grain, 30).expect("by boat");
    let came: u32 = (0..7)
        .flat_map(|_| c.step().delivered)
        .map(|s| s.amount)
        .sum();
    assert_eq!(came, 30);
}

/// Where the only boat is: at which end or from which it has sailed, and days until it sails and
/// until it is there.
fn boat(c: &County) -> (usize, u32, u32) {
    let b = c.lane(0, 1).expect("a lane").fleet()[0];
    (b.from, b.waits, b.left)
}

#[test]
fn a_boat_is_loaded_and_sails_with_its_goods_and_stays_there() {
    let mut c = with_boats(1);
    assert_eq!(boat(&c), (0, 0, 0), "where it was built");
    c.send(0, 1, Good::Grain, 50).expect("it trades");
    c.send(0, 1, Good::Wood, 20).expect("there is room yet");
    assert_eq!(boat(&c), (0, 1, 0));
    let aboard = |c: &County| c.aboard(1, 0).iter().map(|s| s.1).sum::<u32>();
    assert_eq!(aboard(&c), 70);
    for left in (1..=5).rev() {
        assert_eq!(c.step().delivered, []);
        assert_eq!((boat(&c), aboard(&c)), ((0, 0, left), 70));
    }
    let came = c.step().delivered;
    assert_eq!(came.len(), 2, "the day the boat is in");
    assert_eq!((boat(&c), aboard(&c)), ((1, 0, 0), 0));
    (0..10).for_each(|_| _ = c.step());
    assert_eq!(boat(&c), (1, 0, 0), "nothing to do");
}

#[test]
fn a_boat_comes_back_for_goods_that_wait_and_brings_what_there_is() {
    let mut c = with_boats(1);
    c.roads[0].metres = 60_000;
    c.send(0, 1, Good::Grain, 10).expect("it trades");
    (0..6).for_each(|_| _ = c.step());
    assert_eq!(boat(&c), (1, 0, 0));
    assert_eq!(c.days_for(0, 1, 10), Some(11), "five to come, and six");
    c.send(0, 1, Good::Grain, 10).expect("it trades");
    assert_eq!(boat(&c), (1, 0, 5), "it comes empty");
    assert_eq!((c.waiting()[0].amount, c.aboard(1, 0).len()), (10, 0));
    let mut days = 0;
    while c.step().delivered.is_empty() {
        days += 1;
        assert!(days < 20);
    }
    assert_eq!(days + 1, 11, "as was said");
    c.send(1, 0, Good::Wood, 10).expect("it trades");
    assert_eq!((boat(&c), c.waiting().len()), ((1, 1, 0), 0), "it is there");
}

#[test]
fn a_boat_waits_for_goods_that_come_to_it_by_road() {
    let mut c = towns(3);
    c.join(0, 1, 500);
    c.towns.iter_mut().skip(1).for_each(dock);
    c.add_lane(1, 2, 3_000);
    c.build_boat(1, 2).expect("wood enough");
    (0..BOAT_DAYS).for_each(|_| _ = c.step());
    c.send(0, 2, Good::Grain, 30).expect("it trades");
    let b = |c: &County| c.lane(1, 2).expect("a lane").fleet()[0];
    assert_eq!(b(&c).waits, 4, "three days on the road and one to load");
    assert_eq!(c.shipments()[0].days, 9);
    (0..9).for_each(|_| _ = c.step());
    assert_eq!((b(&c).from, c.shipments().len()), (1, 0));
}

#[test]
fn a_route_over_water_has_its_boat_come_back() {
    let mut c = with_boats(1);
    c.roads[0].metres = 60_000;
    c.towns[1] = Town::with(
        1,
        super::super::hall::tests::plots(),
        40,
        super::super::Stock::default(),
    );
    dock_at(&mut c.towns[1]);
    c.towns[0].add_stock(Good::Grain, 5_000);
    c.set_route(0, 1, Good::Grain, 30).expect("it trades");
    (0..80).for_each(|_| _ = c.step());
    let trips = c.lane(0, 1).expect("a lane").fleet()[0].trips;
    assert!(trips >= 4, "{trips} crossings");
}

fn dock_at(t: &mut Town) {
    let kind = BuildingKind::Dock;
    let last = t.plots.iter().last().expect("some").1.id;
    let plot = t.plot(last).expect("there").0;
    let (b, work) = (t.spawn(), kind.labour());
    t.buildings.insert(b, Building { kind, plot, work });
}

#[test]
fn an_overseas_village_trades_once_there_is_a_boat() {
    let mut c = ports();
    c.towns[0].add_stock(Good::Wood, 2_000);
    let plots: Vec<_> = c.towns[0].plots.iter().map(|(_, p)| *p).collect();
    let mut far = Town::settled(7, plots, super::super::Resources::default());
    if !far.has_dock() {
        dock(&mut far);
    }
    let far = c.add_overseas(far);
    assert!(!c.is_players(far) && c.away(0, far).is_none());
    let to_far = |c: &County| {
        c.merchants()
            .iter()
            .any(|m| m.is_in() != Some(far) && m.to == far)
    };
    let theirs = |c: &County| {
        c.merchants()
            .iter()
            .rfind(|m| m.is_in() == Some(far))
            .is_some()
    };
    for _ in 0..120 {
        c.step();
        assert!(!to_far(&c), "nobody walks on water");
    }
    assert!(theirs(&c), "theirs stays at home");
    let ask = *c
        .requests()
        .iter()
        .find(|r| r.village == far)
        .expect("they ask");
    c.towns[0].add_stock(ask.good, ask.amount);
    let send = |c: &mut County| c.send(0, far, ask.good, 10);
    assert_eq!(
        send(&mut c),
        Err(super::super::county::SendError::NowhereToSend)
    );
    c.add_lane(0, far, 6_000);
    c.build_boat(0, far).expect("they have a dock too");
    (0..BOAT_DAYS).for_each(|_| _ = c.step());
    let had = c.towns[0].treasury();
    assert_eq!(send(&mut c), Ok(()));
    let mut came = false;
    let mut traded = false;
    for _ in 0..60 {
        let news = c.step();
        came |= news.delivered.iter().any(|s| s.to == far && s.pays > 0);
        traded |= to_far(&c) || !theirs(&c);
    }
    assert!(came && traded, "{came} {traded} {had}");
}
