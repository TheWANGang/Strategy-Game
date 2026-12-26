//! What the player decides, on its way to the rules. Every change to the game goes through
//! [`TownPlay::bid`] as an [`Order`], so that it can also be sent to whoever else is playing.
//!
//! What is not the player's doing stays outside: setting up a game, and opening a saved one.

use sim::town::council::{Answer, Matter};
use sim::town::loyalty::Change;
use sim::town::orders::{Land as Lay, Order, Refusal};

use super::shared::{Deed, Wish};
use super::voyages::Bound;
use super::*;

impl TownPlay {
    /// Gives an order. Returns the number of the village that it founded, if it did.
    ///
    /// Of a guest it says only that the order can be given: the host has yet to carry it out, and
    /// what comes of it belongs in `carry_out`.
    pub(super) fn bid(&mut self, order: Order) -> Result<Option<usize>, Refusal> {
        self.bid_bound(order, None)
    }

    /// The same with where settlers are `bound` for, if it sends some off by sea.
    pub(super) fn bid_bound(&mut self, order: Order, bound: Option<Bound>) -> Result<Option<usize>, Refusal> {
        if self.is_guest() {
            self.county.clone().obey(&order)?;
            self.wish(Wish::Order { order, bound });
            return Ok(None);
        }
        self.carry_out(self.seat(), order, bound)
    }

    /// Does what the player in seat `by` ordered, in every copy of the game, and all that comes of it
    /// but the village that it may found (`move_in`).
    pub(super) fn carry_out(&mut self, by: u8, order: Order, bound: Option<Bound>) -> Result<Option<usize>, Refusal> {
        let said = self.says_of(&order);
        let ashore = self.county.lands();
        let founded = self.county.obey(&order)?;
        match said {
            Some((Some(village), text, tone)) => self.write(village, text, tone),
            Some((None, text, tone)) => self.tell(self.today(), text, tone),
            None => {}
        }
        match &order {
            Order::Embark { .. } => self.bound.extend(bound),
            Order::Land { .. } | Order::TurnBack { .. } => {
                if let Some(k) = ashore.filter(|k| *k < self.bound.len()) {
                    self.bound.remove(k);
                }
            }
            Order::RaiseCrown { .. } => self.note_rank(),
            Order::Welcome { town } => self.welcomed(*town),
            Order::Answer { matter: Matter::Leave(town), answer: Answer::Yes } => self.heard(*town, Change::Left),
            Order::SendScouts { from, .. } => self.scouts_left(*from, by == self.seat()),
            Order::LeadScouts { id, .. } if by != self.seat() => self.led_by_others(*id),
            Order::See { at, .. } if self.is_guest() => self.saw(*at),
            _ => {}
        }
        self.has_done(Deed::Order { by, order, bound, place: None }, founded);
        Ok(founded)
    }

    /// What the log says of an order, as things stand before it, and in which village it is.
    fn says_of(&self, order: &Order) -> Option<(Option<usize>, String, Tone)> {
        let village = match order {
            Order::Embark { from, .. } | Order::TurnBack { from } => Some(*from),
            Order::Meet { party, .. } => self.gates_of(*party).map(|g| g.0),
            _ => None,
        };
        let (text, tone) = match order {
            Order::Meet { party, welcome } => refugees::met(self.gates_of(*party)?.1, *welcome),
            Order::Answer { matter, answer } => (self.decided(*matter, *answer), Tone::Good),
            Order::MakeLaw(law) => (format!("A new law holds in your kingdom: {}", hall::lower_first(laws::law_name(*law))), Tone::Good),
            Order::UnmakeLaw(law) => (format!("You took a law back: {}", hall::lower_first(laws::law_name(*law))), Tone::Fair),
            Order::BeginWork(p) => (format!("{} is begun", self.project_name(*p)), Tone::Good),
            Order::Embark { metres, .. } => {
                let sea = ledger::many(sim::town::voyage::days_at_sea(*metres), "day", "days");
                (format!("{FIRST_PEOPLE} settlers build a boat, for a shore {:.1} km away. They sail in {BOAT_DAYS} days and are at sea for {sea}", f64::from(*metres) / 1000.0), Tone::Good)
            }
            Order::TurnBack { .. } => ("The settlers found no land to live on, and have come home".into(), Tone::Poor),
            _ => return None,
        };
        Some((village, text, tone))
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
            Refusal::Scout(why) => scouts::no_scouts(why),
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
