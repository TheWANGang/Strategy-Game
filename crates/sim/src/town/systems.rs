//! The village demo's rules, in the order [`schedule`] runs them, once a day.

use std::collections::BTreeMap;

use super::components::{BuildingKind, Education, Good, Home, Job, Need, Peasant};
use super::{
    BEDS, Event, LEARNING_DAYS, LEARNS_AT, LEAVES_AFTER, NEWCOMER_EVERY, SCHOOLED, Town, WELCOMING,
};
use crate::ecs::{Entity, Permille, Schedule};

/// How fast a need recovers in a day when it is met, and wears away when it is not.
const RECOVERS: Permille = Permille::new(100);
const WEARS: Permille = Permille::new(60);

/// The rules, in order. Changing the order changes the game.
#[must_use]
pub fn schedule() -> Schedule<Town, Event> {
    Schedule::default()
        .then("build", build)
        .then("work", work)
        .then("house", house)
        .then("consume", consume)
        .then("services", services)
        .then("learn", learn)
        .then("leave", leave)
        .then("arrive", arrive)
}

/// Every builder does a day's work, on the oldest unfinished building first. Farmers who have
/// no farm yet do the same, on farms only.
pub fn build(w: &mut Town, events: &mut Vec<Event>) {
    let farms = w.places(Job::Farmer).unwrap_or(0);
    let waiting = w.workers(Job::Farmer).saturating_sub(farms);
    put_up(w, waiting, |k| k == BuildingKind::Farm, events);
    put_up(w, w.workers(Job::Builder), |_| true, events);
}

fn put_up(
    w: &mut Town,
    mut hands: u32,
    which: impl Fn(BuildingKind) -> bool,
    events: &mut Vec<Event>,
) {
    for (e, b) in w.buildings.iter_mut().filter(|(_, b)| which(b.kind)) {
        if hands == 0 {
            break;
        }
        let todo = b.kind.labour().saturating_sub(b.work);
        if todo == 0 {
            continue;
        }
        let done = todo.min(hands);
        hands -= done;
        b.work += done;
        if done == todo {
            events.push(Event::Finished {
                building: e,
                kind: b.kind,
            });
        }
    }
}

/// Everybody whose job makes a good adds a day's worth to the village's stock.
pub fn work(w: &mut Town, _: &mut Vec<Event>) {
    for job in Job::ALL {
        if let Some(good) = job.workplace().and_then(BuildingKind::makes) {
            w.add_stock(good, w.makes(job));
        }
    }
}

/// People without a home move into free beds, first come first served.
pub fn house(w: &mut Town, _: &mut Vec<Event>) {
    let mut lodgers: BTreeMap<Entity, u32> = BTreeMap::new();
    for (_, h) in w.homes.iter() {
        *lodgers.entry(h.0).or_default() += 1;
    }
    let houses = w.finished(BuildingKind::House).map(|(e, _)| e);
    let free: Vec<Entity> = houses
        .flat_map(|e| {
            let taken = lodgers.get(&e).copied().unwrap_or(0);
            (taken..BEDS).map(move |_| e)
        })
        .collect();
    let homeless: Vec<Entity> = w
        .peasants
        .entities()
        .filter(|p| !w.homes.contains(*p))
        .collect();
    for (p, house) in homeless.into_iter().zip(free) {
        w.homes.insert(p, Home(house));
    }
}

/// Moves a need towards met or unmet by a day.
fn shift(p: &mut Peasant, need: Need, met: bool) {
    let now = p.need(need);
    let to = if met {
        now.saturating_add(RECOVERS)
    } else {
        now.saturating_sub(WEARS)
    };
    p.set_need(need, to);
}

/// Everybody, those who lack `need` most first, so that what is short is shared round.
fn neediest_first(w: &Town, need: Need) -> Vec<Entity> {
    let mut by: Vec<(Permille, Entity)> =
        w.peasants.iter().map(|(e, p)| (p.need(need), e)).collect();
    by.sort_unstable();
    by.into_iter().map(|(_, e)| e).collect()
}

/// Everybody draws their ration of each good from the stock. The first day somebody goes
/// without is told, and not again until there has been enough for all.
pub fn consume(w: &mut Town, events: &mut Vec<Event>) {
    for (good, need) in [
        (Good::Grain, Need::Grain),
        (Good::Wood, Need::Wood),
        (Good::Meat, Need::Meat),
    ] {
        let mut short = false;
        for e in neediest_first(w, need) {
            let fed = w.take_stock(good, good.ration());
            short |= !fed;
            if let Some(p) = w.peasants.get_mut(e) {
                shift(p, need, fed);
            }
        }
        if w.set_short(good, short) {
            events.push(Event::RanOut { good });
        }
    }
}

/// A home, a seat in a church with priests and a marketplace are had or not. One marketplace
/// does for the whole village.
pub fn services(w: &mut Town, _: &mut Vec<Event>) {
    let market = w.finished(BuildingKind::Marketplace).next().is_some();
    let mut seats = w.seats();
    for e in neediest_first(w, Need::Church) {
        let housed = w.homes.contains(e);
        if let Some(p) = w.peasants.get_mut(e) {
            shift(p, Need::Home, housed);
            shift(p, Need::Church, seats > 0);
            shift(p, Need::Marketplace, market);
        }
        seats = seats.saturating_sub(1);
    }
}

/// People learn to read and write one at a time. A priest who cannot yet teaches themself;
/// apart from that the churches teach the content, until [`SCHOOLED`] of those they serve can.
pub fn learn(w: &mut Town, events: &mut Vec<Event>) {
    let is_new = |e: &Entity| w.peasants.get(*e).is_some_and(|p| !p.is_educated());
    let priests = w.jobs.iter().filter(|(_, j)| **j == Job::Priest);
    let alone = priests.map(|(e, _)| e).find(is_new);
    let served = w.seats().min(w.population());
    let at_church = || {
        let room = w.educated() < SCHOOLED.of(served);
        // Who has begun goes on, so that nobody's days are wasted.
        let pupils = w
            .peasants
            .iter()
            .filter(|(_, p)| room && !p.is_educated() && p.contentment() >= LEARNS_AT);
        pupils
            .max_by_key(|(e, p)| (p.learning, std::cmp::Reverse(*e)))
            .map(|(e, _)| e)
    };
    let Some(e) = alone.or_else(at_church) else {
        return;
    };
    if let Some(p) = w.peasants.get_mut(e) {
        p.learning += 1;
        if p.learning >= LEARNING_DAYS {
            p.education = Education::Basic;
            events.push(Event::Learnt);
        }
    }
}

/// Going without grain or wood altogether, or without most things, is misery. After
/// [`LEAVES_AFTER`] days of it people leave: one a day, so there is time to put things right.
pub fn leave(w: &mut Town, events: &mut Vec<Event>) {
    for (_, p) in w.peasants.iter_mut() {
        let without = |n: Need| p.need(n) == Permille::ZERO;
        let hard =
            without(Need::Grain) || without(Need::Wood) || p.contentment() < Permille::new(300);
        p.misery = if hard { p.misery + 1 } else { 0 };
    }
    let worst = w
        .peasants
        .iter()
        .filter(|(_, p)| p.misery >= LEAVES_AFTER)
        .max_by_key(|(e, p)| (p.misery, std::cmp::Reverse(*e)))
        .map(|(e, _)| e);
    if let Some(e) = worst {
        w.despawn(e);
        events.push(Event::Left);
    }
}

/// While people are content and there is a bed to spare, somebody moves in every few days.
pub fn arrive(w: &mut Town, events: &mut Vec<Event>) {
    let welcoming = w.contentment() >= WELCOMING && w.beds() > w.population();
    if !welcoming {
        w.set_since_arrival(0);
        return;
    }
    let days = w.since_arrival() + 1;
    if days < NEWCOMER_EVERY {
        w.set_since_arrival(days);
        return;
    }
    w.set_since_arrival(0);
    w.add_peasant();
    events.push(Event::Arrived);
}
