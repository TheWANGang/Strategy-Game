//! One player's runtime: drafting, checking, sealing and submitting orders.

use std::fmt;

use sim::{Action, ActionError, Event, GameState, OrderSet, PlayerId, PlayerView, TurnReport};

use crate::commit::Commitment;

/// Where a seat is in the turn cycle.
///
/// A seat always has a view: the table hands one out when the seat joins, and every
/// resolution pushes the next one. So there is no "waiting for a view" phase in this
/// milestone; a reconnecting seat will get one later through
/// [`Seat::apply_view`](crate::Seat::apply_view).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The seat may draft and submit orders for the current turn.
    Planning,
    /// The seat has sealed and submitted its orders; it waits for the turn.
    Submitted,
    /// The turn's report has arrived; the seat waits for the next view.
    Resolved,
}

/// One seat's orders for a turn, sealed with a commitment to their encoding.
///
/// Sealing separates "what I planned" from "what I handed over": the commitment lets
/// the table check that the set it resolves is the one that was submitted (an
/// equivocation check). It is not a signature: without the transport there is
/// nothing proving who sealed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedOrders {
    orders: OrderSet,
    commitment: Commitment,
}

impl SealedOrders {
    /// Seals `orders`, committing to their canonical encoding.
    #[must_use]
    pub fn seal(orders: OrderSet) -> Self {
        let commitment = Commitment::of(&orders);
        Self { orders, commitment }
    }

    /// Reassembles sealed orders from their parts, as a transport decode will.
    ///
    /// The commitment is not checked here; [`LocalTable::submit`](crate::LocalTable::submit)
    /// checks it before the set can resolve.
    #[must_use]
    pub fn from_parts(orders: OrderSet, commitment: Commitment) -> Self {
        Self { orders, commitment }
    }

    /// The sealed order set.
    #[must_use]
    pub fn orders(&self) -> &OrderSet {
        &self.orders
    }

    /// The commitment to the order set's canonical encoding.
    #[must_use]
    pub fn commitment(&self) -> Commitment {
        self.commitment
    }

    /// The seat the set is for.
    #[must_use]
    pub fn player(&self) -> PlayerId {
        self.orders.player
    }

    /// The turn the set is for.
    #[must_use]
    pub fn turn(&self) -> u32 {
        self.orders.turn
    }
}

/// Why a seat refused to seal and submit its draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmitError {
    /// The draft holds no orders; an empty set is a no-op.
    Empty,
    /// The seat already submitted for this turn.
    AlreadySubmitted,
    /// The seat is not planning: the turn is already submitted or resolved.
    NotPlanning(Phase),
    /// The rules refused the draft.
    Illegal(ActionError),
}

impl fmt::Display for SubmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "the draft is empty"),
            Self::AlreadySubmitted => write!(f, "orders for this turn are already submitted"),
            Self::NotPlanning(phase) => write!(f, "cannot submit while {phase:?}"),
            Self::Illegal(error) => write!(f, "the rules refused the draft: {error}"),
        }
    }
}

impl std::error::Error for SubmitError {}

/// One player's runtime at the table.
///
/// A seat holds only what its player may know: the latest [`PlayerView`], the latest
/// [`TurnReport`], the draft for the current turn, and the [`Phase`]. It never
/// exposes the authoritative [`GameState`]; the table owns that. The rules snapshot
/// it checks drafts against is the seat's stand-in for the synced state a networked
/// client will have, and is never returned to the caller.
#[derive(Clone, Debug)]
pub struct Seat {
    player: PlayerId,
    view: PlayerView,
    report: Option<TurnReport>,
    draft: Vec<Action>,
    sealed: Option<SealedOrders>,
    phase: Phase,
    /// The state drafts are checked against. Private: presentation must not reach it.
    rules: GameState,
}

impl Seat {
    /// A seat for `player`, seeing `view` and checking against `rules`.
    ///
    /// Only the table builds seats: the snapshot must match the view's turn, and the
    /// table is what keeps them in step.
    pub(crate) fn new(player: PlayerId, view: PlayerView, rules: GameState) -> Self {
        Self {
            player,
            view,
            report: None,
            draft: Vec::new(),
            sealed: None,
            phase: Phase::Planning,
            rules,
        }
    }

    /// The seat this runtime belongs to.
    #[must_use]
    pub fn player(&self) -> PlayerId {
        self.player
    }

    /// Where the seat is in the turn cycle.
    #[must_use]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// This seat's latest view of the game.
    #[must_use]
    pub fn view(&self) -> &PlayerView {
        &self.view
    }

    /// The latest turn report, if a turn has resolved.
    #[must_use]
    pub fn report(&self) -> Option<&TurnReport> {
        self.report.as_ref()
    }

    /// What happened in the latest resolved turn, in resolution order.
    ///
    /// Empty until a report arrives. Presentation animates these and never invents
    /// facts they do not carry.
    pub fn events(&self) -> impl Iterator<Item = &Event> + '_ {
        self.report.iter().flat_map(|report| report.events.iter())
    }

    /// The actions drafted for this turn, in planned order.
    #[must_use]
    pub fn draft_orders(&self) -> &[Action] {
        &self.draft
    }

    /// The sealed orders, once [`Seat::submit`] has succeeded.
    #[must_use]
    pub fn sealed_orders(&self) -> Option<&SealedOrders> {
        self.sealed.as_ref()
    }

    /// Adds `action` to this turn's draft.
    ///
    /// Returns whether it was accepted: drafts are only taken while [`Phase::Planning`].
    /// Nothing is checked against the rules here; use [`Seat::check_draft`] for that.
    #[must_use]
    pub fn draft(&mut self, action: Action) -> bool {
        if self.phase != Phase::Planning {
            return false;
        }
        self.draft.push(action);
        true
    }

    /// Removes and returns the last drafted action, if any.
    ///
    /// Works in any phase; sealed orders are unaffected.
    #[must_use]
    pub fn undo(&mut self) -> Option<Action> {
        self.draft.pop()
    }

    /// Empties the draft. Sealed orders, once submitted, are unaffected.
    pub fn clear(&mut self) {
        self.draft.clear();
    }

    /// Checks the draft as this seat's order set for the current turn.
    ///
    /// This delegates to `sim`'s `check_orders` against the rules snapshot the table
    /// last supplied, so a set that passes here can still be refused by the table if
    /// the seat is out of date. An empty draft is legal; [`Seat::submit`] is what
    /// refuses it.
    ///
    /// # Errors
    /// The first problem `sim` finds: the set names another player or turn, or an
    /// action is illegal after the actions before it.
    pub fn check_draft(&self) -> Result<(), ActionError> {
        self.rules.check_orders(self.player, &self.order_set())
    }

    /// Validates the draft and seals it as this turn's submission.
    ///
    /// On success the seat moves to [`Phase::Submitted`] and keeps a copy of the
    /// sealed orders; the caller hands them to the table.
    ///
    /// # Errors
    /// Refused if the seat is not planning (already submitted, or the turn is
    /// resolved), if the draft is empty, or if the rules refuse it.
    pub fn submit(&mut self) -> Result<SealedOrders, SubmitError> {
        match self.phase {
            Phase::Planning => {}
            Phase::Submitted => return Err(SubmitError::AlreadySubmitted),
            Phase::Resolved => return Err(SubmitError::NotPlanning(self.phase)),
        }
        if self.draft.is_empty() {
            return Err(SubmitError::Empty);
        }
        let set = self.order_set();
        self.rules
            .check_orders(self.player, &set)
            .map_err(SubmitError::Illegal)?;
        let sealed = SealedOrders::seal(set);
        self.sealed = Some(sealed.clone());
        self.phase = Phase::Submitted;
        Ok(sealed)
    }

    /// Takes a new view.
    ///
    /// A view for a later turn starts a fresh planning phase: the draft and the
    /// sealed orders are cleared. A view for the same turn only refreshes what the
    /// seat sees (a re-send, for example). An older view is ignored.
    pub fn apply_view(&mut self, view: PlayerView) {
        if view.turn < self.view.turn {
            return;
        }
        if view.turn > self.view.turn {
            self.draft.clear();
            self.sealed = None;
            self.phase = Phase::Planning;
        }
        self.view = view;
    }

    /// Takes the report of a resolved turn.
    ///
    /// The report is kept for [`Seat::events`] even when it is stale. It moves the
    /// seat to [`Phase::Resolved`] only if it is for the current view's turn or
    /// later; a report that arrives after the next view leaves the seat planning.
    pub fn apply_report(&mut self, report: TurnReport) {
        if report.turn >= self.view.turn {
            self.phase = Phase::Resolved;
        }
        self.report = Some(report);
    }

    /// Replaces the rules snapshot. The table calls this when it hands out a view.
    pub(crate) fn refresh_rules(&mut self, rules: &GameState) {
        self.rules = rules.clone();
    }

    /// The order set the draft currently stands for.
    fn order_set(&self) -> OrderSet {
        OrderSet {
            player: self.player,
            turn: self.view.turn,
            orders: self.draft.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use sim::{ActionError, OrderSet, RegionId};

    use super::*;
    use crate::test_support::{ME, YOU, p, two_regions};

    fn seat() -> (Seat, GameState, RegionId, RegionId) {
        let (state, a, b) = two_regions();
        let seat = Seat::new(ME, state.view(ME), state.clone());
        (seat, state, a, b)
    }

    #[test]
    fn draft_undo_and_clear() {
        let (mut seat, state, a, _) = seat();
        let action = state.grow_into(a, p(0)).expect("a neighbour");
        assert!(seat.draft(action));
        assert_eq!(seat.draft_orders(), &[action]);
        assert_eq!(seat.undo(), Some(action));
        assert_eq!(seat.undo(), None);
        assert!(seat.draft(action));
        seat.clear();
        assert!(seat.draft_orders().is_empty());
    }

    #[test]
    fn an_empty_draft_cannot_be_submitted() {
        let (mut seat, ..) = seat();
        assert_eq!(seat.submit(), Err(SubmitError::Empty));
    }

    #[test]
    fn duplicate_and_foreign_orders_are_refused() {
        let (mut seat, state, a, b) = seat();
        let grow = state.grow_into(a, p(0)).expect("a neighbour");
        assert!(seat.draft(grow));
        assert!(seat.draft(grow));
        assert_eq!(seat.check_draft(), Err(ActionError::Taken(p(0))));
        assert_eq!(
            seat.submit(),
            Err(SubmitError::Illegal(ActionError::Taken(p(0))))
        );

        seat.clear();
        let foreign = state.grow_into(b, p(4)).expect("B's neighbour");
        assert!(seat.draft(foreign));
        assert_eq!(
            seat.submit(),
            Err(SubmitError::Illegal(ActionError::NotYours(b)))
        );
    }

    #[test]
    fn submitting_closes_drafting_until_the_next_turn() {
        let (mut seat, state, a, _) = seat();
        let action = state.grow_into(a, p(0)).expect("a neighbour");
        assert!(seat.draft(action));
        let sealed = seat.submit().expect("a legal set");
        assert_eq!(seat.phase(), Phase::Submitted);
        assert_eq!(seat.submit(), Err(SubmitError::AlreadySubmitted));
        assert_eq!(seat.sealed_orders(), Some(&sealed));
        assert!(!seat.draft(action), "drafts are closed after submitting");
    }

    #[test]
    fn a_report_and_the_next_view_start_a_new_turn() {
        let (mut seat, mut authority, a, _) = seat();
        let action = authority.grow_into(a, p(0)).expect("a neighbour");
        assert!(seat.draft(action));
        seat.submit().expect("a legal set");
        let report = authority.resolve_turn(&[OrderSet {
            player: ME,
            turn: 0,
            orders: vec![action],
        }]);
        seat.apply_report(report);
        assert_eq!(seat.phase(), Phase::Resolved);
        assert_eq!(seat.events().count(), 1);

        seat.apply_view(authority.view(ME));
        assert_eq!(seat.phase(), Phase::Planning);
        assert_eq!(seat.view().turn, 1);
        assert!(seat.draft_orders().is_empty());
        assert!(seat.sealed_orders().is_none());
    }

    #[test]
    fn an_older_view_is_ignored() {
        let (mut seat, mut authority, _, _) = seat();
        let old = seat.view().clone();
        let _ = authority.resolve_turn(&[]);
        seat.apply_view(authority.view(ME));
        assert_eq!(seat.view().turn, 1);
        seat.apply_view(old);
        assert_eq!(
            seat.view().turn,
            1,
            "an older view does not regress the seat"
        );
    }

    #[test]
    fn a_report_for_an_older_turn_after_a_new_view_keeps_planning() {
        let (mut seat, mut authority, _, _) = seat();
        let report = authority.resolve_turn(&[]);
        seat.apply_view(authority.view(ME));
        assert_eq!(seat.view().turn, 1);
        seat.apply_report(report);
        assert_eq!(
            seat.phase(),
            Phase::Planning,
            "the next view already arrived"
        );
    }

    #[test]
    fn a_seat_is_for_one_player() {
        let (state, _, _) = two_regions();
        let other = Seat::new(YOU, state.view(YOU), state);
        assert_eq!(other.player(), YOU);
        assert_eq!(other.view().player, YOU);
    }
}
