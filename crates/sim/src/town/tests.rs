use super::*;

/// Ten village plots (0 to 9) and four fields (10 to 13), 200 m apart in deep forest.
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
            within: None,
            spare_m2: 0,
        }
    });
    by_hand(Town::found(7, plots).with_resources(hunt()))
}

/// Nobody is paid to build before the test says so, and money is no object.
fn by_hand(mut w: Town) -> Town {
    set(&mut w, Job::Builder, 0);
    rich(&mut w);
    w
}

/// Everybody has all the money they could want, and so does the treasury, for tests that are about something else.
fn rich(w: &mut Town) {
    w.set_treasury(1_000_000 * market::COIN);
    for (_, g) in w.groups.iter_mut() {
        g.purse = g.amount * 10_000 * market::COIN;
    }
    for class in Class::ALL {
        let rate = Permille::ZERO;
        order(w, Command::SetTax { class, rate });
    }
    // All jobs are as good as each other.
    for job in Job::ALL {
        let pay = 20 * market::COIN;
        order(w, Command::SetSalary { job, pay });
    }
}

/// Lets days pass in which nobody takes up a job by themselves.
fn days_without(w: &mut Town, job: Job, n: u32) {
    for _ in 0..n {
        w.step(&[]);
        set(w, job, 0);
    }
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
    order(w, Command::SetPosts { job, count });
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
    set(&mut w, Job::Hunter, 0);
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
    let farmers = |count| Command::SetPosts {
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
    assert_eq!(w.posts(Job::Farmer), 4, "all paid for when it stands");
    assert_eq!(w.workers(Job::Farmer), 0, "but nobody is free");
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
    // Nobody touched the stock, but grain does not keep for ever.
    assert!(has(&w, Good::Grain) < 10);
    assert_eq!(has(&w, Good::Wood), FIRST_STOCK.get(Good::Wood));
    // Builders have to buy theirs. When there is none left, they gather again.
    set(&mut w, Job::Builder, 8);
    assert!(!days(&mut w, 1000).contains(&Event::Left));
}

#[test]
fn those_who_go_cold_quit_and_gather() {
    let mut w = village();
    set(&mut w, Job::Farmer, 4); // and nobody cuts wood
    let cold = (1..400).find(|_| {
        w.step(&[]);
        w.need(Need::Warmth) < Permille::new(800)
    });
    assert!(cold.is_some_and(|d| d > 40), "there is time to act");
    let events = days(&mut w, 400);
    assert!(!events.contains(&Event::Left));
    assert_eq!((w.population(), w.workers(Job::Farmer)), (8, 0));
    assert_eq!(w.need(Need::Warmth), Permille::ONE);
}

/// Two hundred players who build and give out jobs at random, but put people out of work when
/// those run short of something they need: none of them loses anybody, whatever their soil.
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
        let soil = Soil::ALL[usize::try_from(seed % 3).expect("small")];
        let mut w = village().with_resources(hunt().on(soil));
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
                    let _ = w.apply(&Command::SetPosts { job, count });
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
    days(&mut w, 60);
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
        (Job::Farmer, 4, 18),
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
fn farms_and_gardens_go_by_the_soil_and_nothing_else_does() {
    let on = |soil| {
        let has = hunt().and(Resource::Fruit).on(soil);
        let mut w = Town::with(7, plots(), 8, Stock::new(9000, 9000, 0)).with_resources(has);
        rich(&mut w);
        build(&mut w, 10, BuildingKind::Farm);
        build(&mut w, 11, BuildingKind::Orchard);
        build(&mut w, 6, BuildingKind::HuntsmansCabin);
        set(&mut w, Job::Builder, 8);
        days(&mut w, 12);
        set(&mut w, Job::Builder, 0);
        [Job::Farmer, Job::TreeKeeper, Job::Hunter].map(|job| {
            set(&mut w, job, 2);
            let made = w.makes_thousandths(job);
            set(&mut w, job, 0);
            made
        })
    };
    let [poor, fair, good] = Soil::ALL.map(on);
    assert!(fair[0] > 0 && poor[0] < fair[0] && fair[0] < good[0]);
    assert_eq!(good[0], fair[0] * Soil::Rich.grows() / 1000);
    assert_eq!((&poor[1..], &good[1..]), (&fair[1..], &fair[1..]));
    let unsaid = village().soil();
    assert_eq!((unsaid, unsaid.grows()), (Soil::Fair, 1000));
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
    let c = Command::SetPosts {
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
    days_without(&mut w, Job::Priest, 100);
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
/// live on and grow, even when a good part of the wood goes on a church or a trading post.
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
        assert!(w.population() > FIRST_PEOPLE, "{luxury:?}");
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
    let told = ran_out(&events, Good::Meat);
    let events = days(&mut w, 20);
    assert_eq!(told + ran_out(&events, Good::Meat), 1);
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
        let m = w.shop(&w.stock());
        let least = |of: fn(&market::Basket) -> Permille| m.baskets.iter().map(of).min();
        let least = |of| least(of).expect("people");
        (m.eaten, least(|b| b.fed), least(|b| b.varied))
    };
    // In the order of `Good::FOOD`: grain, fruit, meat, bread.
    assert_eq!(meal(0, 99, 0, 0), ([8, 0, 0, 0], one, Permille::ZERO));
    assert_eq!(meal(0, 0, 99, 0), ([0, 0, 8, 0], one, Permille::ZERO));
    assert_eq!(meal(0, 99, 99, 0), ([8, 0, 8, 0], one, one));
    // Three kinds are no more than two, but each lasts longer.
    let (eaten, fed, varied) = meal(0, 99, 99, 99);
    assert_eq!((eaten.iter().sum(), fed, varied), (16u32, one, one));
    assert!(eaten[..3].iter().all(|n| [5, 6].contains(n)), "{eaten:?}");
    // What one kind falls short the others make up.
    assert_eq!(meal(0, 99, 2, 99), ([7, 7, 2, 0], one, one));
    // Everybody is fed before anybody has a second kind.
    let half = Permille::new(500);
    assert_eq!(meal(0, 4, 0, 0), ([4, 0, 0, 0], half, Permille::ZERO));
    assert_eq!(meal(0, 6, 6, 0), ([6, 0, 6, 0], one, half));
    // Those who gather live on their own grain.
    assert_eq!(meal(8, 99, 0, 0), ([0, 0, 0, 0], one, Permille::ZERO));
    assert_eq!(meal(8, 99, 99, 0), ([0, 0, 8, 0], one, one));
    assert_eq!(meal(4, 99, 99, 0), ([4, 0, 8, 0], one, one));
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
    let keepers = Command::SetPosts {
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
fn people_come_sooner_for_any_one_want_and_it_need_not_be_a_trading_post() {
    let every = |church| {
        let mut w = Town::with(7, plots(), 8, Stock::new(9000, 9000, 0));
        // They come in good spirits, which has to wear off first.
        days(&mut w, 40);
        if church {
            build(&mut w, 5, BuildingKind::Church);
        }
        set(&mut w, Job::Builder, 8);
        days(&mut w, 25);
        set(&mut w, Job::Builder, 0);
        if church {
            set(&mut w, Job::Priest, 2);
        }
        days(&mut w, 100);
        w.newcomer_every().expect("nobody goes short")
    };
    let [_, content, plain] = NEWCOMER_EVERY.map(|n| n.1);
    assert_eq!([every(false), every(true)], [plain, content]);
}

#[test]
fn nobody_moves_in_where_people_go_hungry() {
    let mut w = settled();
    build(&mut w, 4, BuildingKind::House);
    finish(&mut w);
    assert!(w.beds() > w.population() && w.newcomer_every().is_some());
    for (_, g) in w.groups.iter_mut() {
        for need in Need::ALL {
            g.set_need(
                need,
                Permille::new(if need == Need::Food { 200 } else { 0 }),
            );
        }
    }
    assert_eq!(w.newcomer_every(), None);
    assert!(!days(&mut w, 1).contains(&Event::Arrived));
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

/// What people of a group ask for.
fn asked(g: &Group) -> Vec<Need> {
    Need::ALL.into_iter().filter(|n| g.asks(*n)).collect()
}

#[test]
fn the_unhappy_work_slower() {
    let mut w = settled();
    let mut at = |met| {
        for (_, g) in w.groups.iter_mut() {
            for n in asked(g) {
                g.set_need(n, Permille::new(met));
            }
        }
        w.makes(Job::Farmer)
    };
    assert_eq!([at(1000), at(500), at(499), at(249)], [18, 18, 16, 14]);
    // One builder at 90% does nine days' work in ten, no more and no less.
    let mut w = village();
    build(&mut w, 2, BuildingKind::Church);
    set(&mut w, Job::Builder, 1);
    for day in 1..=20u32 {
        for (_, g) in w.groups.iter_mut() {
            for n in asked(g) {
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
        for n in asked(g) {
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
        (Job::Farmer, 4, 18_000),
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
    days_without(&mut w, Job::Priest, 110);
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
    let rots = [Good::Grain, Good::Meat].map(|g| w.spoils(g) / 1000);
    assert_eq!(w.flow(Good::Grain), (0, 32 + rots[0]));
    assert_eq!(w.flow(Good::Meat), (10, 8 + rots[1]));
    days(&mut w, 1);
    let after = (w.stock().get(Good::Grain), w.stock().get(Good::Meat));
    // What goes bad is counted after people have eaten.
    assert!((before.0 - after.0 - rots[0]).abs_diff(32) < 2);
    assert!((after.1 + rots[1] - before.1).abs_diff(2) < 2);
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
    let more = Command::SetPosts {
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
    assert_eq!(
        c.found(0, None, 3, plots(), Resources::default(), 550),
        Ok(1)
    );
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
        c.found(0, None, 3, plots(), Resources::default(), 900),
        Err(short)
    );
    assert_eq!(c.can_found(1), Err(FoundError::UnknownVillage));
    assert_eq!(c, was, "a refusal changes nothing");

    c.towns[0].add_stock(Good::Wood, 1);
    days(&mut c.towns[0], 1);
    c.towns[0].add_stock(Good::Grain, 100);
    c.towns[0].add_stock(Good::Wood, 100);
    let had = c.towns[0].stock();
    assert_eq!(
        c.found(0, None, 3, plots(), Resources::default(), 900),
        Ok(1)
    );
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
    assert_eq!(
        c.found(0, None, 3, plots(), Resources::default(), 900),
        Ok(1)
    );
}

fn water(id: u32, metres: u32) -> fishing::Water {
    let id = fishing::WaterId(id);
    fishing::Water { id, metres }
}

fn fish(water: u32) -> Command {
    let water = Some(fishing::WaterId(water));
    Command::Fish { water }
}

/// A village with a shore, plot 14, that has these waters to fish in.
fn on_the_coast(waters: &[(u32, u32)]) -> Town {
    let shore = Plot {
        ground: Ground::Shore,
        id: PlotId(14),
        at: (0, 300),
        trees: Permille::ZERO,
        within: None,
        spare_m2: 0,
    };
    let stock = Stock::new(50_000, 50_000, 0);
    let mut w = by_hand(Town::with(7, plots().into_iter().chain([shore]), 8, stock));
    w.set_waters(waters.iter().map(|(id, metres)| water(*id, *metres)));
    w
}

#[test]
fn a_dock_stands_on_a_shore_and_nowhere_else() {
    let mut w = on_the_coast(&[]);
    let on = |plot: u32, kind| Command::Build {
        plot: PlotId(plot),
        kind,
    };
    let wrong = Err(CommandError::WrongGround(Ground::Shore));
    assert_eq!(w.apply(&on(3, BuildingKind::Dock)), wrong);
    let wrong = Err(CommandError::WrongGround(Ground::Village));
    assert_eq!(w.apply(&on(14, BuildingKind::House)), wrong);
    let before = w.stock();
    order(&mut w, on(14, BuildingKind::Dock));
    assert_eq!(w.stock(), before, "it takes no wood");
}

#[test]
fn boats_fish_only_where_they_are_sent() {
    let mut w = on_the_coast(&[(5, 2_000), (3, 500), (9, fishing::FAR_M + 1)]);
    let ids: Vec<u32> = w.fishing_waters().iter().map(|f| f.id.0).collect();
    assert_eq!(ids, [3, 5], "nearest first, and none too far off");
    assert_eq!(w.apply(&fish(3)), Err(CommandError::NoDock));

    build(&mut w, 14, BuildingKind::Dock);
    set(&mut w, Job::Builder, 8);
    days(&mut w, 2);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Fisher, 2);
    assert!(w.boats_lie_idle());
    assert_eq!(w.makes(Job::Fisher), 0, "nobody has said where");

    let no = CommandError::OutOfReach(fishing::WaterId(9));
    assert_eq!(w.apply(&fish(9)), Err(no));
    order(&mut w, fish(3));
    assert_eq!(w.makes(Job::Fisher), 10, "two feed ten");
    let had = w.stock().get(Good::Meat);
    days(&mut w, 3);
    assert!(w.stock().get(Good::Meat) > had);
    order(&mut w, fish(5));
    let far = w.makes(Job::Fisher);
    assert!((4..10).contains(&far), "less from further off: {far}");
    order(&mut w, Command::Fish { water: None });
    assert_eq!((w.fishes(), w.makes(Job::Fisher)), (None, 0));
}

#[test]
fn the_further_off_the_less_is_caught() {
    let catch = |m| water(1, m).catch().get();
    assert_eq!((catch(0), catch(fishing::NEAR_M)), (1000, 1000));
    assert_eq!(catch(fishing::FAR_M), 1000 - fishing::LOST_FAR.get());
    assert!(catch(1_500) > catch(2_500));
}

#[test]
fn a_neighbour_sends_its_own_boats_out() {
    let shore = Plot {
        ground: Ground::Shore,
        id: PlotId(500),
        at: (0, 0),
        trees: Permille::ZERO,
        within: None,
        spare_m2: 0,
    };
    let mut w = Town::settled(3, many_plots(24).chain([shore]), Resources::default());
    w.set_waters([water(8, 900), water(4, 700)]);
    w.gets_by();
    assert_eq!(w.fishes(), Some(water(4, 700)));
}

/// A village that hunts with `n` hunters, and somebody to put the cabin up first.
fn hunting(n: u32) -> Town {
    // Enough put by that nobody leaves.
    let stock = Stock::new(50_000, 50_000, 0);
    let mut w = by_hand(Town::with(7, plots(), 8, stock).with_resources(hunt()));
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
    // Nobody goes on building one.
    set(&mut w, Job::Builder, 8);
    let done = days(&mut w, 30);
    assert!(!done.iter().any(|e| matches!(e, Event::Finished { .. })));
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
    assert_eq!(c.found(0, None, 3, plots(), fish, 900), Ok(1));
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
    c.found(0, None, 3, plots(), Resources::default(), 900)
        .expect("eleven are idle");
    assert_eq!((c.towns[0].educated(), c.towns[1].educated()), (3, 0));
    let mut w = c.towns[0].clone();
    w.add_people(6);
    w.add_stock(Good::Grain, 400);
    w.add_stock(Good::Wood, 400);
    let mut c = county::County::new(w);
    c.found(0, None, 3, plots(), Resources::default(), 900)
        .expect("nine are idle");
    assert_eq!((c.towns[0].educated(), c.towns[1].educated()), (1, 2));
}

#[test]
fn goods_find_the_way_through_other_villages() {
    let mut c = two();
    c.towns[1].add_people(4);
    assert_eq!(
        c.found(1, None, 4, plots(), Resources::default(), 1_000),
        Ok(2)
    );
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
    // Eight people eat eight meat a day in each, and some goes bad.
    let gone = |had: u32, now: u32| (8..=13).contains(&(had - now));
    let mut was = [here - 30, there];
    for day in 1..=3 {
        let delivered = c.step().delivered;
        assert_eq!(delivered.len(), usize::from(day == 3), "day {day}");
        let come = if day == 3 { 30 } else { 0 };
        let now = [has(&c, 0), has(&c, 1)];
        assert!(
            gone(was[0], now[0]) && gone(was[1] + come, now[1]),
            "{was:?} {now:?}"
        );
        was = now;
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
        Command::SetPosts {
            job: Job::Builder,
            count: 0,
        },
    );
    for _ in 0..40 {
        c.step();
        alone.step(&[]);
    }
    // But for the player's money.
    let shared = c.towns[0].treasury();
    assert_eq!(c.towns[1].treasury(), shared);
    alone.set_treasury(shared);
    assert_eq!(c.towns[1].state_hash(), alone.state_hash());
}

/// Everything a village of any kind may need, for tests that are about something else.
const PLENTY: u32 = 50_000;

/// A village with stone and iron that has all it needs in stock, where `n` peasants who can read
/// are happy and have no job, and four houses.
fn hopeful(n: u32) -> Town {
    let rock = hunt().and(Resource::Stone).and(Resource::Iron);
    let stock = Stock::new(PLENTY, PLENTY, PLENTY);
    let mut w = by_hand(Town::with(7, plots(), 0, stock).with_resources(rock));
    w.add_stock(Good::Fruit, PLENTY);
    w.add_stock(Good::Stone, PLENTY);
    let reader = Kind {
        education: Education::Basic,
        ..Kind::default()
    };
    w.join(Group::new(reader, n, Permille::ONE));
    for plot in [2, 3] {
        build(&mut w, plot, BuildingKind::House);
    }
    finish(&mut w);
    w
}

/// Everything that is going up stands.
fn finish(w: &mut Town) {
    for (_, b) in w.buildings.iter_mut() {
        b.work = b.kind.labour();
    }
}

/// The same with a townhouse, in which `n` townsfolk live who have all they want so far.
fn risen(n: u32) -> Town {
    let mut w = hopeful(n);
    build(&mut w, 0, BuildingKind::Townhouse);
    finish(&mut w);
    assert!(days(&mut w, 1).contains(&Event::Rose { count: n }));
    assert_eq!(w.of_class(Class::Townsfolk), n);
    w
}

fn works(w: &mut Town, plot: u32, kind: BuildingKind) {
    build(w, plot, kind);
    finish(w);
}

fn has(w: &Town, g: Good) -> u32 {
    w.stock().get(g)
}

fn no_build(w: &mut Town, plot: u32, kind: BuildingKind) -> CommandError {
    let was = w.clone();
    let plot = PlotId(plot);
    let why = w.apply(&Command::Build { plot, kind }).expect_err("no");
    assert_eq!(*w, was, "a refused order changes nothing");
    why
}

const TIER: [BuildingKind; 6] = [
    BuildingKind::Bakery,
    BuildingKind::Brewery,
    BuildingKind::Alehouse,
    BuildingKind::Workshop,
    BuildingKind::IronMine,
    BuildingKind::Blacksmith,
];

#[test]
fn a_house_becomes_a_townhouse_and_peasants_townsfolk() {
    let mut w = hopeful(3);
    assert_eq!((w.rising(), w.beds()), (3, 16));
    assert_eq!(
        no_build(&mut w, 5, BuildingKind::Townhouse),
        CommandError::NoHouse(PlotId(5)),
        "only out of a house"
    );
    let (wood, stone) = (has(&w, Good::Wood), has(&w, Good::Stone));
    build(&mut w, 0, BuildingKind::Townhouse);
    assert_eq!(
        (has(&w, Good::Wood), has(&w, Good::Stone)),
        (wood - 4, stone - 4)
    );
    assert_eq!(w.buildings.len(), 4, "in place of the house");
    assert_eq!(w.beds(), 16, "which is lived in all the while");
    set(&mut w, Job::Builder, 1);
    let rose = (0..22).any(|_| {
        feel(&mut w, 1000);
        w.step(&[]).contains(&Event::Rose { count: 3 })
    });
    assert!(rose, "one builder at 110% takes 22 days");
    assert_eq!(w.beds(), 20);
    assert_eq!(w.of_class(Class::Townsfolk), 3, "the builder too");
    assert_eq!(w.workers(Job::Builder), 1, "who keeps the job");
    let people = w.population();
    check_groups(&w, people);
    assert_eq!(
        no_build(&mut w, 1, BuildingKind::Townhouse),
        CommandError::NobodyRises
    );
}

#[test]
fn only_happy_peasants_who_can_read_rise_and_only_as_many_as_there_is_room_for() {
    let mut w = hopeful(10);
    w.add_people(2);
    assert_eq!(w.rising(), 10, "not those who cannot read");
    build(&mut w, 0, BuildingKind::Townhouse);
    finish(&mut w);
    days(&mut w, 1);
    assert_eq!((w.of_class(Class::Townsfolk), w.rising()), (8, 2));
    feel(&mut w, 700);
    assert_eq!(w.rising(), 0, "nor the merely content");
    assert_eq!(
        no_build(&mut w, 1, BuildingKind::Townhouse),
        CommandError::NobodyRises
    );
    // It takes stone, however happy they are.
    let mut w = hopeful(1);
    w.take_stock(Good::Stone, PLENTY - 3);
    assert_eq!(
        no_build(&mut w, 0, BuildingKind::Townhouse),
        CommandError::NotEnoughStone { needs: 4 }
    );
}

#[test]
fn the_tier_is_closed_until_there_are_townsfolk() {
    let mut w = village().with_resources(hunt().and(Resource::Stone).and(Resource::Iron));
    let plot = |k: BuildingKind| if k.ground() == Ground::Field { 10 } else { 5 };
    let shut =
        |w: &mut Town, kind| no_build(w, plot(kind), kind) == CommandError::NotYet(kind.stage());
    days(&mut w, 100);
    assert!(TIER.iter().all(|k| shut(&mut w, *k)));
    // A townhouse takes stone, so quarries are there from the start.
    assert!(w.can_build(PlotId(10), BuildingKind::Quarry).is_ok());
    let mut w = hopeful(1);
    days(&mut w, 1);
    assert_eq!((w.rising(), w.stage()), (1, Stage::Peasants));
    assert!(TIER.iter().all(|k| shut(&mut w, *k)));
    let w = risen(1);
    assert_eq!(w.stage(), Stage::Townsfolk);
    for k in TIER {
        assert!(w.can_build(PlotId(plot(k)), k).is_ok(), "{k:?}");
    }
}

#[test]
fn townsfolk_anywhere_open_the_tier_everywhere() {
    let mut w = risen(2);
    w.add_people(9);
    let mut c = county::County::new(w);
    assert_eq!(
        c.found(0, None, 3, plots(), Resources::default(), 900),
        Ok(1)
    );
    assert_eq!(c.towns[1].stage(), Stage::Townsfolk, "founded with it");
    let mut c = county::County::new(village());
    c.towns.push(risen(1));
    assert_eq!(c.towns[0].stage(), Stage::Peasants);
    c.step();
    assert_eq!(c.towns[0].stage(), Stage::Townsfolk);
    c.towns.pop();
    c.step();
    assert_eq!(c.towns[0].stage(), Stage::Townsfolk, "for good");
}

#[test]
fn townsfolk_ask_for_more_of_most_things() {
    use Class::{Peasant, Townsfolk};
    let asks = |n: Need| [Peasant.asks(n), Townsfolk.asks(n)];
    assert_eq!(asks(Need::Food), [1, 2]);
    assert_eq!(asks(Need::Variety), [1, 1]);
    assert_eq!(asks(Need::Community), [1, 2]);
    assert_eq!(asks(Need::Drinks), [1, 2]);
    assert_eq!(asks(Need::Connection), [1, 1]);
    assert_eq!(asks(Need::Crafts), [0, 1]);
    // What peasants do not ask for makes them no less happy.
    let with = |class, crafts| {
        let kind = Kind {
            class,
            ..Kind::default()
        };
        let mut g = Group::new(kind, 1, Permille::ONE);
        g.set_need(Need::Crafts, crafts);
        g.happiness().get()
    };
    assert_eq!(with(Peasant, Permille::ZERO), 1000);
    assert_eq!(with(Peasant, Permille::ONE), 1000, "no happier than that");
    assert_eq!(with(Townsfolk, Permille::ONE), 1000);
    assert_eq!(with(Townsfolk, Permille::ZERO), 870, "one want of five");
}

/// Four townsfolk with a job, so that they live off the stock, and four peasants likewise.
fn mixed() -> Town {
    let mut w = risen(4);
    let bartender = |class| Kind {
        class,
        education: Education::Basic,
        job: Some(Job::Bartender),
    };
    w.groups = crate::ecs::Store::default();
    for class in Class::ALL {
        let e = w.spawn();
        w.groups
            .insert(e, Group::new(bartender(class), 4, Permille::ONE));
    }
    w
}

/// Something about the peasants' baskets and the townsfolk's, one group each.
fn of(shopping: &Shopping, what: fn(&market::Basket) -> Permille) -> [u16; 2] {
    Class::ALL.map(|c| {
        let mut all = shopping.baskets.iter();
        let mine = all.find(|b| b.kind.class == c).expect("some of each");
        what(mine).get()
    })
}

#[test]
fn townsfolk_need_two_kinds_of_food_and_want_a_third() {
    let w = mixed();
    let meal = |grain, meat, fruit| {
        let mut stock = Stock::new(grain, 0, meat);
        stock.add(Good::Fruit, fruit);
        let m = w.shop(&stock);
        let eaten = m.eaten.iter().sum::<u32>();
        (eaten, of(&m, |b| b.fed), of(&m, |b| b.varied))
    };
    // Peasants have 1 and 1, townsfolk 2 and 1.
    assert_eq!(meal(99, 99, 99), (20, [1000, 1000], [1000, 1000]));
    assert_eq!(meal(99, 99, 0), (16, [1000, 1000], [1000, 0]));
    assert_eq!(meal(99, 0, 0), (8, [1000, 500], [0, 0]));
    assert_eq!(meal(0, 0, 0), (0, [0, 0], [0, 0]));
    // Everybody's first comes before anybody's second.
    assert_eq!(meal(4, 4, 0), (8, [1000, 500], [0, 0]));
    assert_eq!(meal(4, 4, 2), (10, [1000, 750], [0, 0]));
}

#[test]
fn eight_townsfolk_share_a_fire_where_four_peasants_do() {
    let mut w = mixed();
    assert_eq!(w.hearths(), 2, "one each");
    for (_, g) in w.groups.iter_mut() {
        g.amount = 16;
        g.purse *= 4;
    }
    assert_eq!(w.hearths(), 4 + 2);
    let warm = |wood| of(&w.shop(&Stock::new(0, wood, 0)), |b| b.warm);
    assert_eq!(warm(6), [1000, 1000]);
    assert_eq!(warm(5), [750, 1000], "townsfolk first");
    assert_eq!(warm(2), [0, 1000]);
    assert_eq!(warm(1), [0, 500]);
    assert_eq!(warm(0), [0, 0]);
}

#[test]
fn only_townsfolk_brew_smith_and_make_crafts() {
    let mut w = risen(2);
    w.add_people(3);
    works(&mut w, 5, BuildingKind::Workshop);
    works(&mut w, 11, BuildingKind::Quarry);
    // They are found even when they are at work elsewhere.
    set(&mut w, Job::Digger, 4);
    let folk = |w: &Town, job| w.people(|k| k.job == Some(job) && k.class == Class::Townsfolk);
    assert_eq!(folk(&w, Job::Digger), 2, "the best educated first");
    set(&mut w, Job::Crafter, 1);
    assert_eq!((folk(&w, Job::Crafter), w.workers(Job::Digger)), (1, 4));
    set(&mut w, Job::Digger, 3);
    set(&mut w, Job::Crafter, 2);
    assert_eq!(folk(&w, Job::Crafter), 2);
    set(&mut w, Job::Digger, 0);
    set(&mut w, Job::Crafter, 3);
    let crafters = (w.posts(Job::Crafter), w.workers(Job::Crafter));
    assert_eq!(crafters, (3, 2), "the third has to wait for one");
    check_groups(&w, 5);
    for job in [Job::Brewer, Job::Smith, Job::Crafter, Job::Teacher] {
        assert!(job.is_for_townsfolk());
    }
    for job in [Job::Bartender, Job::Digger, Job::Miner] {
        assert!(!job.is_for_townsfolk());
    }
}

/// What a good gained in a day in which nobody took any.
fn gained(w: &mut Town, g: Good) -> u32 {
    let had = has(w, g);
    w.step(&[]);
    has(w, g) - had
}

/// `n` more at a job, just as happy and able to read as townsfolk are, but no faster than others.
fn at_work(w: &mut Town, job: Job, n: u32) {
    let kind = Kind {
        class: Class::Townsfolk,
        education: Education::None,
        job: Some(job),
    };
    w.join(Group::new(kind, n, Permille::ONE));
}

#[test]
fn quarries_and_mines_take_ten_each_and_a_field() {
    let mut w = risen(1);
    works(&mut w, 10, BuildingKind::Quarry);
    works(&mut w, 11, BuildingKind::IronMine);
    assert_eq!(
        (w.places(Job::Digger), w.places(Job::Miner)),
        (Some(10), Some(10))
    );
    at_work(&mut w, Job::Digger, 10);
    at_work(&mut w, Job::Miner, 10);
    assert_eq!(w.flow(Good::Stone), (40, 0), "four for each digger");
    assert_eq!(w.flow(Good::Iron), (20, 0), "for two blacksmiths");
    assert_eq!(BuildingKind::Blacksmith.output(), 10);
    assert_eq!(gained(&mut w, Good::Iron), 20);
    assert_eq!(gained(&mut w, Good::Stone), 40);
    // Nobody opens one unasked.
    let more = Command::SetPosts {
        job: Job::Digger,
        count: 11,
    };
    w.add_people(1);
    assert!(matches!(
        w.apply(&more),
        Err(CommandError::NoPlaces { places: 10, .. })
    ));
}

#[test]
fn what_is_made_out_of_other_goods_uses_them_up() {
    let mut w = risen(1);
    works(&mut w, 5, BuildingKind::Workshop);
    works(&mut w, 6, BuildingKind::Brewery);
    works(&mut w, 7, BuildingKind::Blacksmith);
    at_work(&mut w, Job::Crafter, 4);
    at_work(&mut w, Job::Brewer, 2);
    at_work(&mut w, Job::Smith, 2);
    w.add_stock(Good::Iron, 25);
    assert_eq!(w.flow(Good::Crafts), (60, 9));
    assert_eq!(w.flow(Good::Stone), (0, 6));
    assert_eq!(w.flow(Good::Tools), (10, 0));
    assert_eq!(w.flow(Good::Iron), (0, 10));
    assert_eq!(w.flow(Good::Beer), (40, 9), "one each");
    let (stone, wood) = (has(&w, Good::Stone), has(&w, Good::Wood));
    let burnt = w.hearths();
    let grain = (has(&w, Good::Grain), w.flow(Good::Grain).1);
    let rots = w.spoils(Good::Grain) / 1000;
    let eaten = w.shop(&w.stock()).eaten[0];
    assert_eq!(grain.1 - eaten - rots, 10, "a grain makes four beers");
    w.step(&[]);
    assert_eq!((has(&w, Good::Crafts), has(&w, Good::Beer)), (51, 31));
    assert_eq!(has(&w, Good::Stone), stone - 6);
    assert_eq!(has(&w, Good::Wood), wood - 6 - burnt);
    assert!(has(&w, Good::Grain).abs_diff(grain.0 - grain.1) < 2);
    days(&mut w, 5);
    assert_eq!(
        (has(&w, Good::Tools), has(&w, Good::Iron)),
        (25, 0),
        "no more iron"
    );
    assert_eq!(w.turns_out(Job::Smith), 0);
    assert_eq!(w.makes(Job::Smith), 10);
}

#[test]
fn brewers_and_crafters_leave_people_their_grain_and_firewood() {
    let mut w = risen(1);
    works(&mut w, 5, BuildingKind::Workshop);
    works(&mut w, 6, BuildingKind::Brewery);
    at_work(&mut w, Job::Crafter, 4);
    at_work(&mut w, Job::Brewer, 2);
    let kept = [w.population() * KEPT_DAYS, w.hearths() * KEPT_DAYS];
    w.take_stock(Good::Grain, has(&w, Good::Grain) - kept[0]);
    w.take_stock(Good::Wood, has(&w, Good::Wood) - kept[1]);
    assert_eq!([Job::Brewer, Job::Crafter].map(|j| w.turns_out(j)), [0, 0]);
    let (grain, wood) = (has(&w, Good::Grain), has(&w, Good::Wood));
    let eaten = w.flow(Good::Grain).1;
    w.step(&[]);
    assert!(has(&w, Good::Grain).abs_diff(grain - eaten) < 2);
    assert_eq!(has(&w, Good::Wood), wood - w.hearths());
    assert_eq!((has(&w, Good::Beer), has(&w, Good::Crafts)), (0, 0));
}

#[test]
fn a_bakery_makes_two_loaves_of_a_grain_and_leaves_people_theirs() {
    let mut w = risen(1);
    works(&mut w, 5, BuildingKind::Bakery);
    works(&mut w, 6, BuildingKind::Brewery);
    at_work(&mut w, Job::Baker, 2);
    let used = |w: &Town| {
        let eaten = w.shop(&w.day().stock).eaten[0];
        w.flow(Good::Grain).1 - eaten - w.spoils(Good::Grain) / 1000
    };
    assert_eq!((w.turns_out(Job::Baker), used(&w)), (24, 12));
    let had = has(&w, Good::Grain);
    w.step(&[]);
    assert!(has(&w, Good::Bread) > 0 && has(&w, Good::Grain) <= had - 12);
    // Bakers come before brewers, and neither touches what people need for the next days.
    at_work(&mut w, Job::Brewer, 2);
    let kept = w.population() * KEPT_DAYS;
    w.take_stock(Good::Grain, has(&w, Good::Grain) - kept - 12);
    assert_eq!([Job::Baker, Job::Brewer].map(|j| w.turns_out(j)), [24, 0]);
    w.take_stock(Good::Grain, 12);
    assert_eq!([Job::Baker, Job::Brewer].map(|j| w.turns_out(j)), [0, 0]);
}

#[test]
fn bread_is_the_third_kind_of_food_where_there_is_no_fruit() {
    let w = mixed();
    let varied = |bread| {
        let stock = Stock::new(99, 0, 99).with(Good::Bread, bread);
        of(&w.shop(&stock), |b| b.varied)
    };
    assert_eq!(varied(0), [1000, 0]);
    assert_eq!(varied(99), [1000, 1000]);
    // Anybody can bake.
    assert!(!Job::Baker.is_for_townsfolk());
    assert!(Good::Bread.spoils() > Good::Grain.spoils());
}

#[test]
fn an_alehouse_takes_drinks_but_no_more_than_are_drunk_at_home() {
    let mut w = risen(4);
    works(&mut w, 5, BuildingKind::Alehouse);
    w.add_people(4);
    rich(&mut w);
    w.add_stock(Good::Beer, 1000);
    assert_eq!(w.alehouse_seats(), 0, "nobody serves");
    set(&mut w, Job::Bartender, 1);
    assert_eq!(w.alehouse_seats(), 35);
    set(&mut w, Job::Bartender, 2);
    assert_eq!((w.alehouse_seats(), w.alehouse_guests()), (70, 8));
    assert_eq!(w.flow(Good::Beer), (0, 8), "as much as without it");
    for _ in 0..30 {
        let (had, people) = (has(&w, Good::Beer), w.population());
        w.step(&[]);
        assert_eq!(has(&w, Good::Beer), had - people);
    }
    let need = |w: &Town, n| Class::ALL.map(|c| w.need_of(c, n).get());
    // One drink and one place to go are all peasants ask for, and half of what townsfolk do.
    assert_eq!(need(&w, Need::Drinks), [1000, 500]);
    assert_eq!(need(&w, Need::Community), [1000, 500]);
    // Only those who have a drink have it there.
    let left = has(&w, Good::Beer);
    let people = w.population();
    w.take_stock(Good::Beer, left - (people - 2));
    assert_eq!(w.alehouse_guests(), people - 2);
    let told = days(&mut w, 2);
    assert_eq!(w.alehouse_guests(), 0);
    assert!(told.contains(&Event::RanOut { good: Good::Beer }));
    days(&mut w, 30);
    assert_eq!(need(&w, Need::Drinks), [0, 0]);
    assert_eq!(need(&w, Need::Community), [0, 0]);
}

#[test]
fn a_church_and_an_alehouse_are_what_townsfolk_want() {
    let mut w = risen(6);
    rich(&mut w);
    works(&mut w, 5, BuildingKind::Alehouse);
    works(&mut w, 6, BuildingKind::Church);
    works(&mut w, 7, BuildingKind::Workshop);
    set(&mut w, Job::Bartender, 2);
    set(&mut w, Job::Priest, 2);
    set(&mut w, Job::Crafter, 1);
    w.add_stock(Good::Beer, PLENTY);
    days(&mut w, 40);
    let met = |n| w.need_of(Class::Townsfolk, n).get();
    assert_eq!(met(Need::Community), 1000);
    assert_eq!(met(Need::Crafts), 1000);
    assert_eq!((met(Need::Food), met(Need::Variety)), (1000, 1000));
    assert_eq!(met(Need::Warmth), 1000);
    assert_eq!(met(Need::Drinks), 500, "beer and no cider");
    assert_eq!(met(Need::Connection), 0);
    // 35 for the needs and 3.5 of 5 wants.
    assert_eq!(w.happiness_of(Class::Townsfolk), Permille::new(805));
    assert_eq!(w.need(Need::Crafts).get(), 1000, "peasants would not count");
}

#[test]
fn tools_double_farms_and_then_quarries() {
    let mut w = risen(1);
    works(&mut w, 10, BuildingKind::Farm);
    works(&mut w, 11, BuildingKind::Farm);
    works(&mut w, 12, BuildingKind::Quarry);
    at_work(&mut w, Job::Farmer, 8);
    at_work(&mut w, Job::Digger, 10);
    let makes = |w: &Town| (w.makes(Job::Farmer), w.makes(Job::Digger));
    assert_eq!(makes(&w), (36, 40));
    w.add_stock(Good::Tools, 1);
    assert_eq!(makes(&w), (54, 40), "one farm of two");
    assert_eq!(w.wears_out(Job::Farmer), (1, 2));
    w.add_stock(Good::Tools, 1);
    assert_eq!(makes(&w), (72, 40));
    w.add_stock(Good::Tools, 5);
    assert_eq!(makes(&w), (72, 80));
    assert_eq!(w.flow(Good::Tools), (0, 3), "one each a day");
    w.step(&[]);
    assert_eq!(has(&w, Good::Tools), 4);
    // Orchards and others have no use for them.
    let with: Vec<BuildingKind> = BuildingKind::ALL
        .into_iter()
        .filter(|k| k.takes_tools())
        .collect();
    assert_eq!(with, [BuildingKind::Farm, BuildingKind::Quarry]);
    assert!(BuildingKind::Blacksmith.output() >= 10, "do for ten farms");
}

#[test]
fn quarries_and_mines_are_ruins_where_there_is_nothing_to_dig_for() {
    for (kind, job, r) in [
        (BuildingKind::Quarry, Job::Digger, Resource::Stone),
        (BuildingKind::IronMine, Job::Miner, Resource::Iron),
    ] {
        let mut w = risen(3);
        works(&mut w, 10, kind);
        build(&mut w, 11, kind);
        set(&mut w, job, 2);
        let mut w = w.with_resources(hunt());
        assert_eq!(no_build(&mut w, 12, kind), CommandError::NoResource(r));
        let ruins = |w: &Town| w.buildings.iter().filter(|(_, b)| w.is_ruin(b)).count();
        assert_eq!(ruins(&w), 2, "the half-built one too");
        assert_eq!((w.places(job), w.makes(job)), (Some(0), 0));
        days(&mut w, 1);
        assert!(w.workers(job) == 0 && w.idle() >= 3, "out of work");
        order(&mut w, Command::Demolish { plot: PlotId(10) });
        assert_eq!(ruins(&w), 1);
    }
}

#[test]
fn the_tier_costs_stone_as_well_as_wood() {
    let mut w = risen(1);
    let (wood, stone) = (has(&w, Good::Wood), has(&w, Good::Stone));
    build(&mut w, 5, BuildingKind::Brewery);
    assert_eq!(
        (wood - has(&w, Good::Wood), stone - has(&w, Good::Stone)),
        (60, 60)
    );
    build(&mut w, 10, BuildingKind::Quarry);
    assert_eq!(
        (wood - has(&w, Good::Wood), stone - has(&w, Good::Stone)),
        (120, 60)
    );
    let left = has(&w, Good::Stone);
    w.take_stock(Good::Stone, left - 59);
    assert_eq!(
        no_build(&mut w, 6, BuildingKind::Alehouse),
        CommandError::NotEnoughStone { needs: 60 }
    );
}

/// The whole way in one parcel, played and not set up: a church teaches the happy, a quarry gives
/// stone, a house is made into a townhouse, and those in it brew.
#[test]
fn a_peasant_village_can_come_to_have_a_brewery() {
    let rock = hunt().and(Resource::Fruit).and(Resource::Stone);
    let stock = Stock::new(PLENTY, PLENTY, PLENTY);
    let mut w = Town::with(7, plots(), 24, stock).with_resources(rock);
    for plot in [2, 3, 4, 6] {
        build(&mut w, plot, BuildingKind::House);
    }
    build(&mut w, 5, BuildingKind::Church);
    build(&mut w, 7, BuildingKind::TradingPost);
    set(&mut w, Job::Builder, 12);
    let until = |w: &mut Town, what: &str, is: fn(&Town) -> bool| {
        assert!(
            (0..400).any(|_| {
                w.step(&[]);
                is(w)
            }),
            "{what}: not in 400 days"
        );
    };
    until(&mut w, "church", |w| w.places(Job::Priest) == Some(2));
    set(&mut w, Job::Priest, 2);
    until(&mut w, "readers", |w| w.rising() > 0);
    build(&mut w, 10, BuildingKind::Quarry);
    until(&mut w, "quarry", |w| w.places(Job::Digger) == Some(10));
    set(&mut w, Job::Digger, 5);
    until(&mut w, "stone", |w| {
        has(w, Good::Stone) >= 64 && w.rising() > 0
    });
    build(&mut w, 0, BuildingKind::Townhouse);
    until(&mut w, "townsfolk", |w| w.of_class(Class::Townsfolk) >= 2);
    build(&mut w, 8, BuildingKind::Brewery);
    until(&mut w, "brewery", |w| w.places(Job::Brewer) == Some(2));
    // One in ten can read, and here those are the priests: one of them has to brew.
    set(&mut w, Job::Priest, 1);
    set(&mut w, Job::Brewer, 1);
    until(&mut w, "beer", |w| w.need(Need::Drinks) > Permille::ZERO);
}

/// A village of `n` townsfolk with a schoolhouse, in which everybody is kept happy.
fn with_a_school(n: u32) -> Town {
    let mut w = risen(n);
    works(&mut w, 5, BuildingKind::Schoolhouse);
    w
}

fn happy_days(w: &mut Town, n: u32) {
    for _ in 0..n {
        feel(w, 1000);
        w.step(&[]);
    }
}

fn learned(w: &Town) -> u32 {
    w.people(|k| k.education == Education::High)
}

#[test]
fn a_schoolhouse_comes_with_townsfolk_and_takes_some_stone() {
    let mut w = hopeful(1);
    let why = no_build(&mut w, 5, BuildingKind::Schoolhouse);
    assert_eq!(why, CommandError::NotYet(Stage::Townsfolk));
    let mut w = risen(1);
    let had = (has(&w, Good::Wood), has(&w, Good::Stone));
    build(&mut w, 5, BuildingKind::Schoolhouse);
    let has = (has(&w, Good::Wood), has(&w, Good::Stone));
    assert_eq!((had.0 - has.0, had.1 - has.1), (60, 20));
}

#[test]
fn teachers_are_townsfolk_who_teach_themselves_first() {
    let mut w = with_a_school(2);
    w.add_people(10);
    set(&mut w, Job::Teacher, 2);
    assert_eq!(
        w.people(|k| k.job == Some(Job::Teacher) && k.class == Class::Townsfolk),
        2
    );
    // One at a time, and nobody is taught meanwhile.
    happy_days(&mut w, 19);
    assert_eq!((learned(&w), w.pupils()), (0, 0));
    happy_days(&mut w, 1);
    assert_eq!((learned(&w), w.pupils(), w.educated()), (1, 25, 2));
    happy_days(&mut w, 20);
    assert_eq!((learned(&w), w.pupils()), (2, 50));
    // They work faster still, and are the ones kept and called back.
    let speed = |w: &Town, e| {
        w.groups
            .iter()
            .find(|(_, g)| g.kind.education == e)
            .map(|(_, g)| g.speed())
    };
    assert_eq!(speed(&w, Education::High), Some(1200));
    set(&mut w, Job::Teacher, 0);
    set(&mut w, Job::Teacher, 1);
    assert_eq!(w.pupils(), 25);
}

#[test]
fn a_peasant_cannot_teach_and_a_townsperson_is_found_at_other_work() {
    let mut w = with_a_school(1);
    w.add_people(4);
    works(&mut w, 11, BuildingKind::Quarry);
    set(&mut w, Job::Digger, 1);
    assert_eq!(
        w.people(|k| k.job == Some(Job::Digger) && k.class == Class::Townsfolk),
        1
    );
    set(&mut w, Job::Teacher, 1);
    assert_eq!(
        w.people(|k| k.job == Some(Job::Teacher) && k.class == Class::Townsfolk),
        1
    );
    assert_eq!(w.workers(Job::Digger), 1);
    set(&mut w, Job::Teacher, 2);
    assert_eq!((w.posts(Job::Teacher), w.workers(Job::Teacher)), (2, 1));
}

#[test]
fn a_school_teaches_half_and_nobody_who_is_not_happy() {
    let mut w = with_a_school(2);
    w.add_people(38);
    set(&mut w, Job::Teacher, 2);
    happy_days(&mut w, 40);
    assert_eq!(w.teachers(), 2);
    for _ in 0..60 {
        feel(&mut w, 600);
        w.step(&[]);
    }
    let start = w.educated();
    assert!(start < 20);
    // Two teachers have two pupils.
    happy_days(&mut w, 20);
    assert_eq!(w.educated(), start + 2);
    happy_days(&mut w, 300);
    assert_eq!(w.educated(), w.population() / 2);
    assert_eq!(
        w.most_educated(),
        w.population() / 2,
        "a church adds nothing where all go to school"
    );
}

#[test]
fn a_church_teaches_a_tenth_of_those_the_school_has_no_place_for() {
    let mut w = with_a_school(2);
    works(&mut w, 6, BuildingKind::Church);
    w.add_people(98);
    set(&mut w, Job::Teacher, 2);
    set(&mut w, Job::Priest, 2);
    happy_days(&mut w, 40);
    assert_eq!((w.pupils(), w.seats()), (50, 50));
    let n = w.population();
    assert!(n >= 100, "{n}");
    assert_eq!(w.most_educated(), 25 + 5);
}

#[test]
fn twice_the_schools_teach_everybody() {
    let mut w = with_a_school(2);
    works(&mut w, 6, BuildingKind::Schoolhouse);
    w.add_people(50 - w.population());
    set(&mut w, Job::Teacher, 4);
    happy_days(&mut w, 400);
    assert_eq!((w.population(), w.teachers()), (50, 4));
    assert_eq!((w.most_educated(), w.educated()), (50, 50));
}

#[test]
fn peasants_press_cider_without_stone_or_schooling() {
    let mut w = settled();
    build(&mut w, 5, BuildingKind::CiderPress);
    finish(&mut w);
    set(&mut w, Job::CiderMaker, 2);
    assert_eq!((w.stage(), w.educated()), (Stage::Peasants, 0));
    assert_eq!(BuildingKind::CiderPress.stone(), 0);
    w.add_stock(Good::Grain, 100);
    w.add_stock(Good::Fruit, 100);
    feel(&mut w, 1000);
    // Everybody has one, and eats some of the fruit that is not pressed.
    assert_eq!(w.flow(Good::Cider), (40, 8));
    let eaten = w.shop(&w.stock()).eaten[1];
    let rots = w.spoils(Good::Fruit) / 1000;
    assert_eq!(w.flow(Good::Fruit), (0, 10 + eaten + rots));
    let fruit = has(&w, Good::Fruit);
    w.step(&[]);
    assert_eq!(has(&w, Good::Cider), 32);
    assert!(has(&w, Good::Fruit).abs_diff(fruit - 10 - eaten - rots) < 2);
    feel(&mut w, 0);
    w.add_stock(Good::Cider, 1000);
    days(&mut w, 40);
    assert_eq!(w.need(Need::Drinks), Permille::ONE);
}

#[test]
fn fruit_is_not_pressed_when_people_need_it_to_eat() {
    let mut w = settled();
    build(&mut w, 5, BuildingKind::CiderPress);
    finish(&mut w);
    set(&mut w, Job::CiderMaker, 2);
    set(&mut w, Job::Farmer, 0);
    let grain = has(&w, Good::Grain);
    let meat = has(&w, Good::Meat);
    w.take_stock(Good::Grain, grain);
    w.take_stock(Good::Meat, meat);
    w.add_stock(Good::Fruit, w.population() * KEPT_DAYS);
    assert_eq!(w.turns_out(Job::CiderMaker), 0);
    w.add_stock(Good::Fruit, 3);
    assert_eq!(w.turns_out(Job::CiderMaker), 3 * CIDER_PER_FRUIT);
    w.add_stock(Good::Meat, 100);
    assert_eq!(w.turns_out(Job::CiderMaker), 40);
}

#[test]
fn townsfolk_want_beer_and_cider_and_peasants_either() {
    let mut w = risen(4);
    w.add_people(4);
    w.add_stock(Good::Beer, 1000);
    w.add_stock(Good::Cider, 1000);
    // Two each for townsfolk and one for peasants, of either kind alike.
    assert_eq!((w.flow(Good::Beer), w.flow(Good::Cider)), ((0, 6), (0, 6)));
    let met = |w: &Town| {
        Class::ALL.map(|c| {
            w.shop(&w.stock())
                .baskets
                .iter()
                .find(|b| b.kind.class == c)
                .map_or(0, |b| b.drinks.get())
        })
    };
    assert_eq!(met(&w), [1000, 1000]);
    // Everybody has one before anybody has a second.
    w.take_stock(Good::Beer, 998);
    w.take_stock(Good::Cider, 992);
    assert_eq!(w.shop(&w.stock()).drunk, [2, 8]);
    assert_eq!(met(&w), [1000, 750]);
    w.take_stock(Good::Cider, 4);
    assert_eq!(met(&w), [500, 500], "townsfolk get the first ones");
    // Whoever has any can have it at an alehouse.
    works(&mut w, 5, BuildingKind::Alehouse);
    set(&mut w, Job::Bartender, 2);
    assert_eq!(w.alehouse_guests(), 6);
    w.add_stock(Good::Beer, 100);
    w.add_stock(Good::Cider, 100);
    assert_eq!(w.alehouse_guests(), 8);
    let had = (has(&w, Good::Beer), has(&w, Good::Cider));
    w.step(&[]);
    assert_eq!(
        (has(&w, Good::Beer), has(&w, Good::Cider)),
        (had.0 - 6, had.1 - 6)
    );
}

#[test]
fn an_orchard_gives_some_wood_however_bare_the_land() {
    let bare = plots().into_iter().map(|p| Plot {
        trees: Permille::ZERO,
        ..p
    });
    let stock = Stock::new(PLENTY, PLENTY, PLENTY);
    let has_fruit = Resources::default().and(Resource::Fruit);
    let mut w = by_hand(Town::with(7, bare, 8, stock).with_resources(has_fruit));
    works(&mut w, 10, BuildingKind::Orchard);
    works(&mut w, 11, BuildingKind::Orchard);
    feel(&mut w, 1000);
    set(&mut w, Job::TreeKeeper, 8);
    assert_eq!((w.flow(Good::Wood), w.flow(Good::Fruit).0), ((8, 2), 24));
    let wood = has(&w, Good::Wood);
    w.step(&[]);
    assert_eq!(has(&w, Good::Wood), wood + 8 - 2);
    // Half the keepers, half the wood.
    set(&mut w, Job::TreeKeeper, 2);
    assert_eq!(w.flow(Good::Wood).0, 2);
}

/// All the money there is.
fn money(w: &Town) -> u32 {
    w.treasury() + w.purses()
}

#[test]
fn money_goes_round_and_none_is_made_or_lost() {
    let plenty = Stock::new(PLENTY, PLENTY, PLENTY);
    let mut w = Town::with(7, plots(), 8, plenty).with_resources(hunt());
    works(&mut w, 10, BuildingKind::Farm);
    works(&mut w, 11, BuildingKind::AnimalFarm);
    for job in [Job::Farmer, Job::Herder] {
        let pay = 2 * market::COIN;
        order(&mut w, Command::SetSalary { job, pay });
    }
    set(&mut w, Job::Farmer, 4);
    set(&mut w, Job::Herder, 2);
    w.add_stock(Good::Beer, PLENTY);
    let all = money(&w);
    assert_eq!(all, market::FIRST_TREASURY + 8 * market::POCKET);
    for _ in 0..300 {
        let before = w.treasury();
        let people = w.population();
        let events = w.step(&[]);
        let b = w.books();
        assert_eq!(w.treasury(), before + b.sales + b.tax - b.paid);
        assert!(!events.contains(&Event::Left));
        let came = w.population() - people;
        assert_eq!(came, 0, "no beds");
        assert_eq!(money(&w), all);
    }
    assert!(w.books().sales > 0 && w.books().tax > 0 && w.books().paid > 0);
}

#[test]
fn newcomers_bring_money_and_those_who_leave_take_theirs() {
    let mut w = village();
    let all = money(&w);
    w.add_people(3);
    assert_eq!(money(&w), all + 3 * market::POCKET);
    let e = w.groups.entities().next().expect("somebody");
    let gone = w.take_out(e, 2).expect("two");
    assert_eq!(money(&w) + gone.purse, all + 3 * market::POCKET);
}

#[test]
fn people_buy_what_they_need_before_what_they_want() {
    let mut w = Town::with(7, plots(), 0, Stock::new(99, 99, 99));
    w.add_stock(Good::Beer, 99);
    let kind = Kind {
        job: Some(Job::Woodcutter),
        ..Kind::default()
    };
    w.join(Group::new(kind, 4, Permille::ONE));
    let mut with = |each: u32| {
        w.groups.iter_mut().for_each(|(_, g)| g.purse = 4 * each);
        let b = w.shop(&w.stock()).baskets[0];
        let had = [b.fed, b.warm, b.varied, b.drinks].map(Permille::get);
        assert!(b.spent <= 4 * each);
        (had, b.spent)
    };
    assert_eq!(with(0), ([0, 0, 0, 0], 0));
    assert_eq!(with(100), ([1000, 0, 0, 0], 400));
    assert_eq!(with(125), ([1000, 1000, 0, 0], 500), "a fire is shared");
    assert_eq!(with(225), ([1000, 1000, 1000, 0], 900));
    assert_eq!(with(275), ([1000, 1000, 1000, 500], 1100));
    assert_eq!(with(900), ([1000, 1000, 1000, 1000], 1300));
}

#[test]
fn a_job_that_pays_too_little_is_left_and_not_taken() {
    let mut w = settled();
    let salary = |job, pay| Command::SetSalary { job, pay };
    assert_eq!(w.workers(Job::Farmer), 4);
    order(&mut w, salary(Job::Farmer, 100));
    days(&mut w, 2);
    assert_eq!(w.workers(Job::Farmer), 2, "one a day");
    days(&mut w, 10);
    assert_eq!((w.workers(Job::Farmer), w.posts(Job::Farmer)), (0, 4));
    order(&mut w, salary(Job::Farmer, 125));
    days(&mut w, 1);
    assert_eq!(w.workers(Job::Farmer), 4, "just enough");
    // The educated and townsfolk ask for more.
    let expects = |class, education| {
        let job = None;
        let kind = Kind {
            class,
            education,
            job,
        };
        market::expects(&kind, [0; 2])
    };
    assert_eq!(expects(Class::Peasant, Education::Basic), 175);
    assert_eq!(expects(Class::Townsfolk, Education::High), 325);
}

#[test]
fn people_go_where_the_pay_is_best() {
    let mut w = settled();
    set(&mut w, Job::Hunter, 3);
    let at = |w: &Town| [Job::Farmer, Job::Woodcutter, Job::Hunter].map(|j| w.workers(j));
    assert_eq!((at(&w), w.idle()), ([4, 2, 2], 0));
    days(&mut w, 5);
    assert_eq!(at(&w), [4, 2, 2], "nothing to gain");
    let (job, pay) = (Job::Hunter, 25 * market::COIN);
    order(&mut w, Command::SetSalary { job, pay });
    days(&mut w, 5);
    assert_eq!(w.workers(Job::Hunter), 3, "no more than there are posts");
    assert_eq!(at(&w).iter().sum::<u32>(), 8);
}

#[test]
fn an_empty_treasury_pays_a_part_and_loses_workers_but_nobody_starves() {
    let mut w = settled();
    w.set_treasury(0);
    w.groups.iter_mut().for_each(|(_, g)| g.purse = 0);
    let events = days(&mut w, 1);
    assert!(events.contains(&Event::CouldNotPay));
    assert!(w.is_broke());
    let before = w.idle();
    days(&mut w, 1);
    assert!(w.idle() > before);
    assert!(!days(&mut w, 200).contains(&Event::Left));
}

#[test]
fn a_new_building_is_staffed_by_itself() {
    let mut w = Town::found(7, plots()).with_resources(hunt());
    let (job, pay) = (Job::Farmer, 2 * market::COIN);
    order(&mut w, Command::SetSalary { job, pay });
    build(&mut w, 10, BuildingKind::Farm);
    days(&mut w, 30);
    assert_eq!((w.workers(Job::Builder), w.workers(Job::Farmer)), (2, 4));
    let pull_down = Command::Demolish { plot: PlotId(10) };
    order(&mut w, pull_down);
    assert_eq!((w.posts(Job::Farmer), w.workers(Job::Farmer)), (0, 0));
}

#[test]
fn villages_share_a_treasury() {
    let mut c = two();
    let all =
        |c: &county::County| c.towns[0].treasury() + c.towns.iter().map(Town::purses).sum::<u32>();
    c.step();
    let was = all(&c);
    for _ in 0..20 {
        c.step();
        assert_eq!(c.towns[0].treasury(), c.towns[1].treasury());
        assert_eq!(all(&c), was);
    }
}

#[test]
fn prices_rise_with_want_and_fall_with_plenty() {
    let mut w = settled();
    let grain = |w: &Town| w.price(Good::Grain);
    let was = grain(&w);
    let all = has(&w, Good::Grain);
    w.add_stock(Good::Grain, PLENTY);
    days(&mut w, 1);
    assert!(grain(&w) < was && grain(&w) >= was - 2, "a little a day");
    days(&mut w, 200);
    assert_eq!(grain(&w), market::PRICES.0, "as cheap as can be");
    // Nobody farms any more, and there is next to nothing left.
    set(&mut w, Job::Farmer, 0);
    let all = has(&w, Good::Grain) - all.min(20);
    w.take_stock(Good::Grain, all);
    let was = grain(&w);
    days(&mut w, 2);
    assert!(grain(&w) > was);
    // What nobody has or makes keeps its price.
    assert_eq!(w.price(Good::Tools), market::FIRST_PRICE);
}

/// Sets what a good costs.
fn costs(w: &mut Town, good: Good, price: u32) {
    let all = w.village.iter_mut();
    all.for_each(|(_, v)| v.prices[good as usize] = price);
}

#[test]
fn people_ask_for_more_when_food_is_dear() {
    let mut w = settled();
    let (job, pay) = (Job::Builder, 2 * market::COIN);
    order(&mut w, Command::SetSalary { job, pay });
    let peasant = Kind::default();
    let asks = |w: &Town| market::expects(&peasant, w.living());
    assert_eq!(asks(&w), 125);
    for g in Good::FOOD {
        costs(&mut w, g, 50);
    }
    assert_eq!(asks(&w), 125, "no less when it is cheap");
    for g in Good::FOOD {
        costs(&mut w, g, 250);
    }
    assert!(asks(&w) > pay);
    set(&mut w, Job::Builder, 0);
    set(&mut w, Job::Farmer, 0);
    set(&mut w, Job::Builder, 1);
    assert_eq!(w.workers(Job::Builder), 0, "they could not live on it");
    for g in Good::FOOD {
        costs(&mut w, g, 100);
    }
    set(&mut w, Job::Builder, 1);
    assert_eq!(w.workers(Job::Builder), 1);
}

#[test]
fn people_eat_more_of_what_is_cheap_and_less_if_it_is_dear() {
    let mut w = Town::with(7, plots(), 0, Stock::new(99, 99, 99));
    let kind = Kind {
        job: Some(Job::Woodcutter),
        ..Kind::default()
    };
    w.join(Group::new(kind, 12, Permille::ONE));
    w.groups.iter_mut().for_each(|(_, g)| g.purse = 12 * 100);
    costs(&mut w, Good::Grain, 50);
    let day = w.shop(&w.stock());
    let [grain, _, meat, _] = day.eaten;
    assert!(grain > meat && meat > 0, "{grain} {meat}");
    assert_eq!(day.baskets[0].fed, Permille::ONE);
    for g in [Good::Grain, Good::Meat] {
        costs(&mut w, g, 300);
    }
    let fed = w.shop(&w.stock()).baskets[0].fed;
    assert!(fed < Permille::ONE, "too dear for them");
}

#[test]
fn a_village_with_nothing_to_build_goes_on_working() {
    let builds = [
        BuildingKind::Farm,
        BuildingKind::House,
        BuildingKind::WoodcuttersHut,
    ];
    let mut w = Town::found(7, plots());
    for kind in builds {
        let plot = w.plots.iter().map(|(_, p)| p.id);
        let plot = plot.into_iter().find(|p| w.can_build(*p, kind).is_ok());
        let plot = plot.expect("a free plot");
        order(&mut w, Command::Build { plot, kind });
    }
    let events = days(&mut w, 600);
    assert!(!events.contains(&Event::Left));
    assert_eq!(w.workers(Job::Builder), 2, "still paid, and buying");
    assert!(w.workers(Job::Farmer) > 0 && w.books().sales > 0);
    assert!(w.purses() > 0, "the money has not all gone to the treasury");
}

#[test]
fn salaries_follow_prices_until_the_player_sets_them() {
    let mut w = Town::found(7, plots()).with_resources(hunt());
    w.set_treasury(1_000_000 * market::COIN);
    let pay = |w: &Town| w.salary(Job::Farmer);
    let on = Command::SetAutoSalary { job: Job::Farmer };
    costs(&mut w, Good::Grain, market::PRICES.0);
    let least = w.least_salary(Job::Farmer);
    order(&mut w, on);
    let some_to_spare = least + 1..=least + least.div_ceil(4);
    let enough = some_to_spare.contains(&pay(&w));
    assert!(enough, "always enough to live on: {} {least}", pay(&w));
    costs(&mut w, Good::Grain, 2 * market::COIN);
    order(&mut w, on);
    assert!(pay(&w) > 2 * least);
    // With hardly any money there is no more than that for anybody.
    works(&mut w, 10, BuildingKind::Farm);
    days(&mut w, 2);
    w.set_treasury(0);
    order(&mut w, on);
    let least = w.least_salary(Job::Farmer);
    assert!((least..=least + least.div_ceil(4)).contains(&pay(&w)));
    // What the player sets stays.
    w.set_treasury(1_000_000 * market::COIN);
    let (job, pay_set) = (Job::Farmer, 222);
    order(&mut w, Command::SetSalary { job, pay: pay_set });
    days(&mut w, 20);
    assert!(pay(&w) == pay_set && !w.is_auto_pay(job) && w.is_auto_pay(Job::Builder));
    order(&mut w, on);
    assert!(pay(&w) != pay_set && w.is_auto_pay(job));
}

#[test]
fn farmers_are_kept_on_when_there_is_far_too_much() {
    let mut w = settled();
    order(&mut w, Command::SetAutoSalary { job: Job::Farmer });
    w.add_stock(Good::Grain, PLENTY);
    days(&mut w, 200);
    assert_eq!(w.price(Good::Grain), market::PRICES.0);
    order(
        &mut w,
        Command::SetPosts {
            job: Job::Hunter,
            count: 0,
        },
    );
    order(
        &mut w,
        Command::SetPosts {
            job: Job::Woodcutter,
            count: 0,
        },
    );
    days(&mut w, 5);
    assert_eq!(w.workers(Job::Farmer), 4);
}

#[test]
fn fresh_food_goes_bad_sooner_than_grain_and_drinks_keep() {
    let mut w = Town::with(7, plots(), 0, Stock::new(1000, 1000, 1000));
    w.add_stock(Good::Fruit, 10);
    w.add_stock(Good::Cider, 1000);
    w.step(&[]);
    let left = [Good::Grain, Good::Wood, Good::Meat, Good::Cider].map(|g| has(&w, g));
    assert_eq!(left, [995, 1000, 980, 1000]);
    assert_eq!(w.flow(Good::Meat), (0, 19));
    // Less than one a day adds up.
    days(&mut w, 9);
    assert!((8..10).contains(&has(&w, Good::Fruit)));
}

#[test]
fn automatic_salaries_change_once_a_week() {
    let mut w = settled();
    order(&mut w, Command::SetAutoSalary { job: Job::Farmer });
    w.add_stock(Good::Grain, PLENTY);
    let mut last = w.salary(Job::Farmer);
    let mut changes = Vec::new();
    for _ in 0..70 {
        let day = w.tick;
        days(&mut w, 1);
        if w.salary(Job::Farmer) != last {
            last = w.salary(Job::Farmer);
            changes.push(day);
        }
    }
    assert!(changes.len() > 2, "{changes:?}");
    let on_time = |d: &u64| d.is_multiple_of(market::PAY_DAYS);
    assert!(changes.iter().all(on_time), "{changes:?}");
}

/// What all have together: the treasury, the people and the merchants.
fn all_money(c: &county::County) -> u32 {
    let people: u32 = c.towns.iter().map(Town::purses).sum();
    let merchants: u32 = c.merchants().iter().map(|m| m.purse).sum();
    c.towns[0].treasury() + people + merchants
}

fn all_of(c: &county::County, g: Good) -> u32 {
    let there: u32 = c.towns.iter().map(|t| t.stock().get(g)).sum();
    there + c.merchants().iter().map(|m| m.cargo.get(g)).sum::<u32>()
}

/// Two villages: meat is cheap in the first, which has plenty, and dear in the second, which has none.
fn cheap_and_dear() -> county::County {
    let mut c = two();
    assert_eq!(c.merchants().len(), 1, "one comes with each new village");
    c.towns[0].add_stock(Good::Meat, 5_000);
    let gone = has(&c.towns[1], Good::Meat);
    c.towns[1].take_stock(Good::Meat, gone);
    costs(&mut c.towns[0], Good::Meat, market::PRICES.0);
    costs(&mut c.towns[1], Good::Meat, market::PRICES.1);
    c
}

#[test]
fn merchants_take_goods_from_where_they_are_cheap_to_where_they_are_dear() {
    use merchants::CARRIES;
    let mut c = cheap_and_dear();
    assert_eq!(
        c.merchants()[0].is_in(),
        Some(1),
        "it starts in the new one"
    );
    let (mut taken, mut brought) = (0, 0);
    for _ in 0..60 {
        let before = c.merchants()[0];
        for d in c.step().deals {
            assert!(d.coins > 0);
            let n = d.goods.get(Good::Meat);
            match (d.village, d.bought) {
                (0, true) => taken += n,
                (1, false) => brought += n,
                other => assert_eq!(n, 0, "meat the wrong way: {other:?}"),
            }
        }
        let m = c.merchants()[0];
        assert!(m.load() <= CARRIES && m.purse <= merchants::MERCHANTS_PURSE);
        // They go the whole way, a day at a time.
        assert!(before.left == 0 || m.left == before.left - 1);
    }
    assert!(brought > 0 && (brought..=brought + CARRIES).contains(&taken));
}

#[test]
fn merchants_leave_a_village_what_it_needs() {
    let mut c = two();
    for (good, needs) in county::FOUNDING_GOODS {
        costs(&mut c.towns[0], good, market::PRICES.0);
        costs(&mut c.towns[1], good, market::PRICES.1);
        let has = has(&c.towns[0], good);
        c.towns[0].take_stock(good, has.saturating_sub(needs));
    }
    let mut been = Vec::new();
    for _ in 0..40 {
        let sold = c.step().deals;
        been.extend(c.merchants()[0].is_in());
        let took = |g| {
            sold.iter()
                .any(|d| d.village == 0 && d.bought && d.goods.get(g) > 0)
        };
        assert!(!took(Good::Grain) && !took(Good::Wood), "{sold:?}");
    }
    // With nothing to trade they still go about.
    assert!(been.contains(&0) && been.contains(&1));
}

#[test]
fn trade_makes_and_loses_no_money_or_goods() {
    let mut c = cheap_and_dear();
    let (money, crafts) = (all_money(&c), all_of(&c, Good::Crafts));
    for _ in 0..80 {
        let people: u32 = c.towns.iter().map(Town::population).sum();
        c.step();
        let now: u32 = c.towns.iter().map(Town::population).sum();
        assert_eq!(people, now, "or money would come and go with them");
        assert_eq!(all_money(&c), money);
        assert_eq!(all_of(&c, Good::Crafts), crafts);
    }
    let (sold, bought) = c.towns.iter().fold((0, 0), |n, t| {
        (n.0 + t.books().sold, n.1 + t.books().bought)
    });
    assert!(sold < money && bought < money);
}

#[test]
fn a_poor_treasury_buys_nothing_from_merchants() {
    let mut c = cheap_and_dear();
    c.towns.iter_mut().for_each(|t| t.set_treasury(0));
    for t in &mut c.towns {
        // So that nobody spends anything either.
        t.groups.iter_mut().for_each(|(_, g)| g.purse = 0);
    }
    let m = &mut c.merchants[0];
    m.cargo = Stock::default().with(Good::Crafts, 20);
    (m.from, m.to, m.days, m.left) = (0, 1, 1, 1);
    assert_eq!(c.step().deals, []);
    assert_eq!(
        (c.merchants[0].is_in(), c.merchants[0].load()),
        (Some(1), 20)
    );
}

/// All that a parcel can have.
fn everything() -> Resources {
    let all = Resource::ALL.into_iter();
    all.fold(Resources::default(), Resources::and)
}

/// So many plots in the village and 30 fields.
fn many_plots(village: u32) -> impl Iterator<Item = Plot> {
    (0..village + 30).map(move |n| Plot {
        id: PlotId(n),
        ground: if n < village {
            Ground::Village
        } else {
            Ground::Field
        },
        at: (0, 0),
        trees: Permille::new(700),
        within: None,
        spare_m2: 0,
    })
}

#[test]
fn a_neighbour_lives_on_for_years_whatever_its_parcel_has() {
    for (resources, room) in [(everything(), 24), (Resources::default(), 40)] {
        let mut c = county::County::new(village());
        let k = c.add_neighbour(Town::settled(9, many_plots(room), resources), 900);
        assert_eq!(c.towns[k].population(), settled::PEOPLE);
        for _ in 0..1000 {
            let events = c.step().events;
            assert!(!events.contains(&(k, Event::Left)), "{}", c.towns[k].tick);
            assert!(!c.towns[k].is_broke());
        }
        let t = &c.towns[k];
        assert_eq!(t.population(), settled::PEOPLE);
        assert!(t.happiness() >= Permille::new(500), "{:?}", t.happiness());
        assert!(t.treasury() > 300 * market::COIN);
    }
}

#[test]
fn a_neighbour_is_no_village_of_the_players() {
    use county::{FoundError, SendError};
    let mut c = two();
    let k = c.add_neighbour(Town::settled(9, many_plots(30), everything()), 900);
    assert_eq!([0, 1, k].map(|k| c.is_players(k)), [true, true, false]);
    assert_eq!(c.can_found(k), Err(FoundError::NotYours));
    let unasked = Err(SendError::NotAskedFor { left: 0 });
    assert_eq!(c.send(0, k, Good::Meat, 1), unasked);
    let theirs = c.send(k, 0, Good::Meat, 1);
    assert_eq!(theirs, Err(SendError::NowhereToSend));
    // Its merchant starts out with the player.
    assert_eq!(
        c.merchants().last().and_then(merchants::Merchant::is_in),
        Some(0)
    );
    c.towns[0].add_stock(Good::Tools, 3);
    c.towns[k].set_treasury(123_456);
    c.towns[k].reach(Stage::Townsfolk);
    c.step();
    assert_eq!(c.towns[0].treasury(), c.towns[1].treasury());
    assert_ne!(c.towns[0].treasury(), c.towns[k].treasury());
    assert_eq!(c.towns[0].stage(), Stage::Peasants);
}

#[test]
fn a_neighbour_in_need_finds_a_little_and_piles_nothing_up() {
    let mut c = county::County::new(village());
    let k = c.add_neighbour(Town::settled(9, many_plots(40), everything()), 900);
    c.towns[k].set_treasury(0);
    let grain = has(&c.towns[k], Good::Grain);
    c.towns[k].take_stock(Good::Grain, grain);
    c.towns[k].add_stock(Good::Cider, 50_000);
    for _ in 0..200 {
        c.step();
    }
    let t = &c.towns[k];
    assert!(t.population() > 40, "{}", t.population());
    assert!(t.treasury() > 100 * market::COIN && !t.is_broke());
    assert!(has(t, Good::Grain) > 200 && has(t, Good::Cider) <= 2_500);
}

#[test]
fn salaries_go_by_what_the_market_asks_for_a_meal() {
    // The idle gather grain and buy only what is dear, which makes a meal dearer for all.
    let mut w = settled();
    w.add_people(20);
    set(&mut w, Job::Farmer, 1);
    set(&mut w, Job::Woodcutter, 1);
    w.add_stock(Good::Grain, 5_000);
    w.add_stock(Good::Meat, 5_000);
    costs(&mut w, Good::Meat, market::PRICES.1);
    let living = w.living()[Class::Peasant as usize];
    // With just that much they can have their meal and their share of a fire.
    for (_, g) in w.groups.iter_mut() {
        g.purse = g.amount * living;
    }
    for b in w.shop(&w.stock()).baskets {
        assert_eq!((b.fed, b.warm), (Permille::ONE, Permille::ONE), "{b:?}");
    }
}

#[test]
fn a_village_can_be_founded_past_a_neighbour() {
    let mut w = settled();
    w.add_people(20);
    w.add_stock(Good::Wood, 500);
    w.add_stock(Good::Grain, 500);
    let mut c = county::County::new(w);
    let k = c.add_neighbour(Town::settled(9, many_plots(30), everything()), 900);
    let none = Resources::default();
    let nowhere = c.found(0, Some(9), 3, plots(), none, 600);
    assert_eq!(nowhere, Err(county::FoundError::UnknownVillage));
    let people = c.towns[k].population();
    assert_eq!(c.found(0, Some(k), 3, plots(), none, 600), Ok(2));
    assert_eq!(c.way(0, 2), Some((vec![0, k, 2], 1_500)));
    assert_eq!(c.towns[k].population(), people, "its own stay");
    assert_eq!(c.towns[2].population(), FIRST_PEOPLE);
}

/// A village where all have work, and a church with two posts that nobody has taken.
fn no_priests() -> Town {
    let mut w = settled();
    w.set_treasury(100_000 * market::COIN);
    w.add_stock(Good::Grain, 3_000);
    w.add_stock(Good::Wood, 3_000);
    set(&mut w, Job::Farmer, 0);
    works(&mut w, 4, BuildingKind::Church);
    set(&mut w, Job::Priest, 0);
    set(&mut w, Job::Farmer, 4);
    let left = w.idle();
    set(&mut w, Job::Hunter, left);
    for job in [Job::Farmer, Job::Hunter, Job::Woodcutter] {
        order(&mut w, Command::SetSalary { job, pay: 900 });
    }
    order(&mut w, Command::SetAutoSalary { job: Job::Priest });
    set(&mut w, Job::Priest, 2);
    assert_eq!((w.idle(), w.workers(Job::Priest)), (0, 0));
    w
}

#[test]
fn a_subsidised_job_pays_what_it_takes_to_fill_it() {
    let job = Job::Priest;
    let mut without = no_priests();
    days(&mut without, 5);
    assert_eq!(without.workers(job), 0, "others pay far more");
    let mut w = no_priests();
    let fair = w.salary(job);
    order(&mut w, Command::SetSubsidy { job, on: true });
    assert!(w.is_subsidised(job) && w.is_auto_pay(job));
    assert!(
        w.salary(job) > 900 && w.salary(job) < 950,
        "no more than it takes"
    );
    days(&mut w, 5);
    assert_eq!(w.workers(job), 2);
    // They stay, whatever others offer later.
    for (day, pay) in [(3, 1_500), (9, 2_000), (30, 1_200)] {
        order(
            &mut w,
            Command::SetSalary {
                job: Job::Hunter,
                pay,
            },
        );
        for _ in 0..day {
            w.step(&[]);
            assert_eq!(w.workers(job), 2);
        }
    }
    order(&mut w, Command::SetSubsidy { job, on: false });
    assert!(w.is_auto_pay(job) && w.salary(job) <= fair * 2);
}

#[test]
fn a_subsidy_costs_nothing_that_it_need_not() {
    let mut w = settled();
    w.add_people(3);
    let job = Job::Woodcutter;
    order(&mut w, Command::SetAutoSalary { job });
    let fair = w.salary(job);
    order(&mut w, Command::SetSubsidy { job, on: true });
    assert_eq!(
        w.salary(job),
        fair,
        "all its posts are filled, and no other is open"
    );
    order(&mut w, Command::SetSalary { job, pay: 300 });
    assert!(!w.is_subsidised(job), "the player has set it");
    // Two that are subsidised do not outbid each other.
    let mut w = no_priests();
    for job in [Job::Priest, Job::Hunter] {
        order(&mut w, Command::SetSubsidy { job, on: true });
    }
    set(&mut w, Job::Hunter, 3);
    days(&mut w, 60);
    let most = 1_100;
    assert!(
        [Job::Priest, Job::Hunter]
            .iter()
            .all(|j| w.salary(*j) < most)
    );
}

#[test]
fn peasants_enjoy_crafts_and_do_not_miss_them() {
    let mut w = settled();
    w.add_stock(Good::Grain, PLENTY);
    w.add_stock(Good::Wood, PLENTY);
    let mut without = w.clone();
    w.add_stock(Good::Crafts, 1_000);
    let people = w.population();
    let before = has(&w, Good::Crafts);
    w.step(&[]);
    assert_eq!(has(&w, Good::Crafts), before - people, "one each");
    days(&mut w, 40);
    days(&mut without, 40);
    assert_eq!(w.need_of(Class::Peasant, Need::Crafts), Permille::ONE);
    assert_eq!(without.need_of(Class::Peasant, Need::Crafts).get(), 0);
    let [with, without] = [&w, &without].map(|w| w.happiness().get());
    assert_eq!(with, without + 50);
    // They only spend a little on them: those with 5 coins left buy them for half a coin.
    let people = w.population();
    let mut buys = |price| {
        costs(&mut w, Good::Crafts, price);
        for good in [Good::Grain, Good::Wood] {
            costs(&mut w, good, market::PRICES.0);
        }
        for (_, g) in w.groups.iter_mut() {
            g.purse = g.amount * 550;
        }
        w.shop(&w.stock()).crafts
    };
    assert_eq!(buys(market::COIN / 10), people);
    assert_eq!(buys(market::COIN / 2), people);
    assert!(buys(market::COIN) <= people * 6 / 10 && buys(market::COIN) > 0);
}

#[test]
fn townsfolk_get_the_crafts_first() {
    let mut w = risen(4);
    rich(&mut w);
    w.add_people(6);
    rich(&mut w);
    let mut stock = w.stock();
    let folk = w.of_class(Class::Townsfolk);
    assert!(folk > 0 && w.of_class(Class::Peasant) > 0);
    stock.take(Good::Crafts, stock.get(Good::Crafts));
    stock.add(Good::Crafts, folk);
    let shopping = w.shop(&stock);
    assert_eq!(shopping.crafts, folk);
    assert_eq!(shopping.crafts_wanted, w.population());
    for b in shopping.baskets {
        let all = b.kind.class == Class::Townsfolk;
        assert_eq!(b.crafts == Permille::ONE, all);
    }
}

/// The village, where the first field has two small plots in it (14 and 15).
fn with_small_plots() -> Town {
    let mut w = village();
    for i in [14, 15] {
        let e = w.spawn();
        let p = Plot {
            id: PlotId(i),
            ground: Ground::Village,
            at: (2000, 40),
            trees: Permille::ZERO,
            within: Some(PlotId(10)),
            spare_m2: 0,
        };
        w.plots.insert(e, p);
    }
    w.reach(Stage::Townsfolk);
    w.add_stock(Good::Stone, 100);
    w.add_stock(Good::Wood, 1000);
    w
}

/// Puts up a building at once, paid for as usual.
fn put_up(w: &mut Town, plot: u32, kind: BuildingKind) {
    let plot = PlotId(plot);
    order(w, Command::Build { plot, kind });
    let (e, mut b) = w.building_on(plot).expect("just started");
    b.work = kind.labour();
    w.buildings.insert(e, b);
}

#[test]
fn an_urbanised_field_has_room_for_other_buildings() {
    let mut w = with_small_plots();
    let small = PlotId(14);
    let house = Command::Build {
        plot: small,
        kind: BuildingKind::House,
    };
    let locked = Err(CommandError::NotUrban(small));
    assert_eq!(w.apply(&house), locked);
    let field = PlotId(10);
    let kind = BuildingKind::Urban;
    order(&mut w, Command::Build { plot: field, kind });
    assert_eq!(w.stock().get(Good::Stone), 100 - kind.stone());
    assert_eq!(w.apply(&house), locked, "not before it is finished");
    order(&mut w, Command::Demolish { plot: field });

    put_up(&mut w, 10, kind);
    assert_eq!(w.apply(&house), Ok(()));
    let farm = BuildingKind::Farm;
    let plot = PlotId(15);
    let wrong = Err(CommandError::WrongGround(Ground::Field));
    assert_eq!(w.apply(&Command::Build { plot, kind: farm }), wrong);
}

#[test]
fn an_urbanised_field_only_goes_once_its_plots_are_empty() {
    let mut w = with_small_plots();
    let plot = PlotId(10);
    put_up(&mut w, 10, BuildingKind::Urban);
    let small = PlotId(15);
    let kind = BuildingKind::House;
    order(&mut w, Command::Build { plot: small, kind });
    let clear = Command::Demolish { plot };
    assert_eq!(w.apply(&clear), Err(CommandError::SmallPlotsTaken(plot)));
    order(&mut w, Command::Demolish { plot: small });
    assert_eq!(w.apply(&clear), Ok(()));
    assert!(!w.has_plot(small));
    // It is a field like any other again.
    let kind = BuildingKind::Farm;
    order(&mut w, Command::Build { plot, kind });
}

#[test]
fn a_field_without_small_plots_cannot_be_urbanised() {
    let mut w = with_small_plots();
    let plot = PlotId(11);
    let kind = BuildingKind::Urban;
    let why = CommandError::NoSmallPlots(plot);
    assert_eq!(w.apply(&Command::Build { plot, kind }), Err(why));
}

#[test]
fn merchants_bring_what_a_village_asks_for_and_would_not_get() {
    let run = |ask: u32| {
        let mut c = two();
        c.towns[0].add_stock(Good::Iron, 300);
        assert!(c.ask(1, Good::Iron, ask));
        let money = all_money(&c);
        let mut paid = 0;
        for _ in 0..60 {
            for d in c.step().deals {
                if d.village == 1 && !d.bought {
                    paid += d.coins;
                }
            }
        }
        assert_eq!(all_money(&c), money);
        assert_eq!(all_of(&c, Good::Iron), 300);
        (c, paid)
    };
    let (c, _) = run(0);
    assert_eq!(
        has(&c.towns[1], Good::Iron),
        0,
        "nobody there has use for it"
    );
    let (c, paid) = run(70);
    assert_eq!(has(&c.towns[1], Good::Iron), 70, "as much as it asked for");
    assert!(paid >= 70 * (market::FIRST_PRICE + requests::EXTRA));
    assert_eq!(c.requests(), [], "and then it asks no more");
}

#[test]
fn a_village_can_change_its_mind_and_keeps_what_it_asks_for() {
    let mut c = two();
    c.towns[0].add_stock(Good::Iron, 300);
    assert!(c.to_spare(0)[Good::Iron as usize] > 0);
    assert!(c.ask(0, Good::Iron, 20) && c.ask(0, Good::Iron, 9_999));
    assert_eq!(c.requests().len(), 1);
    assert_eq!(c.requests()[0].amount, requests::MOST_ASKED);
    assert_eq!(c.to_spare(0)[Good::Iron as usize], 0);
    let hash = c.state_hash();
    assert!(c.ask(0, Good::Iron, 0));
    assert_eq!(c.requests(), []);
    assert_ne!(c.state_hash(), hash);
    let k = c.add_neighbour(Town::settled(9, many_plots(30), everything()), 900);
    assert!(!c.ask(k, Good::Iron, 10) && !c.ask(99, Good::Iron, 10));
}

/// A village with a trading post, and a neighbour that has come to ask for something.
fn asked_by_a_neighbour() -> (county::County, requests::Request) {
    let mut c = two();
    c.merchants.clear();
    let k = c.add_neighbour(Town::settled(9, many_plots(30), Resources::default()), 900);
    c.merchants.clear();
    for _ in 0..60 {
        if let Some(r) = c.step().asked.first() {
            assert_eq!(r.village, k);
            return (c, *r);
        }
    }
    panic!("it asks for nothing");
}

#[test]
fn a_neighbour_asks_for_what_it_is_short_of_and_pays_for_it() {
    use county::SendError;
    let (mut c, r) = asked_by_a_neighbour();
    assert!(r.amount >= 10 && r.pays > c.towns[r.village].price(r.good));
    c.towns[0].add_stock(r.good, 500);
    let other = Good::ALL
        .into_iter()
        .find(|g| c.request(r.village, *g).is_none());
    let other = other.expect("it does not ask for everything");
    c.towns[0].add_stock(other, 1);
    let no = |left| Err(SendError::NotAskedFor { left });
    assert_eq!(c.send(0, r.village, other, 1), no(0));
    assert_eq!(c.send(0, r.village, r.good, r.amount + 1), no(r.amount));

    let theirs = c.towns[r.village].treasury();
    assert_eq!(c.send(0, r.village, r.good, r.amount), Ok(()));
    let due = r.amount * r.pays;
    assert_eq!(c.towns[r.village].treasury(), theirs - due, "it is put by");
    assert_eq!(c.send(0, r.village, r.good, 1), no(0), "it is on its way");
    // It goes in parts if a road does not carry it all in a day, each with its own share.
    let (mut paid, mut came) = (0, 0);
    for _ in 0..60 {
        for s in c.step().delivered {
            assert_eq!(s.pays, s.amount * r.pays);
            assert_eq!(c.towns[0].books().sold, s.pays);
            (paid, came) = (paid + s.pays, came + s.amount);
        }
    }
    assert_eq!((paid, came), (due, r.amount));
    assert_eq!(c.towns[0].treasury(), c.towns[1].treasury());
    assert!(c.request(r.village, r.good).is_none());
}

#[test]
fn merchants_answer_a_neighbour_too() {
    let (mut c, r) = asked_by_a_neighbour();
    c.towns[0].add_stock(r.good, 2_000);
    c.merchants.push(merchants::Merchant::new(r.village, 0, 5));
    let mut brought = 0;
    for _ in 0..25 {
        for d in c.step().deals {
            if d.village == r.village && !d.bought {
                brought += d.goods.get(r.good);
            }
        }
    }
    assert!(brought >= r.amount, "{brought} of {}", r.amount);
}

#[test]
fn a_neighbour_that_cannot_pay_gets_nothing() {
    let (mut c, r) = asked_by_a_neighbour();
    c.towns[0].add_stock(r.good, 500);
    c.towns[r.village].set_treasury(0);
    let sent = c.send(0, r.village, r.good, r.amount);
    assert_eq!(sent, Err(county::SendError::CannotPay));
    assert_eq!(c.shipments(), []);
}
