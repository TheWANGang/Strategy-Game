use super::super::hall::tests::{land as rich, plots as inland};
use super::super::lanes::tests::dock;
use super::super::transport::tests::towns;
use super::super::{BuildingKind, Command, Ground, PlotId};
use super::*;

const SHORE: PlotId = PlotId(60);

/// Land for a village with a place for a dock.
fn plots() -> impl Iterator<Item = Plot> {
    let shore = |p: Plot| Plot {
        id: SHORE,
        ground: Ground::Shore,
        ..p
    };
    inland().chain(inland().take(1).map(shore))
}

/// A town with a dock and plenty of everything, and settlers about to leave it.
fn port() -> County {
    let mut c = towns(1);
    dock(&mut c.towns[0]);
    c.towns[0].add_people(FIRST_PEOPLE * 3);
    for (g, n) in embarking_goods() {
        c.towns[0].add_stock(g, n);
    }
    c
}

/// Settlers land after a voyage of 3 km.
fn landed() -> County {
    let mut c = port();
    c.embark(0, 5, 3_000).expect("they go");
    while c.lands().is_none() {
        c.step();
    }
    c.land(0, 5, plots(), rich()).expect("ashore");
    c
}

fn people(c: &County) -> u32 {
    let at_sea: u32 = c.voyages().iter().map(Voyage::people).sum();
    at_sea + c.towns.iter().map(Town::population).sum::<u32>()
}

#[test]
fn it_takes_a_dock_and_a_boat_besides_what_any_village_takes() {
    let mut c = towns(1);
    c.towns[0].add_people(FIRST_PEOPLE * 3);
    c.towns[0].add_stock(Good::Grain, 1_000);
    assert_eq!(c.can_found(0), Ok(()));
    assert_eq!(c.can_embark(0), Err(FoundError::NoDock));
    dock(&mut c.towns[0]);
    let has = c.towns[0].stock().get(Good::Wood);
    let needs = embarking_goods()[1].1;
    assert!(c.towns[0].take_stock(Good::Wood, has) && needs > BOAT_WOOD);
    c.towns[0].add_stock(Good::Wood, needs - 1);
    let before = c.state_hash();
    let good = Good::Wood;
    assert_eq!(
        c.embark(0, 5, 3_000),
        Err(FoundError::NotEnough { good, needs })
    );
    assert_eq!(c.state_hash(), before);
    c.towns[0].add_stock(good, 1);
    assert_eq!(c.embark(0, 5, 3_000), Ok(()));
    assert_eq!(c.towns[0].stock().get(good), 0);
    assert_ne!(c.state_hash(), before);
}

#[test]
fn they_build_a_boat_sail_and_land_and_nobody_is_lost() {
    let mut c = port();
    let had = people(&c);
    c.embark(0, 5, 3_000).expect("they go");
    assert_eq!((people(&c), c.voyages()[0].people()), (had, FIRST_PEOPLE));
    let all = BOAT_DAYS + days_at_sea(3_000);
    for d in (0..all).rev() {
        assert_eq!(c.lands(), None);
        assert_eq!(c.land(0, 5, plots(), rich()), None, "not yet");
        c.step();
        assert_eq!(c.voyages()[0].days(), d);
    }
    // They wait on the beach until there is a village.
    c.step();
    let (tick, had) = (c.towns[0].tick, people(&c));
    let new = c.land(c.lands().expect("there"), 5, plots(), rich());
    assert_eq!((new, people(&c), c.lands()), (Some(1), had, None));
    let t = &c.towns[1];
    assert_eq!((t.population(), t.tick), (FIRST_PEOPLE, tick));
    assert!(
        c.is_players(1)
            && t.buildings
                .iter()
                .any(|(_, b)| b.kind == BuildingKind::House)
    );
    for (g, n) in FOUNDING_GOODS {
        assert_eq!(t.stock().get(g), n);
    }
    assert_eq!((c.away(0, 1), c.road(0, 1)), (None, None), "cut off");
}

#[test]
fn their_boat_sails_as_soon_as_they_have_a_dock() {
    let mut c = landed();
    c.towns[1].add_stock(Good::Grain, 1_000);
    for _ in 0..30 {
        c.step();
    }
    assert_eq!(c.away(0, 1), None);
    let lane = c.lane(0, 1).expect("a lane");
    assert_eq!((lane.boats, lane.is_open()), (1, false));
    let lies = lane.fleet()[0].from;
    assert_eq!(lane.ends[lies], 1, "on their beach");
    let build = Command::Build {
        plot: SHORE,
        kind: BuildingKind::Dock,
    };
    assert_eq!(c.towns[1].apply(&build), Ok(()));
    let days = (0..60).position(|_| {
        c.step();
        c.away(0, 1).is_some()
    });
    assert!(days.is_some(), "eight people can build one");
    c.send(0, 1, Good::Grain, 5).expect("it trades");
    let came = (0..40).any(|_| c.step().delivered.iter().any(|s| s.to == 1));
    assert!(came, "the boat fetches it");
}

#[test]
fn they_come_home_if_there_is_no_land_and_go_on_if_there_is_no_home() {
    let mut c = port();
    let had = (people(&c), c.towns[0].stock().get(Good::Grain));
    c.embark(0, 5, 3_000).expect("they go");
    c.turn_back(0);
    assert_eq!((people(&c), c.towns[0].stock().get(Good::Grain)), had);
    assert!(c.voyages().is_empty());
    c.turn_back(0);

    let mut c = port();
    c.towns.push(c.towns[0].clone());
    c.embark(1, 5, 3_000).expect("they go");
    c.set_neighbour(1, true);
    while c.lands().is_none() {
        c.step();
    }
    let new = c.land(0, 5, plots(), rich()).expect("ashore");
    assert!(c.is_players(new));
}

#[test]
fn a_voyage_is_saved_and_older_saves_have_none() {
    let mut c = port();
    c.embark(0, 5, 3_000).expect("they go");
    (0..8).for_each(|_| _ = c.step());
    let text = serde_json::to_string(&c).expect("it can be written");
    let mut again: County = serde_json::from_str(&text).expect("and read");
    assert_eq!(again.state_hash(), c.state_hash());
    for c in [&mut c, &mut again] {
        while c.lands().is_none() {
            c.step();
        }
        c.land(0, 5, plots(), rich());
        c.step();
    }
    assert_eq!(again.state_hash(), c.state_hash());
}

#[test]
fn a_town_that_is_cut_off_for_long_goes_its_own_way() {
    let mut c = landed();
    let left = (0..400).find(|_| {
        c.step();
        !c.is_players(1)
    });
    assert!(c.towns[1].population() > 0, "they live");
    let day = left.expect("the player is too far away");
    assert!(day > 120, "but there is time to build a dock: {day}");
}
