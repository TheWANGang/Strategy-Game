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
