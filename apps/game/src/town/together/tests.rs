use super::super::save::tests::{open, saved};
use super::super::save::Save;
use super::super::tests::{Desk, villages, wait};
use super::*;

/// The shore of both villages.
const SHORE: PlotId = PlotId(77);

/// A town with a dock and a trading post, and plenty of everything.
fn port(day: u64) -> Town {
    let mut stock = Stock::new(900, 900, 160);
    stock.add(Good::Wood, 300);
    let mut plots = plots_of(&villages().0, |_| 1.0);
    plots.push(sim::town::Plot { id: SHORE, ground: Ground::Shore, at: (90, 0), ..plots[0] });
    let mut t = Town::with(1, plots, 16, stock);
    for (kind, plot) in [(BuildingKind::Dock, SHORE), (BuildingKind::TradingPost, PlotId(5))] {
        t.apply(&Command::Build { plot, kind }).expect("room");
    }
    t.buildings.iter_mut().for_each(|(_, b)| b.work = b.kind.labour());
    t.tick = day;
    t
}

/// A village laid out at a place, as settlement number `settlement`.
fn laid(settlement: usize, hearth: DVec2) -> PlayedVillage {
    PlayedVillage { settlement, hearth, ..villages().0 }
}

fn hello(me: &str) -> Word {
    Word::Hello { me: me.into(), at: [0.0; 2], apart: 30.0, unknown: false }
}

/// What the network does: every word is written out and read again. And what the app does: it lays
/// out the friend's villages.
fn pass_on(from: &mut TownPlay, to: &mut TownPlay) {
    for word in from.words(|_| None) {
        let text = serde_json::to_string(&word).expect("written");
        match serde_json::from_str(&text).expect("read") {
            Word::Village(v) => settles(to, *v),
            word => to.hear(word),
        }
    }
}

fn settles(to: &mut TownPlay, v: Settled) {
    if to.knows_again(&v) {
        return;
    }
    let hearth = DVec2::from_array(v.hearth);
    let road = to.road_to(&v).map(|(_, from, _)| (from, vec![to.villages[from].hearth, hearth]));
    let mut laid = laid(40 + to.villages.len(), hearth);
    laid.lanes = vec![(to.villages[0].settlement, vec![DVec2::ZERO, DVec2::X * 900.0])];
    to.friend_settles(laid, road, Climate::default(), v);
}

/// A player with a port and a neighbour, on this day.
fn alone(at: f64, day: u64) -> TownPlay {
    let mut p = TownPlay::with(port(day), laid(0, DVec2::new(at, 0.0)));
    let (_, neighbour) = villages();
    p.add_neighbour(1, neighbour, vec![DVec2::ZERO, DVec2::X * 900.0], Resources::default(), |_| 1.0);
    p.begin();
    p
}

/// They meet, and tell each other all there is. `again` if they have before.
fn meet(both: &mut [TownPlay; 2], again: bool) {
    for (k, p) in both.iter_mut().enumerate() {
        p.friend = Some(Friend::new(hello(["a", "b"][k])));
        p.meets(again);
    }
    let [a, b] = both;
    for _ in 0..2 {
        pass_on(a, b);
        pass_on(b, a);
    }
}

/// Two who have settled across the water from each other, on this day of each, and have a boat.
fn both(days: [u64; 2]) -> [TownPlay; 2] {
    let mut both = [alone(0.0, days[0]), alone(5_000.0, days[1])];
    meet(&mut both, false);
    for p in &mut both {
        assert!(p.county.is_friends(2) && p.county.is_friends(3) && p.villages.len() == 4);
        p.county.build_boat(0, 2).expect("a boat");
        p.go_on(0);
    }
    both
}

/// Both play for so long (s), each at their own frame rate.
fn play_on(both: &mut [TownPlay; 2], seconds: u32) {
    let [a, b] = both;
    for k in 0..seconds * 10 {
        a.advance(0.1);
        if k % 3 == 0 {
            b.advance(0.3);
        }
        pass_on(a, b);
        pass_on(b, a);
    }
}

fn names(p: &TownPlay) -> Vec<&str> {
    p.villages.iter().map(|v| v.name.as_str()).collect()
}

/// Whether each sees the other's towns as they are.
fn see_each_other(both: &[TownPlay; 2]) {
    for (here, there) in [(0, 1), (1, 0)] {
        for (k, v) in both[here].villages.iter().enumerate() {
            if both[here].county.is_friends(k) {
                assert_eq!(both[here].county.towns[k], both[there].county.towns[v.theirs.expect("a number")]);
            }
        }
    }
}

#[test]
fn each_has_a_game_of_their_own_and_sees_the_other() {
    let mut both = both([3, 3]);
    assert_eq!(names(&both[0]), ["Ashby", "Millbrook (NPC)", "Ashby (friend)", "Millbrook (NPC)"]);
    for p in &both {
        assert!(p.county.is_players(0) && p.county.seat() == 0 && !p.county.is_friends(1));
        // The friend's neighbour is by the road to the friend.
        assert!(p.county.road(2, 3).is_some() && p.county.road(0, 2).is_none() && p.county.lane(0, 2).is_some());
    }
    play_on(&mut both, 60);
    assert!(both[0].today() >= 8, "{}", both[0].today());
    assert_eq!(both[0].today(), both[1].today());
    see_each_other(&both);
}

#[test]
fn what_one_sends_the_other_gets() {
    let mut both = both([3, 3]);
    play_on(&mut both, 400);
    both[0].county.arrives(0, Good::Meat, 20, 0).expect("their own town");
    let had = both[1].town().stock().get(Good::Meat);
    let gift = sim::town::orders::Order::Send { from: 0, to: 2, good: Good::Meat, amount: 20 };
    both[0].bid(gift).expect("by boat");
    let mut most = had;
    for _ in 0..40 {
        play_on(&mut both, 10);
        most = most.max(both[1].town().stock().get(Good::Meat));
    }
    let told = |p: &TownPlay| p.log.iter().map(|t| t.text.clone()).collect::<Vec<_>>();
    assert!(told(&both[1]).iter().any(|t| t.contains("20 meat came from Ashby (friend)") && t.ends_with("a gift")), "{:?}", told(&both[1]));
    assert!(told(&both[0]).iter().any(|t| t.ends_with("got 20 meat")), "{:?}", told(&both[0]));
    assert!(both[1].friend_notes().iter().any(|n| n.text.contains("a gift")));
    both[1].watch(NEWS_S, true);
    assert!(both[1].friend_notes().is_empty(), "it does not stay for ever");
    assert!(both[0].county.shipments().is_empty() && most > had.saturating_sub(20));
}

#[test]
fn there_is_one_clock_and_the_slower_one_has_their_way() {
    let mut both = both([3, 3]);
    both[0].go_on(2);
    play_on(&mut both, 10);
    assert_eq!((both[0].common_speed(), both[1].common_speed()), (0, 0));
    assert!(both[0].friend_note().is_some_and(|n| n.text.contains("slower")) && both[1].friend_note().is_none());
    both[1].go_on(2);
    let day = both[0].today();
    play_on(&mut both, 10);
    assert!(both[0].today() >= day + 8, "both want it to go fast");
    both[1].paused = true;
    play_on(&mut both, 1);
    let day = both[0].today();
    play_on(&mut both, 30);
    assert_eq!((both[0].today(), both[1].today()), (day, day));
    assert!(both[0].friend_note().is_some_and(|n| n.text.contains("paused")));
    both[1].go_on(0);
    play_on(&mut both, 30);
    assert!(both[0].today() > day);
}

#[test]
fn who_falls_behind_catches_up_and_nobody_waits() {
    let mut both = both([3, 3]);
    let day = both[0].today();
    // The friend's window is covered for a minute.
    let [a, b] = &mut both;
    pass_on(b, a);
    for _ in 0..600 {
        a.advance(0.1);
        pass_on(a, b);
    }
    assert!(a.today() >= day + 5 && b.today() == day);
    play_on(&mut both, 2);
    assert_eq!(both[0].today(), both[1].today());
    see_each_other(&both);
}

#[test]
fn who_steps_away_does_not_stop_the_world_for_the_other() {
    let mut both = both([3, 3]);
    play_on(&mut both, 5);
    both[1].watch(watch::AWAY_S, false);
    let day = both[1].today();
    both[1].county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 30, Stock::new(0, 0, 0));
    both[1].county.towns[0].tick = day;
    play_on(&mut both, 100);
    assert!(both[1].is_running() && both[0].today() > day + 5);
    both[1].watch(0.1, true);
    assert!(both[1].shows_report(), "and they are told what they missed");
}

#[test]
fn who_was_away_for_long_goes_on_from_where_they_left() {
    let mut both = both([200, 40]);
    play_on(&mut both, 60);
    let [a, b] = [both[0].today(), both[1].today()];
    assert!((205..212).contains(&a) && (45..52).contains(&b), "nobody's village is left to itself for {a} to {b}");
    let seen = &both[1].county.towns[2];
    assert!(seen.tick.abs_diff(b) <= 1 && seen.stock() == both[0].county.towns[0].stock());
}

#[test]
fn both_play_on_alone_and_find_each_other_again() {
    let mut both = both([3, 3]);
    play_on(&mut both, 30);
    both[1].paused = true;
    play_on(&mut both, 1);
    // Both keep their own game, and open it another day.
    let mut again = both.map(|p| open(Save::read(&saved(&p).text()).expect("a save"), |_| villages().0.sites));
    for p in &mut again {
        assert!(!p.is_shared() && !p.county.is_shared() && p.county.is_players(0));
        assert_eq!(names(p)[2], "Ashby (NPC)");
        assert!(p.villages[2].theirs == Some(0) && p.villages[3].theirs == Some(1));
        p.go_on(0);
        wait(p, 30);
    }
    let known = again[0].villages.len();
    meet(&mut again, true);
    assert_eq!(again[0].villages.len(), known, "nothing is there twice");
    assert_eq!(names(&again[0])[2], "Ashby (friend)");
    play_on(&mut again, 30);
    see_each_other(&again);
    // One leaves.
    again[0].is_left_alone();
    assert!(names(&again[0])[2].ends_with(NEIGHBOUR) && !again[0].is_shared());
    // Somebody else comes: what was the friend's stays on its own.
    let mut other = alone(9_000.0, again[0].today());
    std::mem::swap(&mut other, &mut again[1]);
    meet(&mut again, false);
    assert_eq!(again[0].villages.len(), known + 2);
    assert!(!again[0].county.is_friends(2) && again[0].county.is_friends(known));
}

#[test]
fn what_is_on_its_way_when_a_friend_leaves_is_theirs_when_they_are_back() {
    let mut both = both([3, 3]);
    play_on(&mut both, 400);
    let send = |p: &mut TownPlay, amount| {
        p.county.arrives(0, Good::Meat, amount, 0).expect("their own town");
        p.bid(sim::town::orders::Order::Send { from: 0, to: 2, good: Good::Meat, amount }).expect("by boat");
    };
    send(&mut both[0], 20);
    // One quits, and goes on alone for a while. What is sent then stays with whoever looks after the village.
    let [a, mut b] = both;
    let mut a = open(Save::read(&saved(&a).text()).expect("a save"), |_| villages().0.sites);
    b.is_left_alone();
    a.go_on(0);
    wait(&mut a, 200);
    assert!(a.county.shipments().is_empty());
    // It is kept if they quit once more.
    let a = open(Save::read(&saved(&a).text()).expect("a save"), |_| villages().0.sites);
    let mut both = [a, b];
    meet(&mut both, true);
    let told = || both[1].log.iter().filter(|t| t.text.contains("20 meat came from Ashby")).count();
    assert_eq!(told(), 1);
}

#[test]
fn who_settles_later_finds_the_friend_there_and_a_road_joins_them() {
    let mut a = alone(0.0, 20);
    // The other still leads a band.
    a.friend = Some(Friend::new(hello("a")));
    let mut friend = Friend::new(hello("b"));
    assert!(matches!(a.words(|_| None)[..], [Word::Hello { .. }]), "who they are comes first");
    a.hear(hello("b"));
    friend.hear(hello("a"));
    let mut far: Option<TownPlay> = None;
    for word in a.words(|_| None) {
        match word {
            Word::Village(v) => match &mut far {
                None => far = Some(TownPlay::of_a_friend(laid(5, DVec2::ZERO), Climate::default(), *v)),
                Some(far) => settles(far, *v),
            },
            word => friend.hear(word),
        }
    }
    let far = far.expect("a village");
    assert_eq!((names(&far), far.roots(), friend.day()), (vec!["Ashby (friend)", "Millbrook (NPC)"], vec![5], Some(20)));

    // It shows where the band is until it settles.
    let walks = Walkers { at: [700.0, 0.0], ahead: [1.0, 0.0], people: 8, walking: true };
    for word in friend.words_of_band((false, 0), walks) {
        a.hear(word);
    }
    let seen = a.friend.as_ref().expect("a friend");
    assert_eq!((seen.band_at(), seen.people(0.0).len()), (Some(DVec2::new(700.0, 0.0)), 8));

    let mut b = TownPlay::with(port(0), laid(9, DVec2::new(900.0, 0.0)));
    b.friend = Some(friend);
    b.begins_on(20);
    b.takes_in(far, vec![(5, vec![DVec2::ZERO, DVec2::X])], Some((5, vec![DVec2::ZERO, DVec2::X * 900.0])));
    b.go_on_together();
    b.begin();
    assert_eq!(names(&b), ["Thornwick", "Ashby (friend)", "Millbrook (NPC)"]);
    let day = b.today();
    let mut both = [a, b];
    both[0].go_on(0);
    play_on(&mut both, 30);
    assert_eq!((both[0].today(), both[1].today() > day), (both[1].today(), true));
    let [a, b] = &both;
    assert_eq!(names(a), ["Ashby", "Millbrook (NPC)", "Thornwick (friend)"]);
    assert!(a.county.road(0, 2).is_some() && b.county.road(0, 1).is_some() && b.county.road(1, 2).is_some());
    assert_eq!(a.villages[2].from.as_ref().map(|f| f.0), Some(0));
    assert!(a.friend.as_ref().is_some_and(|f| f.band_at().is_none()), "there is no band any more");
    see_each_other(&both);
    // Goods go by that road.
    both[0].bid(sim::town::orders::Order::Send { from: 0, to: 2, good: Good::Meat, amount: 5 }).expect("by road");
    play_on(&mut both, 100);
    let told: Vec<_> = both[1].log.iter().map(|t| &t.text).collect();
    assert!(told.iter().any(|t| t.contains("5 meat came from Ashby (friend)")), "{told:?} {:?} {:?}", both[0].county.shipments(), both[0].county.waiting());
    // It is a game like any other, that opens again.
    Save::read(&saved(&both[1]).text()).expect("a save");
}

#[test]
fn the_friend_hears_of_a_village_that_is_founded() {
    let mut both = both([3, 3]);
    let hearth = DVec2::new(0.0, 3_000.0);
    let stock = both[0].county.towns[0].stock();
    assert!(FIRST_PEOPLE <= both[0].county.towns[0].idle(), "{stock:?}");
    both[0].founded(1, laid(30, hearth), vec![DVec2::ZERO, hearth], Resources::default(), Climate::default(), |_| 1.0);
    assert_eq!(both[0].villages.len(), 5, "{:?}", both[0].refusal);
    play_on(&mut both, 12);
    assert_eq!(both[1].villages.len(), 5);
    let v = &both[1].villages[4];
    assert!(v.theirs == Some(4) && v.hearth == hearth && v.name.ends_with(FRIENDS) && v.from.as_ref().is_some_and(|f| f.0 == 2));
    see_each_other(&both);
}

#[test]
fn the_settings_say_how_it_stands() {
    let [mut host, _] = both([3, 3]);
    let mut desk = Desk::new(1_600.0, 1_200.0);
    let mut says = |p: &mut TownPlay, what: &str| {
        p.settings = true;
        desk.frame(p, Vec::new());
        desk.frame(p, Vec::new()).iter().any(|(t, _)| t.contains(what))
    };
    assert!(says(&mut host, "Stop sharing"));
    host.is_left_alone();
    assert!(says(&mut host, "Invite a friend"));
    host.company = Company::Open { room: "amber-birch".into(), link: None };
    assert!(says(&mut host, "amber-birch") && says(&mut host, "Close the room"));
    host.company = Company::Failed("no network".into());
    assert!(says(&mut host, "no network"));
}
