use super::super::save::tests::{open, world};
use super::super::tests::{Desk, play, villages, wait};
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

/// What the network does: every word is written out and read again.
fn pass_on(from: &mut TownPlay, to: &mut TownPlay) {
    for word in from.words() {
        let text = serde_json::to_string(&word).expect("written");
        to.hear(serde_json::from_str(&text).expect("read"));
    }
}

/// A host who has played for a while, and a friend who has just come.
fn both() -> (TownPlay, TownPlay) {
    let mut host = play();
    let mut far = villages().1;
    far.lanes = vec![(host.villages[0].settlement, vec![DVec2::ZERO, DVec2::X * 900.0])];
    host.add_overseas(1, far, Resources::default(), |_| 1.0);
    host.begin();
    wait(&mut host, 35);
    let day = host.today();
    assert_eq!(day, 3);
    (host.county.towns[0], host.county.towns[1]) = (port(day), port(day));
    host.county.build_boat(0, 1).expect("a boat");
    let word = host.invite(world(), false, |_| None).expect("there is a village");
    let text = serde_json::to_string(&word).expect("written");
    let Word::Come { save, village } = serde_json::from_str(&text).expect("read") else { panic!("not that word") };
    let mut guest = open(*save, |_| villages().0.sites);
    assert!(guest.joins(village));
    // The land that `open` lays out has no shore.
    (guest.county.towns[0], guest.county.towns[1]) = (port(day), port(day));
    (host, guest)
}

/// Both play for so long (s), each at their own frame rate.
fn play_on(host: &mut TownPlay, guest: &mut TownPlay, seconds: u32) {
    for k in 0..seconds * 10 {
        host.advance(0.1);
        if k % 3 == 0 {
            guest.advance(0.3);
        }
        pass_on(host, guest);
        pass_on(guest, host);
    }
}

#[test]
fn a_friend_takes_over_the_village_across_the_water() {
    let (mut host, mut guest) = both();
    assert!(host.county.is_players(0) && host.county.is_friends(1) && !host.is_guest());
    assert!(guest.county.is_players(1) && guest.county.is_friends(0) && guest.is_guest());
    assert_eq!((guest.here, guest.today()), (1, host.today()));
    assert!(!host.in_the_way(Tool::Found).is_empty(), "nobody founds villages meanwhile");
    let name = |p: &TownPlay, k: usize| p.villages[k].name.clone();
    assert_eq!(name(&host, 1), format!("{}{FRIENDS}", name(&guest, 1)));
    assert_eq!(name(&guest, 0), format!("{}{FRIENDS}", name(&host, 0)));
    play_on(&mut host, &mut guest, 60);
    assert!(host.today() >= 8, "{}", host.today());
    assert_eq!(host.today(), guest.today());
    assert_eq!(host.county.towns, guest.county.towns);
    assert!(host.invite(world(), false, |_| None).is_none(), "one friend at a time");
}

#[test]
fn what_one_sends_the_other_gets() {
    let (mut host, mut guest) = both();
    play_on(&mut host, &mut guest, 400);
    let had = guest.town().stock().get(Good::Meat);
    host.county.arrives(0, Good::Meat, 20, 0).expect("their own town");
    let gift = sim::town::orders::Order::Send { from: 0, to: 1, good: Good::Meat, amount: 20 };
    host.bid(gift).expect("by boat");
    let mut most = had;
    for _ in 0..40 {
        play_on(&mut host, &mut guest, 10);
        most = most.max(guest.town().stock().get(Good::Meat));
    }
    let told = |p: &TownPlay| p.log.iter().map(|t| t.text.clone()).collect::<Vec<_>>();
    assert!(told(&guest).iter().any(|t| t.contains("20 meat came from ") && t.ends_with("a gift")), "{:?}", told(&guest));
    assert!(told(&host).iter().any(|t| t.ends_with("got 20 meat")), "{:?}", told(&host));
    assert!(guest.friend_notes().iter().any(|n| n.text.contains("a gift")));
    guest.watch(NEWS_S, true);
    assert!(guest.friend_notes().is_empty(), "it does not stay for ever");
    assert!(host.county.shipments().is_empty());
    assert!(most > had.saturating_sub(20));
}

#[test]
fn there_is_one_clock_and_the_slower_one_has_their_way() {
    let (mut host, mut guest) = both();
    host.go_on(2);
    play_on(&mut host, &mut guest, 10);
    assert_eq!((host.common_speed(), guest.common_speed()), (0, 0));
    assert!(host.friend_note().is_some_and(|n| n.text.contains("slower")) && guest.friend_note().is_none());
    guest.go_on(2);
    let day = host.today();
    play_on(&mut host, &mut guest, 10);
    assert!(host.today() >= day + 8, "both want it to go fast");
    guest.paused = true;
    play_on(&mut host, &mut guest, 1);
    let day = host.today();
    play_on(&mut host, &mut guest, 30);
    assert_eq!((host.today(), guest.today()), (day, day));
    assert!(host.friend_note().is_some_and(|n| n.text.contains("paused")));
    guest.go_on(0);
    play_on(&mut host, &mut guest, 30);
    assert!(host.today() > day);
}

#[test]
fn who_falls_behind_catches_up_and_nobody_waits() {
    let (mut host, mut guest) = both();
    pass_on(&mut guest, &mut host);
    let day = host.today();
    // The friend's window is covered for a minute.
    for _ in 0..600 {
        host.advance(0.1);
        pass_on(&mut host, &mut guest);
    }
    assert!(host.today() >= day + 5 && guest.today() == day);
    play_on(&mut host, &mut guest, 2);
    assert_eq!(host.today(), guest.today());
    assert_eq!(host.county.towns, guest.county.towns);
}

#[test]
fn who_steps_away_does_not_stop_the_world_for_the_other() {
    let (mut host, mut guest) = both();
    play_on(&mut host, &mut guest, 5);
    guest.watch(watch::AWAY_S, false);
    let day = guest.today();
    guest.county.towns[1] = Town::with(1, plots_of(&villages().0, |_| 1.0), 30, Stock::new(0, 0, 0));
    guest.county.towns[1].tick = day;
    play_on(&mut host, &mut guest, 100);
    assert!(guest.is_running() && host.today() > day + 5);
    guest.watch(0.1, true);
    assert!(guest.shows_report(), "and they are told what they missed");
}

#[test]
fn a_village_is_on_its_own_again_when_the_friend_has_left() {
    let (mut host, mut guest) = both();
    play_on(&mut host, &mut guest, 30);
    guest.paused = true;
    play_on(&mut host, &mut guest, 1);
    host.is_left_alone();
    assert!(host.villages[1].name.ends_with(NEIGHBOUR) && !host.is_shared());
    let day = host.today();
    wait(&mut host, 60);
    assert!(host.today() > day + 4, "nobody holds the clock any more");
    assert!(host.invite(world(), false, |_| None).is_some(), "and somebody can come again");
    // The friend can play on, but it is not their game.
    guest.is_left_alone();
    guest.go_on(0);
    wait(&mut guest, 30);
    assert!(guest.is_guest() && guest.county.is_players(1) && !guest.is_shared());
}

#[test]
fn a_shared_game_that_is_kept_is_played_on_alone() {
    let (mut host, mut guest) = both();
    play_on(&mut host, &mut guest, 20);
    let again = open(Save::read(&super::super::save::tests::saved(&host).text()).expect("a save"), |_| villages().0.sites);
    assert!(!again.is_shared() && !again.county.is_shared() && !again.county.is_players(1));
    assert!(again.villages[1].name.ends_with(NEIGHBOUR), "{}", again.villages[1].name);
}

#[test]
fn the_settings_say_how_it_stands() {
    let (mut host, _) = both();
    let mut desk = Desk::new(1_600.0, 1_200.0);
    let mut says = |p: &mut TownPlay, what: &str| {
        p.settings = true;
        desk.frame(p, Vec::new());
        desk.frame(p, Vec::new()).iter().any(|(t, _)| t.contains(what))
    };
    assert!(says(&mut host, "Stop playing together"));
    host.is_left_alone();
    assert!(says(&mut host, "Invite a friend"));
    host.company = Company::Open { room: "amber-birch".into(), link: None };
    assert!(says(&mut host, "amber-birch") && says(&mut host, "Close the room"));
    host.company = Company::Failed("no network".into());
    assert!(says(&mut host, "no network"));
}
