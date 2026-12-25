//! Requests: a village asks for goods, those it has none of too, and has them brought. For what
//! was asked for it pays a little more than the goods cost, so that it is worth anybody's while.
//!
//! The player asks for any of their villages ([`County::ask`]), and merchants bring it
//! ([`super::merchants`]). A neighbour asks by itself, once in a while, for what it is short of.
//! Merchants bring that as well, or the player sends it ([`County::send`]) and is paid once it
//! arrives. A keeper asks too, for what their town cannot make or is short of, as long as it is
//! needed ([`super::keeper`]).

use super::county::County;
use super::hall::{Duty, Hall, Matter};
use super::market::COIN;
use super::{BuildingKind, Good, Stage, Town};

/// The most of one good that a village can ask for at a time.
pub const MOST_ASKED: u32 = 500;
/// What a village pays for each on top of what the good costs, here or where it comes from.
pub const EXTRA: u32 = COIN / 2;
/// A neighbour thinks about what to ask for once in so many days, the first time after
/// [`FIRST_ASKS`].
const ASKS_EVERY: u64 = 30;
const FIRST_ASKS: u64 = 10;
/// The least and the most of a good that a neighbour asks for, and for how many goods at once.
const NEIGHBOUR_ASKS: (u32, u32) = (10, 60);
const GOODS_AT_ONCE: usize = 2;
/// It is short of a good with less than one part in so many of what there should be.
const SHORT: u32 = 3;
/// It offers no more than one part in so many of its treasury for a good.
const OFFERS: u32 = 8;

/// What a village asks for. There is at most one for each good in each village.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub village: usize,
    pub good: Good,
    /// How much has still to arrive.
    pub amount: u32,
    /// What it pays for each, as of today.
    pub pays: u32,
    /// Whether a keeper asks, and not the player.
    pub by_keeper: bool,
}

impl Town {
    /// What a neighbour would ask for: how much of which goods, the shortest first, of those that a
    /// player at `stage` could make.
    fn is_short_of(&self, stage: Stage) -> Vec<(Good, u32)> {
        let fair = self.fair_stock();
        let (least, most) = NEIGHBOUR_ASKS;
        let can_be_made = |g: &Good| {
            let mut all = BuildingKind::ALL.into_iter();
            all.any(|k| k.makes() == Some(*g) && k.stage() <= stage)
        };
        let mut short: Vec<_> = Good::ALL
            .into_iter()
            .filter(can_be_made)
            .map(|g| (g, self.stock().get(g), fair[g as usize]))
            .filter(|(_, has, fair)| has.saturating_mul(SHORT) < *fair && fair - has >= least)
            .collect();
        short.sort_by_key(|(_, has, fair)| (has * 1000 / fair, std::cmp::Reverse(*fair)));
        let asks = |(g, has, fair): (Good, u32, u32)| (g, (fair - has).min(most) / least * least);
        short.into_iter().map(asks).collect()
    }
}

impl County {
    /// All that is asked for, the longest ago first.
    #[must_use]
    pub fn requests(&self) -> &[Request] {
        &self.requests
    }

    /// What a village asks for of a good, if it does.
    #[must_use]
    pub fn request(&self, village: usize, good: Good) -> Option<&Request> {
        let mut all = self.requests.iter();
        all.find(|r| (r.village, r.good) == (village, good))
    }

    /// Has one of the player's villages ask for `amount` of a good, in place of what it asked for
    /// before, up to [`MOST_ASKED`]. With 0 it asks for none. No time passes. False, and nothing
    /// changed, if the village is not the player's. A keeper then leaves that good to the player.
    pub fn ask(&mut self, village: usize, good: Good, amount: u32) -> bool {
        let is_players = self.is_players(village);
        if is_players {
            self.set_request(village, good, amount.min(MOST_ASKED), false);
            self.towns[village].keeper_lets_be(Matter::Asking(good));
        }
        is_players
    }

    pub(super) fn set_request(&mut self, village: usize, good: Good, amount: u32, by_keeper: bool) {
        let same = |r: &Request| (r.village, r.good) == (village, good);
        if amount == 0 {
            self.requests.retain(|r| !same(r));
        } else if let Some(r) = self.requests.iter_mut().find(|r| same(r)) {
            (r.amount, r.by_keeper) = (amount, by_keeper);
        } else {
            let pays = self.would_pay(village, good);
            self.requests.push(Request {
                village,
                good,
                amount,
                pays,
                by_keeper,
            });
        }
    }

    /// What a village pays for each of a good it asks for: [`EXTRA`] more than it costs there, or
    /// in the cheapest of the villages that have some to spare if that is more.
    #[must_use]
    pub fn would_pay(&self, village: usize, good: Good) -> u32 {
        let all = self.towns.iter().enumerate();
        let sells = all.filter(|(k, _)| *k != village && self.to_spare(*k)[good as usize] > 0);
        let there = sells.map(|(_, t)| t.price(good)).min().unwrap_or(0);
        self.towns[village].price(good).max(there) + EXTRA
    }

    /// What merchants can buy of each good in a village: nothing that it asks for itself.
    #[must_use]
    pub fn to_spare(&self, village: usize) -> [u32; Good::ALL.len()] {
        let mut spare = self.towns[village].to_spare();
        for r in self.requests.iter().filter(|r| r.village == village) {
            spare[r.good as usize] = 0;
        }
        spare
    }

    /// How much of a good is on its way to a village, sent or with merchants.
    #[must_use]
    pub fn on_its_way(&self, to: usize, good: Good) -> u32 {
        let sent = self.shipments().iter();
        let sent = sent.filter(|s| s.to == to && s.good == good);
        let merchants = self.merchants.iter().filter(|m| m.to == to);
        let brought: u32 = merchants.map(|m| m.cargo.get(good)).sum();
        sent.map(|s| s.amount).sum::<u32>() + brought
    }

    /// How much of what a village asks for nobody is bringing yet.
    #[must_use]
    pub fn still_asked(&self, village: usize, good: Good) -> u32 {
        let asked = self.request(village, good).map_or(0, |r| r.amount);
        asked.saturating_sub(self.on_its_way(village, good))
    }

    /// Some of a good has reached a village: it asks for so much less.
    pub(super) fn has_come(&mut self, village: usize, good: Good, amount: u32) {
        if let Some(r) = self.request(village, good) {
            let (left, by_keeper) = (r.amount.saturating_sub(amount), r.by_keeper);
            self.set_request(village, good, left, by_keeper);
        }
    }

    /// What everybody pays today, and what neighbours ask for if it is time. Returns what they ask
    /// for that they did not before.
    pub(super) fn review_requests(&mut self) -> Vec<Request> {
        let mut new = Vec::new();
        let stage = self.towns.first().map_or(Stage::default(), Town::stage);
        for k in 0..self.towns.len() {
            let is_time = self.towns[k].tick % ASKS_EVERY == FIRST_ASKS;
            if self.is_players(k) || !is_time {
                continue;
            }
            let before = std::mem::take(&mut self.requests);
            let (theirs, others) = before.into_iter().partition(|r| r.village == k);
            self.requests = others;
            let theirs: Vec<Request> = theirs;
            let most = self.towns[k].treasury() / OFFERS;
            let short = self.towns[k].is_short_of(stage).into_iter();
            for (good, n) in short.take(GOODS_AT_ONCE) {
                let can_pay = most / self.would_pay(k, good);
                self.set_request(k, good, n.min(can_pay), false);
                if !theirs.iter().any(|r| r.good == good) {
                    new.extend(self.request(k, good).copied());
                }
            }
        }
        self.keepers_need_no_more();
        for k in 0..self.requests.len() {
            let r = self.requests[k];
            self.requests[k].pays = self.would_pay(r.village, r.good);
        }
        new
    }

    /// What keepers asked for is forgotten once there is enough, or when the page is not theirs.
    fn keepers_need_no_more(&mut self) {
        let mut all = std::mem::take(&mut self.requests);
        all.retain(|r| {
            let t = &self.towns[r.village];
            let theirs = t.hall().is_some_and(|h: &Hall| h.keeps(Duty::Merchants));
            !r.by_keeper || theirs && t.stock().get(r.good) < t.should_have(r.good)
        });
        self.requests = all;
    }
}

#[cfg(test)]
mod tests;
