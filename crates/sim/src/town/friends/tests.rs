use super::super::FIRST_PEOPLE;
use super::super::county::FoundError;
use super::super::lanes::tests::dock;
use super::super::transport::tests::towns;
use super::super::voyage::embarking_goods;
use super::*;

/// The player's town, and one across the water that somebody else takes over: both counties.
fn both() -> [County; 2] {
    let mut here = towns(1);
    dock(&mut here.towns[0]);
    here.towns[0].add_people(20);
    let mut other = towns(1).towns.remove(0);
    dock(&mut other);
    other.add_people(20);
    let k = here.add_overseas(other);
    here.add_lane(0, k, 2_000);
    for t in &mut here.towns {
        t.add_stock(Good::Grain, 900);
        t.add_stock(Good::Wood, 900);
    }
    here.build_boat(0, 1).expect("a boat");
    for _ in 0..30 {
        here.step();
    }
    assert_eq!(here.for_a_friend(), Some(1));
    assert!(here.hand_over(1) && !here.hand_over(1) && !here.hand_over(0));
    let there = here.seen_from(1).expect("a village");
    [here, there]
}

/// A day in both, with what goes from one to the other in the evening.
fn day(both: &mut [County; 2]) {
    let news = [both[0].step(), both[1].step()];
    for (k, news) in news.into_iter().enumerate() {
        for s in news.delivered {
            both[1 - k]
                .arrives(s.to, s.good, s.amount, s.pays)
                .expect("theirs");
        }
    }
    let [a, b] = [both[0].towns[0].clone(), both[1].towns[1].clone()];
    assert!(both[1].picture(0, a) && both[0].picture(1, b));
}

#[test]
fn each_has_their_own_town_and_sees_the_other() {
    let mut both = both();
    assert!(both[0].is_players(0) && !both[0].is_players(1) && both[0].is_friends(1));
    assert!(both[1].is_players(1) && !both[1].is_players(0) && both[1].is_friends(0));
    assert_eq!(both[1].seat(), 1);
    for _ in 0..60 {
        day(&mut both);
        assert_eq!(both[0].towns, both[1].towns);
    }
    let own = both[0].towns[0].clone();
    assert!(
        !both[0].picture(0, both[1].towns[1].clone()),
        "nobody else's"
    );
    assert_eq!(both[0].towns[0], own);
}

#[test]
fn a_town_goes_its_own_way_whoever_looks_on() {
    let mut both = both();
    let mut alone = both[1].clone();
    for _ in 0..40 {
        day(&mut both);
        alone.step();
    }
    assert_eq!(both[1].towns[1], alone.towns[1]);
}

#[test]
fn a_picture_from_tomorrow_changes_nothing_about_today() {
    let [mut here, mut there] = both();
    let today = there.today();
    here.step();
    assert!(there.picture(0, here.towns[0].clone()));
    assert_eq!((there.today(), there.towns[0].tick), (today, today + 1));
    there.step();
    assert_eq!((there.today(), there.towns[0].tick), (today + 1, today + 1));
    assert_eq!(there.towns[0], here.towns[0]);
}

#[test]
fn a_gift_leaves_one_county_and_comes_to_the_other_once() {
    let mut both = both();
    let has = |c: &County, k: usize| c.towns[k].stock().get(Good::Meat);
    both[0].towns[0].add_stock(Good::Meat, 50);
    let (mine, theirs) = (has(&both[0], 0), has(&both[1], 1));
    assert!(both[0].trades(0), "a trading post");
    both[0].send(0, 1, Good::Meat, 40).expect("a gift");
    assert_eq!(has(&both[0], 0), mine - 40);
    let mut most = theirs;
    for _ in 0..40 {
        day(&mut both);
        most = most.max(has(&both[1], 1));
        assert!(has(&both[1], 1) <= theirs + 40);
    }
    assert!(both[0].shipments().is_empty() && most > theirs, "{most}");
}

#[test]
fn who_gets_goods_that_cost_something_pays_for_them() {
    let [_, mut there] = both();
    let has = there.towns[1].treasury();
    assert!(has > 10);
    there.arrives(1, Good::Tools, 5, 10).expect("here");
    assert_eq!(there.towns[1].treasury(), has - 10);
    there.arrives(1, Good::Tools, 5, u32::MAX).expect("here");
    assert_eq!(there.towns[1].treasury(), 0, "and no more than there is");
    let before = there.clone();
    assert_eq!(
        there.arrives(0, Good::Tools, 5, 10),
        Err(SendError::NowhereToSend)
    );
    assert_eq!(there, before);
}

#[test]
fn merchants_leave_the_villages_of_others_alone() {
    let mut both = both();
    for _ in 0..60 {
        day(&mut both);
        for c in &both {
            let theirs = |m: &&Merchant| c.is_friends(m.to) || c.is_friends(m.from);
            assert_eq!(c.merchants().iter().filter(theirs).count(), 0);
        }
    }
}

#[test]
fn nobody_founds_a_village_that_the_other_would_not_know_of() {
    let mut both = both();
    let c = &mut both[0];
    c.towns[0].add_people(FIRST_PEOPLE * 3);
    for (g, n) in embarking_goods() {
        c.towns[0].add_stock(g, n);
    }
    assert_eq!(c.can_found(0), Err(FoundError::Shared));
    assert_eq!(c.can_embark(0), Err(FoundError::Shared));
    c.take_back(1);
    assert_eq!(c.can_embark(0), Ok(()));
}

#[test]
fn a_village_looks_after_itself_once_its_player_has_gone() {
    let mut both = both();
    for _ in 0..10 {
        day(&mut both);
    }
    let [here, _] = &mut both;
    assert!(here.take_back(1) && !here.take_back(1));
    assert!(!here.is_shared() && !here.is_players(1));
    assert_eq!(here.merchants().iter().filter(|m| m.from == 1).count(), 1);
    let was = here.towns[1].tick;
    for _ in 0..60 {
        here.step();
    }
    assert_eq!(here.towns[1].tick, was + 60);
    assert!(here.towns[1].population() > 0);
    assert_eq!(
        here.for_a_friend(),
        Some(1),
        "and somebody can take it over"
    );
}

#[test]
fn it_is_kept_and_older_games_are_played_alone() {
    let [here, _] = both();
    let text = serde_json::to_string(&here).expect("written");
    let back: County = serde_json::from_str(&text).expect("read");
    assert_eq!(back, here);
    assert_ne!(here.state_hash(), {
        let mut alone = here.clone();
        alone.friends.clear();
        alone.state_hash()
    });
    let mut old: serde_json::Value = serde_json::from_str(&text).expect("read");
    old.as_object_mut().expect("a county").remove("friends");
    let old: County = serde_json::from_value(old).expect("an older save");
    assert!(!old.is_shared());
}
