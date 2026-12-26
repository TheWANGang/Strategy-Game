use super::super::hall::tests::plots;
use super::super::{Building, PlotId};
use super::*;

/// Forty people with a bakery, a brewery and an animal farm, two at work in each, and `grain`.
pub(in crate::town) fn makers(grain: u32) -> Town {
    let mut w = Town::with(1, plots(), 40, Stock::new(grain, 2_000, 0));
    let places = [
        (30, BuildingKind::Bakery, Job::Baker),
        (31, BuildingKind::Brewery, Job::Brewer),
        (40, BuildingKind::AnimalFarm, Job::Herder),
    ];
    for (plot, kind, job) in places {
        let plot = w.plot(PlotId(plot)).expect("a plot").0;
        let b = w.spawn();
        let work = kind.labour();
        w.buildings.insert(b, Building { kind, plot, work });
        w.set_posts(job, 2);
        w.move_some(None, Some(job), 2, |_| true, |k| k.education);
        assert_eq!(w.workers(job), 2);
    }
    w
}

fn set(kind: BuildingKind, a_day: Option<u32>) -> Command {
    let good = Good::Grain;
    Command::SetShare { kind, good, a_day }
}

fn takes(w: &Town, kind: BuildingKind) -> Takes {
    let all = w.split(Good::Grain).work;
    *all.iter().find(|t| t.kind == kind).expect("it takes grain")
}

const GRAIN: [BuildingKind; 3] = [
    BuildingKind::Bakery,
    BuildingKind::Brewery,
    BuildingKind::AnimalFarm,
];

#[test]
fn a_share_is_the_most_a_workplace_gets() {
    let mut w = makers(5_000);
    let before = GRAIN.map(|k| takes(&w, k).now);
    assert!(before.iter().all(|n| *n > 3), "{before:?}");
    assert_eq!(w.apply(&set(BuildingKind::Bakery, Some(3))), Ok(()));
    assert_eq!(takes(&w, BuildingKind::Bakery).now, 3);
    assert_eq!(w.turns_out(Job::Baker), 6);
    // The others go on as they did, as there is enough.
    assert_eq!(GRAIN.map(|k| takes(&w, k).now)[1..], before[1..]);
    let bread = w.stock().get(Good::Bread);
    w.apply(&set(BuildingKind::Bakery, Some(0))).expect("none");
    w.step(&[]);
    assert_eq!(w.stock().get(Good::Bread), bread);
    // And it is left to them again.
    w.apply(&set(BuildingKind::Bakery, None)).expect("theirs");
    assert_eq!(w.share(BuildingKind::Bakery, Good::Grain), None);
    assert!(takes(&w, BuildingKind::Bakery).now > 3);
}

#[test]
fn a_share_comes_before_what_people_put_by() {
    // Two days' worth: nobody would bake or brew.
    let mut w = makers(80);
    assert_eq!(GRAIN.map(|k| takes(&w, k).now), [0; 3]);
    let could = takes(&w, BuildingKind::Brewery).could;
    w.apply(&set(BuildingKind::Brewery, Some(999))).expect("so");
    assert_eq!(takes(&w, BuildingKind::Brewery).now, could);
    assert_eq!(takes(&w, BuildingKind::Bakery).now, 0);
    let mut left_to_them = makers(80);
    left_to_them.step(&[]);
    w.step(&[]);
    let grain = |w: &Town| w.stock().get(Good::Grain);
    assert!(grain(&w) < grain(&left_to_them), "it was brewed");
    // Not more than there is.
    let mut w = makers(2);
    w.apply(&set(BuildingKind::Brewery, Some(999))).expect("so");
    assert_eq!(takes(&w, BuildingKind::Brewery).now, 2);
}

#[test]
fn what_is_foretold_is_what_happens() {
    for shares in [
        [None, None, None],
        [Some(4), None, Some(6)],
        [None, Some(3), Some(0)],
    ] {
        let mut w = makers(3_000);
        for (kind, a_day) in GRAIN.into_iter().zip(shares) {
            w.apply(&set(kind, a_day)).expect("it takes grain");
        }
        let split = w.split(Good::Grain);
        let (made, gone) = w.flow(Good::Grain);
        assert_eq!(split.sum(), gone, "{shares:?}");
        let had = w.stock().get(Good::Grain);
        w.step(&[]);
        let has = w.stock().get(Good::Grain);
        // Less than a whole one is kept for tomorrow.
        assert!((had + made - gone).abs_diff(has) < 5, "{shares:?}: {has}");
    }
}

#[test]
fn trying_a_share_changes_nothing() {
    let w = makers(3_000);
    let as_it_was = w.clone();
    let more = w.if_shared(BuildingKind::Bakery, Good::Grain, Some(2));
    assert!(more.flow(Good::Bread).0 < w.flow(Good::Bread).0);
    assert_eq!(w, as_it_was);
}

#[test]
fn only_what_a_workplace_takes_can_be_shared_out() {
    let mut w = makers(100);
    let (kind, good) = (BuildingKind::Bakery, Good::Iron);
    let a_day = Some(1);
    let refused = w.apply(&Command::SetShare { kind, good, a_day });
    assert_eq!(refused, Err(CommandError::NoUseFor { kind, good }));
}

#[test]
fn a_share_is_part_of_the_state() {
    let mut w = makers(100);
    let was = w.state_hash();
    w.apply(&set(BuildingKind::Bakery, Some(7))).expect("so");
    assert_ne!(w.state_hash(), was);
    let saved = serde_json::to_string(&w).expect("it can be written");
    assert_eq!(serde_json::from_str::<Town>(&saved).expect("read"), w);
}
