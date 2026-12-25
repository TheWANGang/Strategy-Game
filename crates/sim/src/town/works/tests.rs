use super::super::council::{Answer, Matter};
use super::super::crown::tests::{five, kingdom, supply};
use super::super::loyalty::Reason;
use super::super::roads::GREAT_ROADS_GO_FURTHER;
use super::*;

const ROAD: Project = Project {
    work: Work::GreatRoad,
    town: 4,
};
const GRANARY: Project = Project {
    work: Work::Granary,
    town: 1,
};

/// A kingdom of five towns with wood, stone and coins enough.
fn rich() -> County {
    let mut c = kingdom();
    fill(&mut c);
    c
}

fn fill(c: &mut County) {
    supply(c);
    for k in 0..c.towns.len() {
        let has = c.towns[k].stock().get(Good::Stone);
        c.towns[k].add_stock(Good::Stone, 1_000u32.saturating_sub(has));
        c.towns[k].set_treasury(2_000 * 100);
    }
}

/// Lives until the work is over. Returns how many days that took and what became of it.
fn until_done(c: &mut County, supplied: bool) -> (u32, Wrought) {
    for day in 1..600 {
        if supplied {
            fill(c);
        }
        if let Some(w) = c.step().works.first() {
            return (day, *w);
        }
    }
    panic!("never finished: {:?}", c.site());
}

#[test]
fn a_work_takes_a_crown_and_there_is_one_at_a_time() {
    let mut c = five();
    fill(&mut c);
    assert_eq!(c.begin_work(ROAD), Err(WorksError::NoCrown));
    let mut c = rich();
    let before = c.state_hash();
    let to = |work, town| Project { work, town };
    let no = [
        (to(Work::GreatRoad, 0), WorksError::NoTown),
        (to(Work::Granary, 9), WorksError::NoTown),
        (to(Work::Cathedral, 2), WorksError::NoChurch),
    ];
    for (p, why) in no {
        assert_eq!(c.begin_work(p), Err(why), "{p:?}");
    }
    assert_eq!(c.state_hash(), before);
    let had = c.towns[0].treasury();
    c.begin_work(GRANARY).expect("all it takes");
    assert_eq!(c.towns[3].treasury(), had - GRANARY_COINS);
    assert_ne!(c.state_hash(), before);
    assert_eq!(c.begin_work(ROAD), Err(WorksError::Busy));
}

#[test]
fn a_great_road_brings_a_far_town_nearer() {
    let mut c = rich();
    let costs = c.costs_of(ROAD);
    assert_eq!(costs.labour, ROAD_LABOUR_100_M * 4 * 9);
    let (away, thinks) = (c.away(0, 4).expect("a way"), c.leans_to(4));
    c.begin_work(ROAD).expect("all it takes");
    let said = c.work_days(ROAD).expect("some work on it");
    let (days, how) = until_done(&mut c, true);
    assert_eq!(how, Wrought::Finished(ROAD));
    // The towns grow meanwhile.
    assert!(
        (said / 3..=said + 12).contains(&days),
        "{days} days, not {said}"
    );
    assert_eq!(c.away(0, 4), Some(away / GREAT_ROADS_GO_FURTHER));
    assert!(c.leans_to(4) > thinks);
    assert_eq!(c.can_begin(ROAD), Err(WorksError::Done));
    assert_eq!(c.site(), None);
    assert!(c.towns.iter().all(|t| t.away() == Permille::ZERO));
}

#[test]
fn who_carries_more_makes_less_and_minds() {
    let mut c = rich();
    let makes = |c: &County, k: usize| c.towns[k].hands(super::super::Job::Builder);
    let (made, thinks) = ([makes(&c, 2), makes(&c, 3)], c.leans_to(2));
    assert!(made[0] > 0);
    c.set_share(2, Share::Heavy);
    c.set_share(3, Share::Nothing);
    assert_eq!(c.leans_to(2), thinks, "there is no work yet");
    let fair = c.work_days(GRANARY);
    c.begin_work(GRANARY).expect("all it takes");
    assert_eq!(c.towns[2].away(), HEAVY_HANDS);
    assert!(makes(&c, 2) < made[0]);
    assert_eq!(makes(&c, 3), made[1]);
    assert!(c.leans_to(2) < thinks);
    let why = |c: &County, k: usize| c.why(k).into_iter().find(|w| w.0 == Reason::Works);
    assert_eq!(why(&c, 2), Some((Reason::Works, -FOR_HEAVY)));
    assert_eq!(why(&c, 3), None);
    assert_eq!(why(&c, 1), Some((Reason::Works, FOR_THEIRS - FOR_FAIR)));
    for k in 0..5 {
        c.set_share(k, Share::Heavy);
    }
    assert!(c.work_days(GRANARY) < fair);
    for k in 0..5 {
        c.set_share(k, Share::Nothing);
    }
    assert_eq!(c.work_days(GRANARY), None);
}

#[test]
fn work_waits_for_goods_and_nobody_is_away_meanwhile() {
    let mut c = kingdom();
    fill(&mut c);
    for k in 0..5 {
        let has = c.towns[k].stock().get(Good::Stone);
        c.towns[k].take_stock(Good::Stone, has);
    }
    c.begin_work(GRANARY).expect("coins enough");
    for _ in 0..80 {
        supply(&mut c);
        assert_eq!(c.step().works, []);
    }
    let site = c.site().expect("under way");
    assert!(site.waits() && site.progress() <= Permille::new(100));
    assert!(c.still_lacks(Good::Stone) > 0);
    assert!(c.towns.iter().all(|t| t.away() == Permille::ZERO));
    let (_, how) = until_done(&mut c, true);
    assert_eq!(how, Wrought::Finished(GRANARY));
}

#[test]
fn no_goods_are_lost_or_made() {
    let mut c = rich();
    c.begin_work(GRANARY).expect("all it takes");
    let all = |c: &County| {
        let stock: u32 = c.towns.iter().map(|t| t.stock().get(Good::Stone)).sum();
        let road: u32 = c.shipments().iter().map(|s| s.amount).sum();
        let site = c.site().map_or(0, |s| s.goods()[1].2);
        let of = c.waiting().iter().filter(|l| l.good == Good::Stone);
        let wood = c.shipments().iter().filter(|s| s.good != Good::Stone);
        stock + road - wood.map(|s| s.amount).sum::<u32>()
            + site
            + of.map(|l| l.amount).sum::<u32>()
    };
    let (first, quarried) = (all(&c), c.towns.iter().any(|t| t.flow(Good::Stone).0 > 0));
    assert!(!quarried);
    for _ in 0..30 {
        c.step();
        assert!(all(&c) <= first);
    }
    assert!(c.shipments().iter().any(|s| s.for_works));
    let has = c.site().expect("under way").goods()[1].2;
    assert!(has > 0);
    let stock = c.towns[1].stock().get(Good::Stone);
    assert!(c.give_up_work() && !c.give_up_work());
    assert_eq!(c.towns[1].stock().get(Good::Stone), stock + has);
}

#[test]
fn a_granary_feeds_who_is_short_of_food() {
    let mut c = rich();
    c.begin_work(GRANARY).expect("all it takes");
    until_done(&mut c, true);
    for _ in 0..30 {
        fill(&mut c);
        c.step();
    }
    let grain = c.built()[0].grain;
    assert!(grain >= 20 * GRANARY_TAKES && c.has_grain());
    for g in Good::FOOD {
        let has = c.towns[3].stock().get(g);
        c.towns[3].take_stock(g, has);
    }
    c.step();
    let sent: Vec<_> = c.shipments().iter().filter(|s| s.to == 3).collect();
    assert!(sent.iter().any(|s| s.from == 1 && s.good == Good::Grain));
    assert!(c.built()[0].grain < grain);
}

#[test]
fn a_cathedral_is_made_out_of_a_church_and_all_like_it() {
    let mut c = rich();
    let p = Project {
        work: Work::Cathedral,
        town: 2,
    };
    let t = &mut c.towns[2];
    let plot = t.best_plot(BuildingKind::Church).expect("a plot");
    t.start(t.plot(plot).expect("a plot").0, BuildingKind::Church);
    for (_, b) in t.buildings.iter_mut() {
        b.work = b.kind.labour();
    }
    let before = [c.leans_to(1), c.leans_to(2)];
    c.begin_work(p).expect("all it takes");
    let (_, how) = until_done(&mut c, true);
    assert_eq!(how, Wrought::Finished(p));
    let why = |k: usize| c.why(k).into_iter().find(|w| w.0 == Reason::Works);
    assert_eq!(why(1), Some((Reason::Works, FOR_CATHEDRAL)));
    assert_eq!(why(2), Some((Reason::Works, FOR_CATHEDRAL + FOR_OWN)));
    assert!(before[0] <= c.leans_to(1) || before[1] <= c.leans_to(2));
    assert_eq!(c.can_begin(p), Err(WorksError::Done));
}

#[test]
fn a_work_is_lost_with_its_town() {
    let mut c = rich();
    c.begin_work(ROAD).expect("all it takes");
    for _ in 0..10 {
        c.step();
    }
    assert!(c.let_go(4));
    assert_eq!(c.step().works, [Wrought::Lost(ROAD)]);
    for _ in 0..30 {
        c.step();
    }
    assert!(c.shipments().iter().all(|s| !s.for_works));
}

#[test]
fn a_town_with_a_heavy_load_asks_to_be_let_off() {
    let mut c = rich();
    c.set_share(2, Share::Heavy);
    c.begin_work(GRANARY).expect("all it takes");
    let m = Matter::Burden(2);
    let asked = (0..60).any(|_| {
        fill(&mut c);
        c.step();
        c.matters().iter().any(|b| b.matter == m)
    });
    // Only towns with a mayor or a governor have a say.
    assert!(asked);
    assert!(!m.is_small());
    c.answer(m, Answer::Yes).expect("it waits");
    assert_eq!(c.share(2), Share::Fair);
}

#[test]
fn a_work_goes_on_after_it_was_saved() {
    let mut c = rich();
    c.set_share(2, Share::Heavy);
    c.begin_work(GRANARY).expect("all it takes");
    for _ in 0..15 {
        c.step();
    }
    let mut again: County =
        serde_json::from_str(&serde_json::to_string(&c).expect("written")).expect("read");
    assert_eq!(again, c);
    for _ in 0..90 {
        c.step();
        again.step();
    }
    assert_eq!(again.state_hash(), c.state_hash());
}
