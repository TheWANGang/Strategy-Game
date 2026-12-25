use super::super::Command;
use super::super::Town;
use super::super::charter::Dues;
use super::super::council::{Answer, Matter};
use super::super::crown::tests::supply;
use super::super::governor::tests::three;
use super::super::hall::tests::{kept, order};
use super::super::hall::{Duty, ROOM_DAYS, Trait};
use super::super::laws::MOST_LAWS;
use super::super::loyalty::Change;
use super::super::palace::PalaceError;
use super::*;

/// A kingdom of ten towns in a row, 900 m apart, with the capital at one end. All have mayors.
pub(in crate::town) fn ten() -> County {
    let mut c = three([Trait::Devout, Trait::Mason]);
    c.towns.truncate(1);
    c = {
        let mut only = County::new(c.towns.remove(0));
        for k in 1..10usize {
            let t = kept(k as u64 + 1, [Trait::Devout, Trait::Woods], &Duty::ALL);
            only.towns.push(t);
            only.join(k - 1, k, 900);
        }
        only
    };
    for t in &mut c.towns[1..] {
        for _ in 0..=ROOM_DAYS {
            t.step(&[]);
        }
    }
    let tick = c.towns[0].tick;
    for t in &mut c.towns {
        t.tick = tick;
    }
    supply(&mut c);
    c.raise_crown("Westmark", 0, 0).expect("towns enough");
    c.step();
    c
}

pub(in crate::town) fn regions() -> County {
    let mut c = ten();
    assert_eq!(c.draw_regions(), Ok(2));
    c
}

/// Lives on, with every town of the region thinking so of the player, until something stirs.
fn until(c: &mut County, seat: usize, thinks: i32, days: u32) -> Vec<Stir> {
    let mut out = Vec::new();
    for _ in 0..days {
        supply(c);
        for k in c.region_towns(seat) {
            let now = c.loyalty(k).map_or(0, |l| i32::from(l.get()));
            c.stir(k, thinks - now);
        }
        out.extend(c.step().stirs);
        if out.iter().any(|s| matches!(s, Stir::Rose { .. })) {
            break;
        }
    }
    out
}

#[test]
fn ten_towns_make_regions_and_fewer_do_not() {
    let mut few = super::super::crown::tests::kingdom();
    few.step();
    assert!(!few.has_regions());
    let needs = REGIONS;
    assert_eq!(few.draw_regions(), Err(RegionError::TooFewTowns { needs }));
    let mut c = ten();
    assert!(c.has_regions() && c.regions().is_empty());
    let before = c.state_hash();
    assert_eq!(c.draw_regions(), Ok(2));
    assert_ne!(c.state_hash(), before);
    let mut all: Vec<usize> = Vec::new();
    for r in c.regions() {
        let towns = c.region_towns(r.seat);
        assert!(towns.len() > 1 && !towns.contains(&c.seat()), "{towns:?}");
        assert!(towns.iter().all(|k| c.region_of(*k) == Some(r)));
        all.extend(towns);
    }
    all.sort_unstable();
    all.dedup();
    let sum: usize = c
        .regions()
        .iter()
        .map(|r| c.region_towns(r.seat).len())
        .sum();
    assert_eq!(all.len(), sum, "no town is in two");
    assert!(c.region_of(c.seat()).is_none());
    // The furthest town has a say of its own.
    assert!(c.region(9).is_some());
}

#[test]
fn regions_go_with_too_few_towns() {
    let mut c = regions();
    for k in 1..=10 - KEEPS_REGIONS {
        assert!(c.let_go(k));
    }
    c.step();
    assert!(c.has_regions(), "{KEEPS_REGIONS} are left");
    assert!(c.let_go(6));
    c.step();
    assert!(!c.has_regions() && c.regions().is_empty());
}

#[test]
fn a_calm_region_stays_calm() {
    let mut c = regions();
    for _ in 0..150 {
        // Nobody there was refused anything.
        c.courtiers.clear();
        assert_eq!(until(&mut c, 9, 700, 1), []);
    }
    assert_eq!(c.region(9).map(|r| r.unrest), Some(Permille::ZERO));
    assert_eq!(c.rises_in(9), None);
}

#[test]
fn an_angry_region_stirs_then_demands_and_then_rises_together() {
    let mut c = regions();
    let towns = c.region_towns(9);
    let mut days = 0;
    let (mut stirred, mut asked, mut rose) = (None, None, None);
    while rose.is_none() {
        for k in c.region_towns(9) {
            let now = c.loyalty(k).map_or(0, |l| i32::from(l.get()));
            c.stir(k, 260 - now);
        }
        supply(&mut c);
        let news = c.step();
        days += 1;
        assert!(days < 400, "it never rose");
        for s in news.stirs {
            match s {
                Stir::Stirs(9) => stirred = Some(days),
                Stir::Rose { towns: gone, .. } => {
                    assert_eq!(gone[0], 9);
                    let left = |k: &usize| news.changed.contains(&(*k, Change::Left));
                    assert!(gone.iter().all(left));
                    rose = Some((days, gone));
                }
                _ => {}
            }
        }
        let waits = c.matters().iter().any(|b| b.matter == Matter::HomeRule(9));
        if waits && asked.is_none() {
            asked = Some(days);
        }
    }
    let (day, gone) = rose.expect("it rose");
    let stirred = stirred.expect("it said so");
    assert!(stirred < asked.expect("it asked") && day - stirred >= c.warning_days());
    assert_eq!(gone.len(), towns.len());
    assert!(gone.iter().all(|k| !c.is_players(*k)));
    let other = c.regions().iter().map(|r| r.seat).next();
    let other = other.expect("one is left while there are towns enough");
    let restless = c
        .why_unrest(other)
        .into_iter()
        .find(|w| w.0 == Cause::Rising);
    assert_eq!(restless, Some((Cause::Rising, RIPPLES)));
}

#[test]
fn a_loyal_town_stays_when_its_region_rises_unless_it_ruled_itself() {
    let mut c = regions();
    let towns = c.region_towns(9);
    let loyal = towns[1];
    for k in &towns {
        c.stir(*k, -1000);
        c.stir(*k, if *k == loyal { 700 } else { 260 });
    }
    assert!(!c.would_rise(9).contains(&loyal) && c.would_rise(9).contains(&9));
    assert!(c.rule_region(9, Rule::Home));
    assert_eq!(c.would_rise(9), towns);
}

#[test]
fn how_closely_a_region_is_ruled_has_a_price_either_way() {
    let mut c = regions();
    let town = c.region_towns(9)[1];
    let so = |c: &mut County, rule: Rule| {
        assert!(c.rule_region(9, rule));
        let of = |w: &[(Cause, i32)]| w.iter().find(|w| w.0 == Cause::Rule).map_or(0, |w| w.1);
        (
            c.for_rule(town),
            of(&c.why_unrest(9)),
            c.towns[town].hands_over(),
        )
    };
    let close = so(&mut c, Rule::Close);
    let shared = so(&mut c, Rule::Shared);
    let home = so(&mut c, Rule::Home);
    assert_eq!(shared, (0, 0, 100));
    assert!(close.0 < 0 && close.1 < 0 && close.2 == 100, "{close:?}");
    assert!(home.0 > 0 && home.1 > 0 && home.2 == HOME_DUES, "{home:?}");
    assert!(c.set_dues(Dues::Heavy));
    c.pass_word();
    assert_eq!(
        c.towns[town].hands_over(),
        Dues::Heavy.percent() * HOME_DUES / 100
    );
    assert_eq!(c.towns[0].hands_over(), Dues::Heavy.percent());
}

#[test]
fn a_demand_can_be_granted_bought_off_or_refused() {
    let after = |a: Answer| {
        let mut c = regions();
        assert!(c.stir_region(9, 700));
        c.towns[0].set_treasury(1_000_000);
        c.share_treasury(0);
        c.bring(Matter::HomeRule(9));
        assert!(!Matter::HomeRule(9).is_small());
        let costs = c.outcome(Matter::HomeRule(9), a).coins;
        assert_eq!(c.answer(Matter::HomeRule(9), a), Ok(()));
        assert_eq!(c.towns[0].treasury(), 1_000_000 - costs);
        let r = c.region(9).expect("a region");
        (r.unrest.get(), r.rule, costs > 0)
    };
    let (granted, rule, paid) = after(Answer::Yes);
    assert!(granted < 700 && rule == Rule::Home && !paid);
    let (bought, rule, paid) = after(Answer::Pay);
    assert!(bought < 700 && rule == Rule::Shared && paid);
    let (refused, rule, paid) = after(Answer::No);
    assert!(refused > 700 && rule == Rule::Shared && !paid);
}

#[test]
fn a_visit_or_another_capital_calms_a_region_for_a_while() {
    let mut c = regions();
    assert_eq!(c.visit(0), Err(RegionError::NoRegion));
    assert!(c.stir_region(9, 800));
    for t in &mut c.towns {
        t.set_treasury(0);
    }
    assert!(matches!(c.visit(9), Err(RegionError::CannotPay { .. })));
    for t in &mut c.towns {
        t.set_treasury(1_000_000);
    }
    assert_eq!(c.visit(9), Ok(()));
    assert_eq!(c.region(9).map(|r| r.unrest.get()), Some(600));
    assert!(matches!(c.visit(9), Err(RegionError::TooSoon { .. })));

    let towns = c.region_towns(9);
    let to = towns[1];
    assert!(c.name_region(9, "The East"));
    assert_eq!(c.move_capital(9, 0), Err(RegionError::NoRegion));
    assert_eq!(c.move_capital(9, to), Ok(()));
    let r = c.region(to).expect("the same region");
    assert_eq!((r.unrest.get(), r.name.as_str()), (300, "The East"));
    assert_eq!(c.region_towns(to).len(), towns.len());
    assert_eq!(c.governed_from(9), Some(to));
    c.step();
    assert!(c.region(to).is_some() && c.region(9).is_none());
}

#[test]
fn a_capital_gets_a_royal_hall_and_then_a_palace() {
    let mut none = three([Trait::Devout, Trait::Mason]);
    assert_eq!(none.raise_hall(), Err(PalaceError::NoCrown));
    let mut c = super::super::crown::tests::kingdom();
    let give = |c: &mut County| {
        for g in [super::super::Good::Wood, super::super::Good::Stone] {
            c.towns[0].add_stock(g, 3_000);
        }
        c.towns[0].set_treasury(1_000_000);
        c.share_treasury(0);
    };
    give(&mut c);
    let before = c.leans_to(1);
    assert_eq!(c.raise_hall(), Ok(Grade::Royal));
    assert_eq!(c.raise_hall(), Err(PalaceError::Busy));
    assert_eq!(c.court(), None);
    let mut told = false;
    for _ in 0..Grade::Royal.days() {
        supply(&mut c);
        let grade = Grade::Royal;
        let up = super::super::Event::HallRaised { grade };
        told |= c.step().events.contains(&(0, up));
    }
    assert!(told && c.court() == Some(Grade::Royal));
    assert!(c.for_court() > 0, "{before:?}");
    assert_eq!(c.can_raise_hall(), Err(PalaceError::NoRegions));

    let mut c = regions();
    give(&mut c);
    for (grade, days) in Grade::ALL.map(|g| (g, g.days())) {
        assert_eq!(c.raise_hall(), Ok(grade));
        for _ in 0..days {
            supply(&mut c);
            c.step();
        }
        give(&mut c);
        assert_eq!(c.court(), Some(grade));
        let more = usize::from(grade == Grade::Palace);
        assert_eq!(c.most_laws(), MOST_LAWS + more, "a palace has room for one");
    }
    assert_eq!(c.raise_hall(), Err(PalaceError::Finished));
}

#[test]
fn a_town_nobody_could_keep_is_left_out() {
    let mut c = ten();
    order(&mut c.towns[5], Command::Dismiss);
    c.towns[5].halls = crate::ecs::Store::default();
    assert!(c.draw_regions().is_ok());
    assert_eq!(c.given_to(5), None);
    let _: &Town = &c.towns[5];
}

#[test]
fn a_region_with_a_calling_makes_more_of_one_thing_and_less_of_the_rest() {
    let mut c = regions();
    let [a, b] = [c.regions()[0].seat, c.regions()[1].seat];
    let before = c.state_hash();
    assert!(!c.call_region(0, Some(Calling::Forge)), "the capital's own");
    assert!(!c.call_region(a, None), "it has none");
    assert_eq!(c.state_hash(), before);
    let farms = c.towns[a].makes_thousandths(Job::Farmer);
    assert!(farms > 0);
    assert!(c.call_region(a, Some(Calling::Breadbasket)));
    assert_ne!(c.state_hash(), before);
    assert_eq!(c.towns[a].called_to(Job::Farmer), 100, "nobody has yet");
    supply(&mut c);
    for _ in 0..TAKES_DAYS / 2 {
        supply(&mut c);
        c.step();
    }
    let half = c.towns[a].called_to(Job::Farmer);
    assert!((110..130).contains(&half), "{half}");
    for _ in 0..TAKES_DAYS {
        supply(&mut c);
        c.step();
    }
    for k in c.region_towns(a) {
        assert_eq!(c.towns[k].called_to(Job::Baker), BASKET_FEEDS);
        assert_eq!(c.towns[k].called_to(Job::Smith), BASKET_FORGES);
        assert_eq!(c.towns[k].called_to(Job::Woodcutter), 100);
        assert_eq!(c.towns[k].called_to(Job::Builder), 100);
    }
    assert_eq!(c.towns[0].called_to(Job::Farmer), 100);
    assert!(c.why_unrest(a).contains(&(Cause::Calling, CALLING_STIRS)));

    assert!(c.call_region(b, Some(Calling::Breadbasket)));
    assert_eq!(c.region(a).and_then(Region::calling), None, "only one is");
    assert_eq!(c.towns[a].called_to(Job::Farmer), 100);
}

#[test]
fn a_market_pays_more_dues() {
    let mut c = regions();
    let seat = c.regions()[0].seat;
    let usual = c.towns[seat].hands_over();
    assert!(c.call_region(seat, Some(Calling::Market)));
    for _ in 0..=TAKES_DAYS {
        supply(&mut c);
        c.step();
    }
    assert_eq!(c.towns[seat].hands_over(), usual * MARKET_DUES / 100);
    assert_eq!(c.towns[seat].called_to(Job::Farmer), MARKET_MAKES);
}

#[test]
fn a_rising_takes_the_calling_with_it() {
    let mut c = regions();
    let seat = c.regions()[0].seat;
    c.call_region(seat, Some(Calling::Forge));
    c.stir_region(seat, 900);
    let stirs = until(&mut c, seat, 100, 200);
    let lost = stirs.iter().find_map(|s| match s {
        Stir::Rose { calling, .. } => Some(*calling),
        _ => None,
    });
    assert_eq!(lost, Some(Some(Calling::Forge)));
    c.step();
    assert_eq!(c.calling_of(seat), None);
    assert_eq!(c.towns[seat].called_to(Job::Farmer), 100);
}
