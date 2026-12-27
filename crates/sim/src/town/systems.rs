//! The village demo's rules, in the order [`schedule`] runs them, once a day.

#[allow(clippy::wildcard_imports)]
use super::balance::systems::*;
use super::components::{
    BuildingKind, Class, GRAIN_PER_MEAT, Good, Group, Job, Lessons, Mood, Need, Stage,
};
use super::market::{self, Basket};
use super::{Event, LEAVES_AFTER, SCARCE, SCHOOLED, TOWNHOUSE_BEDS, Town, met};
use crate::ecs::{Entity, Permille, Schedule};

/// The rules, in order. Changing the order changes the game.
#[must_use]
pub fn schedule() -> Schedule<Town, Event> {
    Schedule::default()
        .then("hire", market::hire)
        .then("build", build)
        .then("work", work)
        .then("set_aside", set_aside)
        .then("tend", super::yard::tend)
        .then("raise", raise)
        .then("craft", craft)
        .then("consume", consume)
        .then("spoil", spoil)
        .then("services", services)
        .then("pay", market::pay)
        .then("learn", learn)
        .then("rise", rise)
        .then("leave", leave)
        .then("arrive", arrive)
        .then("keep", super::hall::keep)
}

/// Every builder does a day's work, less if they are unhappy, on whatever is
/// nearest to being finished first, so that a church does not hold up a hut. Those who
/// work on a farm and have none yet do the same, on their own kind of farm only.
pub fn build(w: &mut Town, events: &mut Vec<Event>) {
    for (spare, job) in [(0, Job::Farmer), (2, Job::Herder), (4, Job::TreeKeeper)] {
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
    let mut finished = Vec::new();
    for (todo, e) in sites {
        let Some(b) = w.buildings.get_mut(e).filter(|_| hands > 0) else {
            break;
        };
        let done = todo.min(hands);
        hands -= done;
        b.work += done;
        if done == todo {
            finished.push((e, b.kind));
        }
    }
    for (building, kind) in finished {
        w.open_posts(kind);
        events.push(Event::Finished { building, kind });
    }
}

/// Everybody whose job makes a good out of nothing else adds a day's worth to the village's stock.
/// Farms and quarries wear out the tools they have. What hunters bring in comes out of the
/// parcel's game, which then wins some of it back. Whoever works at something the parcel no
/// longer has, such as game when that is all gone, is out of work.
pub fn work(w: &mut Town, events: &mut Vec<Event>) {
    let killed = w.makes_thousandths(Job::Hunter);
    for job in Job::ALL {
        let place = job.workplace().filter(|k| k.uses().is_empty());
        if let Some(good) = place.and_then(BuildingKind::makes) {
            w.add_thousandths(good, w.makes_thousandths(job));
            if let Some((good, n)) = w.makes_too_thousandths(job) {
                w.add_thousandths(good, n);
            }
        }
    }
    let worn: u32 = Job::ALL.into_iter().map(|j| w.wears_out(j).0).sum();
    w.take_stock(Good::Tools, worn);
    w.has_used(Good::Tools, worn);
    if w.thin_out(killed) {
        events.push(Event::HuntedOut);
    }
    for job in Job::ALL {
        let needs = job.workplace().and_then(BuildingKind::needs);
        if needs.is_some_and(|r| !w.has(r)) {
            w.lay_off(job, u32::MAX);
            w.set_posts(job, 0);
        }
    }
}

/// Whoever the player has set a share for ([`super::shares`]) gets it before anybody else.
pub fn set_aside(w: &mut Town, _: &mut Vec<Event>) {
    for job in Job::ALL.into_iter().filter(|j| j.workplace().is_some()) {
        if w.is_set(job) {
            match job {
                Job::Herder => herd(w),
                _ => w.turn(job),
            }
        }
    }
}

/// Herders turn grain into meat, as far as there is grain to spare ([`Town::spare`]): animals
/// never eat what people will need in the next few days, unless the player has set their share.
pub fn raise(w: &mut Town, _: &mut Vec<Event>) {
    if !w.is_set(Job::Herder) {
        herd(w);
    }
}

fn herd(w: &mut Town) {
    let ready = w.whole(3, w.makes_thousandths(Job::Herder));
    let meat = ready.min(w.lots(&w.stock(), BuildingKind::AnimalFarm));
    if w.take_stock(Good::Grain, meat * GRAIN_PER_MEAT) {
        w.add_stock(Good::Meat, meat);
        w.has_used(Good::Grain, meat * GRAIN_PER_MEAT);
    }
}

/// Cider, bread, beer, crafts and tools are made out of other goods, as far as there are any to
/// spare. Grain goes to the animals first, then to the bakers and last to the brewers.
pub fn craft(w: &mut Town, _: &mut Vec<Event>) {
    for job in [
        Job::CiderMaker,
        Job::Baker,
        Job::Brewer,
        Job::Crafter,
        Job::Smith,
    ] {
        if !w.is_set(job) {
            w.turn(job);
        }
    }
}

/// Moves a need of every group that has it a day on towards the share of its people who have it
/// met.
fn shift(w: &mut Town, need: Need, share: impl Fn(&Group) -> Permille) {
    for (_, g) in w
        .groups
        .iter_mut()
        .filter(|(_, g)| g.asks(need) || g.kind.class.enjoys(need))
    {
        let (now, share) = (g.need(need), share(g));
        let to = if now < share {
            now.saturating_add(RECOVERS).min(share)
        } else {
            now.saturating_sub(WEARS).max(share)
        };
        g.set_need(need, to);
    }
}

/// People go to the market and buy what they need and then what they want, as far as their money
/// and the stock go ([`Town::shop`]). Those who gather their own ([`Town::gathers`]) always have
/// the food they need and a fire. Drinks are had at an alehouse if there is a seat. The
/// money goes to the treasury. The first day there is no longer enough of a good for all who would buy it is told,
/// and not again until there has been.
pub fn consume(w: &mut Town, events: &mut Vec<Event>) {
    let shopping = w.shop(&w.stock());
    let seats = Permille::ratio(w.seats(), w.population());
    let served = Permille::ratio(w.guests(&shopping), shopping.drinkers);
    let of = |which: fn(&Basket) -> Permille| {
        let baskets = &shopping.baskets;
        move |g: &Group| {
            let mine = baskets.iter().find(|b| b.kind == g.kind);
            mine.map_or(Permille::ZERO, which)
        }
    };
    shift(w, Need::Food, of(|b| b.fed));
    shift(w, Need::Variety, of(|b| b.varied));
    shift(w, Need::Warmth, of(|b| b.warm));
    shift(w, Need::Drinks, of(|b| b.drinks));
    shift(w, Need::Crafts, of(|b| b.crafts));
    // People have their drink at an alehouse if there is one, so that takes drinks as well.
    let a_drink = of(|b| b.a_drink);
    shift(w, Need::Community, |g| {
        let ale = u32::from(served.get()) * u32::from(a_drink(g).get()) / 1000;
        let have = [seats, Permille::ratio(ale, 1000)];
        met(g.kind.class, Need::Community, have)
    });

    let mut sales = 0;
    for ((_, g), b) in w.groups.iter_mut().zip(&shopping.baskets) {
        g.purse -= b.spent;
        sales += b.spent;
    }
    let wants = w.wants(&shopping);
    if let Some((_, v)) = w.village.iter_mut().next() {
        v.treasury = v.treasury.saturating_add(sales);
        v.books.sales = sales;
        (v.books.sold, v.books.bought) = (0, 0);
    }

    let food = Good::FOOD
        .into_iter()
        .zip(shopping.eaten.into_iter().zip(shopping.food_wanted));
    let drinks = Good::DRINKS
        .into_iter()
        .zip(shopping.drunk.into_iter().zip(shopping.drinks_wanted));
    let others = [
        (Good::Wood, (shopping.wood, shopping.wood_wanted)),
        (Good::Crafts, (shopping.crafts, shopping.crafts_wanted)),
    ];
    for (good, (used, wanted)) in food.chain(drinks).chain(others) {
        // Of what there is none of, nobody expects any.
        let enough = used == wanted && w.stock().get(good) > 0;
        w.take_stock(good, used);
        if w.set_enough(good, enough) {
            events.push(Event::RanOut { good });
        }
    }
    w.move_prices(wants);
}

/// Some of the food that is left goes bad ([`Good::spoils`]).
pub fn spoil(w: &mut Town, _: &mut Vec<Event>) {
    for good in Good::ALL {
        let gone = w.spoils(good);
        let whole = w.village.iter_mut().next().map_or(0, |(_, v)| {
            let all = v.spoilt[good as usize].saturating_add(gone);
            v.spoilt[good as usize] = all % 1000;
            all / 1000
        });
        w.take_stock(good, whole);
    }
}

/// A home and a trading post are had or not. One trading post does for the whole village.
pub fn services(w: &mut Town, _: &mut Vec<Event>) {
    let post = w.finished(BuildingKind::TradingPost).next().is_some();
    let people = w.population();
    let homes = Permille::ratio(w.beds(), people);
    let post = if post { Permille::ONE } else { Permille::ZERO };
    shift(w, Need::Shelter, |_| homes);
    shift(w, Need::Connection, |_| post);
}

/// People learn one at a time in each place. A priest who cannot read yet teaches themself, and so
/// does a teacher without a high education. The happy learn to read at church, until [`SCHOOLED`]
/// of those it serves can, and at school, where each teacher has a pupil of their own, until
/// [`Town::most_educated`] can.
pub fn learn(w: &mut Town, events: &mut Vec<Event>) {
    let alone = |w: &Town, job: Job| {
        let all = w.groups.iter();
        let mut new = all.filter(|(_, g)| g.kind.job == Some(job) && !job.suits(&g.kind));
        new.next().map(|(e, _)| e)
    };
    // A lesson at church waits while a priest is still learning.
    if let Some(priest) = alone(w, Job::Priest) {
        lesson(w, events, Lessons::Priest, 1, priest);
    } else if w.educated() < SCHOOLED.of(w.seats().min(w.population()))
        && let Some(pupil) = next_pupil(w)
    {
        lesson(w, events, Lessons::Church, 1, pupil);
    }
    if let Some(teacher) = alone(w, Job::Teacher) {
        lesson(w, events, Lessons::Teacher, 1, teacher);
    }
    let teachers = w.teachers();
    if teachers > 0
        && w.educated() < w.most_educated()
        && let Some(pupil) = next_pupil(w)
    {
        lesson(w, events, Lessons::School, teachers, pupil);
    }
}

/// One of the largest group of happy people who cannot read.
fn next_pupil(w: &Town) -> Option<Entity> {
    let all = w.groups.iter();
    all.filter(|(_, g)| !g.kind.is_educated() && g.mood() == Mood::Happy)
        .max_by_key(|(e, g)| (g.amount, std::cmp::Reverse(*e)))
        .map(|(e, _)| e)
}

/// So many days of lessons for one of a group, who is a level further when they have had enough.
fn lesson(w: &mut Town, events: &mut Vec<Event>, at: Lessons, days: u32, from: Entity) {
    if w.has_learnt(at, days)
        && let Some(mut g) = w.take_out(from, 1)
    {
        g.kind.education = g.kind.education.next();
        w.join(g);
        events.push(Event::Learnt);
    }
}

/// Happy peasants who can read become townsfolk, whatever their job, as long as there is a bed in
/// a finished townhouse for them. Once there is anybody who has, the player can build
/// more ([`Stage`]).
pub fn rise(w: &mut Town, events: &mut Vec<Event>) {
    let rising = w.rising();
    let homes = w.finished(BuildingKind::Townhouse);
    let room: u32 = homes.map(|_| TOWNHOUSE_BEDS).sum();
    let count = rising.min(room.saturating_sub(w.of_class(Class::Townsfolk)));
    if count > 0 {
        events.push(Event::Rose { count });
    }
    let ready = w.groups.iter().filter(|(_, g)| Town::would_rise(g));
    let ready: Vec<Entity> = ready.map(|(e, _)| e).collect();
    let mut left = count;
    for e in ready {
        let Some(mut g) = w.take_out(e, left).filter(|_| left > 0) else {
            break;
        };
        left -= g.amount;
        g.kind.class = Class::Townsfolk;
        w.join(g);
    }
    if w.of_class(Class::Townsfolk) > 0 {
        w.reach(Stage::Townsfolk);
    }
}

/// When few have had food, warmth or a home of late, life is too hard. After [`LEAVES_AFTER`]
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
    let who = worst.and_then(|e| w.take_out(e, 1));
    if who.is_some() {
        events.push(Event::Left);
    }
    // Where they go is seen to by the county ([`super::refugees`]).
    if let Some((_, v)) = w.village.iter_mut().next() {
        v.left = who;
    }
}

/// While there is a bed to spare somebody moves in every few days, the sooner the happier people are.
/// Whether that should take a trading post (Iulia's table says so) is still open.
pub fn arrive(w: &mut Town, events: &mut Vec<Event>) {
    let every = w.newcomer_every().filter(|_| w.beds() > w.population());
    let Some(every) = every else {
        w.set_since_arrival(0);
        return;
    };
    let days = w.since_arrival() + 1;
    if days < every {
        w.set_since_arrival(days);
        return;
    }
    w.set_since_arrival(0);
    w.add_people(1);
    events.push(Event::Arrived);
}
