//! Money. People spend what they have at the market. The treasury keeps a share of that, the sales tax, and the
//! rest goes to those who made what was sold, so the more of them there are for what people buy,
//! the less each gets, and the sooner they look for other work. What workshops and farms use up is sold as well: the
//! treasury buys it for them. It can pay a job a salary as well: it has to if
//! nothing that is sold comes of it, such as a priest's. What people do not spend is taxed. No money is made or lost but by people who come with some and leave with it.
//!
//! All sums are in hundredths of a coin ([`COIN`]).

use super::{
    BuildingKind, Class, Event, Good, Group, Job, Kind, Need, Stock, Town, met, share_out,
};
use crate::ecs::Permille;

/// One coin. Every sum of money is held in hundredths.
pub const COIN: u32 = 100;
/// What a good costs at the market, whichever it is: a meal of one kind, a drink, a craft, and
/// wood for one home for a day.
pub const PRICE: u32 = COIN;
/// What the treasury holds on the first day.
pub const FIRST_TREASURY: u32 = 500 * COIN;
/// What everybody has on them when they first come.
pub const POCKET: u32 = 20 * COIN;
/// How many posts a new quarry or mine opens. The player can open the rest.
const FIRST_DIGGERS: u32 = 3;
/// The most a job can pay.
pub const MOST_PAY: u32 = 50 * COIN;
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

/// The least that people of a kind will do a job for: more for townsfolk, and for each level of
/// education.
#[must_use]
pub const fn expects(k: &Kind) -> u32 {
    let class = match k.class {
        // What it costs to live, and no more: food and a share of a fire.
        Class::Peasant => 5 * COIN / 4,
        Class::Townsfolk => 9 * COIN / 4,
    };
    class + k.education.level() * COIN / 2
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
    /// What is paid for the wood: less than for whole homes if some are not full.
    pub wood_paid: u32,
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
            Good::Wood => return (self.wood, self.wood_paid),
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
        (n, n * PRICE)
    }
}

impl Town {
    /// What people would buy of `stock` in a day with the money they have. First each eats one
    /// thing to live on; then those whose class needs two kinds a second one; then they pay for
    /// their share of the fire at home. With what they have left they buy what they want: one more kind of
    /// food, a drink, one of the other kind for those who want two, and a craft. Of
    /// the kinds of food or drink there are, as much of each is had, as far as it goes. Those who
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
        let in_town = |s: &Shopper| s.kind.class.asks(Need::Food) > 1;
        let first = sell(&mut all, PRICE, &mut food, |s| s.each(!s.gathers));
        let second = sell(&mut all, PRICE, &mut food, |s| {
            s.each(!s.gathers && in_town(s) && kinds > 1)
        });
        let before: u32 = all.iter().map(|s| s.purse).sum();
        let (warm, wood, wood_wanted) = Self::sell_wood(&mut all, stock.get(Good::Wood));
        let wood_paid = before - all.iter().map(|s| s.purse).sum::<u32>();
        // One kind more than they have already, and nobody asks for more than there are.
        let more = sell(&mut all, PRICE, &mut food, |s| {
            let kinds = if s.gathers { but_grain + 1 } else { kinds };
            s.each(kinds > s.kind.class.asks(Need::Food))
        });
        let meals = [&first, &second, &more];

        let pours = Good::DRINKS.map(|g| stock.get(g).min(people));
        let mut drinks: u32 = pours.iter().sum();
        let both = pours.iter().all(|n| *n > 0);
        let one = sell(&mut all, PRICE, &mut drinks, |s| s.each(true));
        let two = |s: &Shopper| s.each(both && s.kind.class.asks(Need::Drinks) > 1);
        let other = sell(&mut all, PRICE, &mut drinks, two);
        let most_drinks = pours.map(|n| if n > 0 { people } else { 0 });

        let mut crafts = stock.get(Good::Crafts);
        let made = sell(&mut all, PRICE, &mut crafts, |s| {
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
        Shopping {
            baskets: baskets.collect(),
            eaten: share_out(meals.iter().map(|m| m.all).sum(), there),
            food_wanted: share_out(meals.iter().map(|m| m.wanted).sum(), most),
            drunk: share_out(one.all + other.all, pours),
            drinks_wanted: share_out(one.wanted + other.wanted, most_drinks),
            wood,
            wood_wanted,
            wood_paid,
            crafts: made.all,
            crafts_wanted: made.wanted,
            drinkers: one.all,
        }
    }

    /// Wood is sold by the fire, which as many share as share a home, each paying their part.
    /// Returns the share of each group that is warm, the wood it takes, and what would be bought.
    fn sell_wood(all: &mut [Shopper], stock: u32) -> (Vec<Permille>, u32, u32) {
        let (mut warm, mut left, mut wanted) = (vec![Permille::ZERO; all.len()], stock, 0);
        for class in Class::ALL.into_iter().rev() {
            let share = class.share_a_home();
            let price = PRICE / share;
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
        let bought: u32 = self
            .village
            .iter()
            .next()
            .map_or(0, |(_, v)| v.used.iter().sum());
        let can_buy = self.treasury() >= bought * PRICE;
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
                paid += v.used[good as usize] * PRICE;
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
            v.books.unbought = if can_buy { 0 } else { bought * PRICE };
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
        let more = match good {
            Good::Wood => new * PRICE / Class::Peasant.share_a_home(),
            _ if Good::FOOD.contains(&good) => {
                new * PRICE / u32::try_from(kinds.max(1)).unwrap_or(1)
            }
            _ => 0,
        };
        let used = self.would_use(good);
        let sold = (
            sold + used + more.div_ceil(PRICE),
            paid + used * PRICE + more,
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
/// and some of everybody if the treasury could not pay them. The others without a job take, one by
/// one, whatever would earn them the most of the posts the player pays for, and one a day leaves
/// a job for a better paid one.
pub fn hire(w: &mut Town, _: &mut Vec<Event>) {
    let broke = w.is_broke();
    for job in Job::ALL {
        let workers = w.workers(job);
        if workers == 0 {
            continue;
        }
        let earn = w.would_earn(job, workers);
        let wronged = |k: &Kind| broke || earn < expects(k);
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
        let fit = |k: &Kind| job.is_open_to(k) && earn >= expects(k);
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
