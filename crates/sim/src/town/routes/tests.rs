use super::super::hall::tests::{kept, plots};
use super::super::hall::{Duty, Trait};
use super::super::transport::tests::towns;
use super::super::{Building, BuildingKind, Plot, PlotId, Stock};
use super::*;

/// The first town has a lot and nobody to feed, the second forty people and nothing, 400 m away.
fn hungry() -> County {
    let mut c = towns(2);
    c.towns[1] = Town::with(1, plots(), 40, Stock::default());
    c.towns[0].add_stock(Good::Grain, 3_000);
    c.join(0, 1, 400);
    c
}

fn grain(c: &County, town: usize) -> u32 {
    c.towns[town].stock().get(Good::Grain)
}

#[test]
fn a_route_fills_a_town_up_and_keeps_it_so() {
    let mut c = hungry();
    assert_eq!(c.set_route(0, 1, Good::Grain, 30), Ok(()));
    assert_eq!(c.routes()[0].going, Going::RoadFull);
    c.step();
    assert_eq!(c.waiting(), [], "nothing is piled up");
    assert_eq!(c.shipments()[0].amount, 30, "what a track carries");
    (0..150).for_each(|_| _ = c.step());
    let r = c.routes()[0];
    let should = c.should_have(&r);
    let there = grain(&c, 1) + c.on_its_way(1, Good::Grain);
    assert!(
        should > 0 && there + LEAST_SENT >= should,
        "{there} of {should}"
    );
    assert!(
        there <= should + LEAST_SENT,
        "and no more: {there} of {should}"
    );
    let had = grain(&c, 0);
    (0..30).for_each(|_| _ = c.step());
    assert!(grain(&c, 0) < had, "it goes on");
}

#[test]
fn nobody_is_left_short_by_what_they_send() {
    let mut c = hungry();
    c.towns[0] = towns(1).towns.remove(0);
    c.towns[0].take_stock(Good::Wood, 1_000 - STONE_KEPT - 5);
    c.set_route(0, 1, Good::Wood, 60).expect("a route");
    assert_eq!(c.routes()[0].going, Going::NoneToSpare);
    c.step();
    assert_eq!(c.shipments(), []);
}

#[test]
fn routes_there_and_back_do_not_send_the_same_goods_to_and_fro() {
    let mut c = hungry();
    c.towns[0] = Town::with(1, plots(), 40, Stock::new(1_500, 1_500, 0));
    c.towns[1] = Town::with(1, plots(), 40, Stock::new(1_500, 1_500, 0));
    for k in [0, 1] {
        let kind = BuildingKind::TradingPost;
        let t = &mut c.towns[k];
        let plot = t.can_build(PlotId(20), kind).expect("free");
        let (b, work) = (t.spawn(), kind.labour());
        let post = Building { kind, plot, work };
        t.buildings.insert(b, post);
    }
    c.set_route(0, 1, Good::Grain, 120).expect("there");
    c.set_route(1, 0, Good::Grain, 120).expect("and back");
    for _ in 0..60 {
        c.step();
        let sent: Vec<usize> = c.shipments().iter().map(|s| s.from).collect();
        assert!(!(sent.contains(&0) && sent.contains(&1)), "{sent:?}");
    }
}

#[test]
fn what_makes_no_sense_is_refused() {
    let mut c = hungry();
    let grain = Good::Grain;
    assert_eq!(c.set_route(0, 0, grain, 30), Err(RouteError::NotTheirs));
    assert_eq!(c.set_route(0, 9, grain, 30), Err(RouteError::NotTheirs));
    assert_eq!(c.set_route(0, 1, grain, 0), Err(RouteError::Days));
    assert_eq!(c.set_route(1, 0, grain, 30), Err(RouteError::NoTradingPost));
    c.towns.push(Town::with(
        1,
        std::iter::empty::<Plot>(),
        5,
        Stock::default(),
    ));
    assert_eq!(c.set_route(0, 2, grain, 30), Err(RouteError::NoWay));
    assert_eq!(c.routes(), []);
    c.set_route(0, 1, grain, 30).expect("fine");
    c.set_route(0, 1, grain, 60).expect("changes it");
    assert_eq!((c.routes().len(), c.routes()[0].days), (1, 60));
    assert_eq!(
        (c.best_sender(1, grain), c.best_sender(0, grain)),
        (Some(0), None)
    );
    assert!(c.end_route(0) && !c.end_route(0));
}

#[test]
fn a_town_that_leaves_gets_nothing_until_the_player_says_so() {
    let mut c = hungry();
    c.set_route(0, 1, Good::Grain, 30).expect("a route");
    c.set_neighbour(1, true);
    c.step();
    assert_eq!(
        (c.shipments(), c.routes()[0].going),
        (&[][..], Going::Stopped)
    );
    c.set_neighbour(1, false);
    c.step();
    assert_eq!(c.shipments(), [], "not by itself");
    c.set_route(0, 1, Good::Grain, 30).expect("again");
    c.step();
    assert_eq!(c.shipments().len(), 1);
}

#[test]
fn a_keeper_whose_route_is_ended_lets_it_be() {
    let mut c = hungry();
    let post = c.towns.remove(0);
    let mut first = kept(9, [Trait::Devout, Trait::Mason], &[Duty::Merchants]);
    for (_, b) in post.buildings.iter() {
        let (kind, work) = (b.kind, b.work);
        let plot = first.plot(PlotId(8)).expect("there").0;
        let new = first.spawn();
        first.buildings.insert(new, Building { kind, plot, work });
    }
    first.add_stock(Good::Grain, 5_000);
    c.towns.insert(0, first);
    let set_up = |c: &mut County, days: u32| {
        (0..days).any(|_| {
            c.step();
            c.routes().iter().any(|r| r.good == Good::Grain)
        })
    };
    assert!(set_up(&mut c, 30));
    let k = c.routes().iter().position(|r| r.good == Good::Grain);
    let k = k.expect("grain");
    let r = c.routes()[k];
    assert!(r.by_keeper && r.days >= USUAL_DAYS, "{r:?}");
    assert!(c.end_route(k));
    assert!(!set_up(&mut c, 50), "for a while");
}

#[test]
fn days_are_counted_by_what_is_used_up() {
    let mut t = Town::settled(1, plots(), super::super::hall::tests::land());
    (0..20).for_each(|_| _ = t.step(&[]));
    t.add_stock(Good::Grain, 2_000);
    let before = t.stock().get(Good::Grain);
    let mut made = 0;
    for _ in 0..FAIR_DAYS {
        made += t.flow(Good::Grain).0;
        t.step(&[]);
    }
    let used = before + made - t.stock().get(Good::Grain);
    let says = t.uses(Good::Grain);
    assert!(
        says * 2 > used && says < used * 2,
        "{says} said, {used} used"
    );
}

#[test]
fn a_set_amount_leaves_every_day_whatever_there_is() {
    let mut c = hungry();
    c.towns[0].take_stock(Good::Grain, 4_000 - 25);
    assert_eq!(c.send_daily(0, 1, Good::Grain, 10), Ok(()));
    let sent = |c: &mut County| {
        let had = grain(c, 0);
        c.step();
        had - grain(c, 0)
    };
    assert_eq!([sent(&mut c), sent(&mut c)], [10, 10]);
    // The last of it, though a town would not part with that by itself.
    assert_eq!(sent(&mut c), 5);
    assert_eq!(c.routes()[0].going, Going::NoneToSpare);
    // It goes before what only fills a town up, though that was set up first.
    let mut c = hungry();
    c.set_route(0, 1, Good::Wood, 60).expect("a route");
    c.send_daily(0, 1, Good::Grain, 100).expect("another");
    c.step();
    let goods: Vec<Good> = c.shipments().iter().map(|s| s.good).collect();
    assert_eq!(goods, [Good::Grain], "the track carries 30");
}

#[test]
fn a_set_amount_says_at_once_how_it_goes() {
    let mut c = hungry();
    // To fill the town up would be more than the track carries, but so few are not.
    c.set_route(0, 1, Good::Grain, 60).expect("a route");
    assert_eq!(c.routes()[0].going, Going::RoadFull);
    for (a_day, going) in [
        (4, Going::Filling),
        (100, Going::RoadFull),
        (0, Going::Stocked),
    ] {
        c.send_daily(0, 1, Good::Grain, a_day).expect("the same");
        assert_eq!(c.routes()[0].going, going, "{a_day} a day");
    }
}

#[test]
fn a_route_can_be_told_to_send_nothing() {
    let mut c = hungry();
    c.send_daily(0, 1, Good::Grain, 0).expect("a route");
    (0..5).for_each(|_| _ = c.step());
    assert_eq!((grain(&c, 1), c.shipments().len()), (0, 0));
    // Asking for a full store again puts an end to that.
    c.set_route(0, 1, Good::Grain, 30).expect("the same one");
    assert_eq!((c.routes().len(), c.routes()[0].a_day), (1, None));
}
