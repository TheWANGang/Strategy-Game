//! Money: a command economy. The player's treasury owns every good, gets what people pay for them
//! at the market, and pays everybody who works a salary. What people do not spend is taxed. No
//! money is made or lost but by people who come with some and leave with it.
//!
//! Each village has its own prices, which rise when a good runs short and fall when it piles up
//! ([`Town::price`]). People ask for more pay when it costs more to live. Unless the player sets
//! it, what a job pays follows the price of what it makes ([`Town::fair_salary`]), so that people
//! go where they are needed, but it is always enough to live on. The player can also have a job
//! subsidised: it then pays as much as it takes to fill its posts ([`Town::is_subsidised`]).
//!
//! All sums are in hundredths of a coin ([`COIN`]).

use super::{
    BuildingKind, Class, Education, Event, Good, Group, Job, Kind, Need, Stock, Town, met,
    share_by_price,
};
use crate::ecs::Permille;

/// One coin. Every sum of money is held in hundredths.
pub const COIN: u32 = 100;
/// What any good costs at first: a meal of one kind, a drink, a craft, and wood for one home for
/// a day.
pub const FIRST_PRICE: u32 = COIN;
/// The least and the most a good can cost.
pub const PRICES: (u32, u32) = (COIN / 10, 3 * COIN);
/// A good costs [`FIRST_PRICE`] when there is enough of it for so many days: more if there is
/// less, and less if there is more.
pub const FAIR_DAYS: u32 = 30;
/// A price moves by one part in so many a day at most.
const PRICE_MOVES: u32 = 50;
/// What the treasury holds on the first day.
pub const FIRST_TREASURY: u32 = 500 * COIN;
/// What everybody has on them when they first come.
pub const POCKET: u32 = 20 * COIN;
/// How many posts a new quarry or mine opens. The player can open the rest.
const FIRST_DIGGERS: u32 = 3;
/// The most a job can pay.
pub const MOST_PAY: u32 = 50 * COIN;
/// Workers who have less than this of the food or warmth they need quit, and gather their own.
const HARDSHIP: Permille = Permille::new(500);
/// Of those who would rather not do a job for what it pays, one in so many quits in a day.
const QUIT_ONE_IN: u32 = 10;
/// A job has to bring in this much more than the one they have for people to leave that.
const WORTH_MOVING: u32 = COIN / 10;

/// While the treasury holds less than so many days of salaries, those that are automatic come
/// down towards the least people will work for.
const RESERVE_DAYS: u32 = 20;
/// Automatic salaries change once in so many days.
pub const PAY_DAYS: u64 = 7;
/// One in so many parts more than living costs now is what automatic salaries are at least, as it
/// may be dearer before they change again.
const SLACK: u32 = 5;

/// What an automatic salary is for those who make nothing that has a price.
const fn service_salary(job: Job) -> u32 {
    match job {
        Job::Teacher => 8 * COIN,
        _ => 4 * COIN,
    }
}

/// People spend one part in so many of what they have left on what they enjoy but do not ask for.
const TREAT_ONE_IN: u32 = 10;

/// What share of the money that people have left in the evening is taken until the player says
/// otherwise.
pub const FIRST_TAX: Permille = Permille::new(50);

/// The least that people of a kind will do a job for, where living costs their class `living` a
/// day: that, or what it costs at first prices if that is more. The educated ask for more.
#[must_use]
pub fn expects(k: &Kind, living: [u32; Class::ALL.len()]) -> u32 {
    let class = match k.class {
        Class::Peasant => 5 * COIN / 4,
        Class::Townsfolk => 9 * COIN / 4,
    };
    class.max(living[k.class as usize]) + k.education.level() * COIN / 2
}

/// What one of several goods costs if people have `n` of them, more of the cheaper.
fn blend<const N: usize>(n: u32, there: [u32; N], prices: [u32; N]) -> u32 {
    let had = share_by_price(n, there, prices);
    let all: u32 = had.iter().sum();
    let cost: u32 = had.iter().zip(prices).map(|(n, p)| n * p).sum();
    let cheapest = prices.into_iter().min().unwrap_or(FIRST_PRICE);
    if all == 0 {
        cheapest
    } else {
        cost.div_ceil(all)
    }
}

/// What the treasury took and gave yesterday.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Books {
    /// What people spent at the market.
    pub sales: u32,
    /// What it took of what people had left.
    pub tax: u32,
    pub paid: u32,
    /// What it should have paid.
    pub owed: u32,
    /// What merchants paid it and spent here, and what it paid them.
    pub sold: u32,
    pub bought: u32,
}

/// What people of one kind get at the market in a day, as shares of them that have each thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Basket {
    pub kind: Kind,
    pub spent: u32,
    pub fed: Permille,
    pub varied: Permille,
    pub warm: Permille,
    /// At least one drink, which can be had at an alehouse.
    pub a_drink: Permille,
    pub drinks: Permille,
    pub crafts: Permille,
}

/// A day at the market ([`Town::shop`]). The lists go by [`Good::FOOD`] and [`Good::DRINKS`].
/// What is `wanted` is what people would buy, with the money they have, if there were enough of
/// everything there is any of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shopping {
    pub baskets: Vec<Basket>,
    pub eaten: [u32; Good::FOOD.len()],
    pub food_wanted: [u32; Good::FOOD.len()],
    pub drunk: [u32; Good::DRINKS.len()],
    pub drinks_wanted: [u32; Good::DRINKS.len()],
    pub wood: u32,
    pub wood_wanted: u32,
    pub crafts: u32,
    pub crafts_wanted: u32,
    /// How many have at least one drink.
    pub drinkers: u32,
}

/// People of one kind at the market.
struct Shopper {
    kind: Kind,
    amount: u32,
    gathers: bool,
    purse: u32,
}

impl Shopper {
    /// So many each, if `asks`.
    fn each(&self, asks: bool) -> u32 {
        if asks { self.amount } else { 0 }
    }
}

/// What has been bought of something.
struct Sold {
    /// The share of each group that has it.
    share: Vec<Permille>,
    all: u32,
    /// How many would have it if there were enough.
    wanted: u32,
}

/// Everybody who asks for something buys it if they can pay `price`, as far as `left` of it
/// goes: the higher a class, the sooner, and alike within a class.
fn sell(
    shoppers: &mut [Shopper],
    price: u32,
    left: &mut u32,
    asks: impl Fn(&Shopper) -> u32,
) -> Sold {
    let mut sold = Sold {
        share: vec![Permille::ZERO; shoppers.len()],
        all: 0,
        wanted: 0,
    };
    for class in Class::ALL.into_iter().rev() {
        let ask = |s: &Shopper| {
            let can = s.purse.checked_div(price).unwrap_or(u32::MAX);
            if s.kind.class == class {
                asks(s).min(can)
            } else {
                0
            }
        };
        let mut asking: u32 = shoppers.iter().map(ask).sum();
        let mut there = asking.min(*left);
        // Goods are sold whole, but which of the group go without changes from day to day.
        let part = Permille::ratio(there, asking);
        sold.wanted += asking;
        sold.all += there;
        *left -= there;
        for (s, share) in shoppers.iter_mut().zip(&mut sold.share) {
            let n = ask(s);
            if n > 0 {
                let got = u64::from(there) * u64::from(n) / u64::from(asking);
                let got = u32::try_from(got).unwrap_or(n);
                let able = Permille::ratio(n, s.amount);
                *share = Permille::ratio(part.of(u32::from(able.get())), 1000);
                s.purse -= got * price;
                there -= got;
                asking -= n;
            }
        }
    }
    sold
}

impl Shopping {
    /// How much of a good people would buy if there were enough.
    pub(super) fn wanted(&self, g: Good) -> u32 {
        match g {
            Good::Wood => self.wood_wanted,
            Good::Crafts => self.crafts_wanted,
            _ => match (
                Good::FOOD.iter().position(|f| *f == g),
                Good::DRINKS.iter().position(|d| *d == g),
            ) {
                (Some(k), _) => self.food_wanted[k],
                (_, Some(k)) => self.drinks_wanted[k],
                _ => 0,
            },
        }
    }
}

impl Town {
    /// What people would buy of `stock` in a day with the money they have. First each eats one
    /// thing to live on; then those whose class needs two kinds a second one; then they pay for
    /// their share of the fire at home. With what they have left they buy what they want: one more kind of
    /// food, a drink, one of the other kind for those who want two, and a craft. Peasants buy a
    /// craft only for a part of what they have left ([`TREAT_ONE_IN`]). Of
    /// the kinds of food or drink there are, more is had of the cheaper, as far as it goes, and
    /// all pay the same for it. Those who
    /// gather their own have what they need, and buy only what they want, no grain.
    #[must_use]
    pub fn shop(&self, stock: &Stock) -> Shopping {
        let mut all: Vec<Shopper> = self
            .groups
            .iter()
            .map(|(_, g)| Shopper {
                kind: g.kind,
                amount: g.amount,
                gathers: self.gathers(&g.kind),
                purse: g.purse,
            })
            .collect();
        let people = self.population();
        let is_there = |g: &Good| u32::from(stock.get(*g) > 0);
        let but_grain = is_there(&Good::Fruit) + is_there(&Good::Meat);
        let kinds = but_grain + is_there(&Good::Grain);

        let (most, there) = self.food_for_sale(stock);
        let mut food: u32 = there.iter().sum();
        let food_prices = Good::FOOD.map(|g| self.price(g));
        let meal = blend(people, there, food_prices);
        let in_town = |s: &Shopper| s.kind.class.asks(Need::Food) > 1;
        let first = sell(&mut all, meal, &mut food, |s| s.each(!s.gathers));
        let second = sell(&mut all, meal, &mut food, |s| {
            s.each(!s.gathers && in_town(s) && kinds > 1)
        });
        let (warm, wood, wood_wanted) =
            Self::sell_wood(&mut all, self.price(Good::Wood), stock.get(Good::Wood));
        // One kind more than they have already, and nobody asks for more than there are.
        let more = sell(&mut all, meal, &mut food, |s| {
            let kinds = if s.gathers { but_grain + 1 } else { kinds };
            s.each(kinds > s.kind.class.asks(Need::Food))
        });
        let meals = [&first, &second, &more];

        let pours = Good::DRINKS.map(|g| stock.get(g).min(people));
        let mut drinks: u32 = pours.iter().sum();
        let both = pours.iter().all(|n| *n > 0);
        let drink_prices = Good::DRINKS.map(|g| self.price(g));
        let drink = blend(people, pours, drink_prices);
        let one = sell(&mut all, drink, &mut drinks, |s| s.each(true));
        let two = |s: &Shopper| s.each(both && s.kind.class.asks(Need::Drinks) > 1);
        let other = sell(&mut all, drink, &mut drinks, two);
        let most_drinks = pours.map(|n| if n > 0 { people } else { 0 });

        let mut crafts = stock.get(Good::Crafts);
        let craft = self.price(Good::Crafts);
        let made = sell(&mut all, craft, &mut crafts, |s| {
            if s.kind.class.enjoys(Need::Crafts) {
                s.amount.min(s.purse / TREAT_ONE_IN / craft)
            } else {
                s.each(s.kind.class.asks(Need::Crafts) > 0)
            }
        });

        let had = self.groups.iter().map(|(_, g)| g.purse);
        let baskets = all.iter().zip(had).enumerate().map(|(k, (s, had))| {
            let of = |sold: &Sold| sold.share[k];
            let own = |p| if s.gathers { Permille::ONE } else { p };
            Basket {
                kind: s.kind,
                spent: had - s.purse,
                fed: own(met(s.kind.class, Need::Food, [of(&first), of(&second)])),
                varied: of(&more),
                warm: own(warm[k]),
                a_drink: of(&one),
                drinks: met(s.kind.class, Need::Drinks, [of(&one), of(&other)]),
                crafts: of(&made),
            }
        });
        let meals_sold: u32 = meals.iter().map(|m| m.all).sum();
        let meals_wanted = meals.iter().map(|m| m.wanted).sum();
        Shopping {
            baskets: baskets.collect(),
            eaten: share_by_price(meals_sold, there, food_prices),
            food_wanted: share_by_price(meals_wanted, most, food_prices),
            drunk: share_by_price(one.all + other.all, pours, drink_prices),
            drinks_wanted: share_by_price(one.wanted + other.wanted, most_drinks, drink_prices),
            wood,
            wood_wanted,
            crafts: made.all,
            crafts_wanted: made.wanted,
            drinkers: one.all,
        }
    }

    /// The most of each food that people would have in a day, and how much of that there is. Those
    /// who gather their own buy no grain.
    fn food_for_sale(&self, stock: &Stock) -> ([u32; 3], [u32; 3]) {
        let (people, drawing) = (self.population(), self.draws());
        let most = Good::FOOD.map(|g| match (stock.get(g), g) {
            (0, _) => 0,
            (_, Good::Grain) => drawing,
            _ => people,
        });
        let there = [0, 1, 2].map(|k| most[k].min(stock.get(Good::FOOD[k])));
        (most, there)
    }

    /// Wood is sold by the fire, which as many share as share a home, each paying their part.
    /// Returns the share of each group that is warm, the wood it takes, and what would be bought.
    fn sell_wood(all: &mut [Shopper], a_fire: u32, stock: u32) -> (Vec<Permille>, u32, u32) {
        let (mut warm, mut left, mut wanted) = (vec![Permille::ZERO; all.len()], stock, 0);
        for class in Class::ALL.into_iter().rev() {
            let share = class.share_a_home();
            let price = a_fire / share;
            let asks = |s: &Shopper| s.each(s.kind.class == class && !s.gathers);
            let can = |s: &Shopper| asks(s).min(s.purse / price);
            let homes = all.iter().map(can).sum::<u32>().div_ceil(share);
            wanted += homes;
            let burnt = homes.min(left);
            left -= burnt;
            let sold = sell(all, price, &mut (burnt * share), asks);
            let shares = warm.iter_mut().zip(sold.share);
            shares.for_each(|(w, n)| *w = n.max(*w));
        }
        (warm, stock - left, wanted)
    }

    /// What a good costs in this village.
    #[must_use]
    pub fn price(&self, good: Good) -> u32 {
        let mut all = self.village.iter();
        all.next()
            .map_or(FIRST_PRICE, |(_, v)| v.prices[good as usize].max(1))
    }

    /// What it costs people of each class to have what they need for a day: their food, and
    /// their share of a fire.
    #[must_use]
    pub fn living(&self) -> [u32; Class::ALL.len()] {
        // With what is made today: a little of something dear makes a meal dearer for all, though
        // it is all eaten by the evening.
        let (_, there) = self.food_for_sale(&self.day().stock);
        let meal = blend(self.population(), there, Good::FOOD.map(|g| self.price(g)));
        let fire = self.price(Good::Wood);
        Class::ALL.map(|c| c.asks(Need::Food) * meal + fire / c.share_a_home())
    }

    /// In the evening every price moves a little towards what the good is worth: the fewer days
    /// what is left of it would last those who `want` it, the more.
    pub(super) fn move_prices(&mut self, want: [u32; Good::ALL.len()]) {
        for good in Good::ALL {
            let left = self.stock().get(good);
            let made = Self::makers(good).any(|j| self.workers(j) + self.posts(j) > 0);
            let worth = match (left, want[good as usize]) {
                // Nobody has any to sell, so there is no price to speak of.
                (0, 0) if !made => continue,
                (0, _) => PRICES.1,
                (left, n) => {
                    let worth = u64::from(FIRST_PRICE * FAIR_DAYS) * u64::from(n);
                    u32::try_from(worth / u64::from(left)).unwrap_or(u32::MAX)
                }
            };
            let worth = worth.clamp(PRICES.0, PRICES.1);
            let now = self.price(good);
            let step = now.div_ceil(PRICE_MOVES);
            if let Some((_, v)) = self.village.iter_mut().next() {
                v.prices[good as usize] = worth.clamp(now.saturating_sub(step), now + step);
            }
        }
    }

    /// What people would buy of each good today if there were enough, and workshops and farms
    /// have used. What the idle gather counts too: it is what they would buy if they had work, and
    /// prices should not fall because they have none.
    pub(super) fn wants(&mut self, shopping: &Shopping) -> [u32; Good::ALL.len()] {
        let used = self.village.iter_mut().next();
        let used = used.map(|(_, v)| std::mem::take(&mut v.used));
        let used = used.unwrap_or_default();
        let gather = |c: Class| self.people(|k| k.class == c && self.gathers(k));
        Good::ALL.map(|g| {
            let gathered: u32 = match g {
                Good::Grain => Class::ALL.map(gather).iter().sum(),
                Good::Wood => {
                    let fires = Class::ALL.map(|c| gather(c).div_ceil(c.share_a_home()));
                    fires.iter().sum()
                }
                _ => 0,
            };
            shopping.wanted(g) + gathered + used[g as usize]
        })
    }

    /// What the player's treasury holds.
    #[must_use]
    pub fn treasury(&self) -> u32 {
        self.village.iter().next().map_or(0, |(_, v)| v.treasury)
    }

    /// Takes over another village's treasury, salaries and taxes.
    pub(super) fn same_terms(&mut self, as_in: &Self) {
        let theirs = as_in.village.iter().next().map(|(_, v)| *v);
        if let (Some((_, v)), Some(o)) = (self.village.iter_mut().next(), theirs) {
            (v.treasury, v.salaries, v.taxes) = (o.treasury, o.salaries, o.taxes);
            (v.auto_pay, v.subsidised) = (o.auto_pay, o.subsidised);
        }
    }

    pub(super) fn set_treasury(&mut self, to: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.treasury = to;
        }
    }

    pub(super) fn price_all_alike(&mut self) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.prices = [FIRST_PRICE; Good::ALL.len()];
        }
    }

    /// Notes what a merchant paid the treasury, and what it paid them.
    pub(super) fn trades_with_merchant(&mut self, sold: u32, bought: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.treasury = v.treasury.saturating_add(sold).saturating_sub(bought);
            v.books.sold += sold;
            v.books.bought += bought;
        }
    }

    /// Yesterday's income and expenses.
    #[must_use]
    pub fn books(&self) -> Books {
        let mut all = self.village.iter();
        all.next().map_or(Books::default(), |(_, v)| v.books)
    }

    /// The money that people have, all together.
    #[must_use]
    pub fn purses(&self) -> u32 {
        self.groups.iter().map(|(_, g)| g.purse).sum()
    }

    /// The same for one class.
    #[must_use]
    pub fn purses_of(&self, class: Class) -> u32 {
        let of = self.groups.iter().filter(|(_, g)| g.kind.class == class);
        of.map(|(_, g)| g.purse).sum()
    }

    /// What a job pays a day.
    #[must_use]
    pub fn salary(&self, job: Job) -> u32 {
        let mut all = self.village.iter();
        all.next().map_or(0, |(_, v)| v.salaries[job as usize])
    }

    /// The share of what a class has left in the evening that the treasury takes.
    #[must_use]
    pub fn tax(&self, class: Class) -> Permille {
        let mut all = self.village.iter();
        all.next()
            .map_or(Permille::ZERO, |(_, v)| v.taxes[class as usize])
    }

    /// Whether what a job pays follows from what it makes, and the player has not set it.
    #[must_use]
    pub fn is_auto_pay(&self, job: Job) -> bool {
        let mut all = self.village.iter();
        all.next().is_some_and(|(_, v)| v.auto_pay[job as usize])
    }

    /// Whether what a job pays rises as far as it takes to fill its posts.
    #[must_use]
    pub fn is_subsidised(&self, job: Job) -> bool {
        let mut all = self.village.iter();
        all.next().is_some_and(|(_, v)| v.subsidised[job as usize])
    }

    /// The least that everybody who has a job, or could take it, will do it for: the most
    /// educated of the class it is meant for ask the most.
    #[must_use]
    pub fn least_salary(&self, job: Job) -> u32 {
        expects(&self.typical(job), self.living())
    }

    /// The most educated of the class a job is meant for who do it or have none.
    fn typical(&self, job: Job) -> Kind {
        let (class, least) = if job.is_for_townsfolk() {
            (Class::Townsfolk, Education::Basic)
        } else {
            (Class::Peasant, Education::None)
        };
        let all = self.groups.iter().map(|(_, g)| g.kind);
        let may = all.filter(|k| k.class == class && k.job.is_none_or(|j| j == job));
        Kind {
            class,
            education: may.map(|k| k.education).fold(least, Ord::max),
            job: Some(job),
        }
    }

    /// What an automatic salary should be: twice what it takes to get people when what they make
    /// is at its first price, and more or less as that changes, but always the least they will
    /// work for. Only that while there is no money for more.
    fn fair_salary(&self, job: Job) -> u32 {
        let living = self.living().map(|n| n + n.div_ceil(SLACK));
        let least = expects(&self.typical(job), living);
        let makes = job.workplace().and_then(BuildingKind::makes);
        let fair = makes.map_or(service_salary(job), |good| {
            2 * expects(&self.typical(job), [0; Class::ALL.len()]) * self.price(good) / FIRST_PRICE
        });
        let more = u64::from(fair.saturating_sub(least));
        let bill: u32 = self.groups.iter().map(|(_, g)| self.owed(g)).sum();
        let reserve = u64::from(bill) * u64::from(RESERVE_DAYS);
        let there = u64::from(self.treasury()).min(reserve);
        let more = (more * there).checked_div(reserve).unwrap_or(more);
        (least + u32::try_from(more).unwrap_or(0)).min(MOST_PAY)
    }

    /// Sets what a job pays, if the player has left that to itself.
    pub(super) fn set_fair_salary(&mut self, job: Job) {
        self.set_fair_salaries_of(&[job]);
    }

    pub(super) fn set_fair_salaries(&mut self) {
        self.set_fair_salaries_of(&Job::ALL);
    }

    fn set_fair_salaries_of(&mut self, jobs: &[Job]) {
        // All from the same bill, before any of them changes.
        let fair: Vec<(Job, u32)> = jobs.iter().map(|j| (*j, self.fair_salary(*j))).collect();
        if let Some((_, v)) = self.village.iter_mut().next() {
            for (job, pay) in fair {
                if v.auto_pay[job as usize] {
                    v.salaries[job as usize] = pay;
                }
            }
        }
        self.raise_subsidised();
    }

    /// Raises what subsidised jobs pay, if they would lose people or could not get them: to a
    /// little more than the other jobs those people have or could have. It only comes down again
    /// with the other automatic salaries.
    pub(super) fn raise_subsidised(&mut self) {
        let jobs = Job::ALL.into_iter().filter(|j| self.is_subsidised(*j));
        let pay: Vec<(Job, u32)> = jobs
            .filter_map(|j| Some((j, self.outbids(j)?.min(MOST_PAY))))
            .collect();
        if let Some((_, v)) = self.village.iter_mut().next() {
            for (job, pay) in pay {
                let now = &mut v.salaries[job as usize];
                *now = pay.max(*now);
            }
        }
    }

    /// What a job has to pay for its posts to be filled and stay so, if that depends on what
    /// others pay. Subsidised jobs do not bid against each other, as there would be no end to it.
    fn outbids(&self, job: Job) -> Option<u32> {
        let short = self.posts(job).saturating_sub(self.workers(job));
        let short = if self.is_worth_it(job) { short } else { 0 };
        let others = || {
            let all = Job::ALL.into_iter();
            all.filter(|j| *j != job && !self.is_subsidised(*j))
        };
        // Those who do it, and the idle if there are posts for them, could go where there are
        // others open.
        let may_go = |to: Job| {
            let here = |k: &Kind| k.job == Some(job) || short > 0 && k.job.is_none();
            self.people(|k| here(k) && job.is_open_to(k) && to.is_open_to(k)) > 0
        };
        let open = |j: &Job| self.posts(*j) > self.workers(*j) && self.is_worth_it(*j);
        let rivals = others().filter(open).filter(|j| may_go(*j));
        let to_keep = rivals.map(|j| self.salary(j)).max();
        // With too few idle, the rest have to come from other jobs: the worst paid first.
        let idle = self.people(|k| k.job.is_none() && job.is_open_to(k));
        let from = others().filter(|j| self.people(|k| k.job == Some(*j) && job.is_open_to(k)) > 0);
        let to_get = from.map(|j| self.salary(j)).min();
        let to_get = to_get.filter(|_| idle < short);
        Some(to_keep.max(to_get)? + WORTH_MOVING)
    }

    /// What people hold a job's pay to be when they ask whether it is enough. An automatic salary
    /// may be a little too low for a few days, but they know that it will be put right.
    pub(super) fn seems_to_pay(&self, job: Job) -> u32 {
        if self.is_auto_pay(job) {
            u32::MAX
        } else {
            self.salary(job)
        }
    }

    /// Notes that workshops or farms have used up some of a good today.
    pub(super) fn has_used(&mut self, good: Good, n: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.used[good as usize] += n;
        }
    }

    /// The jobs that make a good, but for those that only happen to.
    fn makers(good: Good) -> impl Iterator<Item = Job> {
        let makes = move |j: &Job| j.workplace().and_then(BuildingKind::makes) == Some(good);
        Job::ALL.into_iter().filter(makes)
    }

    /// How many the treasury will pay to do a job, whether anybody does or not.
    #[must_use]
    pub fn posts(&self, job: Job) -> u32 {
        let mut all = self.village.iter();
        all.next().map_or(0, |(_, v)| v.posts[job as usize])
    }

    pub(super) fn set_posts(&mut self, job: Job, n: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.posts[job as usize] = n;
        }
    }

    /// Opens posts for a new workplace: all it has room for, or a few in a quarry or a mine, as
    /// the treasury pays all of those.
    pub(super) fn open_posts(&mut self, kind: BuildingKind) {
        if let Some((job, n)) = kind.places() {
            let n = match job {
                Job::Digger | Job::Miner => n.min(FIRST_DIGGERS),
                _ => n,
            };
            self.open_posts_for(job, n);
        }
    }

    pub(super) fn open_posts_for(&mut self, job: Job, n: u32) {
        // Those who built their own farm have theirs already.
        let most = self.places(job).unwrap_or(0);
        let to = (self.posts(job) + n).min(most).max(self.posts(job));
        self.set_posts(job, to);
    }

    /// Closes the posts there is no longer a place for. Whoever had one is idle again.
    pub(super) fn close_posts(&mut self, job: Job) {
        let left = self.most(job).unwrap_or(u32::MAX);
        self.lay_off(job, self.workers(job).saturating_sub(left));
        self.set_posts(job, self.posts(job).min(left));
    }

    /// What the treasury owes a group in the evening.
    fn owed(&self, g: &Group) -> u32 {
        g.kind
            .job
            .map_or(0, |j| self.salary(j).saturating_mul(g.amount))
    }

    /// Whether the treasury could not pay everybody yesterday.
    #[must_use]
    pub fn is_broke(&self) -> bool {
        let b = self.books();
        b.paid < b.owed
    }

    /// Those with a job who go hungry or cold, unless their work is what would end that.
    fn suffering(&self, job: Job) -> Vec<Kind> {
        let makes = job.workplace().and_then(BuildingKind::makes);
        let feeds = makes.is_some_and(|g| Good::FOOD.contains(&g));
        let suffers = |g: &Group| {
            g.need(Need::Food) < HARDSHIP && !feeds
                || g.need(Need::Warmth) < HARDSHIP && makes != Some(Good::Wood)
        };
        let all = self.groups.iter().map(|(_, g)| g);
        all.filter(|g| g.kind.job == Some(job) && suffers(g))
            .map(|g| g.kind)
            .collect()
    }

    /// Whether somebody who takes a job can live on it: those without one gather their own food
    /// and wood, and would be mad to stop when there is none to buy, unless to make some.
    fn is_worth_it(&self, job: Job) -> bool {
        let makes = job.workplace().and_then(BuildingKind::makes);
        let food = Good::FOOD.iter().any(|g| self.stock().get(*g) > 0);
        let feeds = makes.is_some_and(|g| Good::FOOD.contains(&g));
        let wood = self.stock().get(Good::Wood) > 0;
        (food || feeds) && (wood || makes == Some(Good::Wood))
    }
}

/// Once a week salaries change that the player has not set. People see what work there is, and what it pays. Some of those who get less than they
/// expect quit, and some of everybody if the treasury could not pay them, or who go hungry or
/// cold. The others without a job take, one by one, the best paid of the open posts, and of those
/// that pay the same the one that makes what is dearest. One person a day leaves a job for a
/// better paid one.
pub fn hire(w: &mut Town, _: &mut Vec<Event>) {
    if w.tick.is_multiple_of(PAY_DAYS) {
        w.set_fair_salaries();
    }
    w.raise_subsidised();
    let (broke, living) = (w.is_broke(), w.living());
    for job in Job::ALL {
        if w.workers(job) == 0 {
            continue;
        }
        let seems = w.seems_to_pay(job);
        let suffering = w.suffering(job);
        let wronged = |k: &Kind| broke || seems < expects(k, living) || suffering.contains(k);
        let n = w.people(|k| k.job == Some(job) && wronged(k));
        w.move_some(Some(job), None, n.div_ceil(QUIT_ONE_IN), wronged, |k| {
            k.education
        });
    }
    if broke {
        return;
    }
    let is_open = |w: &Town, job: Job| w.posts(job) > w.workers(job) && w.is_worth_it(job);
    let worth = |w: &Town, job: Job| {
        let makes = job.workplace().and_then(BuildingKind::makes);
        (w.salary(job), makes.map_or(0, |g| w.price(g)))
    };
    let mut open: Vec<Job> = Job::ALL.into_iter().filter(|j| is_open(w, *j)).collect();
    while w.idle() > 0 {
        let best = open.iter().copied().max_by_key(|j| {
            // Of those that pay the same, the first.
            (worth(w, *j), std::cmp::Reverse(*j))
        });
        let Some(job) = best else { break };
        let idle = w.idle();
        w.fill(job, 1);
        // Nobody who is left may or would, or that was the last post.
        if w.idle() == idle || !is_open(w, job) {
            open.retain(|j| *j != job);
        }
    }
    let mut better: Vec<(u32, Job)> = Job::ALL
        .into_iter()
        .filter(|j| is_open(w, *j))
        .map(|j| (w.salary(j), j))
        .collect();
    better.sort_unstable_by(|a, b| b.cmp(a));
    let mut worse: Vec<(u32, Job)> = Job::ALL
        .into_iter()
        .filter(|j| w.workers(*j) > 0)
        .map(|j| (w.salary(j), j))
        .collect();
    worse.sort_unstable();
    for (earn, job) in better {
        let seems = w.seems_to_pay(job);
        let fit = |k: &Kind| job.is_open_to(k) && seems >= expects(k, living);
        let from = worse.iter().find(|(now, j)| {
            now + WORTH_MOVING <= earn && w.people(|k| k.job == Some(*j) && fit(k)) > 0
        });
        if let Some((_, from)) = from {
            let order = |k: &Kind| std::cmp::Reverse((job.suits(k), k.education));
            w.move_some(Some(*from), Some(job), 1, fit, order);
            break;
        }
    }
}

/// In the evening the treasury takes its share of what people have not spent, and pays them for
/// the day. If it has too little, everybody gets the same part of their salary.
pub fn pay(w: &mut Town, events: &mut Vec<Event>) {
    let was_broke = w.is_broke();
    let mut tax = 0;
    let taxes = Class::ALL.map(|c| w.tax(c));
    for (_, g) in w.groups.iter_mut() {
        let due = taxes[g.kind.class as usize].of(g.purse);
        g.purse -= due;
        tax += due;
    }
    let treasury = w.treasury().saturating_add(tax);
    let owed: Vec<u32> = w.groups.iter().map(|(_, g)| w.owed(g)).collect();
    let bill = owed.iter().map(|n| u64::from(*n)).sum::<u64>();
    let there = u64::from(treasury).min(bill);
    let mut paid = 0;
    for ((_, g), owed) in w.groups.iter_mut().zip(owed) {
        let part = (u64::from(owed) * there).checked_div(bill).unwrap_or(0);
        let part = u32::try_from(part).unwrap_or(owed);
        g.purse = g.purse.saturating_add(part);
        paid += part;
    }
    if let Some((_, v)) = w.village.iter_mut().next() {
        v.treasury = treasury - paid;
        v.books.tax = tax;
        v.books.paid = paid;
        v.books.owed = u32::try_from(bill).unwrap_or(u32::MAX);
    }
    if w.is_broke() && !was_broke {
        events.push(Event::CouldNotPay);
    }
}
