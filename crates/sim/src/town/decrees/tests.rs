use super::super::governor::tests::three;
use super::super::hall::tests::{kept, order};
use super::super::hall::{Aim, Order, Why};
use super::super::{Command, Ground};
use super::*;

const PLAIN: [Trait; 2] = [Trait::Mason, Trait::Woods];

/// Three towns with one governor.
fn province(traits: [Trait; 2]) -> County {
    let mut c = three(traits);
    c.give(1, 0).expect("given");
    c.give(2, 0).expect("given");
    c
}

fn live(c: &mut County, n: u32) -> Vec<(usize, Event)> {
    (0..n).flat_map(|_| c.step().events).collect()
}

fn is_decreed(e: &Event) -> bool {
    let why = |w: &Why| matches!(w, Why::Decreed(_));
    matches!(e, Event::Kept { why: w, .. } if why(w))
}

fn houses(c: &County) -> usize {
    let all = c.towns.iter();
    all.map(|t| t.finished(BuildingKind::House).count()).sum()
}

#[test]
fn three_stand_at_a_time_and_one_takes_the_place_of_another() {
    let mut c = province(PLAIN);
    assert_eq!(c.decree(Decree::Food), Ok(()));
    assert_eq!(c.decree(Decree::Food), Err(DecreeError::Stands));
    assert_eq!(c.decree(Decree::Houses(0)), Err(DecreeError::Senseless));
    let smithies = Decree::Each(BuildingKind::Blacksmith);
    assert_eq!(c.decree(smithies), Err(DecreeError::Senseless));
    assert_eq!(c.decree(Decree::Tax(Permille::new(20))), Ok(()));
    assert_eq!(c.decree(Decree::KeepFields), Ok(()));
    let before = c.state_hash();
    assert_eq!(c.decree(Decree::StayHome), Err(DecreeError::TooMany));
    assert_eq!(c.state_hash(), before);
    assert_eq!(c.decree(Decree::Tax(Permille::new(150))), Ok(()));
    let all: Vec<Decree> = c.decrees().iter().map(|s| s.decree).collect();
    let tax = Decree::Tax(Permille::new(150));
    assert_eq!(all, [Decree::Food, tax, Decree::KeepFields]);
    assert!(c.repeal(tax) && !c.repeal(tax));
    assert_eq!(c.decree(Decree::StayHome), Ok(()));
}

#[test]
fn a_decree_is_carried_out_in_every_town_the_same_way_each_time() {
    let run = || {
        let mut c = province(PLAIN);
        c.decree(Decree::Each(BuildingKind::Church)).expect("made");
        c.decree(Decree::Firewood).expect("made");
        c.decree(Decree::Tax(Permille::new(150))).expect("made");
        let events = live(&mut c, 540);
        (c, events)
    };
    let (c, events) = run();
    for s in c.decrees() {
        assert_eq!(c.carried_out(s), Some((3, 3)), "{s:?}");
    }
    for k in 0..3 {
        assert!(events.iter().any(|(t, e)| *t == k && is_decreed(e)));
        let left = events.iter().filter(|e| **e == (k, Event::Left)).count();
        let people = c.towns[k].population();
        assert!(people > 20 && left <= 5, "{k}: {people}, {left} left");
    }
    assert_eq!(run().0.state_hash(), c.state_hash());
}

#[test]
fn so_many_houses_are_built_in_all_and_then_it_is_over() {
    let mut c = province(PLAIN);
    let before = houses(&c);
    let decree = Decree::Houses(10);
    c.decree(decree).expect("made");
    let mut done = None;
    for day in 1..=400 {
        if c.step().done == [decree] {
            done = Some(day);
            break;
        }
    }
    assert!(done.is_some(), "{:?}", c.decrees());
    let new = houses(&c) - before;
    assert!((10..=12).contains(&new), "{new}");
    assert!(c.decrees().is_empty());
}

#[test]
fn the_restless_see_to_houses_sooner_than_the_thrifty() {
    let days = |t: [Trait; 2]| {
        let mut c = province(t);
        c.decree(Decree::Houses(10)).expect("made");
        (1..=600).find(|_| !c.step().done.is_empty())
    };
    let quick = days([Trait::Restless, Trait::Devout]);
    let slow = days([Trait::Thrifty, Trait::Mason]);
    assert!(quick < slow, "{quick:?} {slow:?}");
}

#[test]
fn the_players_hand_and_an_aim_count_for_more() {
    let mut c = province(PLAIN);
    let class = Class::Peasant;
    c.decree(Decree::Tax(Permille::new(150))).expect("made");
    let set = Permille::new(400);
    order(&mut c.towns[1], Command::SetTax { class, rate: set });
    let aim = Some(Aim::Happiness);
    order(&mut c.towns[2], Command::Guide { aim });
    live(&mut c, 40);
    let taxes: Vec<u16> = c.towns.iter().map(|t| t.tax(class).get()).collect();
    assert_eq!(taxes, [150, 400, 10]);
}

#[test]
fn what_the_player_keeps_is_left_to_them() {
    let mut c = County::new(kept(1, PLAIN, &[Duty::Building]));
    c.decree(Decree::Tax(Permille::new(150))).expect("made");
    c.decree(Decree::Houses(1)).expect("made");
    let before = c.towns[0].tax(Class::Peasant);
    let events = live(&mut c, 60);
    assert_eq!(c.towns[0].tax(Class::Peasant), before);
    let built = |e: &Event| {
        let house = BuildingKind::House;
        matches!(e, Event::Kept { order: Order::Build { kind, .. }, .. } if *kind == house)
    };
    assert!(events.iter().any(|(_, e)| built(e) && is_decreed(e)));
}

#[test]
fn the_thrifty_take_more_and_put_by_more() {
    let c = province([Trait::Thrifty, Trait::Mason]);
    let mut d = province([Trait::OpenHanded, Trait::Mason]);
    let mut c = c;
    let tax = Decree::Tax(Permille::new(100));
    for c in [&mut c, &mut d] {
        c.decree(tax).expect("made");
        c.decree(Decree::Firewood).expect("made");
        live(c, 30);
    }
    let taken = |c: &County| c.towns[1].tax(Class::Peasant).get();
    assert_eq!((taken(&c), taken(&d)), (120, 80));
    let days = |c: &County| {
        let t = &c.towns[1];
        t.decreed_days(&[Good::Wood], t.runs_it().expect("somebody"))
    };
    assert_eq!((days(&c), days(&d)), (Some(110), Some(80)));
}

#[test]
fn fields_are_kept_and_nobody_is_sent_away() {
    let mut c = County::new(kept(1, [Trait::Restless, Trait::Trader], &Duty::ALL));
    c.decree(Decree::KeepFields).expect("made");
    c.decree(Decree::StayHome).expect("made");
    for _ in 0..900 {
        c.step();
        assert_eq!(c.looking(), None);
    }
    let t = &c.towns[0];
    assert!(t.finished(BuildingKind::Urban).next().is_none());
    let free = t
        .plots
        .iter()
        .filter(|(e, p)| p.ground == Ground::Village && !t.is_taken(*e));
    assert_eq!(free.count(), 0);
    // Once it is taken back, they think of it again.
    assert!(c.repeal(Decree::StayHome));
    c.step();
    assert_eq!(c.looking(), Some(0));
}
