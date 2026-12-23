//! Several villages under one player, each a [`Town`] of its own in its own parcel: they share
//! no people and no stock. What they can do for each other is send goods along the road.
//!
//! A village with a finished marketplace can send what it has to any other. The goods leave its
//! stock at once and reach the other's when they have come the whole way; until then nobody has
//! them. It takes no people and costs nothing, for now.

use super::{BuildingKind, Good, Town};
use crate::ecs::Fnv;

/// How far goods get along a road in a day, in metres.
pub const METRES_A_DAY: u32 = 200;

/// Goods on their way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shipment {
    /// The numbers of the villages in [`County::towns`].
    pub from: usize,
    pub to: usize,
    pub good: Good,
    pub amount: u32,
    /// Days the whole way takes, and days still to go.
    pub days: u32,
    pub left: u32,
}

/// Why goods were not sent. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// There is no such village, or it is the same one.
    NowhereToSend,
    /// Only a village with a finished marketplace trades.
    NoMarketplace,
    /// There is less than that, or it was nothing at all.
    NotEnough { has: u32 },
}

/// The villages and what is on the road between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct County {
    pub towns: Vec<Town>,
    /// The longest sent first.
    shipments: Vec<Shipment>,
    /// Days from any village to any other.
    days: u32,
}

impl County {
    /// `road_m`: how long the road between the villages is.
    #[must_use]
    pub fn new(towns: Vec<Town>, road_m: u32) -> Self {
        Self {
            towns,
            shipments: Vec::new(),
            days: road_m.div_ceil(METRES_A_DAY).max(1),
        }
    }

    /// Days that goods are on their way.
    #[must_use]
    pub fn days(&self) -> u32 {
        self.days
    }

    #[must_use]
    pub fn shipments(&self) -> &[Shipment] {
        &self.shipments
    }

    /// Whether a village can send goods: it has a finished marketplace.
    #[must_use]
    pub fn trades(&self, town: usize) -> bool {
        let t = self.towns.get(town);
        t.is_some_and(|t| t.finished(BuildingKind::Marketplace).next().is_some())
    }

    /// Sends `amount` of a good on its way. No time passes.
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
        if from == to || from.max(to) >= self.towns.len() {
            return Err(SendError::NowhereToSend);
        }
        if !self.trades(from) {
            return Err(SendError::NoMarketplace);
        }
        let town = &mut self.towns[from];
        let has = town.stock().get(good);
        if amount == 0 || !town.take_stock(good, amount) {
            return Err(SendError::NotEnough { has });
        }
        self.shipments.push(Shipment {
            from,
            to,
            good,
            amount,
            days: self.days,
            left: self.days,
        });
        Ok(())
    }

    /// One day in every village, and on the road: what gets there in the evening can be used
    /// from the next day on. Returns what happened in each village, by its number, and what
    /// was delivered.
    pub fn step(&mut self) -> (Vec<(usize, super::Event)>, Vec<Shipment>) {
        let mut events = Vec::new();
        for (k, t) in self.towns.iter_mut().enumerate() {
            events.extend(t.step(&[]).into_iter().map(|e| (k, e)));
        }
        for s in &mut self.shipments {
            s.left = s.left.saturating_sub(1);
        }
        let there = |s: &Shipment| s.left == 0;
        let delivered: Vec<Shipment> = self.shipments.iter().copied().filter(there).collect();
        self.shipments.retain(|s| !there(s));
        for s in &delivered {
            self.towns[s.to].add_stock(s.good, s.amount);
        }
        (events, delivered)
    }

    /// A hash of the whole state, for checking that two copies agree.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        let mut h = Fnv::new();
        for t in &self.towns {
            h.write_u64(t.state_hash());
        }
        h.write_u32(self.days);
        for s in &self.shipments {
            h.write_u64(s.from as u64);
            h.write_u64(s.to as u64);
            h.write_u8(s.good as u8);
            for n in [s.amount, s.days, s.left] {
                h.write_u32(n);
            }
        }
        h.finish()
    }
}
