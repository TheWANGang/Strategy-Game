//! Merchants: people of nobody's village who buy goods where they are cheap and sell them where
//! they are dear. One comes with every village that is founded, and with a neighbour.
//!
//! A merchant stays in a village for a few days, buys what it can well do without, and takes it to
//! wherever that pays best for the days it takes. With nothing worth buying they go to where there
//! is something, or else just on to the next village. What a village asks for ([`super::requests`])
//! they load before anything else. They pay the player's treasury and are paid
//! by it. Of what they earn they keep only what they trade with, and spend the rest where they
//! are, so that trade between villages takes no money from the player for good.

use super::county::{County, FOUNDING_GOODS};
use super::market::{COIN, FAIR_DAYS};
use super::{Good, Stock, Town};

/// How many goods a merchant can carry.
pub const CARRIES: u32 = 120;
/// What a merchant comes with, and the most they keep.
pub const MERCHANTS_PURSE: u32 = 100 * COIN;
/// How many days they stay in a village.
pub const STAYS: u32 = 3;
/// A good has to be this much dearer elsewhere for them to take it there.
const WORTH_TAKING: u32 = COIN / 4;
/// The stone that a village keeps to build with.
const STONE_KEPT: u32 = 40;
/// The treasury buys nothing with the money for so many days of salaries.
const KEPT_FOR_PAY: u32 = 5;

/// Somebody who goes from village to village with goods of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Merchant {
    /// The numbers of the villages they last left and are going to, or are in if `left` is 0.
    pub from: usize,
    pub to: usize,
    /// Days the whole way takes, and days still to go.
    pub days: u32,
    pub left: u32,
    /// Days until they go on, once there.
    pub stays: u32,
    pub cargo: Stock,
    pub purse: u32,
}

impl Merchant {
    /// One who has just come to village `to` with people from village `from`.
    pub(super) const fn new(from: usize, to: usize, days: u32) -> Self {
        Self {
            from,
            to,
            days,
            left: 0,
            stays: STAYS,
            cargo: Stock::new(0, 0, 0),
            purse: MERCHANTS_PURSE,
        }
    }

    /// The village they are in, if they are not on the road.
    #[must_use]
    pub const fn is_in(&self) -> Option<usize> {
        if self.left == 0 { Some(self.to) } else { None }
    }

    /// How many goods they have with them.
    #[must_use]
    pub fn load(&self) -> u32 {
        Good::ALL.iter().map(|g| self.cargo.get(*g)).sum()
    }
}

/// What a merchant bought or sold in a village.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deal {
    pub village: usize,
    /// Whether the village sold it to them, and not they to the village.
    pub bought: bool,
    pub goods: Stock,
    pub coins: u32,
}

/// What a merchant could do next: where to go with what, and what that would earn.
struct Trip {
    to: usize,
    goods: Stock,
    earns: u32,
    days: u32,
}

impl Trip {
    /// What it earns a day, to compare it by.
    fn worth(&self) -> u64 {
        u64::from(self.earns) * 1000 / u64::from(self.days.max(1))
    }
}

impl Town {
    /// What there should be of each good: enough for [`FAIR_DAYS`] of what would be used if
    /// there were some of everything and none of it dearer than the rest: what is dear is what
    /// they should bring.
    pub(super) fn fair_stock(&self) -> [u32; Good::ALL.len()] {
        let mut stock = self.stock();
        for g in Good::ALL {
            stock.add(g, 1);
        }
        let mut alike = self.clone();
        alike.price_all_alike();
        let shopping = alike.shop(&stock);
        Good::ALL.map(|g| (shopping.wanted(g) + self.works_up(g)).saturating_mul(FAIR_DAYS))
    }

    /// What a merchant can buy of each good: what is left over when enough is put by for people
    /// to live on, to build with and to found a village.
    pub(super) fn to_spare(&self) -> [u32; Good::ALL.len()] {
        let fair = self.fair_stock();
        Good::ALL.map(|g| {
            let founding = FOUNDING_GOODS.iter().find(|f| f.0 == g).map_or(0, |f| f.1);
            let building = if g == Good::Stone { STONE_KEPT } else { 0 };
            let keeps = fair[g as usize].max(founding).max(building);
            self.stock().get(g).saturating_sub(keeps)
        })
    }
}

impl County {
    /// A day of all merchants, in the evening. Returns what they bought and sold.
    pub(super) fn trade(&mut self) -> Vec<Deal> {
        let mut deals = Vec::new();
        for k in 0..self.merchants.len() {
            let mut m = self.merchants[k];
            if m.left > 0 {
                m.left -= 1;
                if m.left == 0 {
                    m.stays = STAYS;
                    deals.extend(self.sell(&mut m));
                }
            } else if m.stays > 1 {
                m.stays -= 1;
            } else {
                deals.extend(self.go_on(&mut m));
            }
            self.merchants[k] = m;
        }
        deals
    }

    /// The village a merchant has come to buys all they have, as far as the treasury can pay.
    fn sell(&mut self, m: &mut Merchant) -> Option<Deal> {
        let payers = self.share_with(m.to).into_iter();
        let owed: u32 = payers.map(|k| self.towns[k].books().owed).sum();
        let mut deal = Deal {
            village: m.to,
            bought: false,
            goods: Stock::default(),
            coins: 0,
        };
        let town = self.towns.get(m.to)?;
        let mut left = town.treasury().saturating_sub(owed * KEPT_FOR_PAY);
        for g in Good::ALL {
            let asked = self.request(m.to, g).map_or((0, 1), |r| (r.amount, r.pays));
            for (most, price) in [asked, (u32::MAX, self.towns[m.to].price(g))] {
                let n = m.cargo.get(g).min(most).min(left / price);
                if n > 0 && m.cargo.take(g, n) {
                    self.towns[m.to].add_stock(g, n);
                    self.has_come(m.to, g, n);
                    deal.goods.add(g, n);
                    deal.coins += n * price;
                    left -= n * price;
                }
            }
        }
        m.purse += deal.coins;
        let spends = m.purse.saturating_sub(MERCHANTS_PURSE);
        m.purse -= spends;
        self.towns[m.to].trades_with_merchant(spends, deal.coins);
        self.share_treasury(m.to);
        (deal.coins > 0).then_some(deal)
    }

    /// A merchant buys what is worth taking elsewhere, and leaves.
    fn go_on(&mut self, m: &mut Merchant) -> Option<Deal> {
        let at = m.to;
        let trip = self.next_trip(m)?;
        let mut deal = Deal {
            village: at,
            bought: true,
            goods: Stock::default(),
            coins: 0,
        };
        let town = self.towns.get_mut(at)?;
        for g in Good::ALL {
            let n = trip.goods.get(g);
            if n > 0 && town.take_stock(g, n) {
                m.cargo.add(g, n);
                deal.goods.add(g, n);
                deal.coins += n * town.price(g);
            }
        }
        m.purse = m.purse.saturating_sub(deal.coins);
        town.trades_with_merchant(deal.coins, 0);
        self.share_treasury(at);
        (m.from, m.to) = (at, trip.to);
        (m.days, m.left) = (trip.days, trip.days);
        (deal.coins > 0).then_some(deal)
    }

    /// Where it pays best for a merchant to go.
    fn next_trip(&self, m: &Merchant) -> Option<Trip> {
        let (at, all) = (m.to, 0..self.towns.len());
        let spare: Vec<_> = all.clone().map(|k| self.to_spare(k)).collect();
        let room: Vec<_> = all.clone().map(|k| self.room(k)).collect();
        let best = |from: usize| {
            let to = all.clone().filter(move |to| *to != from);
            let trips = to.filter_map(|to| self.trip([from, to], m, &spare[from], &room[to]));
            // Of those that are as good, the first.
            trips.max_by_key(|t| (t.worth(), std::cmp::Reverse(t.to)))
        };
        if let Some(trip) = best(at).filter(|t| t.earns > 0) {
            return Some(trip);
        }
        // Nothing here: to where there is something, counting the whole way.
        let elsewhere = all.clone().filter(|k| *k != at).filter_map(|k| {
            let (days, mut next) = (self.days(at, k)?, best(k)?);
            next.days += days + STAYS;
            Some((next.worth(), std::cmp::Reverse(k), days)).filter(|n| n.0 > 0)
        });
        let next = (at + 1) % self.towns.len();
        let (to, days) = match elsewhere.max() {
            Some((_, k, days)) => (k.0, days),
            None => (next, self.days(at, next).filter(|_| next != at)?),
        };
        Some(Trip {
            to,
            goods: Stock::default(),
            earns: 0,
            days,
        })
    }

    /// What a merchant would take from one village to another: what is asked for there first, then
    /// the most profitable.
    fn trip(
        &self,
        [from, to]: [usize; 2],
        m: &Merchant,
        spare: &[u32; Good::ALL.len()],
        room: &[u32; Good::ALL.len()],
    ) -> Option<Trip> {
        let (here, there) = (&self.towns[from], &self.towns[to]);
        // Each good with how much of it, what each earns, and whether it was asked for.
        let mut lots = Vec::new();
        for g in Good::ALL {
            let (spare, price) = (spare[g as usize], here.price(g));
            let asked = self.still_asked(to, g).min(spare);
            let pays = self.request(to, g).map_or(0, |r| r.pays);
            lots.push((g, asked, pays.saturating_sub(price), true));
            let more = room[g as usize].min(spare).saturating_sub(asked);
            lots.push((g, more, there.price(g).saturating_sub(price), false));
        }
        lots.retain(|(_, n, gain, _)| *n > 0 && *gain >= WORTH_TAKING);
        lots.sort_by_key(|(_, _, gain, asked)| std::cmp::Reverse((*asked, *gain)));
        let (mut carries, mut purse) = (CARRIES.saturating_sub(m.load()), m.purse);
        let mut trip = Trip {
            to,
            goods: Stock::default(),
            earns: 0,
            days: self.days(from, to)?,
        };
        for (g, most, gain, _) in lots {
            let n = most.min(carries).min(purse / here.price(g));
            carries -= n;
            purse -= n * here.price(g);
            trip.goods.add(g, n);
            trip.earns += n * gain;
        }
        Some(trip)
    }

    /// How much more of each good a village has use for, with what is on its way there.
    fn room(&self, to: usize) -> [u32; Good::ALL.len()] {
        let fair = self.towns[to].fair_stock();
        Good::ALL.map(|g| {
            fair[g as usize].saturating_sub(self.towns[to].stock().get(g) + self.on_its_way(to, g))
        })
    }

    /// All villages that share its treasury know what one has just put into it or taken out.
    pub(super) fn share_treasury(&mut self, from: usize) {
        let now = self.towns[from].treasury();
        for k in self.share_with(from) {
            self.towns[k].set_treasury(now);
        }
    }
}
