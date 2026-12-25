//! What a keeper would do next ([`super::hall`]), on each page. They go by what people lack, what
//! there is in store and what the land offers, as a player would; their traits tip the scale.
//!
//! Each of these looks at the village and returns at most one order, which can be carried out as
//! things are, with the reason for it.

use super::county::County;
use super::decrees::Decree;
use super::hall::{Aim, Duty, Hall, Order, Person, Trait, Why};
use super::market::{FIRST_PRICE, FIRST_TAX};
use super::yard::WORKSHOP_PLACES;
use super::{
    BEDS, BuildingKind, Class, Event, Good, Ground, HUNT_FULL, Job, KEPT_DAYS, Mood, Need, PlotId,
    SEATS, Stage, Town,
};
use crate::ecs::Permille;

/// Days' worth of food and firewood that most keepers want in store.
const PUTS_BY_DAYS: u32 = 30;
/// Days' worth of food that is enough to ask more people in.
const FED_DAYS: u32 = 15;
/// What is missing from the store should be there in so many days.
const FILLS_IN_DAYS: u32 = 30;
/// Hunters are taken off when the game would be gone within so many days.
const GAME_DAYS: u32 = 120;
/// A need that is met for fewer than this is worth building for.
const LACKING: Permille = Permille::new(700);
/// The same, if the player wants people to be happy.
const CONTENT_WITH: Permille = Permille::new(950);
/// What is not wanted more than this is not built.
const LEAST_WANTED: u32 = 20;
/// How many people there should be for each animal farm.
const PEOPLE_PER_HERD: u32 = 12;
/// With more posts than this that nobody takes, no more workplaces are built.
const UNFILLED: u32 = 3;
/// A treasury with less than so many days of salaries is running low.
const LOW_DAYS: u32 = 5;
/// How much more a building is wanted if the player has asked for what it is good for.
const ASKED: u32 = 35;
/// How much what is decreed is wanted: more than what people would only like, and less than what
/// the player asks of one town.
const DECREED: u32 = 75;
/// The stone a keeper wants in store, and how much is far too much.
const STONE: (u32, u32) = (80, 400);
/// The wood a village needs for more than its fires.
const WOOD_TO_BUILD: u32 = 80;
/// The least and the most a keeper asks for of a good, and how many goods they ask for at once.
const ASKS_FOR: (u32, u32) = (10, 120);
const ASKED_AT_ONCE: usize = 3;
/// The least and the most a keeper sends at a time.
const LOAD: (u32, u32) = (10, 50);

/// Work that people can do without for a while, the least needed first.
const CAN_WAIT: [Job; 8] = [
    Job::Crafter,
    Job::Bartender,
    Job::Brewer,
    Job::CiderMaker,
    Job::Miner,
    Job::Smith,
    Job::Digger,
    Job::Herder,
];

impl Aim {
    fn is_for(self, kind: BuildingKind) -> bool {
        use BuildingKind as B;
        match self {
            Self::People => matches!(kind, B::House | B::Townhouse),
            // More hands, tools and schooling for them, and what is made out of other goods.
            Self::Goods => {
                let better = [
                    B::House,
                    B::Townhouse,
                    B::Quarry,
                    B::IronMine,
                    B::Schoolhouse,
                ];
                better.contains(&kind) || !kind.uses().is_empty() && kind != B::AnimalFarm
            }
            // Everybody who moves in brings a purse, which ends up in the treasury.
            Self::Money => matches!(kind, B::House | B::Townhouse),
            Self::Happiness => {
                let wanted = [
                    B::Church,
                    B::TradingPost,
                    B::Orchard,
                    B::AnimalFarm,
                    B::Fishery,
                    B::CiderPress,
                    B::Alehouse,
                    B::Brewery,
                    B::Workshop,
                ];
                wanted.contains(&kind)
            }
        }
    }
}

type Next = Option<(Order, Why)>;

/// Something that could go up: how much it is wanted, and why.
struct Wish(BuildingKind, u32, Why);

impl Town {
    /// What the keeper would do next on a page, but for what the player wants left alone.
    pub(super) fn next_for(&self, duty: Duty) -> Next {
        let who = self.runs_it()?;
        match duty {
            Duty::People => self.next_for_people(who),
            Duty::Work => self.next_post(who),
            Duty::Building => self.next_building(who),
            Duty::Merchants => None,
        }
    }

    fn aims_at(&self, aim: Aim) -> bool {
        self.hall().is_some_and(|h| h.aim() == Some(aim))
    }

    /// Whether the player leaves it to the keeper, and the rules allow it now.
    fn is_open_to_keeper(&self, order: Order) -> bool {
        let may = self.hall().is_some_and(|h| h.may(order.about()));
        may && match order {
            Order::Build { plot, kind } => self.can_build(plot, kind).is_ok(),
            _ => order
                .command()
                .is_none_or(|c| self.clone().carry_out(c).is_ok()),
        }
    }

    fn first_open(&self, all: impl IntoIterator<Item = (Order, Why)>) -> Next {
        let mut all = all.into_iter();
        all.find(|(order, _)| self.is_open_to_keeper(*order))
    }

    /// Whether there is, or will soon be, too little to pay everybody.
    fn is_low(&self) -> bool {
        self.is_broke() || self.treasury() < self.books().owed.saturating_mul(LOW_DAYS)
    }

    /// Posts that nobody has taken.
    fn unfilled(&self) -> u32 {
        let open = |j: Job| self.posts(j).saturating_sub(self.workers(j));
        Job::ALL.into_iter().map(open).sum()
    }

    /// What people have in store of some goods, what they want there, and whether it will not be
    /// there in time as things are.
    fn is_short(&self, goods: &[Good], days: u32, at_least: u32) -> bool {
        let has: u32 = goods.iter().map(|g| self.stock().get(*g)).sum();
        let (made, used) = goods
            .iter()
            .map(|g| self.flow(*g))
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        let wanted = (used * days).max(at_least);
        wanted > has && made < used + (wanted - has).div_ceil(FILLS_IN_DAYS)
    }

    /// Taxes, and who teaches.
    fn next_for_people(&self, who: Person) -> Next {
        let low = self.is_low();
        let mut rate = u32::from(FIRST_TAX.get());
        let mut why = Why::Usual;
        if who.is(Trait::Thrifty) {
            (rate, why) = (rate + 50, Why::Habit(Trait::Thrifty));
        }
        if who.is(Trait::OpenHanded) {
            (rate, why) = (rate - 40, Why::Habit(Trait::OpenHanded));
        }
        if let Some((decreed, d)) = self.decreed_tax(who) {
            (rate, why) = (u32::from(decreed), Why::Decreed(d));
        }
        if self.aims_at(Aim::Money) {
            (rate, why) = (rate + 300, Why::Asked(Aim::Money));
        }
        if self.aims_at(Aim::Happiness) {
            (rate, why) = (10, Why::Asked(Aim::Happiness));
        }
        if low && !matches!(why, Why::Decreed(_)) {
            (rate, why) = (rate + 100, Why::Money);
        }
        let rate = Permille::new(u16::try_from(rate).unwrap_or(1000));
        let classes = Class::ALL.into_iter().filter(|c| self.of_class(*c) > 0);
        let taxes = classes
            .filter(|c| self.tax(*c) != rate)
            .map(|class| (Order::Tax { class, rate }, why));
        let teach = [Job::Priest, Job::Teacher].into_iter().filter(|_| !low);
        let teach = teach.filter_map(|job| {
            let (now, posts, places) = (self.workers(job), self.posts(job), self.places(job)?);
            if posts < places {
                let why = if who.is(Trait::Devout) {
                    Why::Habit(Trait::Devout)
                } else {
                    Why::Places(job)
                };
                return Some((Order::Posts { job, count: places }, why));
            }
            let nobody = now < posts && !self.is_subsidised(job);
            nobody.then_some((Order::Subsidise { job }, Why::NoTakers(job)))
        });
        self.first_open(teach.chain(taxes))
    }

    /// Days' worth of what people need that a keeper wants in store.
    fn puts_by(who: Person) -> u32 {
        let mut days = PUTS_BY_DAYS;
        if who.is(Trait::Thrifty) {
            days += 30;
        }
        if who.is(Trait::Trader) || who.is(Trait::Restless) {
            days -= 10;
        }
        days
    }

    /// Whether some goods run short, by what is decreed or else by what a keeper puts by, and why
    /// there should be more.
    fn runs_short(&self, goods: &[Good], who: Person, least: u32) -> Option<Why> {
        if self.is_short(goods, Self::puts_by(who), least) {
            return Some(Why::Short(goods[0]));
        }
        let days = self.decreed_days(goods, who)?;
        let is_it = |d: &&Decree| d.stores().contains(&goods[0]);
        let decree = *self.decrees().iter().find(is_it)?;
        let short = self.is_short(goods, days, least);
        short.then_some(Why::Decreed(decree))
    }

    /// How many posts there are for a job.
    fn next_post(&self, who: Person) -> Next {
        let idle = i32::try_from(self.idle()).unwrap_or(i32::MAX);
        let posts = |job: Job, by: i32| {
            let count = self.posts(job).saturating_add_signed(by);
            (count != self.posts(job)).then_some(Order::Posts { job, count })
        };
        // More of what nobody takes up is of no use.
        let more = |job: Job, by: i32| {
            let full = self.posts(job) <= self.workers(job);
            posts(job, by).filter(|_| full && idle >= by)
        };
        let days = Self::puts_by(who);
        let mut all: Vec<(Option<Order>, Why)> = Vec::new();

        if self
            .hunt_lasts()
            .is_some_and(|d| d < GAME_DAYS || who.is(Trait::Woods))
        {
            all.push((posts(Job::Hunter, -1), Why::Overhunted));
        }
        // Without firewood nobody takes any other job, so that comes first.
        let wood = WOOD_TO_BUILD + self.kept_for_settlers(Good::Wood);
        if let Some(why) = self.runs_short(&[Good::Wood], who, wood) {
            let full = self.posts(Job::Woodcutter) <= self.workers(Job::Woodcutter);
            let cut = posts(Job::Woodcutter, 1).filter(|_| full);
            all.push((cut, why));
        }
        if let Some(why) = self.runs_short(&Good::FOOD, who, 0) {
            for by in [2, 1] {
                all.push((more(Job::Farmer, by), why));
            }
        }
        // Hands are taken off other work if nobody is left to keep people warm and fed.
        let vital = [
            (Job::Woodcutter, &[Good::Wood][..], WOOD_TO_BUILD),
            (Job::Farmer, &Good::FOOD[..], 0),
        ];
        let undone = vital.into_iter().find(|(job, goods, least)| {
            self.posts(*job) > self.workers(*job) && self.is_short(goods, days, *least)
        });
        if let Some((_, goods, _)) = undone.filter(|_| idle == 0) {
            let less = CAN_WAIT.map(|j| (posts(j, -1), Why::Short(goods[0])));
            all.extend(less);
        }
        let sites = self.buildings.iter().any(|(_, b)| self.is_going_up(b));
        let builders = 2 + self.population() / 25 + u32::from(self.is_eager(who));
        if sites && self.posts(Job::Builder) < builders {
            all.push((posts(Job::Builder, 1), Why::Sites));
        }
        // Nor do builders stand about while there is too little to eat.
        let hungry = idle == 0 && self.is_short(&Good::FOOD, FED_DAYS, 0);
        if hungry && !sites && self.posts(Job::Builder) > 1 {
            all.push((posts(Job::Builder, -1), Why::Short(Good::Grain)));
        }
        if self.is_low() {
            all.extend(CAN_WAIT.map(|j| (posts(j, -1), Why::Money)));
            if !sites {
                all.push((posts(Job::Builder, -1), Why::Money));
            }
        }
        if self.aims_at(Aim::Money) && !sites && self.posts(Job::Builder) > 1 {
            all.push((posts(Job::Builder, -1), Why::Asked(Aim::Money)));
        }
        if self.places(Job::Digger) > Some(0) {
            let stone = self.stock().get(Good::Stone);
            if stone < STONE.0 && !self.is_low() && self.posts(Job::Digger) < 4 {
                all.push((more(Job::Digger, 1), Why::Short(Good::Stone)));
            } else if stone > STONE.1 {
                all.push((posts(Job::Digger, -1), Why::Plenty(Good::Stone)));
            }
        }
        for job in Job::ALL {
            let Some((places, good)) = self
                .places(job)
                .zip(job.workplace().and_then(BuildingKind::makes))
            else {
                continue;
            };
            let (at_all, price) = (self.posts(job), self.price(good));
            let basic = [Job::Farmer, Job::Woodcutter, Job::Hunter, Job::Digger];
            let days = self.decreed_days(&[good], who).unwrap_or(0).max(days);
            let glut = self.stock().get(good) > self.flow(good).1.max(1) * days * 4;
            if glut && price < FIRST_PRICE / 4 && at_all > 1 {
                all.push((posts(job, -1), Why::Plenty(good)));
            } else if !basic.contains(&job)
                && at_all < places
                && price > FIRST_PRICE / 2
                && !self.is_low()
            {
                all.push((more(job, 1), Why::Places(job)));
            }
        }
        self.first_open(all.into_iter().filter_map(|(o, why)| Some((o?, why))))
    }

    /// Whether they build more at once.
    fn is_eager(&self, who: Person) -> bool {
        who.is(Trait::Restless) || self.aims_at(Aim::People) || self.aims_at(Aim::Goods)
    }

    /// What goes up next, and where: what is wanted most of all that can be paid for.
    fn next_building(&self, who: Person) -> Next {
        let at_once = 2 + usize::from(self.is_eager(who));
        let sites = self.buildings.iter().filter(|(_, b)| self.is_going_up(b));
        if sites.count() >= at_once {
            return None;
        }
        let mut wishes = self.wishes(who);
        // The order among equals is that of the list.
        wishes.sort_by_key(|w| std::cmp::Reverse(w.1));
        // Nobody works where there is no firewood, so some is always put by, and more until there
        // is somebody to cut it.
        let days = KEPT_DAYS * if who.is(Trait::Thrifty) { 3 } else { 2 };
        let mut put_by = self.population().div_ceil(BEDS) * days;
        if self.makes(Job::Woodcutter) == 0 {
            put_by += WOOD_TO_BUILD;
        }
        // What is decreed to be in store is not all kept from the builders, or nothing would go up
        // for a long time.
        if let Some(days) = self.decreed_days(&[Good::Wood], who) {
            put_by = put_by.max(self.flow(Good::Wood).1 * days / 3);
        }
        put_by += self.kept_for_settlers(Good::Wood);
        let has = self.stock().get(Good::Wood);
        let can_pay = |k: BuildingKind| k.wood() == 0 || has >= k.wood() + put_by;
        let best = wishes
            .into_iter()
            .filter(|w| w.1 >= LEAST_WANTED && can_pay(w.0));
        self.first_open(best.filter_map(|Wish(kind, _, why)| {
            let plot = self.best_plot(kind)?;
            Some((Order::Build { plot, kind }, why))
        }))
    }

    /// The best plot for a building, and of those that are as good the nearest to the middle that
    /// is not by water, as fisheries can stand nowhere else.
    pub(super) fn best_plot(&self, kind: BuildingKind) -> Option<PlotId> {
        let can = self.plots.iter().map(|(_, p)| p);
        let can = can.filter(|p| self.can_build(p.id, kind).is_ok());
        let best = can.max_by_key(|p| {
            let spared = kind.by_water() || !p.by_water;
            (self.suits(p.id, kind), spared, std::cmp::Reverse(p.id))
        });
        best.map(|p| p.id)
    }

    /// How much each kind of building is wanted, from 0 to a little over 100.
    fn wishes(&self, who: Person) -> Vec<Wish> {
        let mut all = Wishes {
            t: self,
            who,
            people: self.population(),
            hungry: self.runs_short(&Good::FOOD, who, 0),
            no_hands: self.unfilled() > UNFILLED,
            out: Vec::new(),
        };
        all.homes();
        all.supplies();
        all.company();
        all.stone_and_plots();
        if self.stage() > Stage::Peasants {
            all.for_townsfolk();
        }
        all.decreed();
        all.out
    }

    /// What a village could spare of a good, and what it is short of, going by what it uses.
    fn spares(&self, good: Good, days: u32) -> u32 {
        let used = self.flow(good).1;
        let kept = (used * days * 2).max(if good == Good::Wood {
            WOOD_TO_BUILD * 2
        } else {
            20
        });
        let kept = kept + self.kept_for_settlers(good);
        self.stock().get(good).saturating_sub(kept)
    }
}

impl County {
    /// Keepers who have the page of the merchants send what their village can spare to those of
    /// the player's others that are short of it.
    pub(super) fn keepers_send(&mut self) -> Vec<(usize, Event)> {
        let mut events = Vec::new();
        for from in 0..self.towns.len() {
            let now = self.towns[from].tick;
            let Some(h) = self.towns[from].hall() else {
                continue;
            };
            if let Some(plan) = h.plan(Duty::Merchants).copied() {
                if plan.due > now {
                    continue;
                }
                let sent = match plan.order {
                    Order::Send { to, good, amount } => self.send(from, to, good, amount).is_ok(),
                    Order::Ask { good, amount } => {
                        self.set_request(from, good, amount, true);
                        true
                    }
                    _ => false,
                };
                let governed = self.towns[from].is_well_governed();
                if let Some(h) = self.towns[from].hall_mut() {
                    h.is_done(Duty::Merchants, now, governed);
                }
                if sent {
                    let (order, why) = (plan.order, plan.why);
                    events.push((from, Event::Kept { order, why }));
                }
            } else if h.is_ready(Duty::Merchants, now)
                && let Some((order, why)) = self.next_load(from).or_else(|| self.next_asked(from))
                && let Some(h) = self.towns[from].hall_mut()
            {
                h.mean_to(Duty::Merchants, order, why, now);
            }
        }
        events
    }

    fn next_load(&self, from: usize) -> Next {
        let here = &self.towns[from];
        let who = here.runs_it()?;
        let days = Town::puts_by(who);
        if !self.trades(from) {
            return None;
        }
        let others = (0..self.towns.len()).filter(|k| *k != from && self.is_players(*k));
        let loads = others.flat_map(|to| Good::ALL.map(|good| (to, good)));
        let loads = loads.filter_map(|(to, good)| {
            let there = &self.towns[to];
            let on_its_way = |s: &super::county::Shipment| s.to == to && s.good == good;
            let at_least = if good == Good::Wood { WOOD_TO_BUILD } else { 0 };
            let short = there.population() > 0 && there.is_short(&[good], days, at_least);
            if !short || self.shipments().iter().any(on_its_way) {
                return None;
            }
            let kept = here
                .decreed_days(&[good], who)
                .map_or(days, |d| days.max(d / 2));
            let amount = here.spares(good, kept).min(LOAD.1);
            let order = Order::Send { to, good, amount };
            (amount >= LOAD.0).then_some((order, Why::ShortThere(good)))
        });
        here.first_open(loads)
    }

    /// What a keeper would ask for: what there is less of than half of what there should be, if
    /// somebody has it to spare. What nobody here can make comes first.
    fn next_asked(&self, town: usize) -> Next {
        let here = &self.towns[town];
        let who = here.runs_it()?;
        let own = self.requests().iter();
        let own = own.filter(|r| r.village == town && r.by_keeper);
        if self.towns.len() < 2 || own.count() >= ASKED_AT_ONCE {
            return None;
        }
        // Food before anything else.
        let hungry = here.is_short(&Good::FOOD, FED_DAYS, 0);
        let vital_only = here.is_low() || hungry;
        let others = (0..self.towns.len()).filter(|k| *k != town);
        let spare: Vec<_> = others.map(|k| self.to_spare(k)).collect();
        let mut all: Vec<(bool, u32, Order)> = Vec::new();
        for good in Good::ALL {
            let vital = good == Good::Wood || Good::FOOD.contains(&good);
            let luxury = good == Good::Crafts || Good::DRINKS.contains(&good);
            // Those who like trade do not wait until it is nearly gone, nor does anybody with food.
            let at_once = who.is(Trait::Trader) || hungry && Good::FOOD.contains(&good);
            let part = if at_once { 1 } else { 2 };
            let there = here.stock().get(good) + self.on_its_way(town, good);
            let should = here.should_have(good);
            let sold: u32 = spare.iter().map(|s| s[good as usize]).sum();
            let n = should.saturating_sub(there).min(sold).min(ASKS_FOR.1);
            let n = n / ASKS_FOR.0 * ASKS_FOR.0;
            if n == 0
                || there * part >= should
                || vital_only && !vital
                || luxury && who.is(Trait::Thrifty)
                || self.request(town, good).is_some()
            {
                continue;
            }
            let made = here.can_make(good);
            let left = there * 1000 / should;
            all.push((made, left, Order::Ask { good, amount: n }));
        }
        all.sort_by_key(|(made, left, _)| (*made, *left));
        here.first_open(all.into_iter().map(|(made, _, order)| {
            let Order::Ask { good, .. } = order else {
                return (order, Why::Usual);
            };
            let why = if made {
                Why::Short(good)
            } else {
                Why::NotMadeHere(good)
            };
            (order, why)
        }))
    }
}

impl Town {
    /// How much of a good there should be: enough for what is used and worked up for a while, and
    /// to build with.
    pub(super) fn should_have(&self, good: Good) -> u32 {
        let least = match good {
            // Animals eat it too, and nobody moves in where there is too little.
            Good::Grain => self.flow(good).1 * FED_DAYS,
            Good::Wood => WOOD_TO_BUILD,
            Good::Stone if self.stage() > Stage::Peasants || self.rising() > 0 => STONE.0,
            _ => 0,
        };
        self.fair_stock()[good as usize].max(least)
    }

    /// Whether anything stands here in which a good is made.
    fn can_make(&self, good: Good) -> bool {
        let mut all = Job::ALL.into_iter();
        all.any(|j| {
            let makes = j.workplace().and_then(BuildingKind::makes) == Some(good);
            makes && self.places(j) > Some(0)
        })
    }
}

/// Gathers what a keeper would build.
struct Wishes<'a> {
    t: &'a Town,
    who: Person,
    people: u32,
    /// Why there should be more food, if there should.
    hungry: Option<Why>,
    /// There are posts enough that nobody takes.
    no_hands: bool,
    out: Vec<Wish>,
}

impl Wishes<'_> {
    /// How much a building is wanted for its use, and how much more, or less, for each trait. One
    /// at a time of each kind but houses.
    fn wish(&mut self, kind: BuildingKind, wanted: u32, why: Why, habits: &[(Trait, i32)]) {
        let going_up = self.all(kind).any(|b| self.t.is_going_up(b));
        let unstaffed = kind.places().is_some() && self.no_hands;
        if kind != BuildingKind::House && going_up || unstaffed {
            return;
        }
        let (mut much, mut because) = (wanted, why);
        for (t, by) in habits.iter().filter(|(t, _)| self.who.is(*t)) {
            much = much.saturating_add_signed(*by);
            if *by > 0 {
                because = Why::Habit(*t);
            }
        }
        let asked = self.t.hall().and_then(Hall::aim);
        if let Some(aim) = asked.filter(|a| a.is_for(kind)) {
            (much, because) = (much + ASKED, Why::Asked(aim));
        }
        self.out.push(Wish(kind, much, because));
    }

    fn all(&self, kind: BuildingKind) -> impl Iterator<Item = &super::Building> {
        let all = self.t.buildings.iter().map(|(_, b)| b);
        all.filter(move |b| b.kind == kind)
    }

    /// Finished or not.
    fn number(&self, kind: BuildingKind) -> u32 {
        u32::try_from(self.all(kind).count()).unwrap_or(u32::MAX)
    }

    /// How many people work in all there are of a kind, or could, behind houses too.
    fn room_to_work(&self, kind: BuildingKind) -> u32 {
        let each = kind.places().map_or(0, |(_, n)| n);
        self.number(kind) * each + self.t.workshops(kind) * WORKSHOP_PLACES
    }

    /// In percent, how far people are from having a need met, if many are.
    fn lack(&self, n: Need) -> u32 {
        let met = self.t.need(n);
        let asked = self.t.groups.iter().any(|(_, g)| g.asks(n));
        let enough = if self.t.aims_at(Aim::Happiness) {
            CONTENT_WITH
        } else {
            LACKING
        };
        if asked && met < enough {
            u32::from(1000 - met.get()) / 10
        } else {
            0
        }
    }

    fn homes(&mut self) {
        let coming = self.all(BuildingKind::House);
        let coming = coming.filter(|b| self.t.is_going_up(b));
        let beds = self.t.beds() + coming.map(|_| BEDS).sum::<u32>();
        let content = Mood::at(self.t.happiness()) >= Mood::Content;
        let eager = self.t.is_eager(self.who);
        let spare = match self.t.hall().and_then(Hall::aim) {
            _ if eager => 8,
            Some(Aim::Money) => 6,
            _ => 3,
        };
        // Newcomers are more hands too, so what is in store need not be all they would like.
        let fed = !self.t.is_short(&Good::FOOD, FED_DAYS, 0);
        if beds < self.people {
            self.wish(BuildingKind::House, 100, Why::Lack(Need::Shelter), &[]);
        } else if content && beds < self.people + spare && (eager || fed) {
            let habits = [(Trait::Restless, 30), (Trait::Mason, -10)];
            self.wish(BuildingKind::House, 50, Why::Room, &habits);
        }
        if self.t.rising() > 0 {
            let habits = [(Trait::Mason, 20)];
            self.wish(BuildingKind::Townhouse, 70, Why::Rising, &habits);
        }
    }

    fn supplies(&mut self) {
        use BuildingKind as B;
        let posted = |j: Job| self.t.posts(j) >= self.t.places(j).unwrap_or(0);
        let cold = self.t.runs_short(&[Good::Wood], self.who, WOOD_TO_BUILD);
        let cold = cold.filter(|_| posted(Job::Woodcutter));
        let no_farm = posted(Job::Farmer);
        if self.number(B::WoodcuttersHut) == 0 {
            // Whether anybody is there to work in it or not: nothing goes on without.
            let (much, why) = (110, Why::Short(Good::Wood));
            self.out.push(Wish(B::WoodcuttersHut, much, why));
        } else if let Some(why) = cold {
            let habits = [(Trait::Woods, -80)];
            self.wish(B::WoodcuttersHut, 85, why, &habits);
        }
        // Whoever has the work starts farms by asking for farmers.
        let has_work = self.t.hall().is_some_and(|h| h.keeps(Duty::Work));
        let by_hand = no_farm && !(self.t.builds_farms() && has_work);
        if let Some(why) = self.hungry.filter(|_| by_hand) {
            self.wish(B::Farm, 80, why, &[]);
        }
        let more = self.lack(Need::Variety) * 6 / 10;
        if more == 0 {
            return;
        }
        let why = Why::Lack(Need::Variety);
        self.wish(B::Fishery, more + 3, why, &[]);
        self.wish(B::Orchard, more + 2, why, &[(Trait::Woods, 15)]);
        if self.t.hunt() > HUNT_FULL / 2 && self.number(B::HuntsmansCabin) == 0 {
            self.wish(B::HuntsmansCabin, more + 1, why, &[(Trait::Woods, -15)]);
        }
        // Animals eat grain and take hands, so there are only so many for so many people.
        let few = self.number(B::AnimalFarm) * PEOPLE_PER_HERD + PEOPLE_PER_HERD <= self.people;
        if self.hungry.is_none() && self.number(B::Farm) > 0 && few {
            self.wish(B::AnimalFarm, more, why, &[]);
        }
    }

    fn company(&mut self) {
        use BuildingKind as B;
        let seats = self.number(B::Church) * SEATS;
        if seats < self.people {
            let much = self.lack(Need::Community) * 6 / 10;
            let habits = [(Trait::Devout, if seats == 0 { 40 } else { 10 })];
            self.wish(B::Church, much, Why::Lack(Need::Community), &habits);
        }
        if self.number(B::TradingPost) == 0 {
            let much = self.lack(Need::Connection) / 2;
            let habits = [(Trait::Trader, 45), (Trait::Thrifty, -15)];
            self.wish(B::TradingPost, much, Why::Lack(Need::Connection), &habits);
        }
        let fruit = self.t.stock().get(Good::Fruit) > 0;
        let drinks = self.lack(Need::Drinks) / 2;
        if drinks > 0 && fruit && self.number(B::CiderPress) * 40 < self.people {
            let habits = [(Trait::Thrifty, -15), (Trait::OpenHanded, 20)];
            self.wish(B::CiderPress, drinks, Why::Lack(Need::Drinks), &habits);
        }
    }

    fn stone_and_plots(&mut self) {
        use BuildingKind as B;
        let grown = self.t.stage() > Stage::Peasants;
        if self.number(B::Quarry) == 0 {
            let much = if grown || self.t.rising() > 0 { 60 } else { 0 };
            let early = if self.people >= 12 { 55 } else { 0 };
            let habits = [(Trait::Mason, early)];
            self.wish(B::Quarry, much, Why::Short(Good::Stone), &habits);
        }
        let mut plots = self.t.plots.iter().map(|(_, p)| p);
        let free = plots.any(|p| {
            p.ground == Ground::Village && self.t.is_open(p) && self.t.building_on(p.id).is_none()
        });
        if grown && !free && !self.t.is_decreed(Decree::KeepFields) {
            let habits = [(Trait::Restless, 20), (Trait::Woods, -45)];
            self.wish(B::Urban, 45, Why::NoPlots, &habits);
        }
    }

    /// What the player wants of every town. How soon it is seen to depends on who does.
    fn decreed(&mut self) {
        for d in self.t.decrees() {
            let habits: &[(Trait, i32)] = match d {
                Decree::Each(BuildingKind::Church | BuildingKind::Schoolhouse) => {
                    &[(Trait::Devout, 30), (Trait::Thrifty, -10)]
                }
                Decree::Each(_) => &[(Trait::Trader, 30), (Trait::Thrifty, -10)],
                Decree::Houses(_) => &[
                    (Trait::Restless, 30),
                    (Trait::Mason, -10),
                    (Trait::Thrifty, -10),
                ],
                _ => continue,
            };
            let kind = match *d {
                Decree::Each(kind) if self.number(kind) == 0 => kind,
                Decree::Houses(_) if self.t.may_house() => BuildingKind::House,
                _ => continue,
            };
            let habit = habits.iter().filter(|(t, _)| self.who.is(*t));
            let much = DECREED.saturating_add_signed(habit.map(|(_, by)| by).sum());
            // What people lack badly is no less urgent for being decreed.
            match self.out.iter_mut().find(|w| w.0 == kind) {
                Some(w) if w.1 >= much => {}
                Some(w) => (w.1, w.2) = (much, Why::Decreed(*d)),
                None => self.out.push(Wish(kind, much, Why::Decreed(*d))),
            }
        }
    }

    fn for_townsfolk(&mut self) {
        use BuildingKind as B;
        let stock = self.t.stock();
        if Good::DRINKS.iter().any(|g| stock.get(*g) > 0) && self.number(B::Alehouse) == 0 {
            let much = self.lack(Need::Community) / 2;
            let habits = [(Trait::OpenHanded, 45), (Trait::Thrifty, -15)];
            self.wish(B::Alehouse, much, Why::Lack(Need::Community), &habits);
        }
        // The rest is worked by townsfolk who can read.
        let able = |k: &super::Kind| k.class == Class::Townsfolk && k.is_educated();
        if self.t.people(able) < 2 {
            return;
        }
        let drinks = self.lack(Need::Drinks) / 2;
        if drinks > 0 && self.hungry.is_none() && self.room_to_work(B::Brewery) * 30 < self.people {
            let habits = [(Trait::OpenHanded, 15)];
            self.wish(B::Brewery, drinks, Why::Lack(Need::Drinks), &habits);
        }
        let enough = |kind: B| kind.places().map_or(1, |(_, n)| n);
        if self.room_to_work(B::Workshop) < enough(B::Workshop) {
            let much = self.lack(Need::Crafts) / 2;
            let habits = [(Trait::Trader, 35), (Trait::Thrifty, -15)];
            self.wish(B::Workshop, much, Why::Lack(Need::Crafts), &habits);
        }
        if self.number(B::Schoolhouse) == 0 {
            let habits = [(Trait::Devout, 45)];
            self.wish(B::Schoolhouse, 25, Why::NoSchool, &habits);
        }
        if self.number(B::IronMine) == 0 {
            let habits = [(Trait::Mason, 15)];
            self.wish(B::IronMine, 20, Why::Short(Good::Tools), &habits);
        }
        if self.room_to_work(B::Blacksmith) < enough(B::Blacksmith) && stock.get(Good::Iron) > 0 {
            self.wish(B::Blacksmith, 40, Why::Short(Good::Tools), &[]);
        }
    }
}

#[cfg(test)]
mod tests;
