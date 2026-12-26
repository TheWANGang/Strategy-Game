//! What the player decides, on its way to the rules. Every change to the game goes through
//! [`TownPlay::bid`] as an [`Order`], so that it can also be sent to whoever else is playing.
//!
//! What is not the player's doing stays outside: setting up a game, and opening a saved one.

use sim::town::orders::{Land as Lay, Order, Refusal};

use super::*;

impl TownPlay {
    /// Gives an order. Returns the number of the village that it founded, if it did.
    pub(super) fn bid(&mut self, order: Order) -> Result<Option<usize>, Refusal> {
        self.county.obey(&order)
    }

    /// Gives an order, and tells the player if it is refused.
    pub(super) fn want(&mut self, order: Order) {
        self.refusal = self.bid(order).err().map(|why| self.refused(why));
    }

    /// An order for one village, whichever is turned to.
    pub(super) fn order_in(&mut self, town: usize, command: Command) {
        // What goes for all towns can be set while looking at a neighbour, whose own it leaves alone.
        let town = if command.is_for_all() && !self.county.is_players(town) { self.county.seat() } else { town };
        self.refusal = match self.bid(Order::Town { town, command }) {
            Err(Refusal::Town(why)) => Some(refusal(why, &self.county.towns[town])),
            // Nothing to click there says otherwise.
            Ok(_) | Err(Refusal::NotYours) => None,
            Err(why) => Some(self.refused(why)),
        };
    }

    /// Why an order was refused, in words.
    pub(super) fn refused(&self, why: Refusal) -> String {
        match why {
            Refusal::Town(why) => refusal(why, self.town()),
            Refusal::Send(why) => ledger::not_sent(why),
            Refusal::Route(why) => ledger::not_routed(why),
            Refusal::Road(why) => not_improved(why),
            Refusal::Boat(why) => no_boat(why),
            Refusal::Found(why) => cannot_found(why),
            Refusal::NotYours => "This village is not yours".into(),
            Refusal::BadLand => "No village can be there".into(),
            Refusal::TooMany => "That is more than anybody could want".into(),
            // The buttons for the rest are only there when it can be done.
            _ => "That cannot be done now".into(),
        }
    }

    /// How a village that was laid out lies, for the rules.
    pub(super) fn lay(&self, seed: u64, v: &PlayedVillage, has: Resources, trees: impl Fn(DVec2) -> f64) -> Lay {
        let of = |settlement: usize| self.villages.iter().position(|o| o.settlement == settlement);
        let lanes = v.lanes.iter().filter_map(|(s, line)| Some((of(*s)?, length_m(line))));
        Lay { seed, plots: plots_of(v, trees), resources: has, waters: waters_of(v), lanes: lanes.collect() }
    }
}
