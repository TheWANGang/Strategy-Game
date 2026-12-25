use super::super::governor::tests::three;
use super::super::hall::Trait;
use super::super::hall::tests::{land, order, plots};
use super::super::{Building, BuildingKind, Command, Good, Job, PlotId};
use super::*;

/// The seat and two more towns, 900 m and 1800 m from it, each with a keeper who sees to all of it.
fn county() -> County {
    let mut c = three([Trait::Devout, Trait::Mason]);
    for k in [1, 2] {
        c.give(k, 0).expect("a mayor");
        c.take_from_governor(k);
    }
    supply(&mut c);
    c
}

fn supply(c: &mut County) {
    for k in c.share_with(0) {
        for g in [Good::Grain, Good::Wood] {
            let has = c.towns[k].stock().get(g);
            c.towns[k].add_stock(g, 3_000u32.saturating_sub(has));
        }
    }
}

fn live(c: &mut County, days: u32) -> Vec<(usize, Change)> {
    let day = |_| {
        supply(c);
        c.step().changed
    };
    (0..days).flat_map(day).collect()
}

/// All that people have is taken from them, everywhere but at the seat.
fn squeeze(c: &mut County, town: usize, rate: u16) {
    for class in Class::ALL {
        let rate = Permille::new(rate);
        order(&mut c.towns[town], Command::SetTax { class, rate });
    }
}

/// The town has nothing good to say of the player.
fn hates(c: &mut County, town: usize) {
    squeeze(c, town, 1000);
    c.stir(town, -600);
}

fn left() -> County {
    let mut c = county();
    live(&mut c, 1);
    assert!(c.let_go(1));
    c
}

#[test]
fn a_town_that_is_seen_to_stays() {
    let mut c = county();
    assert_eq!(live(&mut c, 400), []);
    assert_eq!(c.loyalty(0), None, "the seat has no choice");
    for k in [1, 2] {
        assert!(c.loyalty(k) > Some(Permille::new(500)), "{:?}", c.why(k));
        assert_eq!(c.faith(k), Faith::Steady);
    }
}

#[test]
fn a_town_that_nobody_sees_to_drags_its_feet_then_warns_and_then_leaves() {
    let mut c = three([Trait::Devout, Trait::Mason]);
    let mut news = Vec::new();
    for day in 0..400 {
        supply(&mut c);
        let new = c.step().changed.into_iter().filter(|n| n.0 == 2);
        news.extend(new.map(|n| (day, n.1)));
    }
    let what: Vec<Change> = news.iter().map(|n| n.1).collect();
    let days = LEAST_WARNING_DAYS;
    let all = [Change::Wavers, Change::Warns { days }, Change::Left];
    assert_eq!(what, all, "{news:?}");
    assert!(news[0].0 >= 60, "not at once: {news:?}");
    assert!(news[2].0 - news[1].0 >= days, "{news:?}");
    assert!(c.has_left(2));
}

#[test]
fn the_days_until_it_leaves_stand_still_while_loyalty_grows() {
    let mut c = county();
    hates(&mut c, 1);
    let news = live(&mut c, 30);
    let days = LEAST_WARNING_DAYS;
    assert_eq!(news, [(1, Change::Warns { days })]);
    let left = c.leaves_in(1).expect("it said so");
    assert!(left < days);
    assert_eq!(c.faith(1), Faith::Leaving);

    squeeze(&mut c, 1, 0);
    let mut news = Vec::new();
    while c.faith(1) == Faith::Leaving {
        assert_eq!(c.leaves_in(1), Some(left));
        news.extend(live(&mut c, 1));
    }
    news.extend(live(&mut c, 100));
    assert_eq!(news, [(1, Change::Relents), (1, Change::Steadies)]);
    assert_eq!(c.leaves_in(1), None);
}

#[test]
fn a_warning_is_some_turns_long_however_long_they_are() {
    let mut c = county();
    for (turn, days) in [(4, LEAST_WARNING_DAYS), (12, 48), (48, 192)] {
        c.set_turn_days(turn);
        assert_eq!(c.warning_days(), days);
    }
    let mut c = three([Trait::Devout, Trait::Mason]);
    c.set_turn_days(48);
    live(&mut c, 100);
    c.stir(2, -300);
    let of = |news: Vec<(usize, Change)>| news.into_iter().filter(|n| n.0 == 2).map(|n| n.1);
    let warns = Change::Warns { days: 192 };
    assert!(of(live(&mut c, 192)).eq([warns]));
    assert!(of(live(&mut c, 100)).eq([Change::Left]));
}

#[test]
fn a_town_that_drags_its_feet_heeds_no_decree_and_keeps_half_the_tax() {
    let mut c = county();
    c.decree(Decree::Food).expect("allowed");
    let mut other = c.clone();
    assert!(other.stir(1, -400));
    // It thinks of it in the evening, and is told so the next day.
    for c in [&mut c, &mut other] {
        c.step();
    }
    let was = |c: &County| (c.towns[1].purses(), c.towns[0].purses());
    assert_eq!(was(&c), was(&other));
    for c in [&mut c, &mut other] {
        c.step();
    }
    assert_eq!(other.faith(1), Faith::Wavering);
    assert_eq!(
        (c.towns[1].decrees(), other.towns[1].decrees()),
        (&[Decree::Food][..], &[][..])
    );
    let tax = |c: &County, k: usize| c.towns[k].books().tax;
    assert_eq!(tax(&c, 0), tax(&other, 0));
    assert_eq!(tax(&c, 1) / 2, tax(&other, 1));
    assert!(tax(&c, 1) > 0);
}

#[test]
fn it_takes_its_share_and_looks_after_itself() {
    let mut c = county();
    c.give(1, 0).expect("a mayor");
    c.give(2, 0).expect("a mayor");
    assert!(c.ask(1, Good::Beer, 50));
    live(&mut c, 1);
    let had = c.towns[0].treasury();
    let before = c.clone();
    assert!(!c.let_go(0) && !c.let_go(9));
    assert_eq!(c, before);

    assert!(c.let_go(1));
    assert!(!c.let_go(1), "only once");
    assert!(c.has_left(1) && !c.has_left(2));
    let took = c.towns[1].treasury();
    assert!(took > 0 && took <= MOST_TAKEN);
    assert_eq!(
        (c.towns[0].treasury(), c.towns[2].treasury()),
        (had - took, had - took)
    );
    assert_eq!((c.governs(0), c.requests().len()), (vec![2], 0));
    let h = c.towns[1].hall().expect("a hall");
    assert!(h.keeper().is_some() && Duty::ALL.into_iter().all(|d| h.keeps(d)));

    let people = c.towns[1].population();
    for _ in 0..200 {
        c.step();
    }
    assert!(c.towns[1].population() >= people, "it does well enough");
}

#[test]
fn whoever_left_takes_gifts_and_comes_back_when_asked() {
    let mut c = left();
    c.stir(1, -1000);
    order(
        &mut c.towns[0],
        Command::SetPosts {
            job: Job::Builder,
            count: 0,
        },
    );
    let kind = BuildingKind::TradingPost;
    let plot = c.towns[0].can_build(PlotId(20), kind).expect("free");
    let (b, work) = (c.towns[0].spawn(), kind.labour());
    let post = Building { kind, plot, work };
    c.towns[0].buildings.insert(b, post);
    assert!(!c.welcome(1), "it would not");
    let mut news = Vec::new();
    for day in 0..400 {
        if day % 12 == 0 {
            // More of what it has plenty of would be no gift.
            let short = Good::ALL.into_iter().max_by_key(|g| c.lacks(1, *g));
            let good = short.expect("goods");
            c.towns[0].add_stock(good, 100);
            c.send(0, 1, good, 60).expect("a gift");
        }
        news.extend(c.step().changed.into_iter().filter(|n| n.0 == 1));
        if c.would_return(1) {
            break;
        }
    }
    assert_eq!(
        news,
        [(1, Change::WouldReturn)],
        "{:?} {:?}",
        c.loyalty(1),
        c.why(1)
    );
    assert!(!c.is_players(1), "not before the player says so");
    let both = c.towns[0].treasury() + c.towns[1].treasury();
    assert!(c.welcome(1));
    assert!(c.is_players(1) && !c.has_left(1));
    assert_eq!((c.towns[0].treasury(), c.towns[1].treasury()), (both, both));
    assert!(c.loyalty(1) >= Some(RETURNS));
    assert_eq!(live(&mut c, 100), [], "and stays");
}

#[test]
fn a_neighbour_was_never_the_players_until_somebody_takes_it() {
    let mut c = county();
    let n = c.add_neighbour(Town::settled(9, plots(), land()), 900);
    live(&mut c, 30);
    assert_eq!((c.loyalty(n), c.why(n)), (None, vec![]));
    assert!(!c.has_left(n) && !c.stir(n, 100) && !c.welcome(n));
    assert!(c.take(n, Permille::new(300)));
    assert!(!c.take(n, Permille::ONE), "only once");
    assert_eq!(
        (c.is_players(n), c.loyalty(n)),
        (true, Some(Permille::new(300)))
    );
    live(&mut c, 30);
    assert!(c.loyalty(n) > Some(Permille::new(300)));
}

#[test]
fn a_governor_near_by_brings_a_far_town_closer() {
    let mut c = county();
    c.join(2, 3, 2_000);
    let mut far = c.towns[2].clone();
    far.set_treasury(c.towns[0].treasury());
    c.towns.push(far);
    let of = |c: &County, r| c.why(3).into_iter().find(|w| w.0 == r).map(|w| w.1);
    let alone = of(&c, Reason::Distance).expect("it is far");
    assert_eq!(of(&c, Reason::Governor), None);
    c.give(3, 0).expect("a mayor");
    assert_eq!(of(&c, Reason::Distance), Some(alone / 2));
    assert_eq!(of(&c, Reason::Governor), Some(GOVERNED));
}

#[test]
fn a_realm_is_called_what_it_is() {
    let mut c = County::new(Town::found(1, plots()));
    assert_eq!(c.rank(), Rank::Town);
    c = county();
    assert_eq!(c.rank(), Rank::Confederation);
    assert!(c.let_go(1) && c.let_go(2));
    assert_eq!(c.rank(), Rank::Town);
}

#[test]
fn the_same_days_give_the_same_loyalty() {
    let run = || {
        let mut c = county();
        hates(&mut c, 1);
        live(&mut c, 120);
        c.state_hash()
    };
    let mut other = county();
    let was = other.state_hash();
    other.stir(1, -1);
    assert_ne!(was, other.state_hash(), "loyalty is part of the state");
    assert_eq!(run(), run());
}
