use serde_json::Value;

use super::super::Plot;
use super::super::charter::Stores;
use super::super::components::{Building, Ground, PlotId, Resources, Soil, Stock};
use super::super::county::County;
use super::super::crown::tests::supply;
use super::super::decrees::Decree;
use super::super::loyalty::Rank;
use super::super::region::Rule;
use super::super::region::tests::regions;
use super::*;
use crate::ambition::{Ambitions, Realm};
use crate::ecs::{Permille, Rng};

/// A game as a build of 2026-12-25 wrote it. Do not write it anew to make a test pass: players have
/// saves like it.
const OLD: &str = include_str!("2026-12-25.json");

/// What there is to be saved of a game.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Game {
    county: County,
    ambitions: Ambitions,
    realms: Vec<Realm>,
}

/// A kingdom with regions, a neighbour and a bit of everything else going on.
fn game() -> Game {
    let mut c = regions();
    let mut rng = Rng::new(3);
    c.add_neighbour(c.towns[1].clone(), 700);
    c.decree(Decree::Houses(3)).expect("a decree");
    c.decree(Decree::Each(BuildingKind::Church))
        .expect("another");
    let seat = c.regions()[0].seat;
    assert!(c.name_region(seat, "Eastmarch") && c.rule_region(seat, Rule::Home));
    assert!(c.set_colours(4) && c.set_stores(Stores::Shared));
    let realms = vec![Realm::new(&c, (0..10).collect()), Realm::new(&c, vec![10])];
    let mut ambitions = Ambitions::deal(&mut rng, 2);
    ambitions.keep_any(1, &mut rng);
    let mut g = Game {
        county: c,
        ambitions,
        realms,
    };
    for _ in 0..40 {
        supply(&mut g.county);
        live(&mut g, 1);
    }
    g
}

fn live(g: &mut Game, days: u32) {
    for _ in 0..days {
        g.county.step();
        g.ambitions.judge(&g.county, &mut g.realms);
    }
}

fn write(g: &Game) -> String {
    serde_json::to_string(g).expect("it can be written")
}

fn read(s: &str) -> Game {
    serde_json::from_str(s).expect("it can be read")
}

#[test]
fn a_game_goes_on_as_if_it_had_never_been_saved() {
    let mut g = game();
    let mut again = read(&write(&g));
    assert_eq!(again, g);
    live(&mut g, 15);
    live(&mut again, 15);
    assert_eq!(again.county.state_hash(), g.county.state_hash());
    assert_eq!(again, g);
}

/// If this fails, something was added to the state without `#[serde(default)]`, or something in it
/// was renamed without `#[serde(alias = "...")]`.
#[test]
fn an_old_save_can_be_read() {
    let mut g = read(OLD);
    assert_eq!(g.county.towns.len(), 11);
    assert_eq!(g.county.rank(), Rank::Kingdom);
    assert_eq!(g.county.regions()[0].name, "Eastmarch");
    assert_eq!(g.county.decrees().len(), 1);
    assert!(g.county.towns.iter().all(|t| t.population() > 0));
    live(&mut g, 40);
    assert_eq!(read(&write(&g)), g);
}

#[test]
fn what_is_new_or_gone_since_does_not_matter() {
    let mut save: Value = serde_json::from_str(OLD).expect("it is JSON");
    let village = save
        .pointer_mut("/county/towns/0/village/0")
        .and_then(Value::as_object_mut)
        .expect("a village");
    let grain = village["stock"]["Grain"].clone();
    for table in ["stock", "prices"] {
        let table = village[table].as_object_mut().expect("a table by name");
        table.remove("Bread").expect("a good");
        table.insert("Moonlight".into(), 1.into());
    }
    village.remove("used");
    village.insert("since_removed".into(), 3.into());
    let g: Game = serde_json::from_value(save).expect("it can be read");
    let t = &g.county.towns[0];
    assert_eq!(Value::from(t.stock().get(Good::Grain)), grain);
    assert_eq!(t.stock().get(Good::Bread), 0);
    assert_eq!(t.price(Good::Bread), super::super::market::FIRST_PRICE);
}

#[test]
fn a_fishery_of_an_old_save_becomes_a_dock_on_the_shore() {
    let land = [
        plot(1, 0, Ground::Village, None),
        plot(2, 50, Ground::Village, None),
        plot(3, 90, Ground::Village, None),
    ];
    let mut t = Town::with(7, land, 12, Stock::new(500, 500, 0));
    let (at, _) = t.plot(PlotId(3)).expect("a plot");
    let (b, kind) = (t.spawn(), BuildingKind::Dock);
    let work = kind.labour();
    t.buildings.insert(
        b,
        Building {
            kind,
            plot: at,
            work,
        },
    );
    let old = serde_json::to_string(&t).expect("written");
    let old = old.replace("\"Dock\"", "\"Fishery\"");
    assert!(old.contains("Fishery"));
    let read = |s: &str| serde_json::from_str::<Town>(s).expect("it can be read");
    let mut shore = land.to_vec();
    shore.push(plot(9, 100, Ground::Shore, None));
    let mut t = read(&old);
    assert_eq!(t.move_onto(shore), 0);
    assert_eq!(t.harbour(), Some(PlotId(9)));
    assert_eq!(read(&old).move_onto(land), 1, "there is no shore");
}

#[test]
fn what_keepers_sent_before_there_were_routes_can_be_read() {
    let old = r#"{"Send":{"to":2,"good":"Grain","amount":60}}"#;
    let order: super::super::hall::Order = serde_json::from_str(old).expect("it can be read");
    let days = super::super::routes::USUAL_DAYS;
    let (to, good) = (2, Good::Grain);
    assert_eq!(order, super::super::hall::Order::Keep { to, good, days });
}

#[test]
fn boats_and_routes_go_on_where_they_were() {
    let mut c = super::super::lanes::tests::with_boats(2);
    c.set_route(0, 1, Good::Grain, 30).expect("it trades");
    c.send(0, 1, Good::Wood, 700).expect("it trades");
    (0..3).for_each(|_| _ = c.step());
    let text = serde_json::to_string(&c).expect("written");
    let mut again: County = serde_json::from_str(&text).expect("read");
    assert_eq!(again, c);
    for _ in 0..30 {
        c.step();
        again.step();
    }
    assert_eq!(again.state_hash(), c.state_hash());
}

/// Writes a save to be kept: `cargo test -p sim writes_a_save -- --ignored`.
#[test]
#[ignore = "writes a file"]
fn writes_a_save() {
    let to = std::env::temp_dir().join("save.json");
    std::fs::write(&to, write(&game())).expect("written");
    println!("{}", to.display());
}

fn plot(id: u32, x: i32, ground: Ground, within: Option<u32>) -> Plot {
    Plot {
        id: PlotId(id),
        ground,
        at: (x, 0),
        trees: Permille::ZERO,
        within: within.map(PlotId),
        spare_m2: 0,
    }
}

#[test]
fn a_town_moves_onto_land_that_is_laid_out_differently() {
    let land = [
        plot(1, 0, Ground::Village, None),
        plot(2, 50, Ground::Village, None),
        plot(3, 100, Ground::Village, None),
        plot(4, 300, Ground::Field, None),
        plot(5, 310, Ground::Village, Some(4)),
        plot(6, 330, Ground::Village, Some(4)),
    ];
    let mut t = Town::with(7, land, 12, Stock::new(500, 500, 0));
    let mut put = |plot: u32, kind: BuildingKind| {
        let (at, _) = t.plot(PlotId(plot)).expect("a plot");
        if t.building_on(PlotId(plot)).is_none() {
            let b = t.spawn();
            let work = kind.labour();
            t.buildings.insert(
                b,
                Building {
                    kind,
                    plot: at,
                    work,
                },
            );
        }
    };
    put(3, BuildingKind::Church);
    put(4, BuildingKind::Urban);
    put(6, BuildingKind::Bakery);
    let people = t.population();
    let kinds = |t: &Town| {
        let mut all: Vec<_> = t.buildings.iter().map(|(_, b)| b.kind).collect();
        all.sort_unstable();
        all
    };
    let had = kinds(&t);

    // Other numbers, the other way round, and all a little further on.
    let other = [
        plot(11, 335, Ground::Village, Some(16)),
        plot(12, 104, Ground::Village, None),
        plot(13, 52, Ground::Village, None),
        plot(14, 3, Ground::Village, None),
        plot(16, 290, Ground::Field, None),
    ];
    assert_eq!(t.move_onto(other), 0);
    assert_eq!((kinds(&t), t.population()), (had, people));
    let stands = |t: &Town, id| t.building_on(PlotId(id)).map(|(_, b)| b.kind);
    assert_eq!(stands(&t, 12), Some(BuildingKind::Church));
    assert_eq!(stands(&t, 16), Some(BuildingKind::Urban));
    assert_eq!(stands(&t, 11), Some(BuildingKind::Bakery));

    // And where there is hardly any land, what finds no room is gone.
    let had = t.buildings.len();
    let lost = t.move_onto([plot(1, 0, Ground::Village, None)]);
    assert_eq!((lost as usize, t.buildings.len()), (had - 1, 1));
    for _ in 0..30 {
        t.step(&[]);
    }
}

#[test]
fn a_parcel_keeps_its_soil_and_has_fair_soil_if_the_save_is_older() {
    let has = Resources::default().and(Resource::Iron).on(Soil::Rich);
    let mut saved = serde_json::to_value(has).expect("it can be written");
    assert_eq!(serde_json::from_value(saved.clone()).ok(), Some(has));
    let row = saved.as_object_mut().expect("a map");
    assert!(row.remove("soil").is_some());
    let old: Resources = serde_json::from_value(saved).expect("it can be read");
    assert_eq!(old, has.on(Soil::Fair));
}
