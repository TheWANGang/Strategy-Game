use super::super::hall::tests::{kept, land, plots};
use super::super::hall::{Duty, Trait};
use super::super::{BuildingKind, Command, Event, Job, Need, Stock};
use super::*;
use crate::ecs::Permille;

const WINTER: u64 = 3 * SEASON_DAYS;

/// A village with all it can need, in which nobody gathers for themselves.
fn at_work() -> Town {
    let mut w = Town::with(1, plots(), 8, Stock::new(4000, 4000, 0));
    let count = 8;
    let job = Job::Builder;
    assert_eq!(w.apply(&Command::SetPosts { job, count }), Ok(()));
    w.step(&[]);
    assert_eq!(w.idle(), 0);
    w
}

#[test]
fn a_year_has_four_seasons_and_begins_in_spring() {
    let first = Season::ALL.map(|s| s as u64 * SEASON_DAYS);
    assert_eq!(first.map(Season::of), Season::ALL);
    assert_eq!(first.map(|d| Season::of(d + SEASON_DAYS - 1)), Season::ALL);
    assert_eq!(Season::of(YEAR_DAYS), Season::Spring);
}

#[test]
fn a_year_has_as_much_as_if_there_were_no_seasons() {
    assert_eq!(FIRES.iter().sum::<u32>(), 4 * 2, "in halves");
    assert_eq!(GROWS.iter().sum::<u32>(), 4 * 1000);
    let w = at_work();
    let days = u32::try_from(YEAR_DAYS).expect("short");
    assert_eq!(w.wood_ahead(3, days), 3 * days);
}

#[test]
fn homes_burn_twice_the_wood_in_winter() {
    let burnt = |day| {
        let mut w = at_work();
        w.tick = day;
        let before = w.stock().get(Good::Wood);
        w.step(&[]);
        assert!(w.need(Need::Warmth) >= Permille::new(700));
        before - w.stock().get(Good::Wood)
    };
    // Eight people in two homes.
    let all = Season::ALL.map(|s| burnt(s as u64 * SEASON_DAYS));
    assert_eq!(all, [2, 1, 1, 4]);
}

#[test]
fn with_half_the_wood_a_winters_day_takes_half_the_homes_are_warm() {
    let mut w = at_work();
    w.tick = WINTER;
    let all = w.stock().get(Good::Wood);
    w.take_stock(Good::Wood, all - 2);
    let shopping = w.shop(&w.stock());
    assert_eq!((shopping.wood, shopping.wood_wanted), (2, 4));
    assert!(
        shopping
            .baskets
            .iter()
            .all(|b| b.warm == Permille::new(500))
    );
}

#[test]
fn a_fire_costs_more_in_winter_and_pay_rises_before_it_comes() {
    let mut w = at_work();
    w.tick = WINTER - 1;
    let autumn = w.living();
    assert!(!w.is_auto_pay(Job::Farmer) || w.season() == Season::Autumn);
    w.set_fair_salaries();
    w.tick = WINTER;
    let winter = w.living();
    assert!(winter[0] > autumn[0]);
    assert!(w.salary(Job::Farmer) >= winter[0]);
}

#[test]
fn fields_give_most_in_autumn_and_orchards_as_much_wood_as_ever() {
    let mut w = Town::with(1, plots(), 8, Stock::new(4000, 4000, 0));
    w = w.with_resources(land());
    for kind in [BuildingKind::Farm, BuildingKind::Orchard] {
        w.apply(&Command::Build {
            plot: w.best_plot(kind).expect("room"),
            kind,
        })
        .expect("allowed");
    }
    for (_, b) in w.buildings.iter_mut() {
        b.work = b.kind.labour();
    }
    w.set_posts(Job::Builder, 0);
    w.set_posts(Job::Farmer, 4);
    w.set_posts(Job::TreeKeeper, 4);
    w.step(&[]);
    assert_eq!((w.workers(Job::Farmer), w.workers(Job::TreeKeeper)), (4, 4));
    let mut makes = |s: Season| {
        w.tick = s as u64 * SEASON_DAYS;
        let wood = w.flow(Good::Wood).0;
        (w.makes(Job::Farmer), w.makes(Job::TreeKeeper), wood)
    };
    let all = Season::ALL.map(&mut makes);
    assert_eq!(all, [(18, 12, 4), (18, 12, 4), (27, 18, 4), (9, 6, 4)]);
}

#[test]
fn what_is_in_store_is_measured_against_the_seasons_to_come() {
    let mut w = at_work();
    // In the last week of autumn 40 wood would do for 40 days, if winter did not come.
    w.tick = WINTER - 6;
    let all = w.stock().get(Good::Wood);
    w.take_stock(Good::Wood, all - 40);
    assert_eq!(w.flow(Good::Wood), (0, 1));
    assert_eq!(w.lasts(&[Good::Wood], 100), Some(6 + 8));
    assert_eq!(w.lasts(&[Good::Wood], 14), None, "that long it does");
    // Six days of 1, twelve of 4 and two of 2.
    assert_eq!(w.flow_ahead(Good::Wood, 20), (0, 58u32.div_ceil(20)));
}

#[test]
fn a_town_left_to_its_keeper_comes_through_the_winters() {
    for seed in 1..=4 {
        let mut w = kept(seed, [Trait::Devout, Trait::Mason], &Duty::ALL);
        while w.tick < 4 * YEAR_DAYS {
            let events = w.step(&[]);
            assert!(!events.contains(&Event::Left), "{seed}: day {}", w.tick);
            assert!(
                w.need(Need::Warmth) > Permille::new(700)
                    && w.need(Need::Food) > Permille::new(700),
                "{seed}: day {}, {:?}",
                w.tick,
                w.stock()
            );
        }
    }
}
