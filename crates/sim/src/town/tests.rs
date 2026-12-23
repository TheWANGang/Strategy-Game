use super::*;

/// Ten village plots (0 to 9) and four fields (10 to 13), 200 m apart in deep forest. Plot 2 is by
/// water.
fn village() -> Town {
    let plots = (0..14).map(|i| {
        let ground = if i < 10 {
            Ground::Village
        } else {
            Ground::Field
        };
        Plot {
            id: PlotId(i),
            ground,
            at: (i32::try_from(i).expect("small") * 200, 0),
            trees: Permille::ONE,
            by_water: i == 2,
        }
    });
    Town::found(7, plots).with_resources(hunt())
}

fn hunt() -> Resources {
    Resources::default().and(Resource::Hunt)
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

/// Puts up a farm, a hut and a huntsman's cabin and staffs them with the first eight: enough
/// grain and wood for ten.
fn settled() -> Town {
    let mut w = village();
    build(&mut w, 10, BuildingKind::Farm);
    build(&mut w, 2, BuildingKind::WoodcuttersHut);
    build(&mut w, 3, BuildingKind::HuntsmansCabin);
    set(&mut w, Job::Builder, 8);
    days(&mut w, 7);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Farmer, 4);
    set(&mut w, Job::Woodcutter, 2);
    w
}

#[test]
fn a_village_starts_housed_and_idle() {
    let w = village();
    assert_eq!((w.population(), w.idle(), w.beds()), (8, 8, 8));
    assert_eq!(w.groups.len(), 1, "all alike");
    assert_eq!(w.buildings.len(), 2);
}

#[test]
fn builders_finish_what_is_quickest_first() {
    let mut w = village();
    build(&mut w, 5, BuildingKind::Church);
    build(&mut w, 2, BuildingKind::WoodcuttersHut);
    build(&mut w, 3, BuildingKind::HuntsmansCabin);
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
        [BuildingKind::WoodcuttersHut, BuildingKind::HuntsmansCabin]
    );
}

#[test]
fn jobs_need_places_and_people() {
    let mut w = village();
    order(&mut w, Command::SetBuildsFarms { on: false });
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
    set(&mut w, Job::Builder, 2);
    set(&mut w, Job::Farmer, 4);
    assert_eq!((w.workers(Job::Farmer), w.idle()), (4, 2));
    let before = w.clone();
    assert!(w.apply(&farmers(5)).is_err());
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
fn people_with_nothing_to_do_look_after_themselves() {
    let mut w = village();
    let events = days(&mut w, 1000);
    assert!(!events.contains(&Event::Left));
    assert_eq!(w.population(), 8);
    assert_eq!(
        w.need(Need::Variety),
        Permille::ZERO,
        "but no more than that"
    );
    assert_eq!(w.stock().get(Good::Grain), FIRST_STOCK.get(Good::Grain));
    // Builders with nothing to build are no worse off.
    set(&mut w, Job::Builder, 8);
    assert!(!days(&mut w, 1000).contains(&Event::Left));
}

#[test]
fn only_those_who_go_without_leave() {
    let mut w = village();
    set(&mut w, Job::Farmer, 4); // and nobody cuts wood
    let first = (1..400)
        .find(|_| w.step(&[]).contains(&Event::Left))
        .map(|_| w.tick);
    assert!(
        first.is_some_and(|d| d > 40),
        "there is time to act: {first:?}"
    );
    assert_eq!(w.population(), 7);
    days(&mut w, 200);
    assert_eq!(w.workers(Job::Farmer), 0);
    assert!(w.idle() >= 3, "those who gather stay");
}

/// Two hundred players who build and give out jobs at random, but put people out of work when
/// those run short of something they need: none of them loses anybody.
#[test]
fn no_opening_is_a_dead_end() {
    for seed in 1..=200u64 {
        let mut state = seed * 7919;
        let mut roll = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % 1000).expect("small") % n
        };
        let mut w = village();
        for day in 0..200 {
            if day % 25 == 0 {
                let kind = BuildingKind::ALL[roll(BuildingKind::ALL.len())];
                let free = (0..14).map(PlotId).find(|p| w.can_build(*p, kind).is_ok());
                if let Some(plot) = free {
                    order(&mut w, Command::Build { plot, kind });
                }
            }
            if day % 5 == 0 {
                let hungry = w.groups.iter().filter(|(_, g)| g.lacks(Permille::new(500)));
                let hungry: Vec<Job> = hungry.filter_map(|(_, g)| g.kind.job).collect();
                for job in &hungry {
                    set(&mut w, *job, 0);
                }
                if hungry.is_empty() {
                    let job = Job::ALL[roll(Job::ALL.len())];
                    let count = w.workers(job) + 1;
                    // Refused if there is no place, wood or anybody idle.
                    let _ = w.apply(&Command::SetWorkers { job, count });
                }
            }
            assert!(
                !w.step(&[]).contains(&Event::Left),
                "seed {seed}, day {day}"
            );
        }
    }
}

#[test]
fn a_well_run_village_keeps_its_people_and_grows() {
    let mut w = settled();
    days(&mut w, 200);
    assert_eq!(w.population(), 8, "no beds, no newcomers");
    assert!(w.stock().get(Good::Grain) > 0 && w.stock().get(Good::Wood) > 0);
    build(&mut w, 4, BuildingKind::House);
    set(&mut w, Job::Builder, 1);
    let events = days(&mut w, 60);
    assert!(!events.contains(&Event::Arrived), "life here is too plain");
    assert_eq!(w.population(), 8);
    build(&mut w, 5, BuildingKind::TradingPost);
    let events = days(&mut w, 150);
    assert!(events.contains(&Event::Arrived));
    assert_eq!(w.population(), 12);
}

#[test]
fn a_full_workplace_makes_its_output_and_fewer_hands_a_share() {
    let mut w = village();
    build(&mut w, 10, BuildingKind::Farm);
    build(&mut w, 2, BuildingKind::WoodcuttersHut);
    build(&mut w, 6, BuildingKind::HuntsmansCabin);
    set(&mut w, Job::Builder, 8);
    days(&mut w, 7);
    for (job, n, output) in [
        (Job::Farmer, 4, 15),
        (Job::Woodcutter, 2, 10),
        (Job::Hunter, 3, 20),
    ] {
        set(&mut w, Job::Builder, 0);
        set(&mut w, job, n);
        assert_eq!(w.makes(job), output, "{job:?}");
        set(&mut w, job, 1);
        assert_eq!(w.makes(job), output / n, "one does a share");
        set(&mut w, job, 0);
    }
}

#[test]
fn woodcutters_need_trees_and_go_where_most_are() {
    let mut w = village();
    let bare = w.plots.entities().nth(3).expect("a plot");
    w.plots.get_mut(bare).expect("a plot").trees = Permille::new(300);
    build(&mut w, 3, BuildingKind::WoodcuttersHut);
    build(&mut w, 4, BuildingKind::WoodcuttersHut);
    set(&mut w, Job::Builder, 8);
    days(&mut w, 4);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Woodcutter, 2);
    assert_eq!(w.makes(Job::Woodcutter), 10);
    set(&mut w, Job::Woodcutter, 4);
    assert_eq!(w.makes(Job::Woodcutter), 13);
}

#[test]
fn buildings_drive_off_game() {
    let mut w = village();
    let cabin = BuildingKind::HuntsmansCabin;
    assert_eq!(w.suits(PlotId(5), cabin), Permille::ONE);
    // Plot 4 comes to lie right next to it.
    let near = w.plots.entities().nth(4).expect("a plot");
    w.plots.get_mut(near).expect("a plot").at = (900, 0);
    assert_eq!(w.suits(PlotId(5), cabin), Permille::ONE, "it is empty");
    build(&mut w, 4, BuildingKind::House);
    assert_eq!(w.suits(PlotId(5), cabin), Permille::new(900));
    build(&mut w, 5, cabin);
    assert_eq!(w.suits(PlotId(5), cabin), Permille::new(900), "not itself");
}

#[test]
fn some_buildings_cost_wood() {
    let mut w = village();
    let before = w.stock().get(Good::Wood);
    build(&mut w, 2, BuildingKind::House);
    assert_eq!(w.stock().get(Good::Wood), before);
    build(&mut w, 3, BuildingKind::TradingPost);
    assert_eq!(w.stock().get(Good::Wood), before - 120);
    build(&mut w, 4, BuildingKind::Church);
    assert_eq!(w.stock().get(Good::Wood), before - 180);
    let another = Command::Build {
        plot: PlotId(5),
        kind: BuildingKind::TradingPost,
    };
    let was = w.clone();
    let short = CommandError::NotEnoughWood { needs: 120 };
    assert_eq!(w.apply(&another), Err(short));
    assert_eq!(w, was);
}

#[test]
fn farms_are_started_for_farmers_who_have_none() {
    let mut w = village();
    let wood = w.stock().get(Good::Wood);
    set(&mut w, Job::Farmer, 6);
    let farms = |w: &Town| {
        let all = w.buildings.iter();
        all.filter(|(_, b)| b.kind == BuildingKind::Farm).count()
    };
    assert_eq!((farms(&w), w.workers(Job::Farmer)), (2, 6));
    assert_eq!(w.stock().get(Good::Wood), wood - 20);
    assert!(w.building_on(PlotId(10)).is_some(), "the nearest field");
    assert_eq!(w.makes(Job::Farmer), 0, "not before it stands");
    assert!(!days(&mut w, 4).is_empty(), "they build it themselves");
    assert_eq!(w.places(Job::Farmer), Some(4));
    set(&mut w, Job::Farmer, 8);
    assert_eq!(farms(&w), 2, "there is room for these");
    // Four fields are all there are.
    set(&mut w, Job::Farmer, 0);
    build(&mut w, 12, BuildingKind::Farm);
    build(&mut w, 13, BuildingKind::Farm);
    w.add_people(20);
    let was = w.clone();
    let c = Command::SetWorkers {
        job: Job::Farmer,
        count: 17,
    };
    assert_eq!(w.apply(&c), Err(CommandError::NoFieldLeft));
    assert_eq!(w, was);
}

#[test]
fn a_priest_teaches_themself_before_the_church_serves_anybody() {
    let mut w = settled();
    build(&mut w, 5, BuildingKind::Church);
    set(&mut w, Job::Builder, 1);
    days(&mut w, 100);
    assert_eq!((w.seats(), w.need(Need::Community)), (0, Permille::ZERO));
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Farmer, 4);
    set(&mut w, Job::Priest, 2);
    // One at a time.
    days(&mut w, 19);
    assert_eq!((w.educated(), w.seats()), (0, 0));
    assert!(days(&mut w, 1).contains(&Event::Learnt));
    assert_eq!((w.educated(), w.seats()), (1, 25));
    days(&mut w, 20);
    assert_eq!((w.educated(), w.seats()), (2, 50));
    assert!(w.need(Need::Community) > Permille::ZERO);
    // Who can read is the one kept, and the one called back.
    set(&mut w, Job::Priest, 0);
    set(&mut w, Job::Priest, 1);
    assert_eq!(w.seats(), 25);
}

#[test]
fn a_church_teaches_a_tenth_of_the_content() {
    let mut w = settled();
    build(&mut w, 5, BuildingKind::Church);
    set(&mut w, Job::Builder, 1);
    days(&mut w, 100);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Farmer, 4);
    set(&mut w, Job::Priest, 2);
    days(&mut w, 40);
    w.add_people(32);
    let keep = |w: &mut Town, met, n| {
        for _ in 0..n {
            for (_, g) in w.groups.iter_mut() {
                for need in Need::ALL {
                    g.set_need(need, met);
                }
            }
            w.step(&[]);
        }
    };
    keep(&mut w, Permille::new(600), 60);
    assert_eq!(w.educated(), 2, "nobody is content enough");
    keep(&mut w, Permille::ONE, 100);
    assert_eq!((w.population(), w.educated()), (40, 4));
}

/// The plain things to do first, on land as wooded as it is round a village, are enough to
/// live on, even when a good part of the wood goes on a church. With a trading post they grow.
#[test]
fn a_plain_opening_is_forgiven_a_luxury() {
    for luxury in [
        None,
        Some(BuildingKind::Church),
        Some(BuildingKind::TradingPost),
    ] {
        let mut w = village();
        for (_, p) in w.plots.iter_mut() {
            p.trees = Permille::new(810);
        }
        if let Some(kind) = luxury {
            build(&mut w, 5, kind);
        }
        build(&mut w, 2, BuildingKind::WoodcuttersHut);
        set(&mut w, Job::Farmer, 4);
        set(&mut w, Job::Builder, 3);
        days(&mut w, 26);
        set(&mut w, Job::Builder, 1);
        set(&mut w, Job::Woodcutter, 2);
        build(&mut w, 3, BuildingKind::House);
        let mut after = days(&mut w, 100);
        if luxury == Some(BuildingKind::Church) {
            set(&mut w, Job::Builder, 0);
            set(&mut w, Job::Priest, 1);
        }
        after.extend(days(&mut w, 100));
        assert!(!after.contains(&Event::Left), "{luxury:?}");
        let grew = w.population() > FIRST_PEOPLE;
        let joined = luxury == Some(BuildingKind::TradingPost);
        assert_eq!(grew, joined, "{luxury:?}: {}", w.population());
    }
}

#[test]
fn a_trading_post_serves_everybody() {
    let mut w = settled();
    days(&mut w, 30); // to save up the wood
    build(&mut w, 5, BuildingKind::TradingPost);
    set(&mut w, Job::Builder, 1);
    days(&mut w, 90);
    assert_eq!(w.need(Need::Connection), Permille::ONE);
}

#[test]
fn what_is_short_is_shared_round() {
    let mut w = settled();
    // Six at work live in two homes, but the wood that comes in heats one.
    for (_, p) in w.plots.iter_mut() {
        p.trees = Permille::new(200);
    }
    set(&mut w, Job::Woodcutter, 1);
    w.take_stock(Good::Wood, w.stock().get(Good::Wood));
    days(&mut w, 100);
    for (_, g) in w.groups.iter() {
        let met = g.need(Need::Warmth).get();
        let share = if g.kind.job.is_some() {
            600..=900
        } else {
            1000..=1000
        };
        assert!(share.contains(&met), "{met} {:?}", g.kind);
    }
    assert_eq!(w.population(), 8, "they put up with that");
}

#[test]
fn running_out_is_told_once_and_only_when_somebody_goes_without() {
    let ran_out = |events: &[Event], good| {
        let is = |e: &&Event| **e == Event::RanOut { good };
        events.iter().filter(is).count()
    };
    let mut w = village();
    let events = days(&mut w, 20);
    assert_eq!(w.stock().get(Good::Meat), 0, "used to the last bit");
    assert_eq!(ran_out(&events, Good::Meat), 0, "but everybody had some");
    let events = days(&mut w, 20);
    assert_eq!(ran_out(&events, Good::Meat), 1);
    assert_eq!(ran_out(&events, Good::Fruit), 0, "there never was any");

    // As much wood comes in as is burnt.
    let mut w = settled();
    for (_, p) in w.plots.iter_mut() {
        p.trees = Permille::new(200);
    }
    assert_eq!(w.flow(Good::Wood), (2, 2));
    assert_eq!(ran_out(&days(&mut w, 200), Good::Wood), 0);
}

/// Eight people of whom `idle` have no job, and whatever is in `stock`.
fn at_table(idle: u32, stock: Stock) -> Town {
    let mut w = Town::with(7, plots(), 8, stock).with_resources(hunt());
    build(&mut w, 6, BuildingKind::HuntsmansCabin);
    set(&mut w, Job::Builder, 8 - idle);
    w
}

#[test]
fn people_eat_a_kind_of_food_to_live_on_and_another_because_they_want_it() {
    let one = Permille::ONE;
    let meal = |idle, grain, meat, fruit| {
        let mut w = at_table(idle, Stock::new(grain, 0, meat));
        w.add_stock(Good::Fruit, fruit);
        let m = w.meal(&w.stock());
        (m.eaten, m.fed, m.varied)
    };
    // In the order of `Good::FOOD`: grain, fruit, meat.
    assert_eq!(meal(0, 99, 0, 0), ([8, 0, 0], one, Permille::ZERO));
    assert_eq!(meal(0, 0, 99, 0), ([0, 0, 8], one, Permille::ZERO));
    assert_eq!(meal(0, 99, 99, 0), ([8, 0, 8], one, one));
    // Three kinds are no more than two, but each lasts longer.
    let (eaten, fed, varied) = meal(0, 99, 99, 99);
    assert_eq!((eaten.iter().sum(), fed, varied), (16u32, one, one));
    assert!(eaten.iter().all(|n| [5, 6].contains(n)), "{eaten:?}");
    // What one kind falls short the others make up.
    assert_eq!(meal(0, 99, 2, 99), ([7, 7, 2], one, one));
    // Everybody is fed before anybody has a second kind.
    let half = Permille::new(500);
    assert_eq!(meal(0, 4, 0, 0), ([4, 0, 0], half, Permille::ZERO));
    assert_eq!(meal(0, 6, 6, 0), ([6, 0, 6], one, half));
    // Those who gather live on their own grain; nobody else is there to be fed.
    assert_eq!(
        meal(8, 99, 0, 0),
        ([0, 0, 0], Permille::ZERO, Permille::ZERO)
    );
    assert_eq!(meal(8, 99, 99, 0), ([0, 0, 8], Permille::ZERO, one));
    assert_eq!(meal(4, 99, 99, 0), ([4, 0, 8], one, one));
}

#[test]
fn a_home_burns_one_wood_a_day_however_many_live_there() {
    for (idle, homes) in [(0, 2), (3, 2), (4, 1), (7, 1), (8, 0)] {
        let mut w = at_table(idle, Stock::new(99, 99, 0));
        let had = w.stock().get(Good::Wood);
        assert_eq!(w.flow(Good::Wood), (0, homes), "{idle} idle");
        days(&mut w, 1);
        assert_eq!(w.stock().get(Good::Wood), had - homes);
        days(&mut w, 4);
        assert_eq!(w.need(Need::Warmth), Permille::ONE);
    }
}

#[test]
fn orchards_grow_where_fruit_does() {
    let mut w = village();
    let keepers = Command::SetWorkers {
        job: Job::TreeKeeper,
        count: 4,
    };
    let was = w.clone();
    let no = CommandError::NoResource(Resource::Fruit);
    assert_eq!(w.apply(&keepers), Err(no));
    assert_eq!(w, was);
    let mut w = village().with_resources(Resources::default().and(Resource::Fruit));
    order(&mut w, keepers);
    let (_, b) = w.building_on(PlotId(10)).expect("the nearest field");
    assert_eq!(b.kind, BuildingKind::Orchard);
    days(&mut w, 5);
    assert_eq!(w.places(Job::TreeKeeper), Some(4), "they planted it");
    let (fruit, grain) = (w.makes(Job::TreeKeeper), BuildingKind::Farm.output());
    assert!(fruit > 8 && fruit < grain, "a little less than a farm");
    days(&mut w, 20);
    assert_eq!(w.need(Need::Food), Permille::ONE);
}

#[test]
fn nobody_moves_in_without_a_trading_post() {
    let grows = |post| {
        let mut w = Town::with(7, plots(), 8, Stock::new(9000, 9000, 9000));
        build(&mut w, 4, BuildingKind::House);
        build(&mut w, 5, BuildingKind::Church);
        if post {
            build(&mut w, 6, BuildingKind::TradingPost);
        }
        set(&mut w, Job::Builder, 8);
        days(&mut w, 25);
        set(&mut w, Job::Builder, 0);
        set(&mut w, Job::Priest, 2);
        days(&mut w, 100);
        assert!(w.happiness() >= Permille::new(500));
        w.population() > 8
    };
    assert_eq!([grows(false), grows(true)], [false, true]);
}

#[test]
fn taking_down_a_workplace_or_a_home_turns_people_out() {
    let mut w = settled();
    order(&mut w, Command::Demolish { plot: PlotId(10) });
    assert_eq!((w.workers(Job::Farmer), w.idle()), (0, 6));
    order(&mut w, Command::Demolish { plot: PlotId(0) });
    days(&mut w, 30);
    assert_eq!(w.need(Need::Shelter), Permille::new(500), "beds for half");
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
fn needs_make_a_third_of_happiness_and_wants_the_rest() {
    let with = |met: &[Need]| {
        let mut g = Group::new(Kind::default(), 1, Permille::ZERO);
        for n in met {
            g.set_need(*n, Permille::ONE);
        }
        (g.happiness().get(), g.mood())
    };
    let needs = [Need::Food, Need::Warmth, Need::Shelter];
    assert_eq!(with(&[]), (0, Mood::Rebellious));
    assert_eq!(with(&needs), (350, Mood::Unhappy));
    let [a, b, c] = needs;
    let post = Need::Connection;
    assert_eq!(with(&[a, b, c, post]), (512, Mood::Content));
    let two = [a, b, c, post, Need::Community];
    assert_eq!(with(&two), (675, Mood::Content));
    // All there is for peasants while nobody makes drinks.
    let three = [a, b, c, post, Need::Community, Need::Variety];
    assert_eq!(with(&three), (837, Mood::Happy));
    assert_eq!(with(&Need::ALL), (1000, Mood::Happy));
}

#[test]
fn the_unhappy_work_slower() {
    let mut w = settled();
    let mut at = |met| {
        for (_, g) in w.groups.iter_mut() {
            for n in Need::ALL {
                g.set_need(n, Permille::new(met));
            }
        }
        w.makes(Job::Farmer)
    };
    assert_eq!([at(1000), at(500), at(499), at(249)], [15, 15, 13, 12]);
    // One builder at 90% does nine days' work in ten, no more and no less.
    let mut w = village();
    build(&mut w, 2, BuildingKind::Church);
    set(&mut w, Job::Builder, 1);
    for day in 1..=20u32 {
        for (_, g) in w.groups.iter_mut() {
            for n in Need::ALL {
                g.set_need(n, Permille::new(400));
            }
        }
        w.step(&[]);
        let (_, b) = w.building_on(PlotId(2)).expect("a church");
        assert_eq!(b.work, day * 9 / 10);
    }
}

/// Whatever is done to them, there is one group of a kind, none empty, and nobody is lost.
fn check_groups(w: &Town, people: u32) {
    let mut kinds: Vec<Kind> = w.groups.iter().map(|(_, g)| g.kind).collect();
    let n = kinds.len();
    kinds.sort_unstable();
    kinds.dedup();
    assert_eq!(kinds.len(), n);
    assert!(w.groups.iter().all(|(_, g)| g.amount > 0));
    assert_eq!(w.population(), people);
}

#[test]
fn people_alike_are_one_group_whatever_they_did_before() {
    let mut w = settled();
    check_groups(&w, 8);
    assert_eq!(w.groups.len(), 3, "farmers, woodcutters and one idle");
    let before = w.happiness();
    for n in [0, 3, 1, 5, 2, 4, 0] {
        set(&mut w, Job::Farmer, n);
        check_groups(&w, 8);
    }
    set(&mut w, Job::Woodcutter, 0);
    assert_eq!(w.groups.len(), 1);
    assert_eq!(w.happiness(), before, "changing jobs costs nothing");
    // A crowd is no more entries than a handful.
    w.add_people(10_000);
    check_groups(&w, 10_008);
    assert_eq!(w.groups.len(), 1);
}

#[test]
fn groups_mix_by_their_size() {
    let of = |n, met| Group::new(Kind::default(), n, Permille::new(met));
    let mut g = of(3, 1000);
    g.mix(&of(1, 200));
    assert_eq!((g.amount, g.need(Need::Variety)), (4, Permille::new(800)));
    // Newcomers one by one come to the same as all at once, near enough.
    let (mut one_by_one, mut at_once) = (of(10, 900), of(10, 900));
    for _ in 0..30 {
        one_by_one.mix(&of(1, 700));
    }
    at_once.mix(&of(30, 700));
    let (a, b) = (one_by_one.need(Need::Variety), at_once.need(Need::Variety));
    assert!(a.get().abs_diff(b.get()) <= 5, "{a:?} {b:?}");
}

#[test]
fn happiness_has_four_stages() {
    let at = |n| Mood::at(Permille::new(n));
    assert_eq!([at(0), at(249)], [Mood::Rebellious; 2]);
    assert_eq!([at(250), at(499)], [Mood::Unhappy; 2]);
    assert_eq!([at(500), at(749)], [Mood::Content; 2]);
    assert_eq!([at(750), at(1000)], [Mood::Happy; 2]);
}

/// Makes `n` of the idle able to read.
fn teach(w: &mut Town, n: u32) {
    let idle = Kind::default();
    let e = w.groups.iter().find(|(_, g)| g.kind == idle);
    let (e, _) = e.expect("somebody idle");
    let mut g = w.take_out(e, n).expect("lives here");
    assert_eq!(g.amount, n);
    g.kind.education = Education::Basic;
    w.join(g);
}

fn feel(w: &mut Town, met: u16) {
    for (_, g) in w.groups.iter_mut() {
        for n in Need::ALL {
            g.set_need(n, Permille::new(met));
        }
    }
}

#[test]
fn who_can_read_does_a_tenth_more_whatever_the_job() {
    let mut w = village();
    build(&mut w, 10, BuildingKind::Farm);
    build(&mut w, 2, BuildingKind::WoodcuttersHut);
    build(&mut w, 6, BuildingKind::HuntsmansCabin);
    set(&mut w, Job::Builder, 8);
    days(&mut w, 8);
    set(&mut w, Job::Builder, 0);
    teach(&mut w, 5);
    for (job, n, full) in [
        (Job::Farmer, 4, 15_000),
        (Job::Woodcutter, 2, 10_000),
        (Job::Hunter, 3, 20_000),
    ] {
        set(&mut w, job, n);
        // The happy at 110%, the unhappy at 100% and the rebellious at 90%.
        for (met, speed) in [(1000, 1100), (400, 1000), (100, 900)] {
            feel(&mut w, met);
            assert_eq!(w.makes_thousandths(job), full / 1000 * speed, "{job:?}");
        }
        set(&mut w, job, 0);
    }
    feel(&mut w, 1000);
    set(&mut w, Job::Builder, 5);
    assert_eq!(w.hands(Job::Builder), 5500);
    // Three more who cannot read do no more than a day's work each.
    set(&mut w, Job::Builder, 8);
    assert_eq!(w.hands(Job::Builder), 8500);
}

#[test]
fn who_can_read_works_first_and_is_still_found_for_a_priest() {
    let mut w = settled();
    build(&mut w, 5, BuildingKind::Church);
    set(&mut w, Job::Builder, 1);
    days(&mut w, 110);
    for job in Job::ALL {
        set(&mut w, job, 0);
    }
    teach(&mut w, 1);
    set(&mut w, Job::Farmer, 3);
    let reads = |w: &Town, job| w.people(|k| k.job == Some(job) && k.is_educated());
    assert_eq!(reads(&w, Job::Farmer), 1);
    set(&mut w, Job::Farmer, 1);
    assert_eq!(reads(&w, Job::Farmer), 1, "and is the last to go");
    set(&mut w, Job::Priest, 1);
    assert_eq!((reads(&w, Job::Priest), w.seats()), (1, 25), "at once");
    assert_eq!(w.workers(Job::Farmer), 1, "somebody took over the farm");
    check_groups(&w, 8);
}

/// A village of eight with an animal farm and two herders, and the rest at `farmers` and idle.
fn herding(farmers: u32) -> Town {
    let mut w = village();
    build(&mut w, 11, BuildingKind::AnimalFarm);
    build(&mut w, 10, BuildingKind::Farm);
    set(&mut w, Job::Builder, 8);
    days(&mut w, 5);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Herder, 2);
    set(&mut w, Job::Farmer, farmers);
    w
}

#[test]
fn animals_turn_three_grain_into_one_meat() {
    let mut w = herding(0);
    let before = (w.stock().get(Good::Grain), w.stock().get(Good::Meat));
    // The two herders eat a grain each and everybody a meat.
    assert_eq!(w.makes(Job::Herder), 10, "enough for ten");
    assert_eq!(w.flow(Good::Grain), (0, 32));
    assert_eq!(w.flow(Good::Meat), (10, 8));
    days(&mut w, 1);
    let after = (w.stock().get(Good::Grain), w.stock().get(Good::Meat));
    assert_eq!((before.0 - after.0, after.1 - before.1), (32, 2));
}

#[test]
fn animals_leave_people_their_grain() {
    let mut w = herding(0);
    days(&mut w, 12);
    // Five days for eight people is 40, which only the herders eat from then on.
    let left = w.stock().get(Good::Grain);
    assert!((30..=42).contains(&left), "{left}");
    assert_eq!((w.raised(), w.makes(Job::Herder)), (0, 10));
    days(&mut w, 1);
    assert_eq!(w.stock().get(Good::Grain), left - 2);
    // With farmers at it the surplus goes to the animals and the store stays.
    let mut w = herding(4);
    let events = days(&mut w, 100);
    let short = Event::RanOut { good: Good::Grain };
    assert!(!events.contains(&short));
    let kept = w.stock().get(Good::Grain);
    assert!((30..=45).contains(&kept), "{kept}");
}

#[test]
fn herders_put_up_their_own_farm() {
    let mut w = village();
    set(&mut w, Job::Herder, 2);
    let (_, b) = w.building_on(PlotId(10)).expect("the nearest field");
    assert_eq!(b.kind, BuildingKind::AnimalFarm);
    assert!(!days(&mut w, 11).is_empty(), "they build it themselves");
    assert_eq!(w.places(Job::Herder), Some(2));
    // Farmers do not work on it, nor herders on theirs.
    set(&mut w, Job::Farmer, 1);
    days(&mut w, 3);
    let (_, farm) = w.building_on(PlotId(11)).expect("a farm");
    assert_eq!((farm.kind, farm.work), (BuildingKind::Farm, 3));
    order(&mut w, Command::SetBuildsFarms { on: false });
    let more = Command::SetWorkers {
        job: Job::Herder,
        count: 3,
    };
    assert!(w.apply(&more).is_err());
}

fn plots() -> Vec<Plot> {
    village().plots.iter().map(|(_, p)| *p).collect()
}

/// A village with a trading post, and a new one three days from it.
fn two() -> county::County {
    let mut first = village();
    build(&mut first, 5, BuildingKind::TradingPost);
    set(&mut first, Job::Builder, 8);
    days(&mut first, 8);
    first.add_people(8);
    first.add_stock(Good::Grain, 640);
    first.add_stock(Good::Wood, 480);
    first.add_stock(Good::Meat, 200);
    let mut c = county::County::new(first);
    assert_eq!(c.found(0, 3, plots(), Resources::default(), 550), Ok(1));
    c.towns[1].add_stock(Good::Meat, 100);
    c
}

#[test]
fn founding_a_village_takes_what_it_starts_with_and_eight_idle_people() {
    use county::FoundError;
    let mut w = village();
    w.add_stock(Good::Meat, 500);
    let mut c = county::County::new(w);
    assert_eq!(c.can_found(0), Err(FoundError::NobodyLeft));
    c.towns[0].add_people(2);
    set(&mut c.towns[0], Job::Builder, 3);
    assert_eq!(c.can_found(0), Err(FoundError::TooFewIdle { needs: 8 }));
    set(&mut c.towns[0], Job::Builder, 2);
    assert_eq!(c.can_found(0), Ok(()));
    c.towns[0].take_stock(Good::Wood, 1);
    let was = c.clone();
    let short = FoundError::NotEnough {
        good: Good::Wood,
        needs: 240,
    };
    assert_eq!(
        c.found(0, 3, plots(), Resources::default(), 900),
        Err(short)
    );
    assert_eq!(c.can_found(1), Err(FoundError::UnknownVillage));
    assert_eq!(c, was, "a refusal changes nothing");

    c.towns[0].add_stock(Good::Wood, 1);
    days(&mut c.towns[0], 1);
    c.towns[0].add_stock(Good::Grain, 100);
    c.towns[0].add_stock(Good::Wood, 100);
    let had = c.towns[0].stock();
    assert_eq!(c.found(0, 3, plots(), Resources::default(), 900), Ok(1));
    let (old, new) = (&c.towns[0], &c.towns[1]);
    assert_eq!(
        new.stock(),
        Stock::new(320, 240, 0),
        "and nothing people only want"
    );
    let left = |g| had.get(g) - new.stock().get(g);
    assert!(Good::ALL.iter().all(|g| old.stock().get(*g) == left(*g)));
    assert_eq!((old.population(), old.idle()), (2, 0));
    assert_eq!((new.population(), new.idle(), new.beds()), (8, 8, 8));
    assert_eq!(new.tick, old.tick, "it is the same day in both");
}

#[test]
fn a_well_run_village_can_save_up_to_found_another() {
    let mut w = settled();
    build(&mut w, 5, BuildingKind::TradingPost);
    set(&mut w, Job::Hunter, 0);
    set(&mut w, Job::Builder, 1);
    let mut c = county::County::new(w);
    let mut houses = 6..10;
    let founds = (0..300).find(|_| {
        c.step();
        let w = &mut c.towns[0];
        // Another house whenever all are full, and more people at the farms and huts.
        let building = w.buildings.iter().any(|(_, b)| !b.is_finished());
        if w.beds() <= w.population()
            && !building
            && w.stock().get(Good::Wood) > 60
            && let Some(plot) = houses.next()
        {
            build(w, plot, BuildingKind::House);
        }
        c.can_found(0).is_ok()
    });
    assert!(
        founds.is_some(),
        "not in 300 days: {:?}",
        c.towns[0].stock()
    );
    assert_eq!(c.found(0, 3, plots(), Resources::default(), 900), Ok(1));
}

#[test]
fn only_a_parcel_with_fish_has_fisheries_and_they_are_cheap() {
    let mut inland = village();
    let fishery = Command::Build {
        plot: PlotId(2),
        kind: BuildingKind::Fishery,
    };
    let no = CommandError::NoResource(Resource::Fish);
    assert_eq!(inland.apply(&fishery), Err(no));

    let fish = Resources::default().and(Resource::Fish);
    let mut w = village().with_resources(fish);
    let inland = Command::Build {
        plot: PlotId(3),
        kind: BuildingKind::Fishery,
    };
    assert_eq!(w.apply(&inland), Err(CommandError::NotByWater));
    let before = w.stock();
    order(&mut w, fishery);
    assert_eq!(w.stock(), before, "it takes no wood");
    set(&mut w, Job::Builder, 8);
    days(&mut w, 2);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Fisher, 2);
    assert_eq!(w.makes(Job::Fisher), 10, "two feed ten");
    let (_, hunters) = BuildingKind::HuntsmansCabin.places().expect("staffed");
    assert!(hunters > 2, "a cabin takes more hands");
    assert_eq!(BuildingKind::Fishery.uses(), None, "and animals eat grain");
    let had = w.stock().get(Good::Meat);
    days(&mut w, 10);
    assert_eq!(w.stock().get(Good::Meat), had + 10 * (10 - 8));
}

/// A village that hunts with `n` hunters, and somebody to put the cabin up first.
fn hunting(n: u32) -> Town {
    // Enough put by that nobody leaves.
    let stock = Stock::new(50_000, 50_000, 0);
    let mut w = Town::with(7, plots(), 8, stock).with_resources(hunt());
    build(&mut w, 6, BuildingKind::HuntsmansCabin);
    set(&mut w, Job::Builder, 8);
    days(&mut w, 2);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Hunter, n);
    w
}

#[test]
fn woods_hunted_too_hard_are_empty_for_good() {
    let mut w = hunting(3);
    assert!(w.makes(Job::Hunter) > 10, "far more than other work");
    assert_eq!(w.hunt(), HUNT_FULL);
    let lasts = w.hunt_lasts().expect("three are too many");
    let start = w.tick;
    let mut events = Vec::new();
    while !events.contains(&Event::HuntedOut) {
        assert!(w.tick < 400, "{} left", w.hunt());
        assert!(w.has(Resource::Hunt));
        events = days(&mut w, 1);
    }
    assert!(lasts > 60, "there is time to see it coming: {lasts}");
    // They grow happier, or less so, on the way.
    let took = w.tick - start;
    assert!(took.abs_diff(u64::from(lasts)) < 40, "{took}, not {lasts}");
    assert_eq!((w.hunt(), w.makes(Job::Hunter)), (0, 0));
    assert_eq!((w.workers(Job::Hunter), w.idle()), (0, 8), "out of work");
    assert!(!days(&mut w, 1000).contains(&Event::HuntedOut), "told once");
    assert!(
        w.hunt() == 0 && !w.has(Resource::Hunt),
        "it never comes back"
    );
    let cabin = Command::Build {
        plot: PlotId(5),
        kind: BuildingKind::HuntsmansCabin,
    };
    let no = CommandError::NoResource(Resource::Hunt);
    assert_eq!(w.apply(&cabin), Err(no));
}

#[test]
fn cabins_are_ruins_once_the_game_is_gone() {
    let mut w = hunting(3);
    build(&mut w, 5, BuildingKind::HuntsmansCabin);
    let ruins = |w: &Town| w.buildings.iter().filter(|(_, b)| w.is_ruin(b)).count();
    assert_eq!(ruins(&w), 0);
    while !w.step(&[]).contains(&Event::HuntedOut) {
        assert!(w.tick < 400);
    }
    assert_eq!(ruins(&w), 2, "the half-built one too");
    assert_eq!(w.places(Job::Hunter), Some(0));
    // Nobody goes on building one: builders gather for themselves.
    set(&mut w, Job::Builder, 8);
    let done = days(&mut w, 30);
    assert!(!done.iter().any(|e| matches!(e, Event::Finished { .. })));
    assert_eq!(w.draws(), 0);
    // The plot is of use again once it is cleared.
    let church = Command::Build {
        plot: PlotId(6),
        kind: BuildingKind::Church,
    };
    let taken = CommandError::PlotTaken(PlotId(6));
    assert_eq!(w.apply(&church), Err(taken));
    order(&mut w, Command::Demolish { plot: PlotId(6) });
    order(&mut w, church);
    assert_eq!(ruins(&w), 1);
}

#[test]
fn woods_left_alone_in_time_fill_up_again() {
    let mut w = hunting(3);
    while w.hunt() > 50 {
        assert!(w.tick < 400, "{} left", w.hunt());
        days(&mut w, 1);
    }
    set(&mut w, Job::Hunter, 0);
    let mut before = w.hunt();
    while w.hunt() < HUNT_FULL {
        assert!(w.hunt_flow() >= 0 && w.tick < 2000);
        days(&mut w, 20);
        assert!(w.hunt() > before);
        before = w.hunt();
    }
    days(&mut w, 10);
    assert_eq!(w.hunt(), HUNT_FULL, "and no more");
}

#[test]
fn a_few_hunters_can_hunt_for_ever() {
    let mut w = hunting(2);
    assert_eq!(w.hunt_lasts(), None);
    assert!(!days(&mut w, 2000).contains(&Event::HuntedOut));
    assert!(w.hunt() > HUNT_FULL / 2, "{}", w.hunt());
}

#[test]
fn a_new_village_has_what_its_own_parcel_has() {
    let mut w = village();
    w.add_people(1);
    let mut c = county::County::new(w);
    let fish = Resources::default().and(Resource::Fish);
    assert_eq!(c.found(0, 3, plots(), fish, 900), Ok(1));
    assert_eq!(
        [0, 1].map(|k| c.towns[k].has(Resource::Fish)),
        [false, true]
    );
}

#[test]
fn settlers_keep_what_they_know_and_readers_stay_if_they_can() {
    let mut w = village();
    w.add_stock(Good::Grain, 100);
    let reader = Kind {
        education: Education::Basic,
        ..Kind::default()
    };
    w.join(Group::new(reader, 3, Permille::ONE));
    let mut c = county::County::new(w);
    c.found(0, 3, plots(), Resources::default(), 900)
        .expect("eleven are idle");
    assert_eq!((c.towns[0].educated(), c.towns[1].educated()), (3, 0));
    let mut w = c.towns[0].clone();
    w.add_people(6);
    w.add_stock(Good::Grain, 400);
    w.add_stock(Good::Wood, 400);
    let mut c = county::County::new(w);
    c.found(0, 3, plots(), Resources::default(), 900)
        .expect("nine are idle");
    assert_eq!((c.towns[0].educated(), c.towns[1].educated()), (1, 2));
}

#[test]
fn goods_find_the_way_through_other_villages() {
    let mut c = two();
    c.towns[1].add_people(4);
    assert_eq!(c.found(1, 4, plots(), Resources::default(), 1_000), Ok(2));
    assert_eq!(c.way(0, 2), Some((vec![0, 1, 2], 1_550)));
    assert_eq!(c.way(2, 0), Some((vec![2, 1, 0], 1_550)));
    assert_eq!((c.days(0, 1), c.days(0, 2)), (Some(3), Some(8)));
    assert_eq!(c.way(0, 3), None);
    c.send(0, 2, Good::Meat, 10).expect("it trades");
    (0..8).for_each(|_| drop(c.step()));
    assert!(c.shipments().is_empty());
    // It came in the evening, when everybody had eaten.
    assert_eq!(c.towns[2].stock().get(Good::Meat), 10);
}

#[test]
fn goods_leave_one_village_and_reach_the_other_days_later() {
    let mut c = two();
    let has = |c: &county::County, k: usize| c.towns[k].stock().get(Good::Meat);
    let (here, there) = (has(&c, 0), has(&c, 1));
    c.send(0, 1, Good::Meat, 30).expect("it trades");
    assert_eq!((has(&c, 0), has(&c, 1)), (here - 30, there));
    // Eight people eat eight meat a day in each.
    for day in 1..=3 {
        let (_, delivered) = c.step();
        assert_eq!(delivered.len(), usize::from(day == 3), "day {day}");
        let come = if day == 3 { 30 } else { 0 };
        assert_eq!(has(&c, 0), here - 30 - 8 * day);
        assert_eq!(has(&c, 1), there + come - 8 * day);
    }
    assert!(c.shipments().is_empty());
}

#[test]
fn only_a_village_with_a_trading_post_sends_goods_and_only_what_it_has() {
    use county::SendError;
    let mut c = two();
    let was = c.clone();
    let wood = c.towns[0].stock().get(Good::Wood);
    let mut refused = |from, to, amount| c.send(from, to, Good::Wood, amount).expect_err("refused");
    assert_eq!(refused(1, 0, 5), SendError::NoTradingPost);
    assert_eq!(refused(0, 0, 5), SendError::NowhereToSend);
    assert_eq!(refused(0, 2, 5), SendError::NowhereToSend);
    assert_eq!(refused(0, 1, wood + 1), SendError::NotEnough { has: wood });
    assert_eq!(refused(0, 1, 0), SendError::NotEnough { has: wood });
    assert_eq!(c, was, "a refusal changes nothing");
    c.send(0, 1, Good::Wood, wood).expect("all of it");
    assert_ne!(c.state_hash(), was.state_hash());
}

#[test]
fn villages_share_nothing_but_what_is_sent() {
    let mut c = two();
    let mut alone = c.towns[1].clone();
    order(
        &mut c.towns[0],
        Command::SetWorkers {
            job: Job::Builder,
            count: 0,
        },
    );
    for _ in 0..40 {
        c.step();
        alone.step(&[]);
    }
    assert_eq!(c.towns[1].state_hash(), alone.state_hash());
}
