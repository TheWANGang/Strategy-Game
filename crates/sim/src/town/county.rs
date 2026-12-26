//! Several villages, each a [`Town`] of its own in its own parcel. The player's share no people and
//! no stock, only the player's treasury. A neighbour ([`County::add_neighbour`]) runs itself, with
//! a treasury of its own. What they can do for each other is send
//! goods along the road.
//!
//! A village with a finished trading post can send what it has to any other. The goods leave its
//! stock at once and reach the other's when they have come the whole way; until then nobody has
//! them. It takes no people and costs nothing, for now. To a neighbour it can send only what that
//! asks for ([`super::requests`]), and is paid for it.
//!
//! The player starts with one village. Any village with enough grain, wood and idle people can
//! found another, joined to it by a road ([`County::found`]). A merchant comes along, who then
//! trades between all of them ([`super::merchants`]). A road can be made better ([`super::roads`]).

use serde::{Deserialize, Serialize};

pub use super::balance::county::*;
use super::charter::Charter;
use super::council::{Council, Heard};
use super::crown::Crown;
use super::decrees::{Decree, Standing};
use super::lanes::Aboard;
use super::laws::Laws;
use super::loyalty::{Change, Tie};
use super::merchants::{Deal, Merchant};
use super::refugees::{Refuge, Trek};
use super::region::{Regions, Stir};
use super::requests::Request;
use super::roads::{Road, RoadKind};
use super::routes::Route;
use super::scouts::{Known, ScoutNews, Scouts};
use super::transport::Load;
use super::voyage::Voyage;
use super::wishes::Courtier;
use super::works::{Works, Wrought};
use super::{BuildingKind, FIRST_PEOPLE, Good, Plot, Resources, Stock, Town};
use crate::ecs::{Fnv, StateHash};

/// Goods on their way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shipment {
    /// The numbers of the villages in [`County::towns`].
    pub from: usize,
    pub to: usize,
    pub good: Good,
    pub amount: u32,
    /// Days the whole way takes, and days still to go.
    pub days: u32,
    pub left: u32,
    /// What a neighbour has put by for all of it, which the player gets when it arrives.
    pub pays: u32,
    /// The roads and lanes it takes, by their numbers in [`County::roads`].
    #[serde(default)]
    pub way: Vec<usize>,
    /// The boats that take it over those lanes.
    #[serde(default)]
    pub(super) aboard: Vec<Aboard>,
    /// It is for a great work and not for the village ([`super::works`]).
    #[serde(default)]
    pub for_works: bool,
}

/// Why goods were not sent. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// There is no such village, or it is the same one, or the goods are a neighbour's.
    NowhereToSend,
    /// Only a village with a finished trading post trades.
    NoTradingPost,
    /// There is less than that, or it was nothing at all.
    NotEnough { has: u32 },
    /// The neighbour asks for no more than this that is not on its way already.
    NotAskedFor { left: u32 },
    /// The neighbour has too little money.
    CannotPay,
}

/// Why no village can be founded from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoundError {
    UnknownVillage,
    /// It is a neighbour's.
    NotYours,
    /// Other players play along, and would not know of it.
    Shared,
    /// So many have to live there for settlers to be sent.
    TooFewPeople {
        needs: u32,
    },
    /// It takes this many people without a job.
    TooFewIdle {
        needs: u32,
    },
    /// Nobody would be left behind.
    NobodyLeft,
    /// Nobody sails from a village without a finished dock.
    NoDock,
    NotEnough {
        good: Good,
        needs: u32,
    },
}

/// What happened in a day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News {
    /// In each village, by its number.
    pub events: Vec<(usize, super::Event)>,
    pub delivered: Vec<Shipment>,
    pub deals: Vec<Deal>,
    /// What neighbours ask for from now on.
    pub asked: Vec<Request>,
    /// The decrees that are done with.
    pub done: Vec<Decree>,
    /// The towns that have changed their minds about the player.
    pub changed: Vec<(usize, Change)>,
    /// In the council.
    pub heard: Vec<Heard>,
    /// The ends of the roads that carts can use from now on, and of the lanes with a new boat.
    pub roads: Vec<(RoadKind, [usize; 2])>,
    /// In the regions of a kingdom.
    pub stirs: Vec<Stir>,
    /// Of the great works.
    pub works: Vec<Wrought>,
    /// Of the scouts.
    pub scouts: Vec<ScoutNews>,
    /// Of those who have left their homes.
    pub refugees: Vec<Trek>,
}

/// The villages and what is on the roads between them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct County {
    pub towns: Vec<Town>,
    /// The longest sent first.
    pub(super) shipments: Vec<Shipment>,
    /// What waits for room on the road, the longest first.
    #[serde(default)]
    pub(super) waiting: Vec<Load>,
    #[serde(default)]
    pub(super) routes: Vec<Route>,
    /// One to each village but the first, so there is just one way from any to any other.
    pub(super) roads: Vec<Road>,
    pub(super) merchants: Vec<Merchant>,
    /// The longest ago first.
    pub(super) requests: Vec<Request>,
    /// The numbers of the villages that are not the player's.
    pub(super) neighbours: Vec<usize>,
    /// Those of them that are another player's (friends.rs).
    #[serde(default)]
    pub(super) friends: Vec<usize>,
    /// Each town that was given to a governor, and the town the governor is mayor of.
    pub(super) given: Vec<(usize, usize)>,
    pub(super) decrees: Vec<Standing>,
    pub(super) ties: Vec<Tie>,
    pub(super) turn_days: u32,
    pub(super) seat: usize,
    pub(super) crown: Option<Crown>,
    pub(super) council: Council,
    pub(super) charter: Charter,
    pub(super) regions: Regions,
    #[serde(default)]
    pub(super) works: Works,
    #[serde(default)]
    pub(super) courtiers: Vec<Courtier>,
    #[serde(default)]
    pub(super) laws: Laws,
    /// What has been seen of the land, if it is not known from the start.
    #[serde(default)]
    pub(super) known: Option<Known>,
    #[serde(default)]
    pub(super) scouts: Vec<Scouts>,
    #[serde(default)]
    pub(super) voyages: Vec<Voyage>,
    #[serde(default)]
    pub(super) refuge: Refuge,
}

impl County {
    /// A county with one village.
    #[must_use]
    pub fn new(first: Town) -> Self {
        Self {
            towns: vec![first],
            shipments: Vec::new(),
            waiting: Vec::new(),
            routes: Vec::new(),
            roads: Vec::new(),
            merchants: Vec::new(),
            requests: Vec::new(),
            neighbours: Vec::new(),
            friends: Vec::new(),
            given: Vec::new(),
            decrees: Vec::new(),
            ties: Vec::new(),
            turn_days: 0,
            seat: 0,
            crown: None,
            council: Council::default(),
            charter: Charter::default(),
            regions: Regions::default(),
            works: Works::default(),
            courtiers: Vec::new(),
            laws: Laws::default(),
            known: None,
            scouts: Vec::new(),
            voyages: Vec::new(),
            refuge: Refuge::default(),
        }
    }

    /// Adds a village that is not the player's, at the end of a road of `road_m` metres from the
    /// first. Its merchant is in the first village already. Returns its number.
    pub fn add_neighbour(&mut self, town: Town, road_m: u32) -> usize {
        self.towns.push(town);
        let new = self.towns.len() - 1;
        self.neighbours.push(new);
        self.join(0, new, road_m);
        let days = self.days(new, 0).unwrap_or(1);
        self.merchants.push(Merchant::new(new, 0, days));
        new
    }

    /// A village that no road goes to, and that looks after itself like a neighbour. Boats can get
    /// there once there is a lane ([`County::add_lane`]). Until then its merchant stays at home.
    pub fn add_overseas(&mut self, town: Town) -> usize {
        self.towns.push(town);
        let new = self.towns.len() - 1;
        self.neighbours.push(new);
        self.merchants.push(Merchant::new(new, new, 1));
        new
    }

    pub(super) fn set_neighbour(&mut self, town: usize, on: bool) {
        self.call_all_off(town);
        self.neighbours.retain(|k| *k != town);
        if on {
            self.stop_routes(town);
            self.neighbours.push(town);
        }
    }

    pub(super) fn join(&mut self, from: usize, to: usize, metres: u32) {
        let ends = [from, to];
        self.roads.push(Road::new(ends, metres));
    }

    /// Whether a village is one of the player's.
    #[must_use]
    pub fn is_players(&self, town: usize) -> bool {
        town < self.towns.len() && !self.neighbours.contains(&town)
    }

    /// The villages that share a treasury with this one, itself included.
    pub(super) fn share_with(&self, town: usize) -> Vec<usize> {
        let all = 0..self.towns.len();
        all.filter(|k| *k == town || self.is_players(town) && self.is_players(*k))
            .collect()
    }

    /// Whether a new village can be founded from `from` now.
    ///
    /// # Errors
    /// Returns what is missing.
    pub fn can_found(&self, from: usize) -> Result<(), FoundError> {
        let t = self.towns.get(from).ok_or(FoundError::UnknownVillage)?;
        if !self.is_players(from) {
            return Err(FoundError::NotYours);
        }
        if self.is_shared() {
            return Err(FoundError::Shared);
        }
        let needs = FIRST_PEOPLE;
        if t.idle() < needs {
            return Err(FoundError::TooFewIdle { needs });
        }
        if t.population() == needs {
            return Err(FoundError::NobodyLeft);
        }
        for (good, needs) in FOUNDING_GOODS {
            if t.stock().get(good) < needs {
                return Err(FoundError::NotEnough { good, needs });
            }
        }
        Ok(())
    }

    /// Founds a village on `plots` (as for [`Town::found`]) in a parcel with `resources`, at the
    /// end of a new road of `road_m` metres from `from`, or from the village `past` it, if that is
    /// on the way: people may go on through a neighbour's. [`FIRST_PEOPLE`] of the idle there move to it, the least
    /// educated first, with [`FOUNDING_GOODS`]. It has houses for them, and nothing that people
    /// only want. Returns its number.
    ///
    /// # Errors
    /// As [`County::can_found`]; the state is then unchanged.
    pub fn found(
        &mut self,
        from: usize,
        past: Option<usize>,
        seed: u64,
        plots: impl IntoIterator<Item = Plot>,
        resources: Resources,
        road_m: u32,
    ) -> Result<usize, FoundError> {
        let new = self.begin(from, past, seed, plots, resources, road_m)?;
        self.towns[from].players_placed();
        Ok(new)
    }

    /// The same, whether the player founds it or settlers do.
    pub(super) fn begin(
        &mut self,
        from: usize,
        past: Option<usize>,
        seed: u64,
        plots: impl IntoIterator<Item = Plot>,
        resources: Resources,
        road_m: u32,
    ) -> Result<usize, FoundError> {
        self.can_found(from)?;
        let past = past.unwrap_or(from);
        self.way(from, past).ok_or(FoundError::UnknownVillage)?;
        let old = &mut self.towns[from];
        let mut stock = Stock::default();
        for (good, n) in FOUNDING_GOODS {
            old.take_stock(good, n);
            stock.add(good, n);
        }
        let mut new = Town::with(seed, plots, 0, stock).with_resources(resources);
        new.tick = old.tick;
        new.same_terms(old);
        new.reach(old.stage());
        old.move_idle(&mut new, FIRST_PEOPLE);
        self.towns.push(new);
        let to = self.towns.len() - 1;
        self.join(past, to, road_m);
        let days = self.days(from, to).unwrap_or(1);
        self.merchants.push(Merchant::new(from, to, days));
        Ok(to)
    }

    #[must_use]
    pub fn shipments(&self) -> &[Shipment] {
        &self.shipments
    }

    /// One for each village founded.
    #[must_use]
    pub fn merchants(&self) -> &[Merchant] {
        &self.merchants
    }

    /// Whether a village can send goods: it has a finished trading post.
    #[must_use]
    pub fn trades(&self, town: usize) -> bool {
        let t = self.towns.get(town);
        t.is_some_and(|t| t.finished(BuildingKind::TradingPost).next().is_some())
    }

    /// Sends `amount` of a good on its way. A neighbour takes only what it asks for, and puts by
    /// the money for it at once. One that was the player's, or is another player's, also takes gifts. No time passes.
    ///
    /// # Errors
    /// Returns why it could not be sent; the state is then unchanged.
    pub fn send(
        &mut self,
        from: usize,
        to: usize,
        good: Good,
        amount: u32,
    ) -> Result<(), SendError> {
        let own = from != to && self.is_players(from);
        if !own || self.away(from, to).is_none() {
            return Err(SendError::NowhereToSend);
        }
        if !self.trades(from) {
            return Err(SendError::NoTradingPost);
        }
        let mut pays = 0;
        if !self.is_players(to) {
            let left = self.still_asked(to, good);
            let each = self.request(to, good).map_or(0, |r| r.pays);
            let purse = self.towns[to].treasury();
            if self.has_left(to) || self.is_friends(to) {
                let buys = purse.checked_div(each).unwrap_or(0);
                pays = amount.min(left).min(buys) * each;
            } else if amount > left {
                return Err(SendError::NotAskedFor { left });
            } else {
                pays = amount * each;
            }
            if pays > purse {
                return Err(SendError::CannotPay);
            }
        }
        let town = &mut self.towns[from];
        let has = town.stock().get(good);
        if amount == 0 || !town.take_stock(good, amount) {
            return Err(SendError::NotEnough { has });
        }
        self.towns[to].trades_with_merchant(0, pays);
        self.dispatch(Load {
            from,
            to,
            good,
            amount,
            pays,
            for_works: false,
        });
        Ok(())
    }

    /// Carts take goods from one village to another because the crown says so, for nothing.
    pub(super) fn haul(&mut self, from: usize, to: usize, good: Good, amount: u32) {
        let amount = amount.min(self.towns[from].stock().get(good));
        let goes = amount > 0 && self.away(from, to).is_some();
        if goes && self.towns[from].take_stock(good, amount) {
            self.dispatch(Load {
                from,
                to,
                good,
                amount,
                pays: 0,
                for_works: false,
            });
        }
    }

    /// One day in every village, and on the road: what gets there in the evening can be used
    /// from the next day on. Merchants come and go last.
    pub fn step(&mut self) -> News {
        self.pass_word();
        let mut events = Vec::new();
        // The player has one treasury: it goes round the villages, and all know what is in it.
        let mut treasury = self.towns[self.seat()].treasury();
        let tomorrow = self.today() + 1;
        for k in 0..self.towns.len() {
            let (is_players, is_friends) = (self.is_players(k), self.is_friends(k));
            let t = &mut self.towns[k];
            // Its day passes in its player's county.
            if is_friends {
                t.tick = t.tick.max(tomorrow);
                continue;
            }
            if is_players {
                t.set_treasury(treasury);
            }
            events.extend(t.step(&[]).into_iter().map(|e| (k, e)));
            if is_players {
                treasury = t.treasury();
            } else {
                t.gets_by();
            }
        }
        let own = self.share_with(self.seat());
        // What can be built is the same everywhere.
        let stage = own.iter().map(|k| self.towns[*k].stage()).max();
        for k in own {
            self.towns[k].set_treasury(treasury);
            self.towns[k].reach(stage.unwrap_or_default());
        }
        for s in &mut self.shipments {
            s.left = s.left.saturating_sub(1);
        }
        let there = |s: &Shipment| s.left == 0;
        let delivered: Vec<Shipment> = self.shipments.extract_if(.., |s| there(s)).collect();
        for s in &delivered {
            if s.for_works {
                let over = self.bring_to_site(s);
                self.towns[s.to].add_stock(s.good, over);
                continue;
            }
            // Before it is there.
            let wanted = self.lacks(s.to, s.good);
            self.towns[s.to].add_stock(s.good, s.amount);
            self.has_come(s.to, s.good, s.amount);
            self.is_thanked(s.to, s.amount.min(wanted));
            if s.pays > 0 {
                self.towns[s.from].trades_with_merchant(s.pays, 0);
                self.share_treasury(s.from);
            }
        }
        self.see_to_docks();
        self.new_day_on_roads();
        self.sail_on();
        events.extend(self.keepers_send());
        self.run_routes();
        let asked = self.review_requests();
        self.think_of_settlers();
        events.extend(self.govern());
        let done = self.count_houses(&events);
        let (mut changed, would_leave) = self.think();
        self.loses_crown();
        events.extend(self.build_court());
        let stirs = self.seethe();
        for s in &stirs {
            if let Stir::Rose { towns: gone, .. } = s {
                changed.extend(gone.iter().map(|k| (*k, Change::Left)));
            }
        }
        self.loses_crown();
        let works = self.work_on_works();
        self.abide();
        self.share_stores();
        let (heard, left) = self.sit(&would_leave);
        changed.extend(left.into_iter().map(|k| (k, Change::Left)));
        let roads = self.work_on_roads();
        let scouts = self.scouts_go_on();
        let refugees = self.refugees_go_on();
        News {
            events,
            delivered,
            deals: self.trade(),
            asked,
            done,
            changed,
            heard,
            roads,
            stirs,
            works,
            scouts,
            refugees,
        }
    }

    /// A hash of the whole state, for checking that two copies agree.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        let mut h = Fnv::new();
        for t in &self.towns {
            h.write_u64(t.state_hash());
        }
        for r in &self.roads {
            r.hash_into(&mut h);
        }
        for l in &self.waiting {
            l.hash_into(&mut h);
        }
        self.routes.hash_into(&mut h);
        for s in &self.shipments {
            h.write_u64(s.from as u64);
            h.write_u64(s.to as u64);
            h.write_u8(s.good as u8);
            for n in [s.amount, s.days, s.left, s.pays] {
                h.write_u32(n);
            }
            s.for_works.hash_into(&mut h);
            for k in &s.way {
                h.write_u64(*k as u64);
            }
            for a in &s.aboard {
                a.hash_into(&mut h);
            }
        }
        for r in &self.requests {
            h.write_u64(r.village as u64);
            h.write_u8(r.good as u8);
            h.write_u32(r.amount);
            h.write_u32(r.pays);
            r.by_keeper.hash_into(&mut h);
        }
        for k in &self.neighbours {
            h.write_u64(*k as u64);
        }
        for k in &self.friends {
            h.write_u64(*k as u64 + 1);
        }
        for m in &self.merchants {
            h.write_u64(m.from as u64);
            h.write_u64(m.to as u64);
            for n in [m.days, m.left, m.stays, m.purse] {
                h.write_u32(n);
            }
            for g in Good::ALL {
                h.write_u32(m.cargo.get(g));
            }
        }
        for (town, seat) in &self.given {
            h.write_u64(*town as u64);
            h.write_u64(*seat as u64);
        }
        self.decrees.hash_into(&mut h);
        self.ties.hash_into(&mut h);
        h.write_u32(self.turn_days);
        h.write_u64(self.seat as u64);
        self.crown.hash_into(&mut h);
        self.council.hash_into(&mut h);
        self.charter.hash_into(&mut h);
        self.regions.hash_into(&mut h);
        self.works.hash_into(&mut h);
        self.laws.hash_into(&mut h);
        self.hash_voyages(&mut h);
        for c in &self.courtiers {
            c.hash_into(&mut h);
        }
        self.known.hash_into(&mut h);
        self.scouts.hash_into(&mut h);
        self.refuge.hash_into(&mut h);
        h.finish()
    }
}
