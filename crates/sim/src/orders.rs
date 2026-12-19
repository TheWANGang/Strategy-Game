//! Sealed order sets: one player's whole intent for one turn.

use crate::encode::{put_len, put_u8, put_u32};
use crate::event::Event;
use crate::region::{Action, ActionError, GameState, PlayerId};

/// A player's sealed orders for one turn.
///
/// A set is all-or-nothing: if any action is illegal, the whole set is refused
/// and none of it applies. Keeping a turn's intent together is what lets a
/// player plan an action that depends on an earlier one in the same set, while
/// every action is still checked against the state the earlier ones produce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderSet {
    /// The seat that submitted the set.
    pub player: PlayerId,
    /// The turn the set is for.
    pub turn: u32,
    /// The actions, in the order they were planned.
    pub orders: Vec<Action>,
}

impl OrderSet {
    /// Appends the canonical encoding: player, turn, then each action in order.
    pub fn encode(&self, out: &mut Vec<u8>) {
        put_u8(out, b'O');
        put_u8(out, self.player.0);
        put_u32(out, self.turn);
        put_len(out, self.orders.len());
        for action in &self.orders {
            action.encode(out);
        }
    }
}

impl GameState {
    /// Checks `set` for `player` against this state, as if its actions were
    /// applied in order.
    ///
    /// # Errors
    /// Returns the first problem: the set names another player or turn, or an
    /// action is illegal after the actions before it in the set.
    pub fn check_orders(&self, player: PlayerId, set: &OrderSet) -> Result<(), ActionError> {
        self.staged_orders(player, set).map(|_| ())
    }

    /// Applies `set` to a copy of the state, returning the copy and its events.
    ///
    /// The real state is untouched, so a set that fails halfway leaves nothing
    /// behind. This is the one place that decides what a legal set is; both
    /// [`GameState::check_orders`] and turn resolution use it.
    pub(crate) fn staged_orders(
        &self,
        player: PlayerId,
        set: &OrderSet,
    ) -> Result<(Self, Vec<Event>), ActionError> {
        if set.player != player {
            return Err(ActionError::WrongPlayer {
                expected: player,
                got: set.player,
            });
        }
        let turn = self.turn();
        if set.turn != turn {
            return Err(ActionError::WrongTurn {
                expected: turn,
                got: set.turn,
            });
        }
        let mut after = self.clone();
        let mut events = Vec::with_capacity(set.orders.len());
        for action in &set.orders {
            events.push(after.apply(player, action)?);
        }
        Ok((after, events))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::{ParcelId, RegionId};
    use crate::test_support::{ME, YOU, p, two_regions};

    #[test]
    fn encoding_is_canonical() {
        let set = OrderSet {
            player: PlayerId(1),
            turn: 2,
            orders: vec![
                Action::Grow {
                    region: RegionId(3),
                    from: ParcelId(4),
                    via: 5,
                },
                Action::Shrink {
                    region: RegionId(6),
                    parcel: ParcelId(7),
                },
            ],
        };
        let mut out = Vec::new();
        set.encode(&mut out);
        assert_eq!(
            out,
            vec![
                b'O', 1, 2, 0, 0, 0, 2, 0, 0, 0, // tag, player, turn, count
                0, 3, 0, 0, 0, 4, 0, 0, 0, 5, 0, // grow: tag, region, from, via
                1, 6, 0, 0, 0, 7, 0, 0, 0, // shrink: tag, region, parcel
            ]
        );
    }

    #[test]
    fn a_set_is_checked_after_its_earlier_actions() {
        let (mut state, a, _) = two_regions();
        let first = state.grow_into(a, p(1)).expect("neighbour");
        let second = Action::Grow {
            region: a,
            from: p(1),
            via: 0,
        };
        // On its own the second action is illegal: parcel 1 is not A's yet.
        assert_eq!(state.apply(ME, &second), Err(ActionError::NotOwned(p(1))));
        let set = OrderSet {
            player: ME,
            turn: state.turn(),
            orders: vec![first, second],
        };
        assert_eq!(state.check_orders(ME, &set), Ok(()));
        let report = state.resolve_turn(&[set]);
        assert!(report.rejected.is_empty());
        assert_eq!(state.owner(p(0)), Some(a));
    }

    #[test]
    fn an_illegal_action_refuses_the_whole_set() {
        let (mut state, a, _) = two_regions();
        let before = state.clone();
        // Parcel 3 belongs to B.
        let set = OrderSet {
            player: ME,
            turn: state.turn(),
            orders: vec![Action::Grow {
                region: a,
                from: p(2),
                via: 1,
            }],
        };
        assert_eq!(state.check_orders(ME, &set), Err(ActionError::Taken(p(3))));
        let report = state.resolve_turn(&[set]);
        assert_eq!(report.rejected.len(), 1);
        assert!(report.events.is_empty());
        // Only the turn counter moved.
        assert_eq!(state.turn(), before.turn() + 1);
    }

    #[test]
    fn a_set_must_name_the_checking_player_and_turn() {
        let (state, _, _) = two_regions();
        let set = OrderSet {
            player: ME,
            turn: state.turn(),
            orders: Vec::new(),
        };
        assert_eq!(
            state.check_orders(YOU, &set),
            Err(ActionError::WrongPlayer {
                expected: YOU,
                got: ME,
            })
        );
        let late = OrderSet {
            player: ME,
            turn: state.turn() + 1,
            orders: Vec::new(),
        };
        assert_eq!(
            state.check_orders(ME, &late),
            Err(ActionError::WrongTurn {
                expected: state.turn(),
                got: state.turn() + 1,
            })
        );
    }
}
