//! The village demo's rules, in the order [`schedule`] runs them, once a day.

use std::collections::BTreeMap;

use super::components::{BuildingKind, Good, Home, Job, Need, Peasant};
use super::{BEDS, Event, LEAVES_AFTER, NEWCOMER_EVERY, SEATS, Town, WELCOMING};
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
        .then("shelter and worship", shelter_and_worship)
        .then("leave", leave)
        .then("arrive", arrive)
}

/// Every builder does a day's work, on the oldest unfinished building first.
pub fn build(w: &mut Town, events: &mut Vec<Event>) {
    let mut hands = w.workers(Job::Builder);
    for (e, b) in w.buildings.iter_mut() {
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
        if let Some((good, each)) = job.makes() {
            let made = w.workers(job).saturating_mul(each);
            w.add_stock(good, made);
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
        (Good::Wheat, Need::Wheat),
        (Good::Firewood, Need::Firewood),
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

/// A home, and a seat in a church, are had or not.
pub fn shelter_and_worship(w: &mut Town, _: &mut Vec<Event>) {
    let churches = u32::try_from(w.finished(BuildingKind::Church).count()).unwrap_or(u32::MAX);
    let mut seats = churches.saturating_mul(SEATS);
    for e in neediest_first(w, Need::Church) {
        let housed = w.homes.contains(e);
        if let Some(p) = w.peasants.get_mut(e) {
            shift(p, Need::Home, housed);
            shift(p, Need::Church, seats > 0);
        }
        seats = seats.saturating_sub(1);
    }
}

/// Going without wheat or firewood altogether, or without most things, is misery. After
/// [`LEAVES_AFTER`] days of it people leave: one a day, so there is time to put things right.
pub fn leave(w: &mut Town, events: &mut Vec<Event>) {
    for (_, p) in w.peasants.iter_mut() {
        let without = |n: Need| p.need(n) == Permille::ZERO;
        let hard =
            without(Need::Wheat) || without(Need::Firewood) || p.contentment() < Permille::new(300);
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
