use super::super::save::tests::{open, saved};
use super::super::players::Company;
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

const NAMES: [&str; 3] = ["Ben", "Sam", "Iulia"];

fn peer(k: usize) -> PeerId {
    PeerId::from([k as u8 + 1; 32])
}

fn id(k: usize) -> String {
    format!("id{k}")
}

fn hello(k: usize) -> Word {
    Word::Hello(Hello { id: id(k), name: NAMES[k].into(), seat: k as u8, at: [0.0; 2], apart: 30.0 })
}

/// The player with this seat, who knows nobody yet.
fn seated(k: usize) -> Others {
    Others::of(id(k), NAMES[k].into(), k as u8, Vec::new())
}

fn read(word: &Word) -> Word {
    serde_json::from_str(&serde_json::to_string(word).expect("written")).expect("read")
}

/// What the network does: every word is written out and read again. And what the app does: it lays
/// out the others' villages. All are at the table by their number.
fn talk(all: &mut [TownPlay]) {
    for from in 0..all.len() {
        for (to, word) in all[from].words(|_| None) {
            if let Some(to) = (0..all.len()).find(|k| peer(*k) == to) {
                hears(&mut all[to], from, read(&word));
            }
        }
    }
}

fn hears(to: &mut TownPlay, from: usize, word: Word) {
    match word {
        Word::Village(v) => settles(to, *v, from),
        word => to.hear(peer(from), word),
    }
}

fn settles(to: &mut TownPlay, v: Settled, from: usize) {
    let who = to.others.known(&id(from)).cloned().expect("who they are comes first");
    if to.knows_again(&v, &who) {
        return;
    }
    let hearth = DVec2::from_array(v.hearth);
    let road = to.road_to(&v, &to.others.me, &who.id).map(|(_, from, _)| (from, vec![to.villages[from].hearth, hearth]));
    let mut laid = laid(40 + to.villages.len(), hearth);
    laid.lanes = vec![(to.villages[0].settlement, vec![DVec2::ZERO, DVec2::X * 900.0])];
    to.other_settles(laid, road, Climate::default(), v, &who);
}

/// A player with a port and a neighbour, on this day.
fn alone(at: f64, day: u64) -> TownPlay {
    let mut p = TownPlay::with(port(day), laid(0, DVec2::new(at, 0.0)));
    let (_, neighbour) = villages();
    p.add_neighbour(1, neighbour, vec![DVec2::ZERO, DVec2::X * 900.0], Resources::default(), |_| 1.0);
    p.begin();
    p
}

/// Those of them who are not yet in touch meet, and tell each other all there is.
fn meet(all: &mut [TownPlay]) {
    for (k, p) in all.iter_mut().enumerate() {
        if p.others.me.is_empty() {
            p.others = seated(k);
        }
        for other in (0..3).filter(|o| *o != k) {
            p.others.comes(peer(other), hello(k));
        }
    }
    for _ in 0..3 {
        talk(all);
    }
}

/// So many who have settled across the water from each other, on these days, and have boats.
fn some(days: &[u64]) -> Vec<TownPlay> {
    let mut all: Vec<TownPlay> = days.iter().enumerate().map(|(k, day)| alone(5_000.0 * k as f64, *day)).collect();
    meet(&mut all);
    for p in &mut all {
        assert_eq!(p.villages.len(), 2 * days.len());
        assert!((2..p.villages.len()).all(|k| p.county.is_others(k)));
        p.county.build_boat(0, 2).expect("a boat");
        p.go_on(0);
    }
    all
}

/// All play for so long (s), each at their own frame rate.
fn play_on(all: &mut [TownPlay], seconds: u32) {
    for k in 0..seconds * 10 {
        for (n, p) in all.iter_mut().enumerate() {
            match n {
                0 => p.advance(0.1),
                _ if k % 3 == 0 => p.advance(0.3),
                _ => {}
            }
        }
        talk(all);
    }
}

fn names(p: &TownPlay) -> Vec<&str> {
    p.villages.iter().map(|v| v.name.as_str()).collect()
}

/// The number here of a village of somebody's.
fn of(p: &TownPlay, who: usize, number: usize) -> usize {
    p.of_theirs(&id(who), number).expect("a village")
}

fn told(p: &TownPlay) -> Vec<String> {
    p.log.iter().map(|t| t.text.clone()).collect()
}

fn notes(p: &TownPlay) -> Vec<String> {
    p.news_notes().into_iter().chain(p.others_notes()).map(|n| n.text).collect()
}

/// They are gone from each other's sight.
fn leaves(p: &mut TownPlay, who: usize) {
    p.is_left_by(peer(who));
}

fn again(p: &TownPlay, known: Vec<Known>) -> TownPlay {
    let mut out = open(Save::read(&saved(p).text()).expect("a save"), |_| villages().0.sites);
    out.others = Others::of(p.others.me.clone(), p.others.name.clone(), p.others.seat, known);
    out.names_alone();
    out
}

/// Whether each sees the others' towns as they are.
fn see_each_other(all: &[TownPlay]) {
    for p in all {
        for (k, v) in p.villages.iter().enumerate().filter(|(k, _)| p.county.is_others(*k)) {
            let w = v.whose.as_ref().expect("somebody's");
            let there = all.iter().find(|o| o.others.me == w.who).expect("here");
            assert_eq!(p.county.towns[k], there.county.towns[w.number]);
        }
    }
}

#[test]
fn each_has_a_game_of_their_own_and_sees_the_others() {
    let mut all = some(&[3, 3, 3]);
    assert_eq!(names(&all[0]), ["Ashby", "Millbrook (NPC)", "Ashby (Sam)", "Millbrook (NPC)", "Ashby (Iulia)", "Millbrook (NPC)"]);
    for p in &all {
        assert!(p.county.is_players(0) && p.county.seat() == 0 && !p.county.is_others(1));
        // Another's neighbour is by the road to them.
        assert!(p.county.road(2, 3).is_some() && p.county.road(0, 2).is_none() && p.county.lane(0, 2).is_some());
        assert_eq!(p.others.count(), 2);
    }
    play_on(&mut all, 60);
    assert!(all[0].today() >= 8, "{}", all[0].today());
    assert!(all.iter().all(|p| p.today() == all[0].today()));
    see_each_other(&all);
}

#[test]
fn what_one_sends_the_other_gets_and_nobody_else() {
    let mut all = some(&[3, 3, 3]);
    play_on(&mut all, 400);
    all[0].county.arrives(0, Good::Meat, 20, 0).expect("their own town");
    let gift = sim::town::orders::Order::Send { from: 0, to: 2, good: Good::Meat, amount: 20 };
    all[0].bid(gift).expect("by boat");
    play_on(&mut all, 400);
    let got = |p: &TownPlay| told(p).iter().any(|t| t.contains("20 meat came from Ashby (Ben)") && t.ends_with("a gift"));
    assert!(got(&all[1]) && !got(&all[2]), "{:?}", told(&all[1]));
    assert!(told(&all[0]).iter().any(|t| t.ends_with("got 20 meat")), "{:?}", told(&all[0]));
    assert!(all[0].county.shipments().is_empty());
}

#[test]
fn news_does_not_stay_for_ever() {
    let mut all = some(&[3, 3]);
    all[1].others.is_news("a gift".into());
    assert!(notes(&all[1]).iter().any(|n| n == "a gift"));
    all[1].watch(crate::town::players::NEWS_S, true);
    assert!(!notes(&all[1]).iter().any(|n| n == "a gift"));
}

#[test]
fn there_is_one_clock_and_the_slowest_has_their_way() {
    let mut all = some(&[3, 3, 3]);
    all[0].go_on(2);
    all[1].go_on(2);
    play_on(&mut all, 10);
    assert!(all.iter().all(|p| p.common_speed() == 0));
    assert!(notes(&all[0]).iter().any(|n| n == "Iulia takes it slower"), "{:?}", notes(&all[0]));
    all[2].go_on(2);
    let day = all[0].today();
    play_on(&mut all, 10);
    assert!(all[0].today() >= day + 8, "all want it to go fast");
    all[1].paused = true;
    play_on(&mut all, 1);
    let day = all[0].today();
    play_on(&mut all, 30);
    assert!(all.iter().all(|p| p.today() == day));
    assert!(notes(&all[2]).iter().any(|n| n == "Sam has paused"));
    // Whoever leaves holds up nobody.
    let _ = all.remove(1);
    leaves(&mut all[0], 1);
    leaves(&mut all[1], 1);
    all[0].advance(20.0);
    assert!(all[0].today() > day);
}

#[test]
fn who_falls_behind_catches_up_and_nobody_waits() {
    let mut all = some(&[3, 3]);
    let day = all[0].today();
    // The other's window is covered for a minute.
    let mut waiting = Vec::new();
    for _ in 0..600 {
        all[0].advance(0.1);
        waiting.append(&mut all[0].words(|_| None));
    }
    assert!(all[0].today() >= day + 5 && all[1].today() == day);
    for (_, word) in waiting {
        hears(&mut all[1], 0, word);
    }
    play_on(&mut all, 2);
    assert_eq!(all[0].today(), all[1].today());
    see_each_other(&all);
}

#[test]
fn who_steps_away_does_not_stop_the_world_for_the_others() {
    let mut all = some(&[3, 3]);
    play_on(&mut all, 5);
    all[1].watch(watch::AWAY_S, false);
    let day = all[1].today();
    all[1].county.towns[0] = Town::with(1, plots_of(&villages().0, |_| 1.0), 30, Stock::new(0, 0, 0));
    all[1].county.towns[0].tick = day;
    play_on(&mut all, 100);
    assert!(all[1].is_running() && all[0].today() > day + 5);
    all[1].watch(0.1, true);
    assert!(all[1].shows_report(), "and they are told what they missed");
}

#[test]
fn who_was_away_for_long_goes_on_from_where_they_left() {
    let mut all = some(&[200, 40]);
    play_on(&mut all, 60);
    let [a, b] = [all[0].today(), all[1].today()];
    assert!((205..212).contains(&a) && (45..52).contains(&b), "nobody's village is left to itself for {a} to {b}");
    let seen = &all[1].county.towns[2];
    assert!(seen.tick.abs_diff(b) <= 1 && seen.stock() == all[0].county.towns[0].stock());
}

#[test]
fn all_play_on_alone_and_find_each_other_again() {
    let mut all = some(&[3, 3, 3]);
    play_on(&mut all, 30);
    all[1].paused = true;
    play_on(&mut all, 1);
    // Each keeps their own game, and opens it another day.
    let mut back: Vec<TownPlay> = all.iter().map(|p| again(p, p.others.known.clone())).collect();
    for p in &mut back {
        assert!(!p.is_shared() && !p.county.is_shared() && p.county.is_players(0));
        assert!(names(p)[2].ends_with(", away)") && names(p)[3] == "Millbrook (NPC)", "{:?}", names(p));
        p.go_on(0);
        wait(p, 30);
    }
    meet(&mut back);
    assert!(back.iter().all(|p| p.villages.len() == 6), "nothing is there twice");
    assert_eq!(names(&back[0])[2], "Ashby (Sam)");
    play_on(&mut back, 30);
    see_each_other(&back);
    // One leaves, and what is theirs stays so.
    leaves(&mut back[0], 1);
    assert_eq!((names(&back[0])[2], names(&back[0])[4]), ("Ashby (Sam, away)", "Ashby (Iulia)"));
    assert!(back[0].is_shared());
    // Who was lost for a moment is told everything again.
    leaves(&mut back[1], 0);
    meet(&mut back);
    assert_eq!((names(&back[0])[2], back[0].villages.len()), ("Ashby (Sam)", 6));
}

#[test]
fn what_is_on_its_way_when_somebody_leaves_is_theirs_when_they_are_back() {
    let mut all = some(&[3, 3]);
    play_on(&mut all, 400);
    all[0].county.arrives(0, Good::Meat, 20, 0).expect("their own town");
    all[0].bid(sim::town::orders::Order::Send { from: 0, to: 2, good: Good::Meat, amount: 20 }).expect("by boat");
    // One quits, and goes on alone for a while. What is sent then stays with whoever looks after the village.
    let mut a = again(&all[0], all[0].others.known.clone());
    leaves(&mut all[1], 0);
    a.go_on(0);
    wait(&mut a, 200);
    assert!(a.county.shipments().is_empty());
    // It is kept if they quit once more.
    all[0] = again(&a, a.others.known.clone());
    meet(&mut all);
    assert_eq!(told(&all[1]).iter().filter(|t| t.contains("20 meat came from Ashby")).count(), 1);
}

#[test]
fn who_settles_later_finds_the_others_there_and_a_road_joins_them() {
    let mut a = alone(0.0, 20);
    a.others = seated(0);
    // The second still leads a band.
    a.others.comes(peer(1), hello(0));
    let mut others = seated(1);
    others.comes(peer(0), hello(1));
    assert!(matches!(a.words(|_| None)[..], [(_, Word::Hello(_))]), "who they are comes first");
    a.hear(peer(1), hello(1));
    let Word::Hello(h) = hello(0) else { unreachable!() };
    others.hello(peer(0), &h);
    let ben = others.known(&id(0)).cloned().expect("known");
    let mut far: Option<TownPlay> = None;
    for (_, word) in a.words(|_| None) {
        match word {
            Word::Village(v) => match &mut far {
                None => {
                    let mut first = TownPlay::of_another(laid(5, DVec2::ZERO), Climate::default(), *v, &ben);
                    first.others.known.clone_from(&others.known);
                    far = Some(first);
                }
                Some(far) => settles(far, *v, 0),
            },
            word => others.hear(peer(0), word),
        }
    }
    let far = far.expect("a village");
    assert_eq!((names(&far), far.roots(), others.day()), (vec!["Ashby (Ben)", "Millbrook (NPC)"], vec![5], Some(20)));

    // It shows where the band is until it settles.
    let walks = Walkers { at: [700.0, 0.0], ahead: [1.0, 0.0], people: 8, walking: true };
    for (_, word) in others.words_of_band((false, 0), walks) {
        a.hear(peer(1), word);
    }
    assert_eq!((a.others.band_at(1), a.others.people(0.0).len()), (Some(DVec2::new(700.0, 0.0)), 8));

    let mut b = TownPlay::with(port(0), laid(9, DVec2::new(900.0, 0.0)));
    b.others = others;
    b.begins_on(20);
    b.takes_in(far, vec![(5, vec![DVec2::ZERO, DVec2::X])], Some((5, vec![DVec2::ZERO, DVec2::X * 900.0])));
    b.go_on_together();
    b.begin();
    assert_eq!(names(&b), ["Thornwick", "Ashby (Ben)", "Millbrook (NPC)"]);
    let day = b.today();
    let mut all = vec![a, b];
    all[0].go_on(0);
    play_on(&mut all, 30);
    assert_eq!((all[0].today(), all[1].today() > day), (all[1].today(), true));
    let (a, b) = (&all[0], &all[1]);
    assert_eq!(names(a), ["Ashby", "Millbrook (NPC)", "Thornwick (Sam)"]);
    assert!(a.county.road(0, 2).is_some() && b.county.road(0, 1).is_some() && b.county.road(1, 2).is_some());
    assert_eq!(a.villages[2].from.as_ref().map(|f| f.0), Some(0));
    assert!(a.others.band_at(1).is_none(), "there is no band any more");
    see_each_other(&all);
    // Goods go by that road.
    all[0].bid(sim::town::orders::Order::Send { from: 0, to: 2, good: Good::Meat, amount: 5 }).expect("by road");
    play_on(&mut all, 100);
    assert!(told(&all[1]).iter().any(|t| t.contains("5 meat came from Ashby (Ben)")), "{:?}", told(&all[1]));
    // It is a game like any other, that opens again.
    Save::read(&saved(&all[1]).text()).expect("a save");
}

#[test]
fn the_others_hear_of_a_village_that_is_founded() {
    let mut all = some(&[3, 3, 3]);
    let hearth = DVec2::new(0.0, 3_000.0);
    all[0].founded(1, laid(30, hearth), vec![DVec2::ZERO, hearth], Resources::default(), Climate::default(), |_| 1.0);
    assert_eq!(all[0].villages.len(), 7, "{:?}", all[0].refusal);
    play_on(&mut all, 12);
    for p in &all[1..] {
        let k = of(p, 0, 6);
        let v = &p.villages[k];
        assert!(v.hearth == hearth && v.name.ends_with("(Ben)") && v.from.as_ref().is_some_and(|f| f.0 == of(p, 0, 0)));
        assert_eq!(p.towns_of(&id(0)), 2);
    }
    see_each_other(&all);
}

#[test]
fn nobody_sees_into_the_towns_of_others() {
    let mut all = some(&[3, 3]);
    let p = &mut all[0];
    let mut desk = Desk::new(1_600.0, 1_200.0);
    let mut says = |p: &mut TownPlay| {
        desk.frame(p, Vec::new());
        desk.frame(p, Vec::new()).into_iter().map(|t| t.0).collect::<Vec<_>>()
    };
    p.here = 2;
    let there = says(p);
    assert!(there.iter().any(|t| t.contains("Another player's town")), "{there:?}");
    for what in ["8 beds", "can read", "happy", "a day", "In store"] {
        assert!(!there.iter().any(|t| t.contains(what)), "{what} in {there:?}");
    }
    assert!(!Page::ALL.into_iter().any(|page| p.page_is_here(page)));
    p.point_at(Some(p.plots()[0].site.middle));
    assert!(p.hover.is_none(), "nor is anything told of what stands there");
    // From far off the player's own figures are back, though that town was the last one turned to.
    p.desk.away = true;
    assert!(!p.is_private());
    p.desk.away = false;
    // Neighbours are open to all, and so are one's own.
    for k in [0, 1, 3] {
        p.here = k;
        assert!(p.page_is_here(Page::Work) && !p.is_private(), "{k}");
    }
    // It is no different while they are away.
    leaves(p, 1);
    assert!(p.is_closed(2) && !p.is_closed(3));
}

#[test]
fn the_settings_and_the_list_say_how_it_stands() {
    let mut all = some(&[3, 3, 3]);
    let host = &mut all[0];
    let mut desk = Desk::new(1_600.0, 1_200.0);
    let mut says = |p: &mut TownPlay, what: &str| {
        p.settings = !p.others.open;
        desk.frame(p, Vec::new());
        desk.frame(p, Vec::new()).iter().any(|(t, _)| t.contains(what))
    };
    assert!(says(host, "Let others join"));
    host.others.company = Company::Open { room: "amber-birch".into(), link: None };
    assert!(says(host, "amber-birch") && says(host, "Play on alone") && says(host, "Players"));
    host.others.open = true;
    for what in ["Ben (you)", "Sam", "Iulia", "1 town"] {
        assert!(says(host, what), "{what}");
    }
    leaves(host, 1);
    assert!(says(host, "1 town, away"));
    leaves(host, 2);
    host.others.open = false;
    assert!(says(host, "Close the room"));
    host.others.company = Company::Failed("no network".into());
    assert!(says(host, "no network"));
}
