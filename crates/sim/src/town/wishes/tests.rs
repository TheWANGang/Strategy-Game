use std::sync::OnceLock;

use super::super::council::{Answer, FAIR_AGAIN_DAYS, Matter, WISH_AGAIN_DAYS};
use super::super::crown::tests::{kingdom, supply};
use super::super::loyalty::Reason;
use super::super::region::tests::{regions, ten};
use super::super::region::{Cause, STAYS, Stir};
use super::*;

fn live(c: &mut County, days: u64) {
    for _ in 0..days {
        supply(c);
        c.step();
    }
}

fn counts(c: &County, town: usize) -> i32 {
    let why = c.why(town);
    why.iter()
        .find(|w| w.0 == Reason::Grudge)
        .map_or(0, |w| w.1)
}

/// The regional capitals, with everybody at the court for long enough to want something.
fn court() -> (County, usize, usize) {
    // It takes seconds to get there, so all tests go on from one.
    static COURT: OnceLock<(County, usize, usize)> = OnceLock::new();
    let at = COURT.get_or_init(|| {
        let mut c = regions();
        live(&mut c, SETTLES_DAYS + 1);
        c.towns[0].set_treasury(200_000);
        c.share_treasury(0);
        let [a, b] = [c.regions()[0].seat, c.regions()[1].seat];
        (c, a, b)
    });
    at.clone()
}

fn wants(c: &mut County, seat: usize, wish: Wish) -> Matter {
    c.courtier_mut(seat).expect("at the court").wish = Some(wish);
    let m = Matter::Wish { seat, wish };
    if c.matters().iter().all(|b| b.matter != m) {
        c.bring(m);
    }
    m
}

#[test]
fn governors_and_lone_mayors_are_at_the_court_but_nobody_under_them() {
    let (c, a, b) = court();
    let seats: Vec<usize> = c.courtiers().iter().map(|k| k.seat).collect();
    assert_eq!(seats, [a, b]);
    assert!(c.courtiers().iter().all(|k| k.wish.is_some()));
    let mut c = ten();
    live(&mut c, SETTLES_DAYS + 1);
    assert_eq!(c.courtiers().len(), 9, "every mayor but the capital's");
}

#[test]
fn what_they_want_follows_from_what_they_are_like() {
    let (mut c, a, _) = court();
    let mut first = |t: Trait| {
        let who = &mut c.courtier_mut(a).expect("at the court").who;
        who.traits = [t, t];
        let who = *c.courtier(a).expect("at the court");
        c.next_wish(&who)
    };
    assert_eq!(first(Trait::Trader), Some(Wish::Work(Work::GreatRoad)));
    assert_eq!(first(Trait::OpenHanded), Some(Wish::Title));
    assert!(matches!(first(Trait::Restless), Some(Wish::Town(_))));
}

/// What is refused in some days, which is all that is brought.
fn refused(c: &mut County, days: u32) -> Vec<Matter> {
    let mut all = Vec::new();
    for _ in 0..days {
        live(c, 1);
        for b in c.matters().to_vec() {
            c.answer(b.matter, Answer::No).expect("can be refused");
            all.push(b.matter);
        }
    }
    all
}

/// So many days in which nothing happens.
fn pass(c: &mut County, days: u64) {
    for t in &mut c.towns {
        t.tick += days;
    }
}

#[test]
fn they_bring_it_to_the_council_and_again_when_refused() {
    let (mut c, a, b) = court();
    let asks = |all: &[Matter], seat: usize| {
        let is = |m: &&Matter| matches!(m, Matter::Wish { seat: k, .. } if *k == seat);
        all.iter().filter(is).count()
    };
    let first = refused(&mut c, 40);
    assert_eq!((asks(&first, a), asks(&first, b)), (1, 1), "{first:?}");
    pass(&mut c, WISH_AGAIN_DAYS);
    let again = refused(&mut c, 30);
    assert_eq!((asks(&again, a), asks(&again, b)), (1, 1), "{again:?}");
}

#[test]
fn each_refusal_is_a_grudge_that_their_towns_share() {
    let (mut c, a, b) = court();
    let before = counts(&c, a);
    let m = wants(&mut c, a, Wish::Title);
    assert_eq!(c.outcome(m, Answer::No).grudges, [(a, 1)]);
    c.answer(m, Answer::No).expect("can be refused");
    assert_eq!(c.courtier(a).map(|k| k.grudge), Some(1));
    for k in c.region_towns(a) {
        assert_eq!(counts(&c, k), before - GRUDGE_EACH);
    }
    assert_eq!(counts(&c, b), 0);
    let stirs = |c: &County| {
        let why = c.why_unrest(a);
        why.iter()
            .find(|w| w.0 == Cause::Governor)
            .map_or(0, |w| w.1)
    };
    assert!(stirs(&c) > 0);
    for (days, left) in [(FORGIVES_DAYS - 1, 1), (1, 0)] {
        pass(&mut c, days);
        c.aspire();
        assert_eq!(c.courtier(a).map(|k| k.grudge), Some(left));
    }
    assert_eq!(stirs(&c), 0);
}

#[test]
fn a_warden_is_content_and_the_others_are_jealous() {
    let (mut c, a, b) = court();
    c.slight(a, 2);
    let m = wants(&mut c, a, Wish::Title);
    let out = c.outcome(m, Answer::Yes);
    assert!(out.minds.iter().any(|(k, by)| *k == b && *by < 0));
    assert_eq!(out.grudges, [(a, -2)]);
    c.answer(m, Answer::Yes).expect("free");
    let is = *c.courtier(a).expect("at the court");
    assert!(is.warden && is.grudge == 0 && is.wish.is_none());
    assert!(c.is_able(a));
    live(&mut c, 30);
    assert_eq!(c.courtier(a).and_then(|k| k.wish), None, "for a while");
}

#[test]
fn a_town_goes_from_one_governor_to_the_other_who_resents_it() {
    let (mut c, a, b) = court();
    let theirs = c.region_towns(b);
    let town = theirs.into_iter().skip(1).find(|k| c.could_have(*k, a));
    let Some(town) = town else {
        panic!("a region of three or more")
    };
    let m = wants(&mut c, a, Wish::Town(town));
    assert!(c.outcome(m, Answer::Yes).grudges.contains(&(b, COVETED)));
    c.answer(m, Answer::Yes).expect("free");
    assert_eq!(c.given_to(town), Some(a));
    assert_eq!(c.courtier(b).map(|k| k.grudge), Some(1));
}

#[test]
fn a_road_is_begun_when_it_is_granted_and_giving_it_up_breaks_a_promise() {
    let (mut c, a, _) = court();
    let work = Work::GreatRoad;
    let m = wants(&mut c, a, Wish::Work(work));
    let costs = c.outcome(m, Answer::Yes).coins;
    let had = c.towns[0].treasury();
    assert!(costs > 0);
    c.answer(m, Answer::Yes).expect("coins enough");
    assert_eq!(c.towns[0].treasury(), had - costs, "paid once");
    let p = Project { work, town: a };
    assert_eq!(c.site().map(|s| s.project), Some(p));
    assert_eq!(c.courtier(a).map(|k| k.grudge), Some(0));
    assert!(c.give_up_work());
    assert_eq!(c.courtier(a).map(|k| k.grudge), Some(1));
}

#[test]
fn what_the_crown_does_unasked_counts_too() {
    let (mut c, a, _) = court();
    c.slight(a, 1);
    let work = Work::GreatRoad;
    c.courtier_mut(a).expect("at the court").wish = Some(Wish::Work(work));
    let p = Project { work, town: a };
    c.begin_work(p).expect("coins enough");
    c.aspire();
    let is = c.courtier(a).expect("at the court");
    assert_eq!((is.wish, is.grudge), (None, 0));
}

#[test]
fn a_gift_buys_time_and_nothing_else() {
    let (mut c, a, _) = court();
    c.slight(a, 1);
    let m = wants(&mut c, a, Wish::Title);
    let had = c.towns[0].treasury();
    let costs = c.outcome(m, Answer::Pay).coins;
    c.answer(m, Answer::Pay).expect("coins enough");
    assert_eq!(c.towns[0].treasury(), had - costs);
    let is = c.courtier(a).expect("at the court");
    assert_eq!((is.wish, is.grudge), (Some(Wish::Title), 1));
    let again = wants(&mut c, a, Wish::Title);
    assert!(
        c.outcome(again, Answer::Pay).coins > costs,
        "it takes more each time"
    );
}

#[test]
fn an_able_governor_who_was_slighted_leads_the_rising() {
    let (mut c, a, _) = court();
    let between = i32::from(STAYS.get()) + 50;
    let thinks = |c: &mut County| {
        supply(c);
        for k in c.region_towns(a) {
            let now = c.loyalty(k).map_or(0, |l| i32::from(l.get()));
            c.stir(k, between - now);
        }
    };
    thinks(&mut c);
    assert_eq!(c.would_rise(a), [a]);
    c.slight(a, LEADS.cast_signed());
    c.courtier_mut(a).expect("at the court").warden = true;
    let towns = c.region_towns(a);
    assert_eq!(c.would_rise(a).len(), towns.len());
    let who = c.towns[a].keeper().copied();
    c.stir_region(a, 1000);
    let mut rose = None;
    for _ in 0..200 {
        thinks(&mut c);
        c.stir_region(a, 1000);
        c.courtier_mut(a).expect("at the court").grudge = LEADS;
        let stirs = c.step().stirs;
        rose = stirs.into_iter().find_map(|s| match s {
            Stir::Rose { led, towns, .. } => Some((led, towns)),
            _ => None,
        });
        if rose.is_some() {
            break;
        }
    }
    assert_eq!(rose, Some((who, towns)));
    assert_eq!(c.courtier(a), None);
}

#[test]
fn somebody_new_in_the_hall_holds_nothing_against_the_crown() {
    let (mut c, a, _) = court();
    c.slight(a, 2);
    c.courtier_mut(a).expect("at the court").who.name += 1;
    c.aspire();
    assert_eq!(c.courtier(a).map(|k| k.grudge), Some(0));
}

#[test]
fn a_happy_kingdom_has_a_fair_once_in_a_long_while() {
    let mut c = kingdom();
    let fairs = |all: Vec<Matter>| all.iter().filter(|m| matches!(m, Matter::Fair(_))).count();
    assert_eq!(fairs(refused(&mut c, 1)), 1);
    // They go hungry for a while, and are happy again long before the next.
    assert_eq!(fairs(refused(&mut c, 150)), 0);
    pass(&mut c, FAIR_AGAIN_DAYS - 151);
    assert_eq!(fairs(refused(&mut c, 30)), 1);
}
