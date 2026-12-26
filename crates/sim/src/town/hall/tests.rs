use super::super::county::County;
use super::super::{Education, Ground, Group, Kind, Plot, Resource, Resources, Soil, Stock};
use super::*;

/// Forty plots along a street and sixteen fields, thinly wooded.
pub(in crate::town) fn plots() -> impl Iterator<Item = Plot> {
    (0..56).map(|i: u32| Plot {
        id: PlotId(i),
        ground: if i < 40 {
            Ground::Village
        } else {
            Ground::Field
        },
        at: (i32::try_from(i).expect("small") * 30, 0),
        trees: Permille::new(600),
        within: None,
        spare_m2: 0,
    })
}

pub(in crate::town) fn land() -> Resources {
    let all = [Resource::Hunt, Resource::Fruit, Resource::Stone];
    all.into_iter().fold(Resources::default(), Resources::and)
}

/// A village of eight with a finished hall, on its first day.
fn with_hall(seed: u64) -> Town {
    let mut w = Town::found(seed, plots()).with_resources(land());
    let plot = w.plot(PlotId(9)).expect("there").0;
    let kind = BuildingKind::GuildHall;
    let (b, work) = (w.spawn(), kind.labour());
    w.buildings.insert(b, Building { kind, plot, work });
    assert!(w.step(&[]).contains(&Event::CameForward));
    w
}

pub(in crate::town) fn order(w: &mut Town, c: Command) {
    w.apply(&c).expect("allowed");
}

/// Kept by somebody with these traits, who has these pages.
pub(in crate::town) fn kept(seed: u64, traits: [Trait; 2], pages: &[Duty]) -> Town {
    let mut w = with_hall(seed);
    let name = w.hall().expect("a hall").candidates()[0].name;
    order(&mut w, Command::Appoint { name });
    let h = w.hall_mut().expect("a hall");
    h.keeper.as_mut().expect("a keeper").traits = traits;
    for duty in pages {
        order(
            &mut w,
            Command::HandOver {
                duty: *duty,
                on: true,
            },
        );
    }
    w
}

fn days(w: &mut Town, n: u32) -> Vec<Event> {
    (0..n).flat_map(|_| w.step(&[])).collect()
}

#[test]
fn a_village_has_one_hall_and_three_come_forward() {
    let mut w = Town::found(3, plots());
    let build = |plot| Command::Build {
        plot: PlotId(plot),
        kind: BuildingKind::GuildHall,
    };
    assert_eq!(
        w.apply(&Command::Appoint { name: 0 }),
        Err(CommandError::NoHall)
    );
    order(&mut w, build(5));
    assert_eq!(
        w.apply(&build(6)),
        Err(CommandError::OnlyOne(BuildingKind::GuildHall))
    );
    let events = days(&mut w, 60);
    assert_eq!(
        events.iter().filter(|e| **e == Event::CameForward).count(),
        1
    );
    let h = w.hall().expect("finished");
    let all = h.candidates();
    assert_eq!((all.len(), h.keeper(), h.title()), (CANDIDATES, None, None));
    for (k, p) in all.iter().enumerate() {
        assert!(p.name < NAMES && p.traits[0] != p.traits[1]);
        for q in &all[..k] {
            assert!(p.name != q.name && p.traits[0] != q.traits[0], "{all:?}");
        }
    }
}

#[test]
fn others_come_forward_in_time_and_after_a_dismissal() {
    let mut w = with_hall(4);
    let first = w.hall().expect("a hall").candidates().to_vec();
    days(&mut w, 31);
    let now = w.hall().expect("a hall").candidates().to_vec();
    assert_ne!(first, now);
    let name = (0..NAMES).find(|n| now.iter().all(|p| p.name != *n));
    let nobody = Command::Appoint {
        name: name.expect("some"),
    };
    assert_eq!(w.apply(&nobody), Err(CommandError::NotStanding));
    let hand = Command::HandOver {
        duty: Duty::Work,
        on: true,
    };
    assert_eq!(w.apply(&hand), Err(CommandError::NoKeeper));

    order(&mut w, Command::Appoint { name: now[1].name });
    assert_eq!(w.keeper(), Some(&now[1]));
    order(&mut w, hand);
    order(&mut w, Command::Dismiss);
    let h = w.hall().expect("a hall");
    assert!(h.keeper().is_none() && !h.keeps(Duty::Work));
    assert!(h.candidates().iter().all(|p| p.name != now[1].name));
    assert_eq!(h.candidates().len(), CANDIDATES);
}

#[test]
fn a_keeper_without_a_page_does_nothing() {
    let mut a = kept(5, [Trait::Restless, Trait::Trader], &[]);
    let mut b = a.clone();
    b.halls.iter_mut().for_each(|(_, h)| h.vacate());
    for _ in 0..25 {
        assert_eq!(a.step(&[]), b.step(&[]));
    }
    assert_eq!((a.stock(), a.treasury()), (b.stock(), b.treasury()));
    assert_eq!(a.buildings, b.buildings);
}

#[test]
fn what_is_meant_is_said_first_and_can_be_struck_out() {
    let mut w = kept(6, [Trait::Devout, Trait::Restless], &[Duty::Building]);
    days(&mut w, 1);
    let plan = *w
        .hall()
        .and_then(|h| h.plan(Duty::Building))
        .expect("a plan");
    let Order::Build { plot, kind } = plan.order else {
        panic!("{plan:?}")
    };
    assert!(w.building_on(plot).is_none(), "not yet");
    let mut spared = w.clone();
    let events = days(&mut w, u32::try_from(NOTICE_DAYS).expect("few"));
    let Plan {
        order: what, why, ..
    } = plan;
    assert!(events.contains(&Event::Kept { order: what, why }));
    assert_eq!(w.building_on(plot).map(|(_, b)| b.kind), Some(kind));

    order(
        &mut spared,
        Command::Strike {
            duty: Duty::Building,
        },
    );
    let again = Command::Strike {
        duty: Duty::Building,
    };
    assert_eq!(spared.apply(&again), Err(CommandError::NothingPlanned));
    let built = |w: &Town| w.buildings.iter().filter(|(_, b)| b.kind == kind).count();
    let had = built(&spared);
    days(&mut spared, u32::try_from(LET_BE_DAYS).expect("few") - 1);
    assert_eq!(built(&spared), had, "it is left alone");
}

#[test]
fn the_players_hand_wins() {
    let mut w = kept(
        7,
        [Trait::Thrifty, Trait::Mason],
        &[Duty::Work, Duty::People],
    );
    days(&mut w, 40);
    let class = Class::Peasant;
    assert_eq!(w.tax(class), Permille::new(100), "a thrifty tax");
    let rate = Permille::new(10);
    order(&mut w, Command::SetTax { class, rate });
    order(
        &mut w,
        Command::SetPosts {
            job: Job::Farmer,
            count: 1,
        },
    );
    for _ in 1..LET_BE_DAYS {
        days(&mut w, 1);
        assert_eq!((w.tax(class), w.posts(Job::Farmer)), (rate, 1));
    }
    days(&mut w, 30);
    assert_ne!(w.tax(class), rate, "it is the keeper's again");
    // Taken back, it stays as it is.
    order(
        &mut w,
        Command::HandOver {
            duty: Duty::People,
            on: false,
        },
    );
    order(&mut w, Command::SetTax { class, rate });
    days(&mut w, 200);
    assert_eq!(w.tax(class), rate);
}

#[test]
fn a_hall_that_is_used_becomes_a_town_hall_with_a_mayor() {
    let mut w = kept(8, [Trait::Thrifty, Trait::Mason], &Duty::ALL[..3]);
    let title = |w: &Town| w.hall().and_then(Hall::title);
    assert_eq!(title(&w), Some(Title::Steward));
    let events = days(&mut w, ROOM_DAYS);
    let grew = |e: &&Event| matches!(e, Event::HallGrew { .. });
    assert_eq!(events.iter().filter(grew).count(), 3);
    let h = w.hall().expect("a hall");
    assert_eq!((h.grown(), h.is_town_hall()), (Permille::new(750), false));

    order(
        &mut w,
        Command::HandOver {
            duty: Duty::Merchants,
            on: true,
        },
    );
    assert_eq!(
        title(&w),
        Some(Title::Steward),
        "there is no room for it yet"
    );
    let events = days(&mut w, ROOM_DAYS + 5);
    assert_eq!(
        events.iter().filter(|e| **e == Event::BecameMayor).count(),
        1
    );
    assert_eq!(title(&w), Some(Title::Mayor));

    // The rooms stay, and the title goes by what is kept.
    order(
        &mut w,
        Command::HandOver {
            duty: Duty::People,
            on: false,
        },
    );
    assert_eq!(title(&w), Some(Title::Steward));
    assert!(w.hall().expect("a hall").is_town_hall());
    order(&mut w, Command::Demolish { plot: PlotId(9) });
    assert!(w.hall().is_none() && w.keeper().is_none());
    days(&mut w, 5);
}

/// Left to any pair of traits from the first day, a village lives and grows, on good land and on
/// poor.
#[test]
fn a_village_left_to_a_mayor_gets_on() {
    let with = |a: Trait| {
        for b in Trait::ALL.into_iter().filter(|b| *b > a) {
            for resources in [
                land(),
                Resources::default(),
                Resources::default().on(Soil::Poor),
            ] {
                let mut w = kept(1, [a, b], &Duty::ALL).with_resources(resources);
                let events = days(&mut w, 500);
                let left = events.iter().filter(|e| **e == Event::Left).count();
                let people = w.population();
                assert!(
                    people >= 30 && left <= 3,
                    "{a:?} {b:?} {resources:?}: {people} people, {left} left"
                );
                assert!(events.iter().all(|e| !matches!(e, Event::Refused { .. })));
            }
        }
    };
    std::thread::scope(|s| {
        for a in Trait::ALL {
            s.spawn(move || with(a));
        }
    });
}

/// With only some pages handed over and nobody at the others, nothing goes wrong.
#[test]
fn a_keeper_of_one_page_does_no_harm() {
    for duty in Duty::ALL {
        for a in Trait::ALL {
            let other = if a == Trait::Thrifty {
                Trait::Mason
            } else {
                Trait::Thrifty
            };
            let left_alone = |w: &mut Town| {
                days(w, 200);
                w.population()
            };
            let alone = left_alone(&mut kept(1, [a, other], &[]));
            let with = left_alone(&mut kept(1, [a, other], &[duty]));
            assert!(with + 2 >= alone, "{duty:?} {a:?}: {with} for {alone}");
        }
    }
}

/// When each kind of building first went up, for somebody with these traits.
fn first_built(traits: [Trait; 2], kind: BuildingKind) -> Option<u32> {
    let mut w = kept(1, traits, &Duty::ALL);
    (0..400).find(|_| {
        w.step(&[]);
        w.buildings.iter().any(|(_, b)| b.kind == kind)
    })
}

#[test]
fn traits_decide_what_goes_up_first() {
    use BuildingKind as B;
    let sooner = |kind, a: [Trait; 2], b: [Trait; 2]| {
        let (x, y) = (first_built(a, kind), first_built(b, kind));
        assert!(
            x.is_some() && y.is_none_or(|y| x < Some(y)),
            "{kind:?}: {x:?} {y:?}"
        );
    };
    let plain = [Trait::Thrifty, Trait::Woods];
    sooner(B::Church, [Trait::Devout, Trait::Woods], plain);
    sooner(B::TradingPost, [Trait::Trader, Trait::Woods], plain);
    sooner(B::Quarry, [Trait::Mason, Trait::Woods], plain);
    let people = |traits| {
        let mut w = kept(1, traits, &Duty::ALL);
        days(&mut w, 200);
        w.beds()
    };
    assert!(people([Trait::Restless, Trait::Woods]) > people(plain));
}

#[test]
fn a_keeper_feeds_the_other_village() {
    let mut first = kept(9, [Trait::Thrifty, Trait::Trader], &[Duty::Merchants]);
    first.add_stock(Good::Grain, 5_000);
    let plot = first.plot(PlotId(8)).expect("there").0;
    let kind = BuildingKind::TradingPost;
    let (b, work) = (first.spawn(), kind.labour());
    first.buildings.insert(b, Building { kind, plot, work });
    let mut c = County::new(first);
    let mut poor = Town::with(2, plots(), 0, Stock::default());
    let hand = Kind {
        education: Education::None,
        job: Some(Job::Builder),
        ..Kind::default()
    };
    let e = poor.spawn();
    poor.groups
        .insert(e, Group::new(hand, 8, Permille::new(700)));
    c.towns.push(poor);
    c.join(0, 1, 400);
    let mut sent = 0;
    for _ in 0..20 {
        for (k, e) in c.step().events {
            if let Event::Kept {
                order: Order::Keep { to, .. },
                ..
            } = e
            {
                assert_eq!((k, to), (0, 1));
            }
        }
        sent = sent.max(c.shipments().iter().map(|s| s.amount).sum());
    }
    assert!(sent > 0);
}

#[test]
fn the_same_village_is_kept_the_same_way() {
    let run = || {
        let mut w = kept(11, [Trait::OpenHanded, Trait::Restless], &Duty::ALL);
        let all = days(&mut w, 300);
        (w.state_hash(), all)
    };
    assert_eq!(run(), run());
    let w = kept(11, [Trait::OpenHanded, Trait::Restless], &Duty::ALL);
    let mut other = w.clone();
    order(
        &mut other,
        Command::HandOver {
            duty: Duty::Work,
            on: false,
        },
    );
    assert_ne!(w.state_hash(), other.state_hash());
}

/// How a village fares under an aim, over all pairs of traits.
fn fares(aim: Option<Aim>) -> [u64; 4] {
    let one = |a: Trait, b: Trait| {
        let mut w = kept(1, [a, b], &Duty::ALL);
        order(&mut w, Command::Guide { aim });
        let events = days(&mut w, 400);
        let left = events.iter().filter(|e| **e == Event::Left).count();
        let people = w.population();
        assert!(
            left <= 3 && people >= 30,
            "{aim:?} {a:?} {b:?}: {people} people, {left} left"
        );
        let worth = |g: Good| u64::from(w.flow(g).0);
        let made = Good::ALL.into_iter().map(worth).sum();
        let happy = u64::from(w.happiness().get());
        [w.population().into(), made, w.treasury().into(), happy]
    };
    let mut all = [0; 4];
    for a in Trait::ALL {
        for b in Trait::ALL.into_iter().filter(|b| *b > a) {
            for (sum, n) in all.iter_mut().zip(one(a, b)) {
                *sum += n;
            }
        }
    }
    all
}

#[test]
fn an_aim_takes_hold_at_once_and_outlives_the_keeper() {
    let aim = Some(Aim::Money);
    let mut w = with_hall(5);
    assert_eq!(
        w.apply(&Command::Guide { aim }),
        Err(CommandError::NoKeeper)
    );
    w = kept(5, [Trait::OpenHanded, Trait::Woods], &[Duty::People]);
    days(&mut w, 1);
    let plan = |w: &Town| w.hall().and_then(|h| h.plan(Duty::People)).copied();
    let before = plan(&w).expect("a plan");
    order(&mut w, Command::Guide { aim });
    days(&mut w, 1);
    let after = plan(&w).expect("another plan");
    assert_eq!(after.why, Why::Asked(Aim::Money));
    assert_ne!(before.order, after.order);
    order(&mut w, Command::Dismiss);
    assert_eq!(w.hall().and_then(Hall::aim), aim);
}

#[test]
fn a_keeper_works_towards_what_the_player_asks_for() {
    let (plain, asked) = std::thread::scope(|s| {
        let plain = s.spawn(|| fares(None));
        let asked = Aim::ALL.map(|aim| s.spawn(move || fares(Some(aim))));
        let asked = asked.map(|t| t.join().expect("fares"));
        (plain.join().expect("fares"), asked)
    });
    for (k, aim) in Aim::ALL.into_iter().enumerate() {
        assert!(asked[k][k] > plain[k], "{aim:?}: {:?} {plain:?}", asked[k]);
    }
}

#[test]
fn a_keeper_of_three_years_leaves_a_pupil_and_the_line_goes_on() {
    let first = [Trait::Devout, Trait::Woods];
    let mut w = kept(4, first, &[Duty::People]);
    for good in [Good::Grain, Good::Wood] {
        w.add_stock(good, 20_000);
    }
    let line = |w: &Town| w.hall().expect("a hall").line();
    let pupil = |w: &Town| w.hall().expect("a hall").pupil();
    let mut early = w.clone();
    days(&mut early, 100);
    order(&mut early, Command::Dismiss);
    assert_eq!(pupil(&early), None, "it takes longer than that");

    for n in 1..=3 {
        assert_eq!(line(&w), n);
        let was = *w.keeper().expect("a keeper");
        let duty = Duty::People;
        order(&mut w, Command::HandOver { duty, on: true });
        days(&mut w, u32::try_from(TAUGHT_DAYS).expect("few"));
        order(&mut w, Command::Dismiss);
        assert_eq!(line(&w), 0);
        let name = pupil(&w).expect("a pupil");
        let all = w.hall().expect("a hall").candidates();
        let who = *all.iter().find(|p| p.name == name).expect("stands");
        assert!(who.is(was.traits[0]) && who.traits[0] != who.traits[1]);
        order(&mut w, Command::Appoint { name });
    }
    order(&mut w, Command::Dismiss);
    let name = w.hall().expect("a hall").candidates()[0].name;
    order(&mut w, Command::Appoint { name });
    assert_eq!((line(&w), pupil(&w)), (1, None));
}
