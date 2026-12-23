//! The village demo's rules, in the order [`schedule`] runs them, once a day.

use super::components::{BuildingKind, Education, Good, Group, Job, Kind, Need};
use super::{Event, LEARNS_AT, LEAVES_AFTER, NEWCOMER_EVERY, SCARCE, SCHOOLED, Town, WELCOMING};
use crate::ecs::{Permille, Schedule};

/// How far a need recovers, and wears away, in a day at most.
const RECOVERS: Permille = Permille::new(100);
const WEARS: Permille = Permille::new(60);

/// The rules, in order. Changing the order changes the game.
#[must_use]
pub fn schedule() -> Schedule<Town, Event> {
    Schedule::default()
        .then("build", build)
        .then("work", work)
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

/// Moves a need of every group a day on towards the share of its people who have it met.
fn shift(w: &mut Town, need: Need, share: impl Fn(&Group) -> Permille) {
    for (_, g) in w.groups.iter_mut() {
        let (now, share) = (g.need(need), share(g));
        let to = if now < share {
            now.saturating_add(RECOVERS).min(share)
        } else {
            now.saturating_sub(WEARS).max(share)
        };
        g.set_need(need, to);
    }
}

/// People draw their ration of each good from the stock, as far as it goes and all alike, but
/// for those who gather their own ([`Town::gathers`]): they always have it. The first day
/// somebody goes without is told, and not again until there has been enough for all.
pub fn consume(w: &mut Town, events: &mut Vec<Event>) {
    for (good, need) in [
        (Good::Grain, Need::Grain),
        (Good::Wood, Need::Wood),
        (Good::Meat, Need::Meat),
    ] {
        let people = w.draws(good);
        let fed = people.min(w.stock().get(good) / good.ration());
        w.take_stock(good, fed * good.ration());
        let share = Permille::ratio(fed, people);
        let kinds = w.groups.iter().map(|(_, g)| g.kind);
        let own: Vec<Kind> = kinds
            .filter(|k| good.is_gathered() && w.gathers(k))
            .collect();
        shift(w, need, |g| {
            if own.contains(&g.kind) {
                Permille::ONE
            } else {
                share
            }
        });
        if w.set_short(good, fed < people) {
            events.push(Event::RanOut { good });
        }
    }
}

/// A home, a seat in a church with priests and a marketplace are had or not. One marketplace
/// does for the whole village.
pub fn services(w: &mut Town, _: &mut Vec<Event>) {
    let market = w.finished(BuildingKind::Marketplace).next().is_some();
    let people = w.population();
    let (homes, seats) = (
        Permille::ratio(w.beds(), people),
        Permille::ratio(w.seats(), people),
    );
    let market = if market {
        Permille::ONE
    } else {
        Permille::ZERO
    };
    shift(w, Need::Home, |_| homes);
    shift(w, Need::Church, |_| seats);
    shift(w, Need::Marketplace, |_| market);
}

/// People learn to read and write one at a time. A priest who cannot yet teaches themself;
/// apart from that the churches teach the content, until [`SCHOOLED`] of those they serve can.
pub fn learn(w: &mut Town, events: &mut Vec<Event>) {
    let new = |g: &Group| !g.kind.is_educated();
    let alone = |g: &Group| new(g) && g.kind.job == Some(Job::Priest);
    let priest = w.groups.iter().find(|(_, g)| alone(g)).map(|(e, _)| e);
    let room = w.educated() < SCHOOLED.of(w.seats().min(w.population()));
    let pupils = w.groups.iter().filter(|(_, g)| room && new(g));
    let pupil = pupils
        .filter(|(_, g)| g.contentment() >= LEARNS_AT)
        .max_by_key(|(e, g)| (g.amount, std::cmp::Reverse(*e)))
        .map(|(e, _)| e);
    // A lesson at church waits while a priest is still learning.
    let (which, from) = if priest.is_some() {
        (0, priest)
    } else {
        (1, pupil)
    };
    let Some(from) = from else {
        return;
    };
    if w.has_learnt(which)
        && let Some(mut g) = w.take_out(from, 1)
    {
        g.kind.education = Education::Basic;
        w.join(g);
        events.push(Event::Learnt);
    }
}

/// When few have had grain, wood or a home of late, life is too hard. After [`LEAVES_AFTER`]
/// days of it people leave: one a day, so there is time to put things right. Nobody whose
/// needs are met ever leaves, whatever else they want.
pub fn leave(w: &mut Town, events: &mut Vec<Event>) {
    for (_, g) in w.groups.iter_mut() {
        g.misery = if g.lacks(SCARCE) { g.misery + 1 } else { 0 };
    }
    // The worst off first, and of those the ones without a job.
    let worst = w
        .groups
        .iter()
        .filter(|(_, g)| g.misery >= LEAVES_AFTER)
        .max_by_key(|(e, g)| (g.misery, g.kind.job.is_none(), std::cmp::Reverse(*e)))
        .map(|(e, _)| e);
    if worst.and_then(|e| w.take_out(e, 1)).is_some() {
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
    w.add_people(1);
    events.push(Event::Arrived);
}
