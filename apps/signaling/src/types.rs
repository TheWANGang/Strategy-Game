//! Names and addresses.

use std::sync::Arc;

use crypto::peer_key::PeerId;
use signaling_protocol::{MAX_ROOM_BYTES, v1};

/// The name of a room.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Room(Arc<str>);

impl Room {
    /// Nothing if the name is empty or too long.
    #[must_use]
    pub fn new(name: impl Into<Arc<str>>) -> Option<Self> {
        let name = name.into();
        (1..=MAX_ROOM_BYTES)
            .contains(&name.len())
            .then_some(Self(name))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One run of a peer's program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PeerAddress {
    /// The peer.
    pub peer: PeerId,
    /// Which run it is.
    pub session: u64,
}

impl PeerAddress {
    /// Nothing if the address is missing or not valid.
    pub(crate) fn from_message(address: Option<&v1::PeerAddress>) -> Option<Self> {
        let address = address?;
        let peer = address.peer_id[..].try_into().ok()?;
        Some(Self {
            peer: PeerId::from_bytes(peer).ok()?,
            session: address.session_id,
        })
    }
}

impl From<PeerAddress> for v1::PeerAddress {
    fn from(address: PeerAddress) -> Self {
        Self {
            peer_id: address.peer.to_bytes().to_vec().into(),
            session_id: address.session,
        }
    }
}

/// Names a link, at both of its ends. Random, so that instances need not agree on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LinkId(pub u64);

impl LinkId {
    /// A new one.
    pub(crate) fn random() -> Result<Self, getrandom::Error> {
        getrandom::u64().map(Self)
    }
}
