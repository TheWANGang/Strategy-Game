use super::super::FIRST_PEOPLE;
use super::super::county::FoundError;
use super::super::lanes::tests::dock;
use super::super::transport::tests::towns;
use super::super::voyage::embarking_goods;
use super::*;

/// A town with a dock and plenty of everything.
fn port() -> Town {
    let mut t = towns(1).towns.remove(0);
    dock(&mut t);
    t.add_people(20);
    t.add_stock(Good::Grain, 900);
    t.add_stock(Good::Wood, 900);
    t
}

/// Two players with a town each, across the water from each other: both counties. Each has their
/// own as number 0.
fn both() -> [County; 2] {
    let all = [port(), port()];
    [0, 1].map(|k: usize| {
        let mut c = County::new(all[k].clone());
        assert_eq!(c.add_friends(all[1 - k].clone(), None), 1);
        c.add_lane(0, 1, 2_000);
        c.build_boat(0, 1).expect("a boat");
        c
    })
}

/// A day in both, with what goes from one to the other in the evening.
fn day(both: &mut [County; 2]) {
    let news = [both[0].step(), both[1].step()];
    for (k, news) in news.into_iter().enumerate() {
        for s in news.delivered {
            both[1 - k]
                .arrives(0, s.good, s.amount, s.pays)
                .expect("theirs");
        }
    }
    let [a, b] = [both[0].towns[0].clone(), both[1].towns[0].clone()];
    assert!(both[1].picture(1, a) && both[0].picture(1, b));
}

#[test]
fn each_has_their_own_town_and_sees_the_other() {
    let mut both = both();
    for c in &both {
        assert!(c.is_players(0) && !c.is_players(1) && c.is_friends(1) && c.seat() == 0);
    }
    for _ in 0..60 {
        day(&mut both);
        assert_eq!(both[0].towns[0], both[1].towns[1]);
        assert_eq!(both[0].towns[1], both[1].towns[0]);
    }
    let own = both[0].towns[0].clone();
    assert!(!both[0].picture(0, port()), "nobody else's");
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
    assert_eq!(both[1].towns[0], alone.towns[0]);
}

#[test]
fn a_picture_from_tomorrow_changes_nothing_about_today() {
    let [mut here, mut there] = both();
    let today = there.today();
    here.step();
    assert!(there.picture(1, here.towns[0].clone()));
    assert_eq!((there.today(), there.towns[1].tick), (today, today + 1));
    there.step();
    assert_eq!((there.today(), there.towns[1].tick), (today + 1, today + 1));
    assert_eq!(there.towns[1], here.towns[0]);
}

#[test]
fn a_road_to_a_friends_village_is_one_like_any_other() {
    let mut c = County::new(port());
    let k = c.add_friends(port(), Some((0, 900)));
    let further = c.add_friends(port(), Some((k, 900)));
    assert!(c.road(0, k).is_some() && c.way(0, further).is_some());
    c.send(0, k, Good::Wood, 5).expect("by road");
    assert_eq!(c.merchants().len(), 0, "their merchants go round there");
}

#[test]
fn a_gift_leaves_one_county_and_comes_to_the_other_once() {
    let mut both = both();
    // Till there is a boat.
    for _ in 0..30 {
        day(&mut both);
    }
    let has = |c: &County, k: usize| c.towns[k].stock().get(Good::Meat);
    both[0].towns[0].add_stock(Good::Meat, 50);
    let (mine, theirs) = (has(&both[0], 0), has(&both[1], 0));
    assert!(both[0].trades(0), "a trading post");
    both[0].send(0, 1, Good::Meat, 40).expect("a gift");
    assert_eq!(has(&both[0], 0), mine - 40);
    let mut most = theirs;
    for _ in 0..40 {
        day(&mut both);
        most = most.max(has(&both[1], 0));
        assert!(has(&both[1], 0) <= theirs + 40);
    }
    assert!(both[0].shipments().is_empty() && most > theirs, "{most}");
}

#[test]
fn who_gets_goods_that_cost_something_pays_for_them() {
    let [_, mut there] = both();
    let has = there.towns[0].treasury();
    assert!(has > 10);
    there.arrives(0, Good::Tools, 5, 10).expect("here");
    assert_eq!(there.towns[0].treasury(), has - 10);
    there.arrives(0, Good::Tools, 5, u32::MAX).expect("here");
    assert_eq!(there.towns[0].treasury(), 0, "and no more than there is");
    let before = there.clone();
    assert_eq!(
        there.arrives(1, Good::Tools, 5, 10),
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
fn villages_can_be_founded_while_somebody_plays_along() {
    let mut both = both();
    let c = &mut both[0];
    c.towns[0].add_people(FIRST_PEOPLE * 3);
    for (g, n) in embarking_goods() {
        c.towns[0].add_stock(g, n);
    }
    assert_eq!(c.can_embark(0), Ok(()));
    assert_eq!(c.can_embark(1), Err(FoundError::NotYours));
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
    assert!(here.hand_over(1) && !here.hand_over(1) && !here.hand_over(0));
    assert_eq!(here.merchants().iter().filter(|m| m.from == 1).count(), 0);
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
