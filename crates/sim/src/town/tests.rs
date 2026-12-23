use super::*;

/// Ten village plots (0 to 9) and four fields (10 to 13).
fn village() -> Town {
    let plots = (0..14).map(|i| {
        let ground = if i < 10 {
            Ground::Village
        } else {
            Ground::Field
        };
        (PlotId(i), ground)
    });
    Town::found(7, plots)
}

fn order(w: &mut Town, c: Command) {
    w.apply(&c).expect("allowed");
}

fn build(w: &mut Town, plot: u32, kind: BuildingKind) {
    order(
        w,
        Command::Build {
            plot: PlotId(plot),
            kind,
        },
    );
}

fn set(w: &mut Town, job: Job, count: u32) {
    order(w, Command::SetWorkers { job, count });
}

fn days(w: &mut Town, n: u32) -> Vec<Event> {
    (0..n).flat_map(|_| w.step(&[])).collect()
}

/// Puts up a farm, a hut and a huntsman's house and staffs them for `FIRST_PEOPLE`.
fn settled() -> Town {
    let mut w = village();
    build(&mut w, 10, BuildingKind::Farm);
    build(&mut w, 2, BuildingKind::WoodcuttersHut);
    build(&mut w, 3, BuildingKind::HuntsmansHouse);
    set(&mut w, Job::Builder, 8);
    days(&mut w, 7);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Farmer, 3);
    set(&mut w, Job::Woodcutter, 2);
    set(&mut w, Job::Hunter, 2);
    w
}

#[test]
fn a_village_starts_housed_and_idle() {
    let w = village();
    assert_eq!((w.population(), w.idle(), w.beds()), (8, 8, 8));
    assert_eq!(w.homes.len(), 8);
    assert_eq!(w.buildings.len(), 2);
}

#[test]
fn builders_finish_the_oldest_building_first() {
    let mut w = village();
    build(&mut w, 2, BuildingKind::WoodcuttersHut);
    build(&mut w, 3, BuildingKind::HuntsmansHouse);
    assert!(days(&mut w, 5).is_empty(), "nobody is building");
    set(&mut w, Job::Builder, 5);
    let done: Vec<BuildingKind> = days(&mut w, 7)
        .into_iter()
        .filter_map(|e| match e {
            Event::Finished { kind, .. } => Some(kind),
            _ => None,
        })
        .collect();
    // 32 days of work by five people: the first after four days, both after seven.
    assert_eq!(
        done,
        [BuildingKind::WoodcuttersHut, BuildingKind::HuntsmansHouse]
    );
}

#[test]
fn jobs_need_places_and_people() {
    let mut w = village();
    let farmers = |count| Command::SetWorkers {
        job: Job::Farmer,
        count,
    };
    let no = CommandError::NoPlaces {
        job: Job::Farmer,
        places: 0,
    };
    assert_eq!(w.apply(&farmers(1)), Err(no));
    build(&mut w, 10, BuildingKind::Farm);
    assert_eq!(w.apply(&farmers(1)), Err(no), "not before it is finished");
    set(&mut w, Job::Builder, 8);
    days(&mut w, 3);
    assert_eq!(w.apply(&farmers(1)), Err(CommandError::NobodyFree));
    set(&mut w, Job::Builder, 4);
    set(&mut w, Job::Farmer, 3);
    assert_eq!((w.workers(Job::Farmer), w.idle()), (3, 1));
    let before = w.clone();
    assert!(w.apply(&farmers(4)).is_err());
    assert_eq!(w, before, "a refused order changes nothing");
}

#[test]
fn buildings_go_on_free_plots_of_their_ground() {
    let mut w = village();
    let on = |plot, kind| Command::Build {
        plot: PlotId(plot),
        kind,
    };
    let taken = CommandError::PlotTaken(PlotId(0));
    assert_eq!(w.apply(&on(0, BuildingKind::Church)), Err(taken));
    let ground = CommandError::WrongGround(Ground::Field);
    assert_eq!(w.apply(&on(2, BuildingKind::Farm)), Err(ground));
    let ground = CommandError::WrongGround(Ground::Village);
    assert_eq!(w.apply(&on(10, BuildingKind::House)), Err(ground));
    let unknown = CommandError::UnknownPlot(PlotId(99));
    assert_eq!(w.apply(&on(99, BuildingKind::House)), Err(unknown));
}

#[test]
fn a_neglected_village_empties_one_by_one() {
    let mut w = village();
    let first = (1..200)
        .find(|_| w.step(&[]).contains(&Event::Left))
        .map(|_| w.tick);
    assert!(
        first.is_some_and(|d| d > 40),
        "there is time to act: {first:?}"
    );
    assert_eq!(w.population(), 7);
    days(&mut w, 60);
    assert_eq!(w.population(), 0);
    days(&mut w, 60);
    assert_eq!(w.population(), 0, "and nobody comes to an empty village");
}

#[test]
fn a_well_run_village_keeps_its_people_and_grows() {
    let mut w = settled();
    days(&mut w, 200);
    assert_eq!(w.population(), 8, "no beds, no newcomers");
    for good in Good::ALL {
        assert!(w.stock().get(good) > 0, "{good:?} ran out");
    }
    build(&mut w, 4, BuildingKind::House);
    set(&mut w, Job::Builder, 1);
    let events = days(&mut w, 60);
    assert!(events.contains(&Event::Arrived));
    assert_eq!(w.population(), 12);
    assert_eq!(w.homes.len(), 12);
}

#[test]
fn a_church_is_a_need_but_not_one_people_leave_over() {
    let mut w = settled();
    days(&mut w, 60);
    assert_eq!(w.need(Need::Church), Permille::ZERO);
    assert_eq!(w.population(), 8);
    let before = w.contentment();
    build(&mut w, 5, BuildingKind::Church);
    set(&mut w, Job::Builder, 1);
    days(&mut w, 120);
    assert_eq!(w.need(Need::Church), Permille::ONE);
    assert!(w.contentment() > before);
}

#[test]
fn what_is_short_is_shared_round() {
    let mut w = village();
    // Enough firewood for some of them, some of the time.
    build(&mut w, 2, BuildingKind::WoodcuttersHut);
    set(&mut w, Job::Builder, 8);
    days(&mut w, 2);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Woodcutter, 1);
    days(&mut w, 60);
    let met = w.peasants.iter().map(|(_, p)| p.need(Need::Firewood));
    let (lo, hi) = met.fold((Permille::ONE, Permille::ZERO), |(lo, hi), m| {
        (lo.min(m), hi.max(m))
    });
    assert!(hi.saturating_sub(lo) <= Permille::new(200), "{lo:?} {hi:?}");
}

#[test]
fn running_out_is_told_once_and_only_when_somebody_goes_without() {
    let ran_out = |events: &[Event], good| {
        let is = |e: &&Event| **e == Event::RanOut { good };
        events.iter().filter(is).count()
    };
    let mut w = village();
    let events = days(&mut w, 20);
    assert_eq!(w.stock(), Stock::default(), "used to the last bit");
    assert_eq!(ran_out(&events, Good::Meat), 0, "but everybody had some");
    assert_eq!(ran_out(&days(&mut w, 20), Good::Meat), 1);

    // Twelve people and just enough made for twelve.
    let mut w = settled();
    build(&mut w, 4, BuildingKind::House);
    set(&mut w, Job::Builder, 1);
    days(&mut w, 60);
    assert_eq!((w.population(), w.flow(Good::Meat)), (12, (12, 12)));
    assert_eq!(ran_out(&days(&mut w, 200), Good::Meat), 0);
}

#[test]
fn taking_down_a_workplace_or_a_home_turns_people_out() {
    let mut w = settled();
    order(&mut w, Command::Demolish { plot: PlotId(10) });
    assert_eq!((w.workers(Job::Farmer), w.idle()), (0, 4));
    order(&mut w, Command::Demolish { plot: PlotId(0) });
    assert_eq!(w.homes.len(), 4);
    days(&mut w, 30);
    assert!(w.need(Need::Home) < Permille::new(700));
    let nothing = CommandError::NothingThere(PlotId(10));
    let again = Command::Demolish { plot: PlotId(10) };
    assert_eq!(w.apply(&again), Err(nothing));
}

#[test]
fn same_orders_same_village() {
    let play = || {
        let mut w = settled();
        build(&mut w, 4, BuildingKind::House);
        set(&mut w, Job::Builder, 1);
        let events = days(&mut w, 100);
        (w, events)
    };
    let (a, b) = (play(), play());
    assert_eq!(a, b);
    assert_eq!(a.0.state_hash(), b.0.state_hash());
    assert_ne!(a.0.state_hash(), village().state_hash());
}

#[test]
fn need_weights_add_up() {
    assert_eq!(Need::ALL.iter().map(|n| n.weight()).sum::<u32>(), 10);
    let content = Peasant::new(Permille::ONE).contentment();
    assert_eq!(content, Permille::ONE);
}
