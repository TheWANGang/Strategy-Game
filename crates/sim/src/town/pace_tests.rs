//! How long a game takes, stage by stage. After a change in [`super::balance`] this says whether one
//! still fits in an evening:
//!
//! ```text
//! cargo test --release -p sim a_game_fits_in_an_evening -- --nocapture
//! ```

use std::ops::RangeInclusive;

use super::balance::town::SEASON_DAYS;
use super::county::County;
use super::hall::tests::{land, order, plots};
use super::hall::{Duty, Title};
use super::region::REGIONS;
use super::settlers::tests::live;
use super::{BuildingKind as B, Command, Job, Town};

/// When each stage should be reached, in turns of a season. With two minutes to a turn there are
/// about 75 in two and a half hours, and the last stage needs some of them to be played in.
const STAGES: [(&str, RangeInclusive<u64>); 5] = [
    ("somebody keeps the hall", 4..=8),
    ("a mayor", 7..=13),
    ("a second town", 16..=28),
    ("a crown", 32..=48),
    ("regions", 48..=64),
];

fn build(t: &mut Town, kind: B) -> bool {
    let plot = t.best_plot(kind);
    plot.is_some_and(|plot| t.apply(&Command::Build { plot, kind }).is_ok())
}

/// A sensible opening, two buildings at a time, until there is somebody to leave it all to.
fn open(t: &mut Town, plan: &mut Vec<B>) {
    if let Some(name) = t.hall().and_then(|h| Some(h.candidates().first()?.name)) {
        order(t, Command::Appoint { name });
        for duty in Duty::ALL {
            order(t, Command::HandOver { duty, on: true });
        }
        return;
    }
    let going_up = t.buildings.iter().filter(|(_, b)| t.is_going_up(b));
    if going_up.count() < 2 {
        let next = plan.last().copied();
        if next.is_some_and(|kind| build(t, kind)) {
            plan.pop();
        } else if next.is_none() && t.beds() <= t.population() {
            build(t, B::House);
        }
    }
    for (job, count) in [(Job::Woodcutter, 2), (Job::Farmer, 2), (Job::Builder, 3)] {
        if t.posts(job) < count {
            // Refused until there is a place for them.
            _ = t.apply(&Command::SetPosts { job, count });
        }
    }
}

/// The day that each stage is reached.
fn play(seed: u64) -> Vec<u64> {
    let mut c = County::new(Town::found(seed, plots()).with_resources(land()));
    let mut plan = vec![
        B::GuildHall,
        B::House,
        B::Farm,
        B::House,
        B::WoodcuttersHut,
        B::House,
    ];
    let mut days = Vec::new();
    for day in 1..=SEASON_DAYS * STAGES[STAGES.len() - 1].1.end() {
        if c.towns[0].keeper().is_none() {
            open(&mut c.towns[0], &mut plan);
        }
        live(&mut c, 1, REGIONS);
        let first = &c.towns[0];
        let is_mayor = first.hall().and_then(super::hall::Hall::title) == Some(Title::Mayor);
        let reached = match days.len() {
            0 => first.keeper().is_some(),
            1 => is_mayor,
            2 => c.towns.len() > 1,
            3 => c.raise_crown("Aldermark", 0, 0).is_ok(),
            _ => c.towns.len() >= REGIONS && c.draw_regions().is_ok(),
        };
        if reached {
            days.push(day);
        }
        if days.len() == STAGES.len() {
            break;
        }
    }
    days
}

#[test]
fn a_game_fits_in_an_evening() {
    let games: Vec<Vec<u64>> = std::thread::scope(|s| {
        let all: Vec<_> = (1..=3).map(|seed| s.spawn(move || play(seed))).collect();
        all.into_iter().map(|g| g.join().expect("plays")).collect()
    });
    for (n, (stage, turns)) in STAGES.iter().enumerate() {
        let day = |g: &Vec<u64>| g.get(n).copied();
        let at: Vec<_> = games.iter().map(day).collect();
        let in_turns: Vec<_> = at
            .iter()
            .map(|d| d.map(|d| d.div_ceil(SEASON_DAYS)))
            .collect();
        println!("{stage}: turns {in_turns:?}, days {at:?}, wanted {turns:?}");
        let fits = |t: &Option<u64>| t.is_some_and(|t| turns.contains(&t));
        assert!(in_turns.iter().all(fits), "{stage}: {in_turns:?}");
    }
}
