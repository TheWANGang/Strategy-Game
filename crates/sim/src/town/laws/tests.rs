use super::super::crown::tests::{five, kingdom, supply};
use super::super::loyalty::Reason;
use super::super::region::Cause;
use super::super::region::tests::regions;
use super::super::{Building, Town};
use super::*;

fn live(c: &mut County, days: u64) {
    for _ in 0..days {
        supply(c);
        c.step();
    }
}

fn counts(c: &County, town: usize) -> i32 {
    let why = c.why(town);
    why.iter().find(|w| w.0 == Reason::Laws).map_or(0, |w| w.1)
}

/// The same, when everybody has taken to a law and it could be taken back.
fn under(mut c: County, law: Law) -> County {
    c.make_law(law).expect("room for it");
    for t in &mut c.towns {
        t.tick += LAW_STANDS_DAYS;
    }
    c.pass_word();
    c
}

#[test]
fn only_a_crown_makes_laws_and_only_a_few() {
    let mut c = five();
    assert_eq!(c.make_law(Law::GuildRights), Err(LawError::NoCrown));
    let mut c2 = kingdom();
    assert_eq!(c2.make_law(Law::GuildRights), Ok(()));
    assert_eq!(c2.make_law(Law::GuildRights), Err(LawError::Stands));
    assert_eq!(c2.make_law(Law::GrainReserve), Ok(()));
    let before = c2.state_hash();
    let most = MOST_LAWS;
    assert_eq!(
        c2.make_law(Law::FreeMovement),
        Err(LawError::TooMany { most })
    );
    assert_eq!(c2.state_hash(), before);
    c.raise_crown("Westmark", 0, 0).expect("towns enough");
    assert_eq!(c.make_law(Law::GuildRights), Ok(()));
}

#[test]
fn people_take_to_a_law_slowly_and_it_cannot_be_taken_back_soon() {
    let mut c = kingdom();
    c.make_law(Law::LocalCustoms).expect("room for it");
    assert_eq!(c.taken_to(Law::LocalCustoms), Permille::ZERO);
    assert_eq!(counts(&c, 1), 0);
    live(&mut c, u64::from(LAW_TAKES_DAYS) / 2);
    assert_eq!(c.taken_to(Law::LocalCustoms), Permille::new(500));
    let half = counts(&c, 1);
    live(&mut c, u64::from(LAW_TAKES_DAYS) / 2);
    assert_eq!(counts(&c, 1), c.for_law(1, Law::LocalCustoms));
    assert_eq!(counts(&c, 1), half * 2);
    assert!(matches!(
        c.unmake_law(Law::LocalCustoms),
        Err(LawError::TooSoon { .. })
    ));
    live(&mut c, LAW_STANDS_DAYS - u64::from(LAW_TAKES_DAYS));
    assert_eq!(c.unmake_law(Law::LocalCustoms), Ok(()));
    assert_eq!(counts(&c, 1), 0);
    assert_eq!(c.unmake_law(Law::LocalCustoms), Err(LawError::DoesNotStand));
}

#[test]
fn every_law_has_those_who_mind_it() {
    let mut c = regions();
    let [a, b] = [c.regions()[0].seat, c.regions()[1].seat];
    c.call_region(a, Some(Calling::Breadbasket));
    c.call_region(b, Some(Calling::Forge));
    assert!(c.for_law(a, Law::GrainReserve) < 0);
    assert!(c.for_law(b, Law::GuildRights) > 0);
    assert!(c.for_law(a, Law::GuildRights) < 0);
    c.call_region(b, Some(Calling::Market));
    assert!(c.for_law(b, Law::FreeMovement) > 0);
    let far = |k: usize| c.for_law(k, Law::LocalCustoms);
    assert!(far(1) < 0 && far(9) > 0);
}

#[test]
fn guilds_make_more_and_others_less() {
    let plain = kingdom();
    let c = under(plain.clone(), Law::GuildRights);
    let of = |c: &County, job: Job| c.towns[1].called_to(job);
    assert_eq!(
        (of(&plain, Job::Crafter), of(&plain, Job::Farmer)),
        (100, 100)
    );
    assert_eq!(of(&c, Job::Crafter), GUILDS_MAKE);
    assert_eq!(of(&c, Job::Farmer), OTHERS_MAKE);
}

#[test]
fn with_their_own_customs_regions_pay_less_and_are_calmer() {
    let plain = regions();
    let c = under(plain.clone(), Law::LocalCustoms);
    let dues = |c: &County| c.towns[1].hands_over();
    assert_eq!((dues(&plain), dues(&c)), (100, CUSTOMS_DUES));
    let seat = c.regions()[0].seat;
    let calms = |c: &County| {
        let why = c.why_unrest(seat);
        why.iter().find(|w| w.0 == Cause::Laws).map_or(0, |w| w.1)
    };
    assert_eq!((calms(&plain), calms(&c)), (0, -CUSTOMS_CALM));
}

#[test]
fn a_reserve_is_filled_in_good_times_and_opened_in_bad() {
    let mut c = under(kingdom(), Law::GrainReserve);
    live(&mut c, 100);
    let has = c.reserve(1);
    assert!(has > 0 && has <= c.towns[1].population() * RESERVE_HOLDS_DAYS);
    for g in Good::FOOD {
        let all = c.towns[1].stock().get(g);
        assert!(c.towns[1].take_stock(g, all));
    }
    c.abide();
    assert!(c.reserve(1) < has);
    assert_eq!(c.towns[1].stock().get(Good::Grain), has - c.reserve(1));
    let all: u32 = c.reserve(1) + c.towns[1].stock().get(Good::Grain);
    c.unmake_law(Law::GrainReserve).expect("long ago");
    assert_eq!(c.towns[1].stock().get(Good::Grain), all, "none is lost");
}

#[test]
fn a_town_that_leaves_takes_its_reserve_along() {
    let mut c = under(kingdom(), Law::GrainReserve);
    live(&mut c, 50);
    let (put_by, has) = (c.reserve(4), c.towns[4].stock().get(Good::Grain));
    assert!(put_by > 0 && c.let_go(4));
    c.abide();
    assert_eq!(c.reserve(4), 0);
    assert_eq!(c.towns[4].stock().get(Good::Grain), has + put_by);
}

#[test]
fn people_go_where_it_is_better_and_nobody_is_lost() {
    let mut c = under(kingdom(), Law::FreeMovement);
    // Many without a bed in one, and more beds than people in another.
    c.towns[2].add_people(MOVES_FROM);
    live(&mut c, 20);
    let all: Vec<_> = c.towns[1].plots.iter().map(|p| p.0).collect();
    let free = all.into_iter().find(|e| !c.towns[1].is_taken(*e));
    let plot = free.expect("room");
    let (house, work) = (c.towns[1].spawn(), BuildingKind::House.labour());
    let kind = BuildingKind::House;
    c.towns[1]
        .buildings
        .insert(house, Building { kind, plot, work });
    let of = |c: &County| c.towns.iter().map(Town::population).collect::<Vec<_>>();
    let before = of(&c);
    let happy: Vec<Permille> = c.towns.iter().map(Town::happiness).collect();
    c.go_where_it_is_better();
    let after = of(&c);
    let lost = (0..5).find(|k| after[*k] < before[*k]);
    let won = (0..5).find(|k| after[*k] > before[*k]);
    let (Some(lost), Some(won)) = (lost, won) else {
        panic!("nobody went: {before:?} {happy:?}")
    };
    assert!(happy[won] > happy[lost]);
    assert_eq!(after.iter().sum::<u32>(), before.iter().sum::<u32>());
}

#[test]
fn laws_fall_with_the_crown() {
    let mut c = under(kingdom(), Law::GuildRights);
    for k in 2..5 {
        assert!(c.let_go(k));
    }
    live(&mut c, 2);
    assert!(c.crown().is_none() && c.laws().is_empty());
    assert_eq!(c.towns[1].called_to(Job::Crafter), 100);
}
