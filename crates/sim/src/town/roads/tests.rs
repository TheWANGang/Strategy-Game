use super::super::county::County;
use super::super::{Good, Plot, Stock, Town};
use super::*;

fn town() -> Town {
    let mut stock = Stock::new(4_000, 1_000, 200);
    stock.add(Good::Stone, 200);
    Town::with(1, std::iter::empty::<Plot>(), 20, stock)
}

/// Two of the player's villages on a road of 1,150 m, and a neighbour 900 m from the first.
fn three() -> County {
    let mut c = County::new(town());
    c.towns.push(town());
    c.join(0, 1, 1_150);
    let near = c.add_neighbour(town(), 900);
    assert_eq!(near, 2);
    c
}

#[test]
fn a_cart_road_costs_by_its_length_and_makes_goods_faster() {
    let mut c = three();
    assert_eq!(c.days(0, 1), Some(6));
    let road = *c.road(1, 0).expect("a road, from either end");
    assert_eq!(road.kind, RoadKind::Track);
    let has = |c: &County, g: Good| c.towns[0].stock().get(g);
    let before = road.costs().map(|(g, _)| has(&c, g));
    assert_eq!(c.improve(0, 1), Ok(()));
    let after = road.costs().map(|(g, n)| has(&c, g) + n);
    assert_eq!(before, after);
    assert_eq!(road.costs(), [(Good::Wood, 24), (Good::Stone, 36)]);

    for left in (0..road.days_to_make()).rev() {
        assert_eq!(c.days(0, 1), Some(6), "no faster until it is done");
        let done = c.step().roads;
        assert_eq!(c.road(0, 1).map(Road::days_left), Some(left));
        assert_eq!(
            done,
            if left == 0 {
                vec![(RoadKind::CartRoad, [0, 1])]
            } else {
                vec![]
            }
        );
    }
    assert_eq!(c.road(0, 1).map(|r| r.kind), Some(RoadKind::CartRoad));
    assert_eq!((c.days(0, 1), c.days(1, 0)), (Some(3), Some(3)));
    assert!(c.step().roads.is_empty(), "told once");
}

#[test]
fn each_road_on_the_way_counts_by_itself() {
    let mut c = three();
    assert_eq!(c.days(1, 2), Some(11), "2,050 m of track");
    c.improve(0, 2).expect("to a neighbour as well");
    (0..9).for_each(|_| _ = c.step());
    assert_eq!(
        c.days(1, 2),
        Some(8),
        "1,150 m of track, and 900 m of cart road"
    );
}

#[test]
fn what_cannot_be_improved_costs_nothing() {
    let mut c = three();
    c.improve(0, 1).expect("begun");
    let mut poor = three();
    poor.towns[0].take_stock(Good::Stone, 170);
    let refuses = |c: &mut County, from: usize, to: usize, why: ImproveError| {
        let before = c.state_hash();
        assert_eq!(c.improve(from, to), Err(why));
        assert_eq!(c.state_hash(), before);
    };
    refuses(&mut c, 0, 1, ImproveError::Done);
    refuses(&mut c, 1, 0, ImproveError::Done);
    refuses(&mut c, 1, 2, ImproveError::NoRoad);
    refuses(&mut c, 0, 9, ImproveError::NoRoad);
    refuses(&mut c, 2, 0, ImproveError::NotYours);
    refuses(&mut c, 9, 0, ImproveError::NotYours);
    let good = Good::Stone;
    refuses(&mut poor, 0, 1, ImproveError::NotEnough { good, needs: 36 });
}

#[test]
fn work_on_a_road_is_part_of_the_state() {
    let (mut a, b) = (three(), three());
    assert_eq!(a.state_hash(), b.state_hash());
    a.roads[0].left = 100;
    assert_ne!(a.state_hash(), b.state_hash());
    a.roads[0].left = 0;
    a.roads[0].kind = RoadKind::CartRoad;
    assert_ne!(a.state_hash(), b.state_hash());
}
