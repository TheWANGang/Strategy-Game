//! The local table: an in-process authority for one machine and several seats.

use std::collections::BTreeMap;
use std::fmt;

use sim::{ActionError, GameState, OrderSet, PlayerId, PlayerView, TurnReport};

use crate::commit::Commitment;
use crate::seat::{SealedOrders, Seat};

/// What one seat receives when a turn resolves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatUpdate {
    /// The seat's view of the state after resolution.
    pub view: PlayerView,
    /// The report of the turn that just resolved.
    pub report: TurnReport,
}

/// The outcome of one resolved turn.
///
/// Each joined seat already received its update; this is the record for the code
/// that drives presentation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedTurn {
    turn: u32,
    report: TurnReport,
    updates: BTreeMap<PlayerId, SeatUpdate>,
}

impl ResolvedTurn {
    /// The turn that was resolved.
    #[must_use]
    pub fn turn(&self) -> u32 {
        self.turn
    }

    /// The report of the resolved turn, as every seat saw it.
    #[must_use]
    pub fn report(&self) -> &TurnReport {
        &self.report
    }

    /// What `player` received, if it was seated.
    #[must_use]
    pub fn update(&self, player: PlayerId) -> Option<&SeatUpdate> {
        self.updates.get(&player)
    }

    /// Every seat's update, in player-id order.
    pub fn updates(&self) -> impl Iterator<Item = (PlayerId, &SeatUpdate)> + '_ {
        self.updates
            .iter()
            .map(|(&player, update)| (player, update))
    }
}

/// Why the table refused a sealed submission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No seat for this player has joined the table.
    UnknownPlayer(PlayerId),
    /// The player already has sealed orders in for this turn.
    AlreadySubmitted(PlayerId),
    /// The sealed set's commitment does not match its canonical encoding.
    BadCommitment(PlayerId),
    /// The orders are for a turn the table is no longer on.
    WrongTurn {
        /// The table's turn.
        expected: u32,
        /// The turn the orders name.
        got: u32,
    },
    /// The rules refused the set.
    Illegal(PlayerId, ActionError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPlayer(player) => write!(f, "player {} is not seated", player.0),
            Self::AlreadySubmitted(player) => {
                write!(f, "player {} already submitted this turn", player.0)
            }
            Self::BadCommitment(player) => {
                write!(
                    f,
                    "player {}'s commitment does not match its orders",
                    player.0
                )
            }
            Self::WrongTurn { expected, got } => {
                write!(
                    f,
                    "orders for turn {got}, but the table is on turn {expected}"
                )
            }
            Self::Illegal(player, error) => {
                write!(f, "player {}'s orders were refused: {error}", player.0)
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// An in-process authority: owns the state, collects one sealed set per seat, and
/// resolves a turn when every joined seat has submitted.
///
/// It is the first demo's whole world (one machine, several seats) and the test
/// double for a networked session. It has no IO, threads or clock: callers decide
/// when seats join, submit and resolve. It never hands out the [`GameState`];
/// presentation sees [`Seat`]s, [`ResolvedTurn`]s, [`LocalTable::turn`] and
/// [`LocalTable::state_hash`] only.
#[derive(Debug)]
pub struct LocalTable {
    state: GameState,
    seats: BTreeMap<PlayerId, Seat>,
    submissions: BTreeMap<PlayerId, SealedOrders>,
}

impl LocalTable {
    /// A table over `state`, with no seats yet.
    #[must_use]
    pub fn new(state: GameState) -> Self {
        Self {
            state,
            seats: BTreeMap::new(),
            submissions: BTreeMap::new(),
        }
    }

    /// The turn being played.
    #[must_use]
    pub fn turn(&self) -> u32 {
        self.state.turn()
    }

    /// A stable hash of the authoritative state, for desync checks and replays.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        self.state.state_hash()
    }

    /// The joined seats, in player-id order.
    pub fn players(&self) -> impl Iterator<Item = PlayerId> + '_ {
        self.seats.keys().copied()
    }

    /// Whether `player` has sealed orders in for this turn.
    #[must_use]
    pub fn has_submitted(&self, player: PlayerId) -> bool {
        self.submissions.contains_key(&player)
    }

    /// Joins `player` and returns its seat, creating it on first join.
    ///
    /// Idempotent: joining again returns the same seat untouched. The new seat
    /// starts in [`Phase::Planning`](crate::Phase) with the current view.
    pub fn join(&mut self, player: PlayerId) -> &mut Seat {
        let view = self.state.view(player);
        let rules = self.state.clone();
        self.seats
            .entry(player)
            .or_insert_with(|| Seat::new(player, view, rules))
    }

    /// The seat for `player`, if joined.
    #[must_use]
    pub fn seat(&self, player: PlayerId) -> Option<&Seat> {
        self.seats.get(&player)
    }

    /// The seat for `player`, if joined, for drafting and sealing.
    #[must_use]
    pub fn seat_mut(&mut self, player: PlayerId) -> Option<&mut Seat> {
        self.seats.get_mut(&player)
    }

    /// Files one seat's sealed orders for the current turn.
    ///
    /// The table is the authority, so it checks the submission itself: the player
    /// must be seated and must not have submitted yet, the commitment must match the
    /// order set's canonical encoding (an equivocation check), the set must be for
    /// the current turn, and the rules must accept it.
    ///
    /// # Errors
    /// One of the [`Refusal`] variants; nothing is filed on failure.
    pub fn submit(&mut self, sealed: SealedOrders) -> Result<(), Refusal> {
        let player = sealed.player();
        if !self.seats.contains_key(&player) {
            return Err(Refusal::UnknownPlayer(player));
        }
        if self.submissions.contains_key(&player) {
            return Err(Refusal::AlreadySubmitted(player));
        }
        if sealed.commitment() != Commitment::of(sealed.orders()) {
            return Err(Refusal::BadCommitment(player));
        }
        let turn = self.state.turn();
        if sealed.turn() != turn {
            return Err(Refusal::WrongTurn {
                expected: turn,
                got: sealed.turn(),
            });
        }
        self.state
            .check_orders(player, sealed.orders())
            .map_err(|error| Refusal::Illegal(player, error))?;
        self.submissions.insert(player, sealed);
        Ok(())
    }

    /// Resolves the turn if every joined seat has submitted.
    ///
    /// Order sets resolve in stable player-id order, so the result does not depend
    /// on the order seats submitted in. On resolution the turn advances, every seat
    /// receives the report and its next view, and the submissions are cleared.
    ///
    /// Returns `None` while a joined seat is missing a submission, or before any
    /// seat has joined.
    pub fn try_resolve(&mut self) -> Option<ResolvedTurn> {
        if self.seats.is_empty()
            || self
                .seats
                .keys()
                .any(|player| !self.submissions.contains_key(player))
        {
            return None;
        }
        let sets: Vec<OrderSet> = self
            .submissions
            .values()
            .map(|sealed| sealed.orders().clone())
            .collect();
        let report = self.state.resolve_turn(&sets);
        self.submissions.clear();

        let mut updates = BTreeMap::new();
        for (&player, seat) in &mut self.seats {
            let view = self.state.view(player);
            seat.apply_report(report.clone());
            seat.apply_view(view.clone());
            seat.refresh_rules(&self.state);
            updates.insert(
                player,
                SeatUpdate {
                    view,
                    report: report.clone(),
                },
            );
        }
        Some(ResolvedTurn {
            turn: report.turn,
            report,
            updates,
        })
    }
}

#[cfg(test)]
mod tests {
    use sim::{Action, ActionError, OrderSet, PlayerId, RegionId};

    use super::*;
    use crate::Phase;
    use crate::test_support::{ME, YOU, p, table};

    fn grow(table: &LocalTable, region: RegionId, target: sim::ParcelId) -> Action {
        table.state.grow_into(region, target).expect("a legal grow")
    }

    fn submit(table: &mut LocalTable, player: PlayerId, action: Action) -> SealedOrders {
        assert!(table.seat_mut(player).expect("seated").draft(action));
        let sealed = table
            .seat_mut(player)
            .expect("seated")
            .submit()
            .expect("a legal set");
        table.submit(sealed.clone()).expect("filed");
        sealed
    }

    #[test]
    fn two_seats_resolve_and_each_gets_its_own_view() {
        let (mut table, a, b) = table();
        table.join(ME);
        table.join(YOU);
        assert!(table.try_resolve().is_none(), "no submissions yet");

        let action_a = grow(&table, a, p(0));
        submit(&mut table, ME, action_a);
        assert!(table.try_resolve().is_none(), "YOU has not submitted yet");
        let action_b = grow(&table, b, p(4));
        submit(&mut table, YOU, action_b);

        let resolved = table.try_resolve().expect("both submitted");
        assert_eq!(resolved.turn(), 0);
        assert!(resolved.report().rejected.is_empty());
        assert_eq!(resolved.report().events.len(), 2);

        let me = resolved.update(ME).expect("ME was seated");
        let you = resolved.update(YOU).expect("YOU was seated");
        assert_eq!(me.view.player, ME);
        assert_eq!(you.view.player, YOU);
        assert_eq!(me.view.turn, 1);
        assert_eq!(you.view.turn, 1);
        assert_eq!(me.report.turn, 0);

        let a_view = me.view.regions.iter().find(|r| r.id == a).expect("A");
        assert_eq!(a_view.parcels, vec![p(0), p(1)]);
        let b_view = you.view.regions.iter().find(|r| r.id == b).expect("B");
        assert_eq!(b_view.parcels, vec![p(3), p(4)]);
    }

    #[test]
    fn a_seat_cannot_submit_twice() {
        let (mut table, a, _) = table();
        table.join(ME);
        let action = grow(&table, a, p(0));
        let sealed = submit(&mut table, ME, action);

        assert_eq!(table.submit(sealed), Err(Refusal::AlreadySubmitted(ME)));
        assert_eq!(
            table.seat_mut(ME).expect("seated").submit(),
            Err(crate::SubmitError::AlreadySubmitted)
        );
    }

    #[test]
    fn orders_for_a_finished_turn_are_refused() {
        let (mut table, a, b) = table();
        table.join(ME);
        table.join(YOU);
        let action_a = grow(&table, a, p(0));
        let stale = submit(&mut table, ME, action_a);
        let action_b = grow(&table, b, p(4));
        submit(&mut table, YOU, action_b);
        table.try_resolve().expect("both submitted");

        assert_eq!(
            table.submit(stale),
            Err(Refusal::WrongTurn {
                expected: 1,
                got: 0,
            })
        );
    }

    #[test]
    fn a_set_naming_another_player_is_refused() {
        let (mut table, _, b) = table();
        table.join(ME);
        let foreign = table.state.grow_into(b, p(4)).expect("legal for YOU");
        let set = OrderSet {
            player: ME,
            turn: table.turn(),
            orders: vec![foreign],
        };
        assert_eq!(
            table.submit(SealedOrders::seal(set)),
            Err(Refusal::Illegal(ME, ActionError::NotYours(b)))
        );
        assert!(!table.has_submitted(ME));
    }

    #[test]
    fn a_tampered_commitment_is_refused() {
        let (mut table, a, _) = table();
        table.join(ME);
        let action = grow(&table, a, p(0));
        assert!(table.seat_mut(ME).expect("seated").draft(action));
        let honest = table
            .seat_mut(ME)
            .expect("seated")
            .submit()
            .expect("a legal set");
        let empty = SealedOrders::seal(OrderSet {
            player: ME,
            turn: honest.turn(),
            orders: Vec::new(),
        });
        let tampered = SealedOrders::from_parts(honest.orders().clone(), empty.commitment());
        assert_ne!(tampered.commitment(), honest.commitment());

        assert_eq!(table.submit(tampered), Err(Refusal::BadCommitment(ME)));
        assert!(!table.has_submitted(ME));
        table
            .submit(honest)
            .expect("the honest set still goes through");
    }

    #[test]
    fn resolution_does_not_depend_on_submission_order() {
        let (mut first, a, b) = table();
        let (mut second, _, _) = table();
        for table in [&mut first, &mut second] {
            table.join(ME);
            table.join(YOU);
        }
        let grow_a = grow(&first, a, p(0));
        let grow_b = grow(&first, b, p(4));

        submit(&mut first, ME, grow_a);
        submit(&mut first, YOU, grow_b);
        submit(&mut second, YOU, grow_b);
        submit(&mut second, ME, grow_a);

        let one = first.try_resolve().expect("all submitted");
        let two = second.try_resolve().expect("all submitted");
        assert_eq!(first.state_hash(), second.state_hash());
        assert_eq!(one, two);
    }

    #[test]
    fn a_seat_view_updates_after_resolve() {
        let (mut table, a, b) = table();
        table.join(ME);
        table.join(YOU);
        let before = table.seat(ME).expect("seated").view().hash();
        let action_a = grow(&table, a, p(0));
        submit(&mut table, ME, action_a);
        let action_b = grow(&table, b, p(4));
        submit(&mut table, YOU, action_b);
        table.try_resolve().expect("both submitted");

        let seat = table.seat(ME).expect("seated");
        assert_eq!(seat.phase(), Phase::Planning);
        assert_eq!(seat.view().turn, 1);
        assert_ne!(seat.view().hash(), before);
        assert_eq!(seat.report().expect("report").turn, 0);
        assert_eq!(seat.events().count(), 2);
    }
}
