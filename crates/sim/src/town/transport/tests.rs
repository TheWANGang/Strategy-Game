use super::super::county::SendError;
use super::super::roads::{CART_ROAD_CARRIES, RoadKind, TRACK_CARRIES};
use super::super::{Building, BuildingKind, Good, Ground, Plot, PlotId, Stock, Town};
use super::*;
use crate::ecs::Permille;

/// So many towns that can all send goods, with 1,000 grain and 1,000 wood each and nobody in them.
pub(in crate::town) fn towns(n: usize) -> County {
    let town = || {
        let plots = (1..30).map(|k| Plot {
            id: PlotId(k),
            ground: Ground::Village,
            at: (0, 0),
            trees: Permille::ZERO,
            within: None,
            spare_m2: 0,
        });
        let mut t = Town::with(1, plots, 0, Stock::new(1_000, 1_000, 0));
        let kind = BuildingKind::TradingPost;
        let plot = t.can_build(PlotId(29), kind).expect("free");
        let (b, work) = (t.spawn(), kind.labour());
        t.buildings.insert(b, Building { kind, plot, work });
        t
    };
    let mut c = County::new(town());
    c.towns.extend((1..n).map(|_| town()));
    c
}

fn wood(c: &County, town: usize) -> u32 {
    c.towns[town].stock().get(Good::Wood)
}

#[test]
fn a_road_carries_so_much_a_day_and_the_rest_waits() {
    let mut c = towns(2);
    c.join(0, 1, 400);
    assert_eq!(c.carries(0, 1), Some(TRACK_CARRIES));
    c.send(0, 1, Good::Wood, 60).expect("it trades");
    c.send(0, 1, Good::Wood, 40)
        .expect("one load with the last");
    assert_eq!(wood(&c, 0), 900, "it is all put by");
    assert_eq!(c.shipments()[0].amount, 30);
    assert_eq!(c.waiting()[0].amount, 70);
    assert_eq!(c.on_its_way(1, Good::Wood), 100, "nobody else sends it");
    assert_eq!(c.waiting().len(), 1);
    let mut came = Vec::new();
    for _ in 0..6 {
        came.push(c.step().delivered.iter().map(|s| s.amount).sum::<u32>());
    }
    assert_eq!(came, [0, 30, 30, 30, 10, 0]);
    assert_eq!((wood(&c, 1), c.waiting().len()), (1_100, 0));
}

#[test]
fn what_takes_the_same_road_shares_it_and_the_first_goes_first() {
    let mut c = towns(3);
    c.join(0, 1, 400);
    c.join(1, 2, 400);
    c.join(0, 2, 5_000);
    c.send(0, 1, Good::Wood, 40).expect("it trades");
    assert_eq!(c.way(0, 2), Some((vec![0, 1, 2], 800)));
    assert_eq!(c.days_for(0, 2, 10), Some(5), "one to wait, four to go");
    assert_eq!(c.days_for(0, 2, 30), Some(6));
    c.send(0, 2, Good::Wood, 30).expect("it trades");
    assert_eq!(c.waiting().len(), 2);
    c.step();
    let left: Vec<u32> = c.waiting().iter().map(|l| l.amount).collect();
    assert_eq!(left, [10], "10 of the first and 20 of the second went");
}

#[test]
fn goods_take_the_quickest_way_and_not_the_shortest() {
    let mut c = towns(4);
    // Straight there, or round by two cart roads. The way round over 3 is as quick.
    c.join(0, 1, 1_000);
    for (a, b) in [(0, 3), (3, 1), (0, 2), (2, 1)] {
        c.join(a, b, 800);
    }
    assert_eq!(c.way(0, 1).map(|w| w.0), Some(vec![0, 1]));
    for r in &mut c.roads[1..] {
        r.kind = RoadKind::CartRoad;
    }
    assert_eq!(c.away(0, 1), Some(800));
    assert_eq!(c.way(0, 1), Some((vec![0, 2, 1], 1_600)), "always this one");
    let both = 2 * CART_ROAD_CARRIES + TRACK_CARRIES;
    assert_eq!(
        c.carries(0, 1),
        Some(both),
        "what is too much takes the others"
    );
    c.join(1, 2, 10);
    assert_eq!(c.way(3, 3), Some((vec![3], 0)));
    c.towns.push(towns(1).towns.remove(0));
    assert_eq!((c.way(0, 4), c.days_for(0, 4, 1)), (None, None));
    assert_eq!(c.send(0, 4, Good::Wood, 1), Err(SendError::NowhereToSend));
}

#[test]
fn what_waits_can_be_called_off_and_stays_when_a_town_leaves() {
    let mut c = towns(2);
    c.join(0, 1, 400);
    c.send(0, 1, Good::Wood, 100).expect("it trades");
    let before = c.state_hash();
    assert!(!c.call_off(1) && c.call_off(0));
    assert_ne!(c.state_hash(), before);
    assert_eq!((wood(&c, 0), c.waiting().len()), (970, 0));
    c.send(0, 1, Good::Grain, 100).expect("tomorrow");
    c.set_neighbour(1, true);
    assert_eq!(c.waiting(), []);
    assert_eq!(c.towns[0].stock().get(Good::Grain), 1_000);
}

#[test]
fn nothing_paid_for_is_lost_when_a_load_goes_in_parts() {
    let mut l = Load {
        from: 0,
        to: 1,
        good: Good::Wood,
        amount: 100,
        for_works: false,
        pays: 1_001,
    };
    let parts = [30, 30, 30, 30].map(|n| l.split(n));
    assert_eq!(parts.iter().map(|p| p.amount).sum::<u32>(), 100);
    assert_eq!(parts.iter().map(|p| p.pays).sum::<u32>(), 1_001);
    assert_eq!((l.amount, l.pays), (0, 0));
}

#[test]
fn a_cart_road_brings_a_town_closer_and_none_leaves_it_far_off() {
    let mut c = towns(3);
    c.join(0, 1, 5_000);
    let track = c.away(0, 1);
    c.roads[0].kind = RoadKind::CartRoad;
    assert!(c.away(0, 1) < track);
    assert_eq!(c.away(0, 2), None);
}

#[test]
fn only_what_a_town_is_short_of_earns_thanks() {
    let mut c = towns(2);
    assert_eq!(c.lacks(1, Good::Wood), 0, "there is plenty");
    c.towns[1] = Town::with(1, std::iter::empty::<Plot>(), 20, Stock::new(0, 0, 0));
    assert!(c.lacks(1, Good::Grain) >= 20, "though nobody could pay");
    assert!(c.lacks(1, Good::Wood) > 0);
    assert_eq!(c.lacks(1, Good::Stone), 0);
}
