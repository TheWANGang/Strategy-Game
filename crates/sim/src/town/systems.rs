//! The village demo's rules, in the order [`schedule`] runs them, once a day.

use super::components::{
    BuildingKind, Education, GRAIN_PER_MEAT, Good, Group, Job, Kind, Mood, Need,
};
use super::{Event, LEAVES_AFTER, NEWCOMER_EVERY, SCARCE, SCHOOLED, Town};
use crate::ecs::{Entity, Permille, Schedule};

/// How far a need recovers, and wears away, in a day at most.
const RECOVERS: Permille = Permille::new(100);
const WEARS: Permille = Permille::new(60);

/// The rules, in order. Changing the order changes the game.
#[must_use]
pub fn schedule() -> Schedule<Town, Event> {
    Schedule::default()
        .then("build", build)
        .then("work", work)
        .then("raise", raise)
        .then("consume", consume)
        .then("services", services)
        .then("learn", learn)
        .then("leave", leave)
        .then("arrive", arrive)
}

/// Every builder does a day's work, less if they are unhappy, on whatever is
/// nearest to being finished first, so that a church does not hold up a hut. Farmers and herders
/// who have no farm yet do the same, on their own kind of farm only.
pub fn build(w: &mut Town, events: &mut Vec<Event>) {
    for (spare, job) in [(0, Job::Farmer), (2, Job::Herder)] {
        let workers = w.workers(job);
        let waiting = workers.saturating_sub(w.places(job).unwrap_or(0));
        if waiting > 0 {
            let share = Permille::ratio(waiting, workers).of(w.hands(job));
            let days = w.whole(spare, share);
            put_up(w, days, |k| job.workplace() == Some(k), events);
        }
    }
    let days = w.whole(1, w.hands(Job::Builder));
    put_up(w, days, |_| true, events);
}

fn put_up(
    w: &mut Town,
    mut hands: u32,
    which: impl Fn(BuildingKind) -> bool,
    events: &mut Vec<Event>,
) {
    let sites = w.buildings.iter();
    let sites = sites.filter(|(_, b)| which(b.kind) && w.is_going_up(b));
    let mut sites: Vec<(u32, Entity)> = sites
        .map(|(e, b)| (b.kind.labour().saturating_sub(b.work), e))
        .filter(|(todo, _)| *todo > 0)
        .collect();
    sites.sort_unstable();
    for (todo, e) in sites {
        let Some(b) = w.buildings.get_mut(e).filter(|_| hands > 0) else {
            break;
        };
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

/// Everybody whose job makes a good out of nothing else adds a day's worth to the village's stock.
/// What hunters bring in comes out of the parcel's game, which then wins some of it back. When
/// that is all gone they are out of work.
pub fn work(w: &mut Town, events: &mut Vec<Event>) {
    let killed = w.makes_thousandths(Job::Hunter);
    for job in Job::ALL {
        let place = job.workplace().filter(|k| k.uses().is_none());
        if let Some(good) = place.and_then(BuildingKind::makes) {
            w.add_thousandths(good, w.makes_thousandths(job));
        }
    }
    if w.thin_out(killed) {
        w.lay_off(Job::Hunter, u32::MAX);
        events.push(Event::HuntedOut);
    }
}

/// Herders turn grain into meat, as far as there is grain to spare ([`Town::feed`]): animals
/// never eat what people will need in the next few days.
pub fn raise(w: &mut Town, _: &mut Vec<Event>) {
    let ready = w.whole(3, w.makes_thousandths(Job::Herder));
    let meat = ready.min(w.feed(0) / GRAIN_PER_MEAT);
    if w.take_stock(Good::Grain, meat * GRAIN_PER_MEAT) {
        w.add_stock(Good::Meat, meat);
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
/// apart from that the churches teach the happy, until [`SCHOOLED`] of those they serve can.
pub fn learn(w: &mut Town, events: &mut Vec<Event>) {
    let new = |g: &Group| !g.kind.is_educated();
    let alone = |g: &Group| new(g) && g.kind.job == Some(Job::Priest);
    let priest = w.groups.iter().find(|(_, g)| alone(g)).map(|(e, _)| e);
    let room = w.educated() < SCHOOLED.of(w.seats().min(w.population()));
    let pupils = w.groups.iter().filter(|(_, g)| room && new(g));
    let pupil = pupils
        .filter(|(_, g)| g.mood() == Mood::Happy)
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

/// While people are content on average and there is a bed to spare, somebody moves in every few days.
pub fn arrive(w: &mut Town, events: &mut Vec<Event>) {
    let welcoming = Mood::at(w.happiness()) >= Mood::Content && w.beds() > w.population();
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
