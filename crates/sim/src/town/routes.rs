//! Standing routes: a town is to be kept stocked with so many days' worth of a good, from another
//! ([`Route`]). Every morning what is lacking there leaves, as far as the sender can do without it
//! and the roads have room. Nothing is piled up to wait: what cannot go today is still in the
//! sender's stock tomorrow.
//!
//! The player sets them up, and so do keepers with the page of the merchants
//! ([`super::keeper`]). What the player decreed to be in store is what the keepers' routes keep
//! there ([`super::decrees`]).

use serde::{Deserialize, Serialize};

use super::balance::decrees::TO_SPARE_DAYS;
pub use super::balance::routes::*;
use super::county::County;
use super::market::FAIR_DAYS;
use super::merchants::STONE_KEPT;
use super::transport::Load;
use super::{BEDS, Good, Town};
use crate::ecs::{Fnv, StateHash};

/// How a route is getting on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Going {
    /// There is enough, with what is on its way.
    Stocked,
    /// All that is lacking and can be spared is leaving.
    Filling,
    /// The sender needs what it has.
    NoneToSpare,
    /// More would go if the roads carried it.
    RoadFull,
    /// The sender has no finished trading post.
    NoPost,
    NoWay,
    /// Nobody there has any use for it.
    NoUse,
    /// One of the towns left the player. It rests until the player starts it again.
    Stopped,
}

/// Keeps a town stocked from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    /// The numbers of the villages in the [`County`].
    pub from: usize,
    pub to: usize,
    pub good: Good,
    /// For how many days there should be enough.
    pub days: u32,
    /// Whether a keeper set it up, and ends it when the town can do without.
    pub by_keeper: bool,
    /// So many leave every day instead, whatever there is at either end ([`County::send_daily`]).
    #[serde(default)]
    pub a_day: Option<u32>,
    pub going: Going,
}

/// Why there can be no such route. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteError {
    /// Both have to be the player's, and not the same.
    NotTheirs,
    NoTradingPost,
    NoWay,
    /// Not from [`LEAST_DAYS`] to [`MOST_DAYS`].
    Days,
}

impl StateHash for Route {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.from as u64);
        h.write_u64(self.to as u64);
        h.write_u8(self.good as u8);
        h.write_u32(self.days);
        self.by_keeper.hash_into(h);
        h.write_u32(self.a_day.map_or(0, |n| n.saturating_add(1)));
        h.write_u8(self.going as u8);
    }
}

impl Town {
    /// How much of a good is used up here in [`FAIR_DAYS`] as things are, if there is enough of
    /// it and it is not dear. Food and firewood count for as many as live here, whether or not
    /// they could pay for it.
    pub(super) fn uses(&self, good: Good) -> u32 {
        let people = self.population();
        let to_live = match good {
            Good::Wood => self.wood_ahead(people.div_ceil(BEDS), FAIR_DAYS),
            _ if Good::FOOD.contains(&good) => {
                let others = Good::FOOD.iter().filter(|g| **g != good);
                let others: u32 = others.map(|g| self.stock().get(*g)).sum();
                (people * FAIR_DAYS).saturating_sub(others)
            }
            _ => 0,
        };
        let mut enough = self.clone();
        enough.price_all_alike();
        enough.add_stock(good, people * PLENTY_EACH);
        let used = enough.flow_ahead(good, FAIR_DAYS).1;
        let used = used.saturating_sub(enough.spoils(good) / 1000);
        (used * FAIR_DAYS).max(to_live)
    }
}

impl County {
    /// The standing routes, in the order in which they are seen to.
    #[must_use]
    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    /// How much there should be in a town for a route to be content: enough for its days, and for
    /// as long as more takes to get there.
    #[must_use]
    pub fn should_have(&self, r: &Route) -> u32 {
        let under_way = self.days(r.from, r.to).unwrap_or(0);
        let days = u64::from(r.days + under_way);
        let used = u64::from(self.towns[r.to].uses(r.good)) * days;
        let lived = self.towns[r.to].population() > 0;
        let least = match r.good {
            Good::Wood | Good::Stone if lived => STONE_KEPT,
            _ => 0,
        };
        let used = u32::try_from(used.div_ceil(u64::from(FAIR_DAYS))).unwrap_or(u32::MAX);
        used.max(least)
    }

    /// What a town can send away of a good on a route: not what its own people need, what was
    /// decreed to be in store, what its settlers will take, or what other routes bring here.
    #[must_use]
    pub fn can_do_without(&self, town: usize, good: Good) -> u32 {
        let t = &self.towns[town];
        let building = match good {
            Good::Wood | Good::Stone => STONE_KEPT,
            _ => 0,
        };
        let here = self.routes.iter();
        let here = here.filter(|r| r.to == town && r.good == good && r.going != Going::Stopped);
        let brought = here.map(|r| self.should_have(r)).max().unwrap_or(0);
        let uses = t.uses(good);
        let decreed = t.decrees().iter().filter(|d| d.stores().contains(&good));
        // With some to spare, as keepers see to it, or a bad day here breaks the decree.
        let decreed = decreed.map(|d| d.days() + TO_SPARE_DAYS).max().unwrap_or(0);
        let own = uses.max(uses.saturating_mul(decreed) / FAIR_DAYS);
        let keeps = (own + t.kept_for_settlers(good)).max(building).max(brought);
        t.stock().get(good).saturating_sub(keeps)
    }

    /// The player sets up a route, or changes the one there is. It starts tomorrow.
    ///
    /// # Errors
    /// Returns why there can be none; the state is then unchanged.
    pub fn set_route(
        &mut self,
        from: usize,
        to: usize,
        good: Good,
        days: u32,
    ) -> Result<(), RouteError> {
        self.keep_stocked(from, to, good, days, false)
    }

    /// The player has a town send another so much of a good every day, out of all it has. None at
    /// all is also something to decide: then no keeper sends any there from here.
    ///
    /// # Errors
    /// Returns why there can be no such route; the state is then unchanged.
    pub fn send_daily(
        &mut self,
        from: usize,
        to: usize,
        good: Good,
        a_day: u32,
    ) -> Result<(), RouteError> {
        self.keep_stocked(from, to, good, USUAL_DAYS, false)?;
        let same = |r: &Route| (r.from, r.to, r.good) == (from, to, good);
        if let Some(k) = self.routes.iter().position(same) {
            self.routes[k].a_day = Some(a_day);
            self.routes[k].going = self.today_on(&self.routes[k]).0;
        }
        Ok(())
    }

    pub(super) fn keep_stocked(
        &mut self,
        from: usize,
        to: usize,
        good: Good,
        days: u32,
        by_keeper: bool,
    ) -> Result<(), RouteError> {
        if from == to || !self.is_players(from) || !self.is_players(to) {
            return Err(RouteError::NotTheirs);
        }
        if !(LEAST_DAYS..=MOST_DAYS).contains(&days) {
            return Err(RouteError::Days);
        }
        if !self.trades(from) {
            return Err(RouteError::NoTradingPost);
        }
        if self.away(from, to).is_none() {
            return Err(RouteError::NoWay);
        }
        let mut new = Route {
            from,
            to,
            good,
            days,
            by_keeper,
            a_day: None,
            going: Going::Filling,
        };
        new.going = self.today_on(&new).0;
        let same = |r: &&mut Route| (r.from, r.to, r.good) == (from, to, good);
        match self.routes.iter_mut().find(same) {
            Some(r) => *r = new,
            None => self.routes.push(new),
        }
        Ok(())
    }

    /// The player ends a route. A keeper who set it up lets that good be for a while. Whether
    /// there was such a route.
    pub fn end_route(&mut self, route: usize) -> bool {
        if route >= self.routes.len() {
            return false;
        }
        let r = self.routes.remove(route);
        if r.by_keeper {
            self.towns[r.from].lets_be_sent(r.good);
        }
        true
    }

    /// The town that is best placed to keep another stocked: of those that trade and can do
    /// without some, the one with the most to spare for each day that it takes.
    #[must_use]
    pub fn best_sender(&self, to: usize, good: Good) -> Option<usize> {
        let others = (0..self.towns.len()).filter(|k| *k != to && self.is_players(*k));
        let can = others.filter(|k| self.trades(*k)).filter_map(|k| {
            let days = self.days(k, to)?;
            Some((k, self.can_do_without(k, good) / days))
        });
        can.max_by_key(|(k, much)| (*much, std::cmp::Reverse(*k)))
            .map(|(k, _)| k)
    }

    /// How a route is getting on, and how much leaves on it now.
    fn today_on(&self, r: &Route) -> (Going, u32) {
        if r.going == Going::Stopped || !self.is_players(r.from) || !self.is_players(r.to) {
            return (Going::Stopped, 0);
        }
        if !self.trades(r.from) {
            return (Going::NoPost, 0);
        }
        let Some(room) = self.room_today(r.from, r.to) else {
            return (Going::NoWay, 0);
        };
        if let Some(asked) = r.a_day {
            let goes = asked.min(self.towns[r.from].stock().get(r.good));
            return match asked {
                0 => (Going::Stocked, 0),
                _ if goes > room => (Going::RoadFull, room),
                _ if goes < asked => (Going::NoneToSpare, goes),
                _ => (Going::Filling, goes),
            };
        }
        let should = self.should_have(r);
        if should == 0 {
            return (Going::NoUse, 0);
        }
        let there = self.towns[r.to].stock().get(r.good) + self.on_its_way(r.to, r.good);
        let lacks = should.saturating_sub(there);
        // Not a handful every day.
        let least = LEAST_SENT.min(should.div_ceil(3));
        if lacks < least {
            return (Going::Stocked, 0);
        }
        let spare = self.can_do_without(r.from, r.good);
        let goes = lacks.min(spare);
        if goes < least {
            return (Going::NoneToSpare, 0);
        }
        if goes > room {
            return (Going::RoadFull, room);
        }
        (Going::Filling, goes)
    }

    /// A morning on all routes. Those with a set amount go first.
    pub(super) fn run_routes(&mut self) {
        let mut turns: Vec<usize> = (0..self.routes.len()).collect();
        turns.sort_by_key(|k| self.routes[*k].a_day.is_none());
        for k in turns {
            if self.routes[k].by_keeper {
                self.routes[k].days = self.days_kept(&self.routes[k]);
            }
            let r = self.routes[k];
            let (going, amount) = self.today_on(&r);
            self.routes[k].going = going;
            if going == Going::RoadFull {
                self.call_boats(r.from, r.to);
            }
            if amount > 0 && self.towns[r.from].take_stock(r.good, amount) {
                self.dispatch(Load {
                    from: r.from,
                    to: r.to,
                    good: r.good,
                    amount,
                    pays: 0,
                    for_works: false,
                });
            }
        }
        let done = |c: &Self, r: &Route| {
            let (made, used) = c.towns[r.to].flow(r.good);
            r.by_keeper && r.going == Going::Stocked && made > used
        };
        let ended: Vec<bool> = self.routes.iter().map(|r| done(self, r)).collect();
        let mut ended = ended.into_iter();
        self.routes.retain(|_| !ended.next().unwrap_or(false));
    }

    /// For how many days a keeper's route keeps enough: what is decreed, if that is more.
    fn days_kept(&self, r: &Route) -> u32 {
        let who = self.towns[r.from].runs_it();
        let decreed = who.and_then(|w| self.towns[r.to].decreed_days(&[r.good], w));
        decreed.unwrap_or(0).clamp(USUAL_DAYS, MOST_DAYS)
    }

    /// A town has left: what was sent to it and from it stops, until the player says otherwise.
    pub(super) fn stop_routes(&mut self, town: usize) {
        for r in &mut self.routes {
            if r.from == town || r.to == town {
                r.going = Going::Stopped;
            }
        }
    }
}

#[cfg(test)]
mod tests;
