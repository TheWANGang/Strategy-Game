//! A band on the move (ADR 0027's first tier): the people a game starts with, before they have
//! settled anywhere. They walk where they are told, live off what they carry, and found the
//! player's first village out of what is left ([`Band::settle`]).
//!
//! As elsewhere in the sim the land itself is unknown here: the presentation finds the way and says
//! how hard each leg of it is ([`Leg`]). A day is made of [`PARTS`], so that a band can be
//! sent elsewhere in the middle of one; nobody eats before a day is over.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::county::METRES_A_DAY;
use super::{FIRST_PEOPLE, FIRST_STOCK, Good, Plot, Resources, Stock, Town};
use crate::ecs::{Fnv, StateHash};

/// How many parts a day has.
pub const PARTS: u32 = 20;
/// Metres of open ground that a band covers in a part of a day: in a day, as far as goods do.
pub const REACH: u32 = METRES_A_DAY / PARTS;
/// What people live on, in the order they eat it: what keeps worst goes first.
pub const FOOD: [Good; 3] = [Good::Fruit, Good::Meat, Good::Grain];
/// A band that camps finds a little more than it eats, till it has food for this many days.
pub const FORAGED_DAYS: u32 = 10;
/// Days in a row without food on the way before somebody leaves.
pub const LEAVES_AFTER_DAYS: u32 = 3;
/// These never leave each other, so there is always somebody to found a village.
pub const FEWEST: u32 = 4;

/// A straight part of the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leg {
    /// Where it ends, in metres.
    pub to: (i32, i32),
    /// How many metres of open ground it is worth.
    pub effort: u32,
}

/// What happened to a band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandEvent {
    Arrived,
    /// The food ran out.
    Hungry,
    /// Somebody left, for want of food.
    Left,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Band {
    people: u32,
    /// How many times as far as a band with all its goods they come in a day.
    pace: u32,
    stock: Stock,
    /// Where the leg they are on began, in metres.
    from: (i32, i32),
    /// How much of that leg's effort they have behind them.
    done: u32,
    way: VecDeque<Leg>,
    /// Parts of days gone by.
    parts: u64,
    /// Whether they have walked at all today.
    walked: bool,
    /// Days in a row that they walked without food.
    hungry: u32,
}

impl Band {
    /// The people and goods that a village would otherwise start with, at a place.
    #[must_use]
    pub fn new(at: (i32, i32)) -> Self {
        Self {
            people: FIRST_PEOPLE,
            pace: 1,
            stock: FIRST_STOCK,
            from: at,
            done: 0,
            way: VecDeque::new(),
            parts: 0,
            walked: false,
            hungry: 0,
        }
    }

    /// A few people from a village with only `stock` to carry, on this day of the game.
    pub(super) fn party(at: (i32, i32), people: u32, stock: Stock, pace: u32, day: u64) -> Self {
        Self {
            people,
            pace,
            stock,
            parts: day * u64::from(PARTS),
            ..Self::new(at)
        }
    }

    #[must_use]
    pub fn people(&self) -> u32 {
        self.people
    }

    #[must_use]
    pub fn stock(&self) -> &Stock {
        &self.stock
    }

    /// Everything there is to eat: one feeds somebody for a day.
    #[must_use]
    pub fn food(&self) -> u32 {
        FOOD.iter().map(|g| self.stock.get(*g)).sum()
    }

    /// Whole days gone by.
    #[must_use]
    pub fn day(&self) -> u64 {
        self.parts / u64::from(PARTS)
    }

    /// Parts of days gone by.
    #[must_use]
    pub fn parts(&self) -> u64 {
        self.parts
    }

    /// Whether they are out of food, on the way.
    #[must_use]
    pub fn is_hungry(&self) -> bool {
        self.hungry > 0
    }

    /// The legs still to go, the one they are on first.
    pub fn way(&self) -> impl Iterator<Item = &Leg> {
        self.way.iter()
    }

    #[must_use]
    pub fn is_walking(&self) -> bool {
        !self.way.is_empty()
    }

    /// Where they are, in metres.
    #[must_use]
    pub fn at(&self) -> (i32, i32) {
        let Some(leg) = self.way.front() else {
            return self.from;
        };
        let between = |a: i32, b: i32| {
            let gone =
                (i64::from(b) - i64::from(a)) * i64::from(self.done) / i64::from(leg.effort.max(1));
            i32::try_from(i64::from(a) + gone).unwrap_or(b)
        };
        (
            between(self.from.0, leg.to.0),
            between(self.from.1, leg.to.1),
        )
    }

    /// How many metres of open ground they cover in the next part of a day: half as many when hungry.
    #[must_use]
    pub fn reach(&self) -> u32 {
        let reach = REACH * self.pace;
        if self.is_hungry() { reach / 2 } else { reach }
    }

    /// Days till they are there, as they walk now.
    #[must_use]
    pub fn days_to_go(&self) -> u32 {
        let effort: u32 = self
            .way
            .iter()
            .fold(0, |sum, l| sum.saturating_add(l.effort));
        effort
            .saturating_sub(self.done)
            .div_ceil(self.reach() * PARTS)
    }

    /// Sends them along a way from where they are ([`Band::at`]), in place of any other.
    pub fn go(&mut self, way: impl IntoIterator<Item = Leg>) {
        self.halt();
        self.way.extend(way);
    }

    /// Has them go on along another way once they are at the end of this one.
    pub fn go_on(&mut self, way: impl IntoIterator<Item = Leg>) {
        self.way.extend(way);
    }

    /// Has them forget all of the way but its next legs, this many of them.
    pub fn keep(&mut self, legs: usize) {
        if legs == 0 {
            self.halt();
        }
        self.way.truncate(legs);
    }

    /// Has them stop where they are.
    pub fn halt(&mut self) {
        self.from = self.at();
        self.done = 0;
        self.way.clear();
    }

    /// Lets a part of a day go by.
    pub fn step(&mut self) -> Vec<BandEvent> {
        let mut events = Vec::new();
        if self.is_walking() {
            self.walked = true;
            self.done = self.done.saturating_add(self.reach());
            while let Some(leg) = self.way.front().filter(|l| self.done >= l.effort).copied() {
                self.done -= leg.effort;
                self.from = leg.to;
                self.way.pop_front();
            }
            if self.way.is_empty() {
                self.done = 0;
                events.push(BandEvent::Arrived);
            }
        }
        self.parts += 1;
        if self.parts.is_multiple_of(u64::from(PARTS)) {
            if std::mem::take(&mut self.walked) {
                self.eat(&mut events);
            } else {
                self.forage();
            }
        }
        events
    }

    /// A day on the way: everybody eats one of what they carry.
    fn eat(&mut self, events: &mut Vec<BandEvent>) {
        let mut wants = self.people;
        for good in FOOD {
            let n = wants.min(self.stock.get(good));
            self.stock.take(good, n);
            wants -= n;
        }
        if wants == 0 {
            self.hungry = 0;
            return;
        }
        if self.hungry == 0 {
            events.push(BandEvent::Hungry);
        }
        self.hungry += 1;
        if self.hungry.is_multiple_of(LEAVES_AFTER_DAYS) && self.people > FEWEST {
            self.people -= 1;
            events.push(BandEvent::Left);
        }
    }

    /// A day in camp: they find what they eat, as people without a job do in a village, and
    /// berries besides.
    fn forage(&mut self) {
        self.hungry = 0;
        let room = (self.people * FORAGED_DAYS).saturating_sub(self.food());
        self.stock.add(Good::Fruit, room.min(self.people));
    }

    /// Where this many parts of a day bring them, and the way they come there, its last leg cut
    /// off where they are then.
    #[must_use]
    pub fn after(&self, parts: u32) -> (Self, Vec<Leg>) {
        let mut then = self.clone();
        (0..parts).for_each(|_| _ = then.step());
        let gone = self.way.len() - then.way.len();
        let mut way: Vec<Leg> = self.way.iter().take(gone).copied().collect();
        if then.done > 0 {
            way.push(Leg {
                to: then.at(),
                effort: then.done,
            });
        }
        // What they have behind them of the leg they are on now is no part of it.
        if let Some(first) = way.first_mut() {
            first.effort = first.effort.saturating_sub(self.done);
        }
        (then, way)
    }

    /// The way still to go from where they are: of the leg they are on, only what is left.
    #[must_use]
    pub fn left(&self) -> Vec<Leg> {
        let mut way: Vec<Leg> = self.way.iter().copied().collect();
        if let Some(first) = way.first_mut() {
            first.effort = first.effort.saturating_sub(self.done);
        }
        way
    }

    /// Founds a village with all they have on `plots` (as for [`Town::found`]), in a parcel with
    /// `resources`.
    #[must_use]
    pub fn settle(
        &self,
        seed: u64,
        plots: impl IntoIterator<Item = Plot>,
        resources: Resources,
    ) -> Town {
        Town::with(seed, plots, self.people, self.stock).with_resources(resources)
    }
}

impl StateHash for Band {
    fn hash_into(&self, h: &mut Fnv) {
        for n in [self.people, self.pace, self.done, self.hungry] {
            h.write_u32(n);
        }
        for g in Good::ALL {
            h.write_u32(self.stock.get(g));
        }
        for leg in self.way.iter().chain([&Leg {
            to: self.from,
            effort: 0,
        }]) {
            h.write_u32(leg.to.0.cast_unsigned());
            h.write_u32(leg.to.1.cast_unsigned());
            h.write_u32(leg.effort);
        }
        h.write_u64(self.parts);
        self.walked.hash_into(h);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Ground, PlotId};
    use super::*;
    use crate::ecs::Permille;

    fn leg(x: i32, y: i32, effort: u32) -> Leg {
        Leg { to: (x, y), effort }
    }

    fn days(b: &mut Band, n: u32) -> Vec<BandEvent> {
        (0..n * PARTS).flat_map(|_| b.step()).collect()
    }

    fn plots() -> Vec<Plot> {
        (0..20)
            .map(|k| Plot {
                id: PlotId(k),
                ground: if k < 14 {
                    Ground::Village
                } else {
                    Ground::Field
                },
                at: (k.cast_signed() * 30, 0),
                trees: Permille::new(800),
                within: None,
                spare_m2: 0,
            })
            .collect()
    }

    #[test]
    fn a_band_covers_open_ground_at_the_pace_of_goods_and_hard_ground_slower() {
        let mut open = Band::new((0, 0));
        open.go([leg(1_000, 0, 1_000)]);
        assert_eq!(open.days_to_go(), 1_000 / METRES_A_DAY);
        days(&mut open, 1);
        assert_eq!(open.at(), (METRES_A_DAY.cast_signed(), 0));
        let mut woods = Band::new((0, 0));
        woods.go([leg(1_000, 0, 2_000)]);
        days(&mut woods, 1);
        assert_eq!(woods.at(), (METRES_A_DAY.cast_signed() / 2, 0));
    }

    #[test]
    fn it_goes_round_corners_and_stops_at_the_end() {
        let mut b = Band::new((0, 0));
        b.go([leg(100, 0, 100)]);
        b.go_on([leg(100, 200, 200)]);
        let mut seen = Vec::new();
        let mut events = Vec::new();
        for _ in 0..3 * PARTS {
            events.extend(b.step());
            seen.push(b.at());
        }
        assert!(seen.contains(&(100, 0)) && seen.contains(&(100, 100)));
        assert_eq!((b.at(), b.is_walking()), ((100, 200), false));
        assert_eq!(events, [BandEvent::Arrived], "once");
    }

    #[test]
    fn what_is_left_of_a_way_takes_as_long_as_the_way_itself() {
        let mut b = Band::new((0, 0));
        b.go([leg(100, 0, 130), leg(100, 300, 400)]);
        (0..7).for_each(|_| _ = b.step());
        assert_eq!(b.left(), [leg(100, 0, 60), leg(100, 300, 400)]);
        let left: u32 = b.left().iter().map(|l| l.effort).sum();
        let mut parts = 0;
        while b.is_walking() {
            b.step();
            parts += 1;
        }
        assert_eq!(parts, left.div_ceil(METRES_A_DAY / PARTS));
        assert!(b.left().is_empty());
    }

    #[test]
    fn it_can_be_sent_elsewhere_from_where_it_is() {
        let mut b = Band::new((0, 0));
        b.go([leg(1_000, 0, 1_000)]);
        (0..5).for_each(|_| _ = b.step());
        let at = b.at();
        assert_eq!(at, (50, 0));
        b.go([leg(50, 500, 500)]);
        assert_eq!(b.at(), at, "nobody jumps");
        b.step();
        assert_eq!(b.at(), (50, 10));
        b.halt();
        days(&mut b, 1);
        assert_eq!(b.at(), (50, 10));
    }

    #[test]
    fn a_way_can_change_in_the_middle_of_a_day_without_a_jump() {
        let mut b = Band::new((0, 0));
        b.go([leg(100, 0, 130), leg(100, 900, 900)]);
        for parts in [0, 3, 13, 14, 19] {
            let (then, gone) = b.after(parts);
            let mut sent = b.clone();
            sent.go(gone.into_iter().chain([leg(700, 0, 900)]));
            (0..parts).for_each(|_| _ = sent.step());
            assert_eq!(sent.at(), then.at(), "after {parts}");
            assert_eq!(sent.way().last(), Some(&leg(700, 0, 900)));
        }
        // The same when they are in the middle of a leg already.
        b.step();
        let (then, gone) = b.after(5);
        b.go(gone);
        days(&mut b, 1);
        assert_eq!((b.at(), b.is_walking()), (then.at(), false));
    }

    #[test]
    fn the_rest_of_a_way_can_change_without_a_stop() {
        let mut b = Band::new((0, 0));
        b.go([leg(100, 0, 100), leg(100, 100, 100), leg(200, 100, 100)]);
        b.step();
        b.keep(1);
        b.go_on([leg(100, -100, 100)]);
        assert_eq!(b.at(), (10, 0));
        days(&mut b, 1);
        assert_eq!(b.at(), (100, -100));
        b.go([leg(300, -100, 200)]);
        b.step();
        b.keep(0);
        assert_eq!((b.at(), b.is_walking()), ((110, -100), false));
    }

    #[test]
    fn walking_takes_food_and_camping_does_not() {
        let mut b = Band::new((0, 0));
        let food = b.food();
        days(&mut b, 5);
        assert_eq!(b.food(), food, "there is enough, so nothing is put by");
        b.go([leg(10_000, 0, 10_000)]);
        days(&mut b, 5);
        assert_eq!(b.food(), food - 5 * FIRST_PEOPLE);
        assert_eq!(b.stock().get(Good::Grain), 320, "meat goes first");
        assert_eq!(b.stock().get(Good::Wood), 240);
    }

    #[test]
    fn without_food_it_slows_down_and_shrinks_but_never_dies_out() {
        let mut b = Band::new((0, 0));
        b.go([leg(1_000_000, 0, 1_000_000)]);
        let lasts = b.food() / FIRST_PEOPLE;
        assert_eq!(days(&mut b, lasts), []);
        assert_eq!(days(&mut b, 1), [BandEvent::Hungry]);
        assert_eq!(b.reach(), REACH / 2);
        assert_eq!(days(&mut b, LEAVES_AFTER_DAYS - 1), [BandEvent::Left]);
        days(&mut b, 200);
        assert_eq!((b.people(), b.food()), (FEWEST, 0));
        // A rest puts it on its feet again.
        b.halt();
        days(&mut b, 100);
        assert!(!b.is_hungry());
        assert_eq!(b.food(), FEWEST * FORAGED_DAYS);
    }

    #[test]
    fn a_village_starts_with_what_the_band_has_left() {
        let mut b = Band::new((0, 0));
        let same = b.settle(7, plots(), Resources::default());
        assert_eq!(
            same,
            Town::found(7, plots()),
            "at once, it is the start without a band"
        );
        b.go([leg(10_000, 0, 10_000)]);
        days(&mut b, 30);
        let t = b.settle(7, plots(), Resources::default());
        assert_eq!((t.population(), t.stock()), (b.people(), *b.stock()));
    }

    #[test]
    fn those_who_settle_with_nothing_to_eat_live_on() {
        let mut b = Band::new((0, 0));
        b.go([leg(1_000_000, 0, 1_000_000)]);
        days(&mut b, 200);
        let mut t = b.settle(7, plots(), Resources::default());
        (0..200).for_each(|_| _ = t.step(&[]));
        assert!(t.population() >= FEWEST, "{}", t.population());
    }
}
