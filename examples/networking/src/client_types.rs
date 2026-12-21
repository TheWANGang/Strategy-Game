use netclient::RestoredGameState;

use crate::demo_action::DemoAction;

/// A completed turn's action bundles for the example's history display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClientActionTurn {
    /// Zero-based turn number.
    pub(crate) turn: u64,
    /// Actions grouped by the player seat that submitted them.
    pub(crate) bundles: Vec<ClientActionBundle>,
}

/// One player's ordered actions in a completed turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClientActionBundle {
    /// Zero-based player seat.
    pub(crate) seat: u32,
    /// Actions in submission order.
    pub(crate) actions: Vec<DemoAction>,
}

/// Application event payloads used by the protobuf-backed demo client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClientAppEvent {
    /// Broadcast a player's display name to connected peers.
    PlayerAlias(String),
    /// Ask one peer for its current game snapshot.
    ClientStateRequest,
    /// Tell a requester that no game snapshot is currently available.
    NoActiveGame,
    /// Supply an authenticated application and networking checkpoint.
    ClientStateSnapshot(Box<ClientGameStateSnapshot>),
}

/// Application history and authenticated networking state for recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClientGameStateSnapshot {
    /// Opaque game identifier.
    pub(crate) game_id: Vec<u8>,
    /// Monotonic per-game revision used to reject stale relayed checkpoints.
    pub(crate) sequence: u64,
    /// Last completed turn, if the game has resolved one.
    pub(crate) last_completed_turn: Option<u64>,
    /// Application-visible action history grouped by turn.
    pub(crate) history: Vec<ClientActionTurn>,
    /// Full networking and generic reducer state for the active game.
    pub(crate) network_state: RestoredGameState<DemoAction, String>,
    /// Signature from the checkpoint referee over the complete snapshot.
    pub(crate) signature: Vec<u8>,
}

impl ClientGameStateSnapshot {
    /// Check that app history, network state, and reducer checkpoint describe
    /// the same next turn.
    pub(crate) fn turn_state_is_consistent(&self) -> bool {
        let expected_turn = match self.last_completed_turn {
            Some(turn) => turn.checked_add(1),
            None => Some(0),
        };
        let Some(expected_turn) = expected_turn else {
            return false;
        };
        if self.network_state.turn_id.0 != expected_turn
            || self.network_state.previous_turn.map(|turn| turn.0) != self.last_completed_turn
        {
            return false;
        }
        self.network_state
            .turn_checkpoint
            .as_ref()
            .is_none_or(|checkpoint| {
                checkpoint.context.game_id.as_bytes() == self.game_id
                    && checkpoint.context.turn_id.0 == expected_turn
                    && checkpoint.previous_turn.map(|turn| turn.0) == self.last_completed_turn
            })
    }
}
