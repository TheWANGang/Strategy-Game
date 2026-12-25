use super::super::Education;
use super::super::hall::tests::kept;
use super::super::yard::{YARD_DAYS, Yard, YardKind};
use super::*;

#[test]
fn a_keeper_counts_the_workshops_behind_houses() {
    let mut w = kept(1, [Trait::Thrifty, Trait::Woods], &Duty::ALL);
    w.add_people(40);
    for (_, g) in w.groups.iter_mut() {
        g.kind.class = Class::Townsfolk;
        g.kind.education = Education::Basic;
        g.set_need(Need::Drinks, Permille::ZERO);
    }
    for good in [Good::Grain, Good::Meat, Good::Wood] {
        w.add_stock(good, 5_000);
    }
    w.reach(Stage::Townsfolk);
    let who = w.runs_it().expect("a keeper");
    let wants = |w: &Town| {
        let all = w.wishes(who);
        all.iter().any(|x| x.0 == BuildingKind::Brewery)
    };
    assert!(wants(&w));
    let needs = w.population().div_ceil(30);
    for _ in 0..needs {
        let house = w.spawn();
        let kind = Some(YardKind::Brewhouse);
        let days = YARD_DAYS;
        w.yards.insert(house, Yard { kind, days });
    }
    assert_eq!(w.workshops(BuildingKind::Brewery), needs);
    assert!(!wants(&w));
}
