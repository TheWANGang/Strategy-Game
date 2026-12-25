use super::super::hall::tests::kept;
use super::super::yard::{YARD_DAYS, Yard, YardKind};
use super::super::{Building, Education, Group, Kind};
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

/// Though the few townsfolk who miss a third kind of food hardly show among all the others.
#[test]
fn a_keeper_builds_a_bakery_for_townsfolk_without_a_third_kind_of_food() {
    let mut w = kept(1, [Trait::Thrifty, Trait::Woods], &Duty::ALL);
    w.add_people(40);
    let townsfolk = Kind {
        class: Class::Townsfolk,
        ..Kind::default()
    };
    w.join(Group::new(townsfolk, 4, Permille::ONE));
    // Little that goes bad soon, or the keeper would have more grown first.
    w.add_stock(Good::Grain, 20_000);
    w.add_stock(Good::Wood, 5_000);
    w.reach(Stage::Townsfolk);
    let field = w.plots.iter().find(|(_, p)| p.ground == Ground::Field);
    let plot = field.expect("a field").0;
    let farm = w.spawn();
    let kind = BuildingKind::Farm;
    let work = kind.labour();
    w.buildings.insert(farm, Building { kind, plot, work });
    let who = w.runs_it().expect("a keeper");
    let wants = |w: &Town| {
        let all = w.wishes(who);
        all.iter().any(|x| x.0 == BuildingKind::Bakery)
    };
    assert!(!wants(&w), "they have had all they want so far");
    for (_, g) in w.groups.iter_mut() {
        let has_it = g.kind.class == Class::Peasant;
        let met = if has_it {
            Permille::ONE
        } else {
            Permille::ZERO
        };
        g.set_need(Need::Variety, met);
    }
    assert!(w.need(Need::Variety) > LACKING, "on the whole all is well");
    assert!(wants(&w));
    // With one, only when bread runs short.
    let plots = w.plots.iter().filter(|(_, p)| p.ground == Ground::Village);
    let plot = plots.last().expect("a plot").0;
    let bakery = w.spawn();
    let kind = BuildingKind::Bakery;
    let work = kind.labour();
    w.buildings.insert(bakery, Building { kind, plot, work });
    assert!(wants(&w));
    w.add_stock(Good::Bread, w.population());
    assert!(!wants(&w));
}
