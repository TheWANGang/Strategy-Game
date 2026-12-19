//! Resolving a turn from sealed order sets.

use crate::event::TurnReport;
use crate::orders::OrderSet;
use crate::region::GameState;

/// The first turn of a game.
pub const FIRST_TURN: u32 = 0;

impl GameState {
    /// The turn being played.
    #[must_use]
    pub fn turn(&self) -> u32 {
        self.turn
    }

    /// Resolves one turn from every player's sealed orders.
    ///
    /// Order sets are sorted by [`PlayerId`](crate::PlayerId) with a stable
    /// sort, so the result does not depend on the order they arrive in; actions
    /// inside a set keep their planned order. Each player submits one set per
    /// turn (duplicates are a protocol error, not something resolve decides).
    /// Each set is checked and applied as a whole against the state the earlier
    /// sets produced. A set for the wrong player or turn, or with an illegal
    /// action, is refused whole and listed in the report. The turn advances by
    /// one at the end, even if every set was refused.
    #[must_use]
    pub fn resolve_turn(&mut self, orders: &[OrderSet]) -> TurnReport {
        let turn = self.turn;
        let mut events = Vec::new();
        let mut rejected = Vec::new();
        let mut sets: Vec<&OrderSet> = orders.iter().collect();
        sets.sort_by_key(|set| set.player);
        for set in sets {
            match self.staged_orders(set.player, set) {
                Ok((after, set_events)) => {
                    *self = after;
                    events.extend(set_events);
                }
                Err(error) => rejected.push((set.player, error)),
            }
        }
        self.turn = self.turn.saturating_add(1);
        TurnReport {
            turn,
            events,
            rejected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Event;
    use crate::region::ActionError;
    use crate::test_support::{ME, YOU, contested, p, two_regions};

    #[test]
    fn resolution_does_not_depend_on_input_order() {
        let (state, a, b) = two_regions();
        let grow_a = state.grow_into(a, p(1)).expect("A's neighbour");
        let grow_b = state.grow_into(b, p(4)).expect("B's neighbour");
        let orders_a = OrderSet {
            player: ME,
            turn: state.turn(),
            orders: vec![grow_a],
        };
        let orders_b = OrderSet {
            player: YOU,
            turn: state.turn(),
            orders: vec![grow_b],
        };

        let mut first = state.clone();
        let report_first = first.resolve_turn(&[orders_a.clone(), orders_b.clone()]);
        let mut second = state;
        let report_second = second.resolve_turn(&[orders_b, orders_a]);

        assert_eq!(first, second);
        assert_eq!(report_first, report_second);
        assert_eq!(
            report_first.events,
            vec![
                Event::RegionGrew {
                    region: a,
                    from: p(2),
                    to: p(1),
                    player: ME,
                },
                Event::RegionGrew {
                    region: b,
                    from: p(3),
                    to: p(4),
                    player: YOU,
                },
            ]
        );
    }

    #[test]
    fn a_contested_parcel_goes_to_the_lower_player() {
        let (state, a, b) = contested();
        let grab_a = state.grow_into(a, p(2)).expect("A's neighbour");
        let grab_b = state.grow_into(b, p(2)).expect("B's neighbour");
        let orders_a = OrderSet {
            player: ME,
            turn: state.turn(),
            orders: vec![grab_a],
        };
        let orders_b = OrderSet {
            player: YOU,
            turn: state.turn(),
            orders: vec![grab_b],
        };

        // The higher player's set is listed first, but ME resolves first.
        let mut forward = state.clone();
        let report = forward.resolve_turn(&[orders_b.clone(), orders_a.clone()]);
        assert_eq!(forward.owner(p(2)), Some(a));
        assert_eq!(report.rejected, vec![(YOU, ActionError::Taken(p(2)))]);

        let mut backward = state;
        let _ = backward.resolve_turn(&[orders_a, orders_b]);
        assert_eq!(forward, backward);
    }

    #[test]
    fn a_set_for_the_wrong_turn_is_reported_and_ignored() {
        let (mut state, a, _) = two_regions();
        let grow = state.grow_into(a, p(1)).expect("A's neighbour");
        let before = state.clone();
        let set = OrderSet {
            player: ME,
            turn: state.turn() + 1,
            orders: vec![grow],
        };
        let report = state.resolve_turn(&[set]);
        assert_eq!(report.turn, before.turn());
        assert!(report.events.is_empty());
        assert_eq!(
            report.rejected,
            vec![(
                ME,
                ActionError::WrongTurn {
                    expected: before.turn(),
                    got: before.turn() + 1,
                },
            )]
        );
        assert_eq!(state.owner(p(1)), before.owner(p(1)));
        assert_eq!(state.turn(), before.turn() + 1);
    }

    #[test]
    fn replaying_the_same_orders_reproduces_the_hash() {
        let (state, a, b) = two_regions();
        let start_hash = state.state_hash();
        let mut live = state.clone();
        let mut replay = state;

        let turn_one = vec![
            OrderSet {
                player: ME,
                turn: live.turn(),
                orders: vec![live.grow_into(a, p(1)).expect("A's neighbour")],
            },
            OrderSet {
                player: YOU,
                turn: live.turn(),
                orders: vec![live.grow_into(b, p(4)).expect("B's neighbour")],
            },
        ];
        assert_eq!(live.resolve_turn(&turn_one), replay.resolve_turn(&turn_one));
        assert_eq!(live.state_hash(), replay.state_hash());
        assert_ne!(live.state_hash(), start_hash);

        let turn_two = vec![OrderSet {
            player: ME,
            turn: live.turn(),
            orders: vec![live.grow_into(a, p(0)).expect("A's neighbour")],
        }];
        assert_eq!(live.resolve_turn(&turn_two), replay.resolve_turn(&turn_two));
        assert_eq!(live.state_hash(), replay.state_hash());
    }
}
