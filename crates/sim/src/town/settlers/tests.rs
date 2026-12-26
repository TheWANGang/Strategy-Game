use super::super::hall::tests::{kept, land, order, plots};
use super::super::hall::{Duty, Hall, Title, Trait};
use super::super::{Command, Event, Soil};
use super::*;

fn mayor(c: &County, town: usize) -> bool {
    c.towns[town].hall().and_then(Hall::title) == Some(Title::Mayor)
}

/// Lives through `n` days as a player would who refuses nothing. There is a place for `places`
/// villages, all alike.
pub(in crate::town) fn live(c: &mut County, n: u32, places: usize) -> Vec<(usize, Event)> {
    let mut all = Vec::new();
    for _ in 0..n {
        all.extend(c.step().events);
        if let Some(k) = c.looking() {
            if c.towns.len() < places {
                c.place_found(k);
            } else {
                c.no_place(k);
            }
        }
        for k in 0..c.towns.len() {
            if c.sets_off(k) {
                let seed = u64::try_from(c.towns.len()).expect("few");
                c.settle(k, None, seed, plots(), land(), 900).expect("goes");
            }
        }
    }
    all
}

/// A town with a mayor that has no plot left.
fn full_town() -> County {
    let mut t = kept(1, [Trait::Restless, Trait::Thrifty], &Duty::ALL);
    for _ in 0..100 {
        t.step(&[]);
    }
    let all = t.plots.iter().map(|(e, _)| e);
    let free: Vec<_> = all.filter(|e| !t.is_taken(*e)).collect();
    for plot in free {
        let kind = match t.plots.get(plot).expect("there").ground {
            Ground::Village => BuildingKind::House,
            Ground::Field | Ground::Shore => BuildingKind::Farm,
        };
        let (b, work) = (t.spawn(), kind.labour());
        t.buildings
            .insert(b, super::super::Building { kind, plot, work });
    }
    t.add_people(LEAST_PEOPLE);
    let mut c = County::new(t);
    c.step();
    assert!(mayor(&c, 0) && c.towns[0].is_full());
    c
}

#[test]
fn settlers_go_ten_days_after_there_is_a_place_and_one_of_them_leads() {
    let mut c = full_town();
    assert_eq!(c.looking(), Some(0));
    assert!(!c.sets_off(0));
    c.towns[0].add_stock(Good::Grain, 2_000);
    c.towns[0].add_stock(Good::Wood, 2_000);
    order(
        &mut c.towns[0],
        Command::Guide {
            aim: Some(Aim::People),
        },
    );
    c.place_found(0);
    let due = c.towns[0].tick + SETTLERS_NOTICE_DAYS;
    assert_eq!(c.towns[0].party().and_then(Party::goes), Some(due));
    assert_eq!(c.looking(), None);
    for _ in 0..SETTLERS_NOTICE_DAYS {
        assert!(!c.sets_off(0));
        c.step();
    }
    assert!(c.sets_off(0));

    let all = |c: &County| c.towns.iter().map(Town::population).sum::<u32>();
    let (people, wood) = (all(&c), c.towns[0].stock().get(Good::Wood));
    let to = c.settle(0, None, 7, plots(), land(), 900).expect("they go");
    assert_eq!((all(&c), c.towns[to].population()), (people, FIRST_PEOPLE));
    assert_eq!(c.towns[0].stock().get(Good::Wood), wood - 300);
    assert_eq!(
        c.towns[to].stock().get(Good::Wood),
        240,
        "the hall is paid for"
    );
    assert!(c.towns[0].party().is_none() && !c.sets_off(0));
    let leader = *c.towns[to].leader().expect("one of them");
    assert_ne!(Some(leader.name), c.towns[0].keeper().map(|p| p.name));
    let site = |b: &super::super::Building| b.kind == BuildingKind::GuildHall;
    assert!(c.towns[to].buildings.iter().any(|(_, b)| site(b)));

    let events = live(&mut c, 80, 2);
    let took = |e: &&(usize, Event)| **e == (to, Event::LeaderKeepsHall);
    assert_eq!(events.iter().filter(took).count(), 1);
    assert!(!events.contains(&(to, Event::CameForward)));
    let h = c.towns[to].hall().expect("a hall");
    assert_eq!((h.keeper(), h.aim()), (Some(&leader), Some(Aim::People)));
    assert!(Duty::ALL.into_iter().all(|d| h.keeps(d)) && h.candidates().is_empty());
    assert!(c.towns[to].leader().is_none());
}

#[test]
fn the_player_can_refuse_or_hurry_them() {
    let mut c = full_town();
    let go = Command::SendSettlers { go: true };
    let stay = Command::SendSettlers { go: false };
    let mut refused = c.clone();
    order(&mut refused.towns[0], stay);
    assert_eq!(refused.towns[0].apply(&stay), Err(CommandError::NoSettlers));
    assert_eq!(refused.towns[0].apply(&go), Err(CommandError::NoSettlers));
    for _ in 1..REFUSED_DAYS {
        refused.step();
        assert_eq!(refused.looking(), None);
    }
    refused.step();
    refused.step();
    assert_eq!(refused.looking(), Some(0), "they ask again");
    refused.no_place(0);
    refused.step();
    assert_eq!(refused.looking(), None);

    c.place_found(0);
    order(&mut c.towns[0], go);
    c.towns[0].add_stock(Good::Grain, 2_000);
    assert!(c.towns[0].stock().get(Good::Wood) < 300);
    assert!(!c.sets_off(0), "there is too little wood");
    c.towns[0].add_stock(Good::Wood, 2_000);
    assert!(c.sets_off(0));
}

#[test]
fn only_the_mayor_of_a_full_town_sends_settlers() {
    let mut c = full_town();
    let duty = Duty::Work;
    order(&mut c.towns[0], Command::HandOver { duty, on: false });
    c.step();
    assert!(c.towns[0].party().is_none(), "they are mayor no longer");
    order(&mut c.towns[0], Command::HandOver { duty, on: true });
    c.step();
    assert!(c.towns[0].party().is_some());

    let mut c = full_town();
    order(&mut c.towns[0], Command::SendSettlers { go: false });
    let plot = c.towns[0].plots.iter().map(|(_, p)| p.id).nth(20);
    let plot = plot.expect("there");
    order(&mut c.towns[0], Command::Demolish { plot });
    assert!(!c.towns[0].is_full());
}

#[test]
fn a_place_with_something_new_is_liked_best() {
    let c = full_town();
    let iron = Resources::default().and(Resource::Iron);
    let plain = c.likes(Resources::default(), 60, 500);
    assert!(c.likes(iron, 40, 500) > plain);
    assert_eq!(c.likes(land(), 60, 500), plain, "there is all that already");
    assert!(plain > c.likes(Resources::default(), 60, 3_000));
    assert!(plain > c.likes(Resources::default(), 30, 500));
    let on = |soil| c.likes(Resources::default().on(soil), 60, 500);
    assert!(on(Soil::Poor) < plain && plain < on(Soil::Rich));
}

/// Left alone, one town becomes four, whoever is mayor of the first, and all of them do well.
#[test]
fn towns_left_to_their_mayors_become_several() {
    let with = |a: Trait| {
        let b = if a == Trait::Thrifty {
            Trait::Mason
        } else {
            Trait::Thrifty
        };
        let run = || {
            let mut c = County::new(kept(1, [a, b], &Duty::ALL));
            let events = live(&mut c, 1_300, 4);
            (c, events)
        };
        let (c, events) = run();
        assert_eq!(c.towns.len(), 4, "{a:?}");
        for (k, t) in c.towns.iter().enumerate() {
            let left = |e: &&(usize, Event)| **e == (k, Event::Left);
            let left = events.iter().filter(left).count();
            let people = t.population();
            assert!(
                people >= 30 && left <= 5,
                "{a:?} {k}: {people}, {left} left"
            );
            assert!(mayor(&c, k), "{a:?} {k}");
        }
        if a == Trait::Mason {
            assert_eq!(run().0.state_hash(), c.state_hash());
        }
    };
    std::thread::scope(|s| {
        for a in Trait::ALL {
            s.spawn(move || with(a));
        }
    });
}
