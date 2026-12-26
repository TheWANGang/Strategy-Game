use super::super::Class;
use super::super::Command;
use super::super::crown::tests::{five, kingdom, supply};
use super::super::hall::tests::order;
use super::super::loyalty::{Change, LEAST_WARNING_DAYS, Reason};
use super::*;
use crate::ecs::Permille;

fn live(c: &mut County, days: u32) -> Vec<Heard> {
    let day = |_| {
        supply(c);
        c.step().heard
    };
    (0..days).flat_map(day).collect()
}

fn from_council(c: &County, town: usize) -> i32 {
    let why = c.why(town);
    why.iter()
        .find(|w| w.0 == Reason::Council)
        .map_or(0, |w| w.1)
}

/// Puts a matter before the council, whatever else there is.
fn brought(m: Matter) -> County {
    let mut c = kingdom();
    c.bring(m);
    c
}

#[test]
fn only_a_kingdom_has_a_council() {
    let mut c = five();
    assert_eq!(live(&mut c, 100), []);
    c.raise_crown("Westmark", 0, 0).expect("towns enough");
    assert!(c.has_council());
    assert!(!live(&mut c, 30).is_empty());
}

#[test]
fn it_brings_a_few_matters_at_a_time_and_not_the_same_again() {
    let mut c = kingdom();
    let mut all: Vec<Matter> = Vec::new();
    for _ in 0..100 {
        for h in live(&mut c, 1) {
            let Heard::Brought(m) = h else {
                panic!("not answered: {h:?}")
            };
            assert!(!all.iter().any(|a| a.is_like(m)), "{m:?} after {all:?}");
            all.push(m);
        }
        assert!(c.matters().len() <= MOST_WAITING);
        for b in c.matters().to_vec() {
            assert_eq!(b.by, Some(0), "the governor speaks");
            assert_eq!(c.answer(b.matter, Answer::No), Ok(()));
        }
    }
    assert!((2..=2 * 100 / 12 + 2).contains(&all.len()), "{all:?}");
}

#[test]
fn a_dispute_over_a_road_pleases_one_or_costs_money() {
    let m = Matter::Road([1, 2]);
    let c = brought(m);
    let decided = |a: Answer| {
        let mut c = c.clone();
        assert_eq!(c.answer(m, a), Ok(()));
        assert_eq!(c.answer(m, a), Err(CouncilError::NotWaiting));
        (
            from_council(&c, 1),
            from_council(&c, 2),
            c.towns[0].treasury(),
        )
    };
    let had = c.towns[0].treasury();
    assert_eq!(decided(Answer::Yes), (SIDED, -SLIGHTED, had));
    assert_eq!(decided(Answer::No), (-SLIGHTED, SIDED, had));
    assert_eq!(decided(Answer::Pay), (SHARED, SHARED, had - ROAD_PER_KM));

    let mut poor = c.clone();
    for t in &mut poor.towns {
        t.set_treasury(0);
    }
    let before = poor.state_hash();
    let needs = ROAD_PER_KM;
    assert_eq!(
        poor.answer(m, Answer::Pay),
        Err(CouncilError::CannotPay { needs })
    );
    let fair = Matter::Fair(1);
    assert_eq!(
        poor.answer(fair, Answer::Yes),
        Err(CouncilError::NotWaiting)
    );
    assert_eq!(poor.state_hash(), before);
}

#[test]
fn what_was_decided_is_forgotten_little_by_little() {
    let mut c = brought(Matter::Fair(1));
    c.answer(Matter::Fair(1), Answer::Yes)
        .expect("money enough");
    let at_first = from_council(&c, 1);
    supply(&mut c);
    c.step();
    assert_eq!(from_council(&c, 1), at_first - 1);
}

#[test]
fn money_from_the_crown_is_in_peoples_purses() {
    for m in [Matter::Fair(1), Matter::Relief(1)] {
        let mut c = brought(m);
        let pays = c.outcome(m, Answer::Yes).coins;
        let (had, purses) = (c.towns[0].treasury(), c.towns[1].purses());
        c.answer(m, Answer::Yes).expect("money enough");
        assert_eq!(c.towns[0].treasury(), had - pays);
        assert_eq!(c.towns[1].treasury(), had - pays);
        let got = c.towns[1].purses() - purses;
        assert!(
            pays > 0 && got <= pays && got + 10 > pays,
            "{got} of {pays}"
        );
    }
}

#[test]
fn food_goes_by_cart_from_one_town_to_another() {
    let (good, amount) = (Good::Grain, 100);
    let m = Matter::Food {
        town: 2,
        from: 1,
        good,
        amount,
    };
    let mut c = brought(m);
    let had = c.towns[1].stock().get(good);
    c.answer(m, Answer::Yes).expect("allowed");
    assert_eq!(c.towns[1].stock().get(good), had - amount);
    let sent = c.shipments().last().expect("a cart");
    assert_eq!((sent.from, sent.to), (1, 2));
    let waits = c.waiting().iter().map(|l| l.amount).sum::<u32>();
    assert_eq!(sent.amount + waits, amount, "the rest goes tomorrow");
    assert!(from_council(&c, 2) > 0 && from_council(&c, 1) < 0);
}

#[test]
fn a_hungry_town_asks_for_food() {
    let mut c = kingdom();
    for g in Good::FOOD {
        let has = c.towns[3].stock().get(g);
        c.towns[3].take_stock(g, has);
    }
    let asks = |m: &Matter| matches!(m, Matter::Food { town: 3, .. });
    assert!(c.troubles().iter().any(asks), "{:?}", c.troubles());
}

#[test]
fn what_nobody_answers_is_held_against_the_crown() {
    let m = Matter::Road([1, 2]);
    let mut c = brought(m);
    let heard = live(&mut c, LEAST_ANSWER_DAYS);
    assert!(heard.contains(&Heard::Lapsed(m)), "{heard:?}");
    for k in [1, 2] {
        assert!(from_council(&c, k) < 0);
    }
}

#[test]
fn a_ruling_on_the_border_changes_it() {
    let m = Matter::Border {
        town: 1,
        to: Border::Toll,
    };
    let mut c = brought(m);
    c.answer(m, Answer::Yes).expect("allowed");
    assert_eq!(c.border(), Border::Toll);
}

/// Nothing is any better in town 4 for another day.
fn hates(c: &mut County) {
    supply(c);
    c.minds_council(4, -1000);
    let rate = Permille::new(1000);
    for class in Class::ALL {
        order(&mut c.towns[4], Command::SetTax { class, rate });
    }
    assert!(c.leans_to(4) < Permille::new(250), "{:?}", c.why(4));
}

/// Town 4 has had enough. Returns the day it was heard.
fn one_would_leave() -> County {
    let mut c = kingdom();
    c.stir(4, -700);
    for _ in 0..LEAST_WARNING_DAYS + 40 {
        hates(&mut c);
        let news = c.step();
        assert!(!news.changed.contains(&(4, Change::Left)), "not unheard");
        if news.heard.contains(&Heard::Brought(Matter::Leave(4))) {
            return c;
        }
    }
    panic!("never heard");
}

fn days_until_gone(c: &mut County) -> Option<u32> {
    (1..300).find(|_| {
        hates(c);
        c.step().changed.contains(&(4, Change::Left))
    })
}

#[test]
fn a_town_that_would_leave_a_kingdom_is_heard_first() {
    let c = one_would_leave();
    let m = Matter::Leave(4);
    let mut goes = c.clone();
    goes.answer(m, Answer::Yes).expect("allowed");
    assert!(goes.has_left(4));

    let mut held = c.clone();
    held.answer(m, Answer::No).expect("allowed");
    assert!(held.is_held(4) && held.leaves_in(4) == Some(HELD_DAYS));
    assert!([1, 2, 3].iter().all(|k| from_council(&held, *k) < 0));
    let days = days_until_gone(&mut held).expect("it goes in the end");
    assert!((HELD_DAYS..HELD_DAYS + 5).contains(&days), "{days}");

    let mut unheard = c;
    let days = days_until_gone(&mut unheard).expect("nobody stops it");
    assert!(days <= LEAST_ANSWER_DAYS, "{days}");
}

#[test]
fn a_matter_is_dropped_with_the_town_it_is_about() {
    let mut c = brought(Matter::Road([1, 2]));
    assert!(c.let_go(2));
    live(&mut c, 1);
    assert!(!c.matters().iter().any(|b| b.matter.towns().contains(&2)));
}
