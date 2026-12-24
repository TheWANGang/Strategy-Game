//! Money. People spend what they have at the market. The treasury keeps a share of that, the
//! sales tax, and the rest goes to those who made what was sold, so the more of them there are
//! for what people buy, the less each gets, and the sooner they look for other work. What
//! workshops and farms use up is sold as well: the treasury buys it for them. It can pay a job a
//! salary as well: it has to if nothing that is sold comes of it, such as a priest's. What people
//! do not spend is taxed. No money is made or lost but by people who come with some and leave
//! with it.
//!
//! Each village has its own prices, which rise when a good runs short and fall when it piles up
//! ([`Town::price`]). People ask for more pay when it costs more to live.
//!
//! All sums are in hundredths of a coin ([`COIN`]).

use super::{
    BuildingKind, Class, Event, Good, Group, Job, Kind, Need, Stock, Town, met, share_by_price,
};
use crate::ecs::Permille;

/// One coin. Every sum of money is held in hundredths.
pub const COIN: u32 = 100;
/// What any good costs at first: a meal of one kind, a drink, a craft, and wood for one home for
/// a day.
pub const FIRST_PRICE: u32 = COIN;
/// The least and the most a good can cost.
pub const PRICES: (u32, u32) = (COIN / 4, 3 * COIN);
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

/// What the treasury pays for a job a day until the player says otherwise. Those who make what
/// people buy live off that, and get nothing more; the others make nothing that is sold.
#[must_use]
pub const fn first_salary(job: Job) -> u32 {
    match job {
        Job::Teacher => 8 * COIN,
        Job::Smith => 7 * COIN,
        Job::Builder | Job::Priest | Job::Digger | Job::Miner | Job::Bartender => 4 * COIN,
        _ => 0,
    }
}

/// What share of the money that people have left in the evening is taken until the player says
/// otherwise.
pub const FIRST_TAX: Permille = Permille::new(50);

/// The share of what is sold that the treasury keeps until the player says otherwise.
pub const FIRST_SALES_TAX: Permille = Permille::new(250);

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

/// Splits what was paid for several goods together by what `units` of each cost.
fn split<const N: usize>(paid: u32, units: [u32; N], prices: [u32; N]) -> [u32; N] {
    let mut worth: u64 = (0..N)
        .map(|k| u64::from(units[k]) * u64::from(prices[k]))
        .sum();
    let mut left = u64::from(paid);
    std::array::from_fn(|k| {
        let mine = u64::from(units[k]) * u64::from(prices[k]);
        let part = (left * mine).checked_div(worth).unwrap_or(0);
        worth -= mine;
        left -= part;
        u32::try_from(part).unwrap_or(u32::MAX)
    })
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
    /// What those who made the goods got, for them and for what the treasury bought.
    pub shared: u32,
    /// What it took of what people had left.
    pub tax: u32,
    pub paid: u32,
    /// What it should have bought for workshops and farms and could not pay for.
    pub unbought: u32,
    /// What it should have paid.
    pub owed: u32,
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
    /// What is paid for each good, by [`Good::ALL`]. For wood that is less than for whole homes
    /// if some are not full.
    pub paid: [u32; Good::ALL.len()],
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
    /// How much of a good is sold, and what is paid for it.
    #[must_use]
    pub fn sold(&self, g: Good) -> (u32, u32) {
        let n = match g {
            Good::Wood => self.wood,
            Good::Crafts => self.crafts,
            _ => match (
                Good::FOOD.iter().position(|f| *f == g),
                Good::DRINKS.iter().position(|d| *d == g),
            ) {
                (Some(k), _) => self.eaten[k],
                (_, Some(k)) => self.drunk[k],
                _ => 0,
            },
        };
        (n, self.paid[g as usize])
    }

    /// How much of a good people would buy if there were enough.
    fn wanted(&self, g: Good) -> u32 {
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
    /// food, a drink, one of the other kind for those who want two, and a craft. Of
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
        let (people, drawing) = (self.population(), self.draws());
        let is_there = |g: &Good| u32::from(stock.get(*g) > 0);
        let but_grain = is_there(&Good::Fruit) + is_there(&Good::Meat);
        let kinds = but_grain + is_there(&Good::Grain);

        let most = Good::FOOD.map(|g| match (stock.get(g), g) {
            (0, _) => 0,
            (_, Good::Grain) => drawing,
            _ => people,
        });
        let there = [0, 1, 2].map(|k| most[k].min(stock.get(Good::FOOD[k])));
        let mut food: u32 = there.iter().sum();
        let food_prices = Good::FOOD.map(|g| self.price(g));
        let meal = blend(people, there, food_prices);
        let in_town = |s: &Shopper| s.kind.class.asks(Need::Food) > 1;
        let first = sell(&mut all, meal, &mut food, |s| s.each(!s.gathers));
        let second = sell(&mut all, meal, &mut food, |s| {
            s.each(!s.gathers && in_town(s) && kinds > 1)
        });
        let money = |all: &[Shopper]| all.iter().map(|s| s.purse).sum::<u32>();
        let before = money(&all);
        let (warm, wood, wood_wanted) =
            Self::sell_wood(&mut all, self.price(Good::Wood), stock.get(Good::Wood));
        let wood_paid = before - money(&all);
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
            s.each(s.kind.class.asks(Need::Crafts) > 0)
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
        let eaten = share_by_price(meals_sold, there, food_prices);
        let poured = share_by_price(one.all + other.all, pours, drink_prices);
        let mut paid = [0; Good::ALL.len()];
        paid[Good::Wood as usize] = wood_paid;
        paid[Good::Crafts as usize] = made.all * craft;
        for (g, n) in (Good::FOOD.iter()).zip(split(meals_sold * meal, eaten, food_prices)) {
            paid[*g as usize] = n;
        }
        let drinks_paid = (one.all + other.all) * drink;
        for (g, n) in (Good::DRINKS.iter()).zip(split(drinks_paid, poured, drink_prices)) {
            paid[*g as usize] = n;
        }
        Shopping {
            baskets: baskets.collect(),
            eaten,
            food_wanted: share_by_price(meals_wanted, most, food_prices),
            drunk: poured,
            drinks_wanted: share_by_price(one.wanted + other.wanted, most_drinks, drink_prices),
            wood,
            wood_wanted,
            paid,
            crafts: made.all,
            crafts_wanted: made.wanted,
            drinkers: one.all,
        }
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
        let (stock, people) = (self.stock(), self.population());
        let there = Good::FOOD.map(|g| stock.get(g).min(people));
        let meal = blend(people, there, Good::FOOD.map(|g| self.price(g)));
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
    pub(super) fn wants(&self, shopping: &Shopping) -> [u32; Good::ALL.len()] {
        let used = self.village.iter().next().map(|(_, v)| v.used);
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
            v.sales_tax = o.sales_tax;
        }
    }

    pub(super) fn set_treasury(&mut self, to: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.treasury = to;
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

    /// The share of what is sold that the treasury keeps.
    #[must_use]
    pub fn sales_tax(&self) -> Permille {
        let mut all = self.village.iter();
        all.next().map_or(Permille::ZERO, |(_, v)| v.sales_tax)
    }

    /// What each of those doing a job got yesterday out of what was sold.
    #[must_use]
    pub fn bonus(&self, job: Job) -> u32 {
        let mut all = self.village.iter();
        all.next().map_or(0, |(_, v)| v.bonuses[job as usize])
    }

    /// Notes what those doing a job have made today, in thousandths.
    pub(super) fn has_made(&mut self, job: Job, thousandths: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.made[job as usize] = thousandths;
        }
    }

    /// Notes that workshops or farms have used up some of a good today.
    pub(super) fn has_used(&mut self, good: Good, n: u32) {
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.used[good as usize] += n;
        }
    }

    /// How much of a good workshops and farms use in a day as things are.
    fn would_use(&self, good: Good) -> u32 {
        if good == Good::Tools {
            return Job::ALL.map(|j| self.wears_out(j).1).iter().sum();
        }
        let users = Job::ALL.into_iter().filter_map(|j| {
            let kind = j.workplace()?;
            let (_, n) = kind.uses().iter().find(|(g, _)| *g == good)?;
            Some(self.would_make(j, self.workers(j)) / 1000 * n / kind.lot())
        });
        users.sum()
    }

    /// What those who make a good get when `paid` is paid for `sold` of it and they have
    /// made `made` thousandths: nothing for what was in stock already.
    fn to_makers(&self, (sold, paid): (u32, u32), made: u32) -> u32 {
        let theirs = Permille::ONE.saturating_sub(self.sales_tax()).of(paid);
        let sold = u64::from(sold) * 1000;
        let share = u64::from(theirs) * u64::from(made).min(sold);
        let share = share.checked_div(sold).unwrap_or(0);
        u32::try_from(share).unwrap_or(theirs)
    }

    /// Shares out what was sold today among those who made it, by how much of it they did.
    /// Returns what they got.
    pub(super) fn share_sales(&mut self, shopping: &Shopping) -> u32 {
        // The treasury buys nothing for the workshops that it could not pay for.
        let bought: u32 = self.village.iter().next().map_or(0, |(_, v)| {
            Good::ALL
                .map(|g| v.used[g as usize] * self.price(g))
                .iter()
                .sum()
        });
        let can_buy = self.treasury() >= bought;
        let Some(v) = self.village.iter().next().map(|(_, v)| *v) else {
            return 0;
        };
        let mut bonuses = [0; Job::ALL.len()];
        for good in Good::ALL {
            let made = Self::makers(good).map(|j| (j, v.made[j as usize]));
            let made: Vec<(Job, u32)> = made.collect();
            let all: u32 = made.iter().map(|(_, n)| n).sum();
            let (mut sold, mut paid) = shopping.sold(good);
            if can_buy {
                sold += v.used[good as usize];
                paid += v.used[good as usize] * self.price(good);
            }
            let theirs = u64::from(self.to_makers((sold, paid), all));
            for (job, n) in made {
                let part = theirs * u64::from(n);
                let each = u64::from(all) * u64::from(self.workers(job));
                let each = part.checked_div(each).unwrap_or(0);
                bonuses[job as usize] = u32::try_from(each).unwrap_or(0);
            }
        }
        let mut shared = 0;
        for (_, g) in self.groups.iter_mut() {
            let got = g.kind.job.map_or(0, |j| bonuses[j as usize] * g.amount);
            g.purse += got;
            shared += got;
        }
        if let Some((_, v)) = self.village.iter_mut().next() {
            v.bonuses = bonuses;
            v.used = [0; Good::ALL.len()];
            v.books.unbought = if can_buy { 0 } else { bought };
        }
        shared
    }

    /// The jobs that make a good, but for those that only happen to.
    fn makers(good: Good) -> impl Iterator<Item = Job> {
        let makes = move |j: &Job| j.workplace().and_then(BuildingKind::makes) == Some(good);
        Job::ALL.into_iter().filter(makes)
    }

    /// What `n` people would make at a job in a day, in thousandths, as things are.
    fn would_make(&self, job: Job, n: u32) -> u32 {
        let Some((kind, places)) = job.workplace().and_then(|k| Some((k, k.places()?.1))) else {
            return 0;
        };
        let now = self.makes_thousandths(job);
        let each = now.checked_div(self.workers(job)).filter(|n| *n > 0);
        let all = each.unwrap_or(kind.output() * 1000 / places) * n;
        // What they work with may come in the same day.
        let mut stock = self.stock();
        for (good, _) in kind.uses() {
            let raw = Self::makers(*good);
            let raw = raw.filter(|j| j.workplace().is_some_and(|k| k.uses().is_empty()));
            stock.add(*good, raw.map(|j| self.makes(j)).sum());
        }
        let lots = self.lots(&stock, kind);
        all.min(lots.saturating_mul(kind.lot() * 1000))
    }

    /// What each could expect to get a day at a job if `n` did it: the salary, and their share
    /// of what is sold.
    #[must_use]
    pub fn would_earn(&self, job: Job, n: u32) -> u32 {
        self.would_earn_with(job, n, 0)
    }

    /// The same if `new` of them had no job before: they stop gathering, and buy what they need
    /// at the market like everybody else.
    pub(super) fn would_earn_with(&self, job: Job, n: u32, new: u32) -> u32 {
        let good = job.workplace().and_then(BuildingKind::makes);
        let Some(good) = good.filter(|_| n > 0) else {
            return self.salary(job);
        };
        let mine = self.would_make(job, n);
        let others = Self::makers(good).filter(|j| *j != job);
        let others: u32 = others.map(|j| self.would_make(j, self.workers(j))).sum();
        // What they make can be bought the same day.
        let mut stock = self.stock();
        stock.add(good, (mine + others) / 1000);
        let (sold, paid) = self.shop(&stock).sold(good);
        let kinds = Good::FOOD.iter().filter(|g| stock.get(**g) > 0).count();
        // Those who start tomorrow buy as well, in thousandths of a unit.
        let more = match good {
            Good::Wood => new * 1000 / Class::Peasant.share_a_home(),
            _ if Good::FOOD.contains(&good) => {
                new * 1000 / u32::try_from(kinds.max(1)).unwrap_or(1)
            }
            _ => 0,
        };
        let (used, price) = (self.would_use(good), self.price(good));
        let sold = (
            sold + used + more.div_ceil(1000),
            paid + used * price + more * price / 1000,
        );
        let theirs = u64::from(self.to_makers(sold, mine + others)) * u64::from(mine);
        let all = u64::from(mine + others) * u64::from(n);
        let bonus = theirs.checked_div(all).unwrap_or(0);
        self.salary(job) + u32::try_from(bonus).unwrap_or(0)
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
            // Those who built their own farm have theirs already.
            let most = self.places(job).unwrap_or(0);
            let to = (self.posts(job) + n).min(most).max(self.posts(job));
            self.set_posts(job, to);
        }
    }

    /// What the treasury owes a group in the evening. Those who gather their own do no work.
    fn owed(&self, g: &Group) -> u32 {
        let job = g.kind.job.filter(|_| !self.gathers(&g.kind));
        job.map_or(0, |j| self.salary(j).saturating_mul(g.amount))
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

/// People see what work there is. Some of those who earn less at their job than they expect quit,
/// and some of everybody if the treasury could not pay them, or who go hungry or cold. The others without a job take, one by
/// one, whatever would earn them the most of the posts the player pays for, and one a day leaves
/// a job for a better paid one.
pub fn hire(w: &mut Town, _: &mut Vec<Event>) {
    let (broke, living) = (w.is_broke(), w.living());
    for job in Job::ALL {
        let workers = w.workers(job);
        if workers == 0 {
            continue;
        }
        let earn = w.would_earn(job, workers);
        let suffering = w.suffering(job);
        let wronged = |k: &Kind| broke || earn < expects(k, living) || suffering.contains(k);
        let n = w.people(|k| k.job == Some(job) && wronged(k));
        w.move_some(Some(job), None, n.div_ceil(QUIT_ONE_IN), wronged, |k| {
            k.education
        });
    }
    if broke {
        return;
    }
    let is_open = |w: &Town, job: Job| w.posts(job) > w.workers(job) && w.is_worth_it(job);
    let next = |w: &Town, job: Job| w.would_earn(job, w.workers(job) + 1);
    let first = |w: &Town, job: Job| w.would_earn_with(job, w.workers(job) + 1, 1);
    let mut open: Vec<Job> = Job::ALL.into_iter().filter(|j| is_open(w, *j)).collect();
    while w.idle() > 0 {
        let best = open.iter().copied().max_by_key(|j| {
            // Of those that pay the same, the first.
            (first(w, *j), std::cmp::Reverse(*j))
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
        .map(|j| (next(w, j), j))
        .collect();
    better.sort_unstable_by(|a, b| b.cmp(a));
    let mut worse: Vec<(u32, Job)> = Job::ALL
        .into_iter()
        .filter(|j| w.workers(*j) > 0)
        .map(|j| (w.would_earn(j, w.workers(j)), j))
        .collect();
    worse.sort_unstable();
    for (earn, job) in better {
        let fit = |k: &Kind| job.is_open_to(k) && earn >= expects(k, living);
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
