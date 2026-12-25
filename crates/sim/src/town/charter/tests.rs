use super::super::Good;
use super::super::Town;
use super::super::council::{Answer, Heard, Matter};
use super::super::crown::tests::{five, kingdom, supply};
use super::super::governor::tests::three;
use super::super::hall::Trait;
use super::super::hall::tests::plots;
use super::super::loyalty::Reason;
use super::*;

fn counts(c: &County, town: usize, reason: Reason) -> i32 {
    let why = c.why(town);
    why.iter().find(|w| w.0 == reason).map_or(0, |w| w.1)
}

#[test]
fn one_town_agrees_on_nothing_and_a_confederation_can() {
    let mut c = County::new(Town::found(1, plots()));
    let before = c.state_hash();
    assert!(!c.name_realm("Westmark") && !c.set_colours(1));
    assert!(!c.set_dues(Dues::Heavy) && !c.set_stores(Stores::Shared));
    assert!(!c.let_council_settle(true));
    assert_eq!(c.state_hash(), before);

    let mut c = three([Trait::Devout, Trait::Mason]);
    assert!(!c.name_realm("  ") && !c.name_realm(&"x".repeat(LONGEST_NAME + 1)));
    let mut last = c.state_hash();
    let mut differs = |c: &County| {
        let now = c.state_hash();
        std::mem::replace(&mut last, now) != now
    };
    assert!(c.name_realm(" Three Rivers ") && differs(&c));
    assert_eq!(c.charter().name, "Three Rivers");
    assert!(c.set_colours(3) && differs(&c));
    assert!(c.set_dues(Dues::Heavy) && differs(&c));
    assert!(c.set_stores(Stores::Shared) && differs(&c));
    assert!(!c.let_council_settle(true), "there is no council");
}

#[test]
fn heavy_dues_bring_more_and_please_less() {
    let after = |dues: Dues| {
        let mut c = five();
        assert!(c.set_dues(dues));
        let tax = (0..10).map(|_| {
            supply(&mut c);
            c.step();
            c.towns.iter().map(|t| t.books().tax).sum::<u32>()
        });
        (tax.sum::<u32>(), counts(&c, 1, Reason::Dues))
    };
    let [light, usual, heavy] = Dues::ALL.map(after);
    assert!(
        light.0 < usual.0 && usual.0 < heavy.0,
        "{light:?} {usual:?} {heavy:?}"
    );
    assert!(light.1 > 0 && usual.1 == 0 && heavy.1 < 0);
}

#[test]
fn common_stores_feed_a_town_that_is_short() {
    let carts = |stores: Stores| {
        let mut c = five();
        assert!(c.set_stores(stores));
        for g in Good::FOOD {
            let has = c.towns[2].stock().get(g);
            c.towns[2].take_stock(g, has);
        }
        c.step();
        let to = |k: usize| {
            c.shipments()
                .iter()
                .filter(|s| s.to == k && s.good.is_food())
                .count()
        };
        (
            to(2),
            to(1),
            counts(&c, 1, Reason::Stores),
            counts(&c, 2, Reason::Stores),
        )
    };
    assert_eq!(carts(Stores::Apart), (0, 0, 0, 0));
    assert_eq!(carts(Stores::Shared), (1, 0, -FOR_STORES, FOR_STORES));
}

#[test]
fn a_council_can_settle_what_is_small_by_itself() {
    let mut c = kingdom();
    assert!(c.let_council_settle(true));
    let mut settled = Vec::new();
    for _ in 0..100 {
        supply(&mut c);
        for h in c.step().heard {
            match h {
                Heard::Settled(m, a) => {
                    assert!(m.is_small() && m.answers().contains(&a));
                    settled.push(m);
                }
                Heard::Brought(m) | Heard::Lapsed(m) => assert!(!m.is_small(), "{m:?}"),
            }
        }
        assert!(c.matters().iter().all(|b| !b.matter.is_small()));
    }
    assert!(!settled.is_empty());
}

#[test]
fn a_poor_crown_pays_for_nothing_its_council_settles() {
    let mut c = kingdom();
    assert!(c.let_council_settle(true));
    for t in &mut c.towns {
        t.set_treasury(0);
    }
    let mut out = Vec::new();
    c.bring(Matter::Fair(1));
    c.settle_small(&mut out);
    assert_eq!(out, [Heard::Settled(Matter::Fair(1), Answer::No)]);
}
