//! How the networking crates name a peer.
//!
//! A [`PeerAddress`] is one running program: the id of its peer, and the [`SessionId`] of
//! this run. The rules are in this crate's `README.md`.

#![warn(missing_docs)]

use crypto::peer_key::PeerId;
use web_time::{SystemTime, UNIX_EPOCH};

/// One run of a peer's program, named by when it started. Later ones are larger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(u64);

impl SessionId {
    /// A session that starts now. Call this once, when the program starts.
    #[must_use]
    pub fn now() -> Self {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Self(u64::try_from(time.as_millis()).unwrap_or(u64::MAX))
    }

    /// A session that started this many milliseconds after the start of 1970.
    #[must_use]
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis)
    }

    /// When the session started, in milliseconds since the start of 1970.
    #[must_use]
    pub const fn as_millis(self) -> u64 {
        self.0
    }
}

/// One run of a peer's program, among all peers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerAddress {
    /// The peer.
    pub peer: PeerId,
    /// Which run of its program. One peer can have several at once.
    pub session: SessionId,
}
