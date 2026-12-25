use super::super::hall::tests::{kept, land, order, plots};
use super::super::hall::{Order, Trait, Why};
use super::super::merchants::Merchant;
use super::super::{Command, Event, Resource, Resources};
use super::*;

/// A kept village where there is no stone, and one of the player's that has plenty.
fn without_stone() -> County {
    let bare = Resources::default().and(Resource::Fruit);
    let first = kept(1, [Trait::Thrifty, Trait::Woods], &Duty::ALL).with_resources(bare);
    let mut c = County::new(first);
    let mut other = Town::settled(9, plots(), land());
    other.add_stock(Good::Stone, 3_000);
    c.towns.push(other);
    c.join(0, 1, 500);
    c.merchants.push(Merchant::new(0, 1, 5));
    c
}

/// What the keeper of the first village asks for in so many days, and why.
fn asked_in(c: &mut County, days: u32) -> Vec<(Good, Why)> {
    let mut all = Vec::new();
    for _ in 0..days {
        all.extend(c.step().events.into_iter().filter_map(|(k, e)| match e {
            Event::Kept {
                order: Order::Ask { good, .. },
                why,
                ..
            } if k == 0 => Some((good, why)),
            _ => None,
        }));
    }
    all
}

#[test]
fn a_keeper_asks_for_the_stone_there_is_not_and_it_comes() {
    let run = || {
        let mut c = without_stone();
        let asked = asked_in(&mut c, 400);
        (asked, c)
    };
    let (asked, c) = run();
    let stone = (Good::Stone, Why::NotMadeHere(Good::Stone));
    assert!(asked.contains(&stone), "{asked:?}");
    assert!(c.towns[1].stock().get(Good::Stone) < 3_000);
    let all = c.towns[0].buildings.iter();
    let built = |k: BuildingKind| k.stone() > 0;
    assert!(all.filter(|(_, b)| built(b.kind)).count() > 0);
    assert_eq!(run().1.state_hash(), c.state_hash());
}

/// Lives on until the keeper has asked for something.
fn until_asked(c: &mut County) -> Good {
    for _ in 0..400 {
        if let Some((good, _)) = asked_in(c, 1).first() {
            return *good;
        }
    }
    panic!("they ask for nothing");
}

#[test]
fn what_the_player_asks_for_is_left_alone() {
    let mut c = without_stone();
    let good = until_asked(&mut c);
    assert!(c.request(0, good).expect("asked for").by_keeper);

    assert!(c.ask(0, good, 0));
    assert!(asked_in(&mut c, 50).iter().all(|(g, _)| *g != good));

    // It is asked for until all of it has come, however much there is.
    c.towns[0].add_stock(good, 5_000);
    assert!(c.ask(0, good, 500));
    c.review_requests();
    assert!(!c.request(0, good).expect("asked for").by_keeper);
}

#[test]
fn a_keeper_asks_no_longer_than_it_is_needed() {
    let mut c = without_stone();
    let good = until_asked(&mut c);
    let mut enough = c.clone();
    enough.towns[0].add_stock(good, 5_000);
    enough.review_requests();
    assert_eq!(enough.request(0, good), None);

    let duty = Duty::Merchants;
    order(&mut c.towns[0], Command::HandOver { duty, on: false });
    c.review_requests();
    assert_eq!(c.request(0, good), None);
}

#[test]
fn nobody_is_asked_who_has_none_to_spare() {
    let mut c = without_stone();
    let there = c.towns[1].stock().get(Good::Stone);
    c.towns[1].take_stock(Good::Stone, there);
    c.towns[1] = c.towns[1].clone().with_resources(Resources::default());
    let asked = asked_in(&mut c, 200);
    assert!(asked.iter().all(|(g, _)| *g != Good::Stone), "{asked:?}");
}
