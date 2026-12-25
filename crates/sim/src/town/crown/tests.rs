use super::super::Town;
use super::super::governor::tests::three;
use super::super::hall::tests::{kept, land, plots};
use super::super::hall::{Duty, Trait};
use super::super::loyalty::Faith;
use super::*;
use crate::ecs::Permille;

/// Five towns in a row, 900 m apart. The mayor of the first governs the others.
pub(in crate::town) fn five() -> County {
    let mut c = three([Trait::Devout, Trait::Mason]);
    for k in 3..5 {
        let mut t = kept(k as u64 + 1, [Trait::Devout, Trait::Woods], &Duty::ALL);
        t.tick = c.towns[0].tick;
        c.towns.push(t);
        c.join(k - 1, k, 900);
    }
    for k in 1..5 {
        c.give(k, 0).expect("a mayor");
    }
    supply(&mut c);
    c
}

pub(in crate::town) fn supply(c: &mut County) {
    for k in c.share_with(c.seat()) {
        for g in [Good::Grain, Good::Wood] {
            let has = c.towns[k].stock().get(g);
            c.towns[k].add_stock(g, 3_000u32.saturating_sub(has));
        }
    }
}

pub(in crate::town) fn kingdom() -> County {
    let mut c = five();
    c.raise_crown("Westmark", 2, 0).expect("towns enough");
    c
}

#[test]
fn a_crown_takes_towns_enough_and_a_hall_for_its_council() {
    let few = three([Trait::Devout, Trait::Mason]);
    assert!(!few.can_be_crowned());
    let needs = KINGDOM;
    assert_eq!(
        few.clone().raise_crown("Westmark", 0, 0),
        Err(CrownError::TooFewTowns { needs })
    );
    let mut c = five();
    assert!(c.can_be_crowned());
    assert_eq!(c.rank(), Rank::Confederation);
    let before = c.state_hash();
    assert_eq!(c.raise_crown("  ", 0, 0), Err(CrownError::BadName));
    let long = "x".repeat(LONGEST_NAME + 1);
    assert_eq!(c.raise_crown(&long, 0, 0), Err(CrownError::BadName));
    assert_eq!(c.raise_crown("Westmark", 0, 9), Err(CrownError::NotYours));
    assert!(!c.set_border(Border::Toll), "each town has its own");
    assert_eq!(c.state_hash(), before);
    assert_eq!(c.raise_crown(" Westmark ", 0, 0), Ok(()));
    assert_ne!(c.state_hash(), before);
    assert_eq!(c.rank(), Rank::Kingdom);
    assert_eq!(c.crown().map(|k| k.name.as_str()), Some("Westmark"));
    assert_eq!(c.raise_crown("Eastmark", 0, 0), Err(CrownError::HasCrown));
}

#[test]
fn another_capital_is_the_seat_and_the_first_town_can_leave() {
    let mut c = five();
    c.raise_crown("Westmark", 0, 2).expect("towns enough");
    assert_eq!(c.seat(), 2);
    assert_eq!(c.loyalty(2), None);
    assert_eq!(c.loyalty(0), Some(OLD_SEATS_LOYALTY));
    c.step();
    assert!(!c.let_go(2));
    let treasury = c.towns[0].treasury();
    assert!(c.let_go(0));
    assert!(!c.is_players(0));
    assert_eq!(c.share_with(c.seat()), [1, 2, 3, 4]);
    let left = c.towns[2].treasury();
    assert!(left > 0 && left < treasury, "{left} of {treasury}");
    for _ in 0..30 {
        supply(&mut c);
        c.step();
        let own: Vec<u32> = [1, 2, 3, 4].map(|k| c.towns[k].treasury()).to_vec();
        assert!(own.iter().all(|t| *t == own[0]), "one treasury: {own:?}");
    }
}

#[test]
fn a_crown_is_lost_with_too_many_towns() {
    let mut c = kingdom();
    assert!(c.let_go(4));
    assert!(c.let_go(3));
    c.step();
    assert_eq!(c.rank(), Rank::Kingdom, "{KEEPS_CROWN} are left");
    assert!(c.let_go(2));
    c.step();
    assert_eq!(c.rank(), Rank::Confederation);
    assert_eq!((c.border(), c.matters().len()), (Border::Open, 0));
}

#[test]
fn a_border_is_the_crowns_to_toll_or_close() {
    let mut c = kingdom();
    let outside = c.add_neighbour(Town::found(9, plots()).with_resources(land()), 900);
    let price = c.towns[0].price(Good::Tools);
    let pays = |c: &County, from, to| c.pays_after_toll(from, to, Good::Tools);
    assert_eq!(pays(&c, outside, 0), Some(price));
    assert!(c.set_border(Border::Toll));
    assert!(!c.set_border(Border::Toll), "it is so already");
    assert_eq!(pays(&c, outside, 0), Some(price - TOLL.of(price)));
    assert_eq!(pays(&c, 1, 0), Some(price), "within the realm");
    assert!(pays(&c, 0, outside).is_some_and(|p| p == c.towns[outside].price(Good::Tools)));
    assert!(c.set_border(Border::Closed));
    assert_eq!((pays(&c, outside, 0), pays(&c, 0, outside)), (None, None));
    assert_eq!(pays(&c, 1, 0), Some(price));
}

#[test]
fn no_merchant_carries_goods_over_a_closed_border() {
    let crossed = |border: Border| {
        let mut c = kingdom();
        let outside = c.add_neighbour(Town::found(9, plots()).with_resources(land()), 900);
        c.set_border(border);
        c.towns[outside].add_stock(Good::Tools, 400);
        let mut goods = 0;
        for _ in 0..120 {
            supply(&mut c);
            c.step();
            let over = |a: usize, b: usize| c.is_players(a) != c.is_players(b);
            let on_way = c.merchants().iter().filter(|m| m.left == m.days);
            goods += on_way
                .filter(|m| over(m.from, m.to))
                .map(super::super::merchants::Merchant::load)
                .sum::<u32>();
        }
        goods
    };
    assert!(crossed(Border::Open) > 0);
    assert_eq!(crossed(Border::Closed), 0);
}

#[test]
fn a_village_that_left_thinks_less_of_a_closed_border() {
    let mut c = kingdom();
    assert!(c.let_go(4));
    let open = c.leans_to(4);
    c.set_border(Border::Toll);
    let toll = c.leans_to(4);
    c.set_border(Border::Closed);
    assert!(open > toll && toll > c.leans_to(4));
    assert_eq!(c.faith(1), Faith::Steady);
    assert!(c.loyalty(4) > Some(Permille::ZERO));
}
