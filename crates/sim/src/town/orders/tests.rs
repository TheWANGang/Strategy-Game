use super::super::crown::tests::kingdom;
use super::super::hall::tests::{land as rich, plots};
use super::super::hall::{Aim, Duty};
use super::super::lanes::tests::dock;
use super::super::laws::Law;
use super::super::region::tests::regions;
use super::super::scouts::Known;
use super::super::transport::tests::towns;
use super::super::voyage::embarking_goods;
use super::super::works::Work;
use super::super::yard::YardKind;
use super::super::{BuildingKind, Class, FIRST_PEOPLE, Ground, Job};
use super::*;
use crate::ecs::{Permille, Rng};

const NOWHERE: usize = 99;

fn land() -> Land {
    Land {
        seed: 5,
        plots: plots().collect(),
        resources: rich(),
        waters: Vec::new(),
        lanes: Vec::new(),
    }
}

/// The same order after a journey to somebody else.
fn sent(o: &Order) -> Order {
    let text = serde_json::to_string(o).expect("can be written");
    serde_json::from_str(&text).expect("can be read")
}

/// Two villages with trading posts and a road, the first with people and goods to spare, and a
/// neighbour.
fn two() -> County {
    let mut c = towns(2);
    c.join(0, 1, 900);
    c.towns[0].add_people(FIRST_PEOPLE * 3);
    let first = Town::settled(9, plots(), rich());
    c.add_neighbour(first, 900);
    c.hide_land(Known::nothing(40, 40, 100));
    c
}

fn pick<T: Copy>(r: &mut Rng, of: &[T]) -> T {
    let n = u32::try_from(of.len()).expect("few");
    of[r.below(n) as usize]
}

/// Any order at all, about towns that are there or not.
fn anything(r: &mut Rng, c: &County) -> Order {
    let n = u32::try_from(c.towns.len()).expect("few") + 1;
    let town = r.below(n) as usize;
    let to = r.below(n) as usize;
    let good = pick(r, &Good::ALL);
    let amount = pick(r, &[0, 1, 30, 500, u32::MAX]);
    let on = r.below(2) == 0;
    match r.below(36) {
        0..=5 => Order::Town {
            town,
            command: any_command(r, c, town),
        },
        6 => Order::Send {
            from: town,
            to,
            good,
            amount,
        },
        7 => Order::CallOff {
            from: town,
            to,
            good,
            for_works: on,
        },
        8 => Order::Ask { town, good, amount },
        9 => Order::SetRoute {
            from: town,
            to,
            good,
            days: amount,
        },
        10 if on => Order::SendDaily {
            from: town,
            to,
            good,
            a_day: amount,
        },
        10 => Order::EndRoute {
            from: town,
            to,
            good,
        },
        11 => Order::ImproveRoad { from: town, to },
        12 => Order::BuildBoat { from: town, to },
        13 => Order::Found {
            from: town,
            past: on.then_some(to),
            road_m: amount,
            land: land(),
        },
        14 => Order::PlaceSettlers { town, found: on },
        15 => Order::Settle {
            from: town,
            past: on.then_some(to),
            road_m: 900,
            land: land(),
        },
        16 => Order::Embark {
            from: town,
            seed: 3,
            metres: amount,
        },
        17 => Order::Land {
            from: town,
            land: land(),
        },
        18 => Order::TurnBack { from: town },
        19 => Order::SendScouts {
            from: town,
            at: (500, 500),
        },
        20 => Order::LeadScouts {
            id: r.below(3),
            on: c.towns[0].tick + u64::from(r.below(8) == 0),
            way: (0..r.below(4)).map(|_| any_leg(r)).collect(),
            homeward: on,
        },
        21 => Order::See {
            at: any_leg(r).to,
            radius_m: pick(r, &[0, 300, u32::MAX]),
        },
        _ => any_rule(r, c, town, to),
    }
}

fn any_leg(r: &mut Rng) -> Leg {
    let far = [0, 700, 3_900, 9_000, i32::MIN];
    let effort = pick(r, &[0, 900, u32::MAX]);
    Leg {
        to: (pick(r, &far[..4]), pick(r, &far)),
        effort,
    }
}

/// What is about all towns together.
fn any_rule(r: &mut Rng, c: &County, town: usize, to: usize) -> Order {
    let on = r.below(2) == 0;
    let name = pick(
        r,
        &[
            "",
            "Westmark",
            "A name that is far too long for any realm on earth",
        ],
    );
    let decree = match r.below(5) {
        0 => Decree::Food,
        1 => Decree::Houses(pick(r, &[0, 3, u32::MAX])),
        2 => Decree::Each(pick(r, &BuildingKind::ALL)),
        3 => Decree::Tax(Permille::new(300)),
        _ => Decree::Firewood,
    };
    match r.below(15) {
        0 if on => Order::Decree(decree),
        0 => Order::Repeal(decree),
        1 if on => Order::Give { town, governor: to },
        1 => Order::TakeBack { town },
        2 => Order::Welcome { town },
        3 => Order::NameRealm(name.into()),
        4 => Order::SetDues(pick(r, &Dues::ALL)),
        5 if on => Order::SetStores(pick(r, &Stores::ALL)),
        5 => Order::SetColours(3),
        6 => Order::RaiseCrown {
            name: name.into(),
            colours: 1,
            capital: town,
        },
        7 if on => Order::SetBorder(pick(r, &Border::ALL)),
        7 => Order::LetCouncilSettle(on),
        8 => match c.matters().first() {
            Some(b) => Order::Answer {
                matter: b.matter,
                answer: pick(r, &[Answer::Yes, Answer::No, Answer::Pay]),
            },
            None => Order::Answer {
                matter: Matter::Relief(town),
                answer: Answer::Yes,
            },
        },
        9 if on => Order::MakeLaw(pick(r, &Law::ALL)),
        9 => Order::UnmakeLaw(pick(r, &Law::ALL)),
        10 if on => Order::BeginWork(Project {
            work: pick(r, &[Work::GreatRoad, Work::Granary, Work::Cathedral]),
            town,
        }),
        10 => Order::GiveUpWork,
        11 if on => Order::SetShare {
            town,
            share: pick(r, &[Share::Nothing, Share::Fair, Share::Heavy]),
        },
        11 => Order::RaiseHall,
        12 => match r.below(3) {
            0 => Order::DrawRegions,
            1 => Order::NameRegion {
                seat: town,
                name: name.into(),
            },
            _ => Order::RuleRegion {
                seat: town,
                rule: pick(r, &Rule::ALL),
            },
        },
        13 if on => Order::Meet {
            party: c.refugees().first().map_or(1, |p| p.id),
            welcome: pick(r, &[Welcome::TakeIn, Welcome::Feed, Welcome::TurnAway]),
        },
        13 => Order::SetGates(pick(r, &[Gates::Ask, Gates::Beds, Gates::Shut])),
        _ => match r.below(4) {
            0 => Order::CallRegion {
                seat: town,
                calling: on.then(|| pick(r, &Calling::ALL)),
            },
            1 => Order::VisitRegion { seat: town },
            2 => Order::MoveCapital { seat: town, to },
            _ => Order::SetTurnDays(pick(r, &[1, 12, u32::MAX])),
        },
    }
}

fn any_command(r: &mut Rng, c: &County, town: usize) -> Command {
    let plot = PlotId(r.below(60));
    let job = pick(r, &Job::ALL);
    let on = r.below(2) == 0;
    let hall = c.towns.get(town).and_then(Town::hall);
    match r.below(17) {
        0..=2 => Command::Build {
            plot,
            kind: pick(r, &BuildingKind::ALL),
        },
        3 => Command::Demolish { plot },
        4 => Command::SetYard {
            plot,
            kind: on.then(|| pick(r, &YardKind::ALL)),
        },
        5 => Command::SetPosts {
            job,
            count: pick(r, &[0, 1, 4, MOST_POSTS, u32::MAX]),
        },
        6 => Command::SetSalary {
            job,
            pay: pick(r, &[0, 100, u32::MAX]),
        },
        7 => Command::SetTax {
            class: pick(r, &Class::ALL),
            rate: Permille::new(400),
        },
        8 => Command::SetAutoSalary { job },
        9 => Command::SetSubsidy { job, on },
        10 => Command::SetBuildsFarms { on },
        11 => Command::Appoint {
            name: hall
                .and_then(|h| h.candidates().first())
                .map_or(7, |p| p.name),
        },
        12 => Command::Dismiss,
        13 => Command::HandOver {
            duty: pick(r, &Duty::ALL),
            on,
        },
        14 => Command::Guide {
            aim: on.then(|| pick(r, &Aim::ALL)),
        },
        15 => Command::SetShare {
            kind: pick(r, &BuildingKind::ALL),
            good: pick(r, &Good::ALL),
            a_day: on.then(|| pick(r, &[0, 5, u32::MAX])),
        },
        _ if on => Command::Strike {
            duty: pick(r, &Duty::ALL),
        },
        _ => Command::SendSettlers { go: on },
    }
}

/// Plays `days` of random orders in two copies, one of which gets them by post.
fn play(mut here: County, seed: u64, days: u32) -> u32 {
    let mut there = here.clone();
    let mut r = Rng::new(seed);
    let mut obeyed = 0;
    for day in 0..days {
        let mut orders = Vec::new();
        // Tried out first, one after the other, as a host would.
        let mut trial = here.clone();
        for _ in 0..12 {
            let o = anything(&mut r, &trial);
            let before = trial.clone();
            match trial.obey(&o) {
                Ok(_) => obeyed += 1,
                Err(why) => assert!(
                    trial == before,
                    "{o:?} was refused ({why:?}) and did something"
                ),
            }
            orders.push(o);
        }
        let posted: Vec<Order> = orders.iter().map(sent).collect();
        assert_eq!(posted, orders);
        assert_eq!(here.live(&orders), there.live(&posted), "day {day}");
        assert_eq!(here.state_hash(), there.state_hash(), "day {day}");
        assert!(here == there, "day {day}: the hash missed something");
    }
    obeyed
}

/// Three tests, so that they run side by side.
#[test]
fn two_copies_of_a_few_towns_stay_the_same() {
    for seed in 0..3 {
        assert!(play(two(), seed, 60) > 30);
    }
}

#[test]
fn two_copies_of_a_kingdom_stay_the_same() {
    for seed in 0..3 {
        assert!(play(kingdom(), seed, 30) > 30);
    }
}

#[test]
fn two_copies_of_a_realm_with_regions_stay_the_same() {
    for seed in 0..2 {
        assert!(play(regions(), seed, 20) > 30);
    }
}

#[test]
fn a_copy_that_misses_an_order_is_found_out() {
    let mut here = two();
    let mut there = here.clone();
    here.live(&[Order::Send {
        from: 0,
        to: 1,
        good: Good::Wood,
        amount: 1,
    }]);
    there.live(&[]);
    assert_ne!(here.state_hash(), there.state_hash());
}

#[test]
fn nobody_orders_a_neighbour_about() {
    let mut c = two();
    let before = c.clone();
    for town in [2, NOWHERE] {
        for order in [
            Order::Town {
                town,
                command: Command::SetBuildsFarms { on: true },
            },
            Order::Ask {
                town,
                good: Good::Wood,
                amount: 5,
            },
            Order::PlaceSettlers { town, found: false },
            Order::SetShare {
                town,
                share: Share::Heavy,
            },
        ] {
            assert_eq!(c.obey(&order), Err(Refusal::NotYours), "{order:?}");
        }
    }
    assert_eq!(c, before);
}

#[test]
fn what_jobs_pay_is_the_same_in_all_towns_but_the_neighbours() {
    let mut c = two();
    let job = Job::Farmer;
    let was = c.towns[2].salary(job);
    let command = Command::SetSalary { job, pay: was + 50 };
    assert_eq!(c.obey(&Order::Town { town: 1, command }), Ok(None));
    let pay = |k: usize| c.towns[k].salary(job);
    assert_eq!([pay(0), pay(1), pay(2)], [was + 50, was + 50, was]);
}

#[test]
fn a_new_village_comes_with_its_land_and_waters() {
    let mut c = two();
    for (g, n) in embarking_goods() {
        c.towns[0].add_stock(g, n);
    }
    let water = Water {
        id: super::super::fishing::WaterId(3),
        metres: 400,
    };
    let order = Order::Found {
        from: 0,
        past: None,
        road_m: 900,
        land: Land {
            waters: vec![water],
            lanes: vec![(0, 2_000)],
            ..land()
        },
    };
    assert_eq!(c.obey(&sent(&order)), Ok(Some(3)));
    assert_eq!(c.towns[3].population(), FIRST_PEOPLE);
    assert_eq!(c.towns[3].fishing_waters(), [water]);
    assert!(c.lane(0, 3).is_some() && c.road(0, 3).is_some());
}

#[test]
fn land_that_cannot_be_is_refused() {
    let mut c = two();
    c.towns[0].add_stock(Good::Grain, 1_000);
    let twice = plots().chain(plots()).collect();
    let mut lost: Vec<Plot> = plots().collect();
    lost[0].within = Some(PlotId(12_345));
    let bad = [
        Land {
            plots: Vec::new(),
            ..land()
        },
        Land {
            plots: twice,
            ..land()
        },
        Land {
            plots: lost,
            ..land()
        },
        Land {
            lanes: vec![(NOWHERE, 100)],
            ..land()
        },
    ];
    let found = |land: Land, road_m| Order::Found {
        from: 0,
        past: None,
        road_m,
        land,
    };
    let before = c.clone();
    for land in bad {
        assert_eq!(c.obey(&found(land, 900)), Err(Refusal::BadLand));
    }
    assert_eq!(c.obey(&found(land(), u32::MAX)), Err(Refusal::BadLand));
    assert_eq!(c, before);
    assert_eq!(c.obey(&found(land(), 900)), Ok(Some(3)));
}

#[test]
fn settlers_by_sea_go_ashore_by_order() {
    let mut c = towns(1);
    dock(&mut c.towns[0]);
    c.towns[0].add_people(FIRST_PEOPLE * 3);
    for (g, n) in embarking_goods() {
        c.towns[0].add_stock(g, n);
    }
    let ashore = Order::Land {
        from: 0,
        land: Land {
            plots: plots()
                .map(|p| Plot {
                    ground: if p.id == PlotId(0) {
                        Ground::Shore
                    } else {
                        p.ground
                    },
                    ..p
                })
                .collect(),
            ..land()
        },
    };
    let go = Order::Embark {
        from: 0,
        seed: 5,
        metres: 3_000,
    };
    let (_, refused) = c.live(&[ashore.clone(), go]);
    assert_eq!(
        refused,
        [(0, Refusal::NothingToDo)],
        "nobody has sailed yet"
    );
    while c.lands().is_none() {
        c.step();
    }
    assert_eq!(c.obey(&ashore), Ok(Some(1)));
    assert_eq!(c.towns[1].population(), FIRST_PEOPLE);
    assert!(c.lane(0, 1).is_some());
}

#[test]
fn a_share_from_afar_is_never_more_than_all() {
    let text = r#"{"Town":{"town":0,"command":{"SetTax":{"class":"Peasant","rate":60000}}}}"#;
    let order: Order = serde_json::from_str(text).expect("can be read");
    let rate = Permille::ONE;
    let class = Class::Peasant;
    assert_eq!(
        order,
        Order::Town {
            town: 0,
            command: Command::SetTax { class, rate }
        }
    );
}
