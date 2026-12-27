use super::super::hall::tests::{land as rich, plots};
use super::super::loyalty::FIRST_LOYALTY;
use super::super::transport::tests::towns;
use super::super::{Building, BuildingKind, Class, LEAVES_AFTER, PlotId};
use super::*;

/// So many finished houses more.
fn houses(t: &mut Town, n: u32) {
    for _ in 0..n {
        let free = (1..30).map(PlotId).find_map(|p| {
            let kind = BuildingKind::House;
            t.can_build(p, kind).ok()
        });
        let kind = BuildingKind::House;
        let (b, work) = (t.spawn(), kind.labour());
        let plot = free.expect("a free plot");
        t.buildings.insert(b, Building { kind, plot, work });
    }
}

/// Two towns of the player's, 900 m apart, where nobody works, with food and wood for long. In each live 8,
/// and there are beds for 12.
fn two() -> County {
    let mut c = towns(2);
    c.join(0, 1, 900);
    for t in &mut c.towns {
        houses(t, 1);
        t.add_stock(Good::Grain, 5_000);
        t.add_stock(Good::Wood, 5_000);
        t.add_people(8);
    }
    c
}

fn folk(n: u32) -> Vec<Group> {
    let mut g = on_the_road(Group::new(Kind::default(), n, WEARY));
    g.purse = n * 700;
    vec![g]
}

/// `n` from the first town are at the gates of the second.
fn at_gates(c: &mut County, n: u32) -> u32 {
    let leg = Leg::Waiting {
        at: 1,
        left: WAITS_AT_GATE_DAYS,
    };
    c.start(Some(0), leg, folk(n))
}

fn people(c: &County) -> u32 {
    let on_road: u32 = c.refugees().iter().map(Party::people).sum();
    on_road + c.towns.iter().map(Town::population).sum::<u32>()
}

fn sees(c: &mut County, days: u32) -> Vec<Trek> {
    (0..days).flat_map(|_| c.step().refugees).collect()
}

#[test]
fn those_who_leave_go_together_and_wait_at_the_next_town() {
    let mut c = two();
    // No homes for most of them, so that they leave one by one.
    c.towns[0].add_people(30);
    let mut left = 0;
    let mut seen = Vec::new();
    for _ in 0..LEAVES_AFTER + 60 {
        let news = c.step();
        let was = |e: &&(usize, super::super::Event)| **e == (0, super::super::Event::Left);
        left += u32::try_from(news.events.iter().filter(was).count()).expect("few");
        seen.extend(news.refugees);
        if seen.iter().any(|t| matches!(t, Trek::AtGates { .. })) {
            break;
        }
    }
    let Some(Trek::SetOut {
        from: 0,
        to: 1,
        people,
    }) = seen.first().copied()
    else {
        panic!("{seen:?}");
    };
    assert!(people > 1 && people <= left, "{people} of {left}");
    let at = seen.iter().find_map(|t| match t {
        Trek::AtGates {
            at, from, people, ..
        } => Some((*at, *from, *people)),
        _ => None,
    });
    assert_eq!(at, Some((1, Some(0), people)));
}

#[test]
fn the_player_takes_them_in_as_they_are() {
    let mut c = two();
    let id = at_gates(&mut c, 9);
    c.refuge.parties[0].folk[0].kind.education = Education::Basic;
    let had = c.towns[1].population();
    assert_eq!(c.meet(id, Welcome::TakeIn), Ok(()));
    let t = &c.towns[1];
    assert_eq!((t.population(), t.educated()), (had + 9, 9));
    assert!(t.population() > t.beds(), "more than there are beds for");
    let came = t.groups.iter().find(|(_, g)| g.kind.is_educated());
    assert_eq!(came.map(|(_, g)| (g.purse, g.misery)), Some((9 * 700, 0)));
    assert!(c.refugees().is_empty());
    let again = c.meet(id, Welcome::TakeIn);
    assert_eq!(again, Err(RefugeeError::NotThere));
}

#[test]
fn if_nobody_answers_the_free_beds_are_theirs_and_the_rest_go_on() {
    let mut c = two();
    at_gates(&mut c, 7);
    assert!(sees(&mut c, WAITS_AT_GATE_DAYS - 1).is_empty());
    assert_eq!(c.refugees()[0].waits_at(), Some(1));
    // Others have moved in meanwhile.
    houses(&mut c.towns[1], 1);
    let free = c.towns[1].free_beds();
    let had = c.towns[1].population();
    let news = c.step().refugees;
    let new = c.towns[1].population() - had;
    let Some(Trek::Settled { at: 1, people }) = news.first().copied() else {
        panic!("{news:?}");
    };
    assert!(
        people < 7 && people <= free && new >= people,
        "{people} of {free}"
    );
    assert_eq!(c.towns[1].free_beds(), 0);
    // The other town is the one they have left, so there is nowhere else.
    let gone = Trek::Gone {
        from: 1,
        people: 7 - people,
    };
    assert_eq!(news[1..], [gone]);
}

#[test]
fn food_for_the_way_is_paid_once_and_nobody_minds() {
    let mut c = two();
    let id = at_gates(&mut c, 6);
    let had = c.towns[1].food_in_store();
    let loyal = c.loyalty(1);
    assert_eq!(c.meet(id, Welcome::Feed), Ok(()));
    assert_eq!(c.towns[1].food_in_store(), had - 6 * FOOD_FOR_THE_WAY);
    assert_eq!(c.loyalty(1), loyal);
    let hash = c.state_hash();
    for w in [Welcome::TakeIn, Welcome::Feed, Welcome::TurnAway] {
        assert_eq!(c.meet(id, w), Err(RefugeeError::NotThere), "one answer");
    }
    assert_eq!(c.state_hash(), hash);
    let gone = Trek::Gone { from: 1, people: 6 };
    assert_eq!(sees(&mut c, 1), [gone]);

    let id = at_gates(&mut c, 6);
    for g in Good::FOOD {
        let n = c.towns[1].stock().get(g);
        c.towns[1].take_stock(g, n);
    }
    let needs = 6 * FOOD_FOR_THE_WAY;
    let short = RefugeeError::TooLittleFood { needs };
    assert_eq!(c.meet(id, Welcome::Feed), Err(short));
}

#[test]
fn all_towns_mind_when_people_are_turned_away_and_their_own_town_most() {
    let mut c = towns(3);
    c.join(0, 1, 900);
    c.join(1, 2, 900);
    for t in &mut c.towns {
        t.add_people(4);
    }
    c.start(Some(1), Leg::Waiting { at: 0, left: 5 }, folk(5));
    let id = c.refugees()[0].id;
    assert_eq!(c.meet(id, Welcome::TurnAway), Ok(()));
    let less = |k: usize| {
        let now = c.loyalty(k).expect("a town of ours").get();
        i32::from(FIRST_LOYALTY.get()) - i32::from(now)
    };
    assert_eq!((less(1), less(2)), (OWN_TURNED_AWAY, TURNED_AWAY));
}

#[test]
fn a_rule_for_all_towns_spares_the_player_the_question() {
    let walk = |gates: Gates| {
        let mut c = two();
        assert!(gates == Gates::Ask || c.set_gates(gates));
        assert!(!c.set_gates(gates));
        let leg = Leg::Walking {
            from: 0,
            to: 1,
            days: 5,
            left: 1,
        };
        c.start(Some(0), leg, folk(3));
        (sees(&mut c, 1), c.refugees().len())
    };
    assert!(matches!(
        walk(Gates::Ask).0[..],
        [Trek::AtGates {
            at: 1,
            people: 3,
            ..
        }]
    ));
    let settled = Trek::Settled { at: 1, people: 3 };
    assert_eq!(walk(Gates::Beds), (vec![settled], 0));
    let (refused, gone) = (
        Trek::Refused { at: 1, people: 3 },
        Trek::Gone { from: 1, people: 3 },
    );
    assert_eq!(walk(Gates::Shut), (vec![refused, gone], 0));
}

#[test]
fn a_neighbour_takes_as_many_as_it_has_beds_for() {
    let mut c = two();
    c.set_neighbour(1, true);
    let had = c.towns[1].population();
    let leg = Leg::Walking {
        from: 0,
        to: 1,
        days: 5,
        left: 1,
    };
    let id = c.start(Some(0), leg, folk(9));
    let seen = sees(&mut c, 1);
    let Some(Trek::Settled { at: 1, people }) = seen.first().copied() else {
        panic!("{seen:?}");
    };
    assert!(c.towns[1].population() >= had + people && c.towns[1].free_beds() == 0);
    assert_eq!(c.can_meet(id, Welcome::TakeIn), Err(RefugeeError::NotThere));
}

#[test]
fn they_choose_beds_and_happiness_over_a_short_way() {
    let mut c = towns(4);
    for (k, metres) in [(1, 400), (2, 900), (3, 900)] {
        c.join(0, k, metres);
    }
    for t in &mut c.towns {
        t.add_people(4);
    }
    houses(&mut c.towns[2], 3);
    assert_eq!(c.haven(Some(0), &[0]).map(|h| h.0), Some(2));
    assert_eq!(c.haven(Some(0), &[0, 2]).map(|h| h.0), Some(1));
    assert_eq!(c.haven(Some(0), &[0, 1, 2, 3]), None);
}

#[test]
fn after_hard_winters_some_come_from_afar_and_never_too_many() {
    let (mut came, mut most) = (0, 0);
    let years = 12;
    for seed in 0..5 {
        let mut c = County::new(Town::settled(seed, plots(), rich()));
        for day in 1..=years * YEAR_DAYS {
            let was = c.towns[0].tick;
            for t in c.step().refugees {
                if let Trek::AtGates {
                    from: None, people, ..
                } = t
                {
                    assert!(was / YEAR_DAYS + 1 >= FIRST_FROM_AFAR, "day {day}");
                    came += 1;
                    most = most.max(people);
                }
            }
        }
    }
    let could = u32::try_from(5 * (years + 1 - FIRST_FROM_AFAR)).expect("few");
    assert!(came > could / 3 && came < could, "{came} of {could}");
    assert!((6..=MOST_FROM_AFAR).contains(&most), "{most}");
}

#[test]
fn they_are_kept_in_a_save_and_two_copies_agree() {
    let mut c = two();
    at_gates(&mut c, 7);
    c.towns[0].add_people(30);
    sees(&mut c, LEAVES_AFTER + 8);
    assert!(!c.refugees().is_empty());
    let text = serde_json::to_string(&c).expect("can be written");
    let mut again: County = serde_json::from_str(&text).expect("can be read");
    assert!(again == c && again.state_hash() == c.state_hash());
    assert_eq!(sees(&mut c, 40), sees(&mut again, 40));
    assert_eq!(c.state_hash(), again.state_hash());
}

#[test]
fn nobody_is_lost_or_made_on_the_way() {
    let mut c = two();
    c.towns[0].add_people(30);
    let mut all = people(&c);
    let mut gone = 0;
    for day in 0..80 {
        let news = c.step();
        let came = |e: &&(usize, super::super::Event)| e.1 == super::super::Event::Arrived;
        all += u32::try_from(news.events.iter().filter(came).count()).expect("few");
        for t in &news.refugees {
            if let Trek::Gone { people, .. } = t {
                gone += people;
            }
        }
        if let Some(id) = c.refugees().iter().find_map(|p| p.waits_at().map(|_| p.id)) {
            assert_eq!(c.meet(id, Welcome::Feed), Ok(()));
        }
        assert_eq!(people(&c) + gone, all, "day {day}");
    }
    assert!(gone > 0);
}

#[test]
fn those_who_can_do_most_find_a_bed_first() {
    let mut c = two();
    at_gates(&mut c, 3);
    let mut one = folk(1)[0];
    one.kind.class = Class::Townsfolk;
    let p = &mut c.refuge.parties[0];
    p.folk.push(one);
    let out = p.take_out(2);
    assert_eq!(out[0].kind.class, Class::Townsfolk);
    assert_eq!(
        (out.iter().map(|g| g.purse).sum::<u32>(), p.people()),
        (1_400, 2)
    );
}

#[test]
fn nobody_goes_to_another_players_village() {
    let mut c = two();
    c.neighbours.push(1);
    let walking = Leg::Walking {
        from: 0,
        to: 1,
        days: 3,
        left: 2,
    };
    c.start(Some(0), walking, folk(2));
    let mut other = c.clone();
    assert!(
        sees(&mut other, 5).contains(&Trek::Settled { at: 1, people: 2 }),
        "a neighbour takes them in"
    );
    assert!(c.hand_over(1));
    let there = c.towns[1].population();
    assert_eq!(sees(&mut c, 5), [Trek::Gone { from: 1, people: 2 }]);
    assert_eq!(c.haven(Some(0), &[0]), None);
    assert_eq!(c.towns[1].population(), there);
}
