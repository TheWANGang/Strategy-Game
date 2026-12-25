use super::super::hall::tests::{kept, land, order, plots};
use super::super::hall::{Pace, ROOM_DAYS};
use super::super::{BuildingKind, Command, Town};
use super::*;

/// Three towns of the player's: the first has a mayor, the second a keeper with no page yet and
/// the third nobody.
pub(in crate::town) fn three(governor: [Trait; 2]) -> County {
    let mut c = County::new(kept(1, governor, &Duty::ALL));
    let own = kept(2, [Trait::Devout, Trait::Woods], &[]);
    let mut nobody = kept(3, [Trait::Devout, Trait::Woods], &[]);
    order(&mut nobody, Command::Dismiss);
    c.towns.extend([own, nobody]);
    for _ in 0..=ROOM_DAYS {
        c.towns[0].step(&[]);
    }
    // They are all on the same day.
    let tick = c.towns[0].tick;
    for t in &mut c.towns[1..] {
        t.tick = tick;
    }
    c.join(0, 1, 900);
    c.join(1, 2, 900);
    c
}

#[test]
fn a_mayor_given_other_towns_is_their_governor() {
    let mut c = three([Trait::Thrifty, Trait::Mason]);
    assert_eq!(c.title(0), Some(Title::Mayor));
    assert_eq!(c.give(1, 0), Ok(()));
    assert_eq!(c.give(2, 0), Ok(()));
    assert_eq!(c.title(0), Some(Title::Governor));
    assert_eq!((c.governs(0), c.governed_from(2)), (vec![1, 2], Some(0)));
    for k in [1, 2] {
        let h = c.towns[k].hall().expect("a hall");
        assert!(Duty::ALL.into_iter().all(|d| h.keeps(d)));
        let runs = c.towns[k].runs_it().expect("somebody");
        assert_eq!(runs.traits, [Trait::Thrifty, Trait::Mason]);
        assert_eq!(runs.name, h.keeper().expect("somebody").name);
    }
    let events = c.step().events;
    assert!(events.contains(&(0, Event::BecameGovernor)));

    assert!(c.take_from_governor(1));
    assert!(!c.take_from_governor(1));
    let own = c.towns[1].runs_it().expect("somebody").traits;
    assert_eq!(own, [Trait::Devout, Trait::Woods]);
    assert_eq!(c.governs(0), [2]);
}

#[test]
fn only_a_mayor_governs_and_only_the_players_towns() {
    let mut c = three([Trait::Thrifty, Trait::Mason]);
    let neighbour = c.add_neighbour(Town::found(9, plots()).with_resources(land()), 900);
    let before = c.state_hash();
    assert_eq!(c.give(0, 0), Err(GovernError::SameTown));
    assert_eq!(c.give(2, 1), Err(GovernError::NoMayor));
    assert_eq!(c.give(neighbour, 0), Err(GovernError::NotYours));
    assert_eq!(c.give(9, 0), Err(GovernError::NotYours));
    let hall = c.towns[2].finished(BuildingKind::GuildHall).next();
    let hall = hall.expect("a hall").1.plot;
    let plot = c.towns[2].plots.get(hall).expect("a plot").id;
    let mut bare = c.clone();
    order(&mut bare.towns[2], Command::Demolish { plot });
    assert_eq!(bare.give(2, 0), Err(GovernError::NoHall));
    assert_eq!(c.state_hash(), before);
    c.give(1, 0).expect("given");
    assert_eq!(c.give(2, 1), Err(GovernError::NoMayor));
    assert_eq!(c.give(0, 1), Err(GovernError::NoMayor));
}

#[test]
fn a_governor_who_is_not_mayor_at_home_has_no_say() {
    let mut c = three([Trait::Thrifty, Trait::Mason]);
    c.give(1, 0).expect("given");
    let page = |on| Command::HandOver {
        duty: Duty::Work,
        on,
    };
    order(&mut c.towns[0], page(false));
    c.step();
    assert_eq!((c.governed_from(1), c.given_to(1)), (None, Some(0)));
    assert_eq!(c.title(0), Some(Title::Steward));
    let own = c.towns[1].runs_it().expect("somebody").traits;
    assert_eq!(own, [Trait::Devout, Trait::Woods]);
    order(&mut c.towns[0], page(true));
    c.step();
    assert_eq!(c.title(0), Some(Title::Governor));
}

#[test]
fn the_hall_grows_a_wing_in_time() {
    let mut c = three([Trait::Thrifty, Trait::Mason]);
    c.give(1, 0).expect("given");
    let mut wings = 0;
    for day in 1..=WING_DAYS + 5 {
        let grew = c.step().events.contains(&(0, Event::HallGrewWing));
        assert_eq!(grew, day == WING_DAYS);
        wings += u32::from(grew);
    }
    assert_eq!(wings, 1);
    assert_eq!(c.towns[1].pace(), Pace::Quick);
    assert_eq!(c.towns[2].pace(), Pace::Usual);
    assert_eq!(c.towns[0].hall().expect("a hall").wing(), Permille::ONE);
}

#[test]
fn a_village_founded_from_the_province_is_part_of_it() {
    let mut c = three([Trait::Thrifty, Trait::Mason]);
    c.joins_province(3, 0);
    assert_eq!(c.given_to(3), None);
    c.give(1, 0).expect("given");
    c.joins_province(3, 1);
    c.joins_province(4, 0);
    assert_eq!((c.given_to(3), c.given_to(4)), (Some(0), Some(0)));
}
