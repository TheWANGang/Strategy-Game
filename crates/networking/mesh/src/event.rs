//! Events and per-peer status reported to the layer above.

use protocol::v1::AdvertiseRejectReason;

use crate::id::PeerId;

/// Reachability of one remote peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerStatus {
    /// Seen on the peer list or by gossip; handshake not started.
    Signaling,
    /// Offer or answer is in flight.
    Ice,
    /// `sg` is open; `Hello` is incomplete.
    HelloWait,
    /// Hello-complete direct link.
    Direct,
    /// Not direct, but the neighbor graph has a path.
    Relayed,
    /// Not direct and no graph path.
    Unreachable,
}

impl PeerStatus {
    /// Whether the layer above may send application bytes to this peer.
    #[must_use]
    pub fn can_send(self) -> bool {
        matches!(self, Self::Direct | Self::Relayed)
    }
}

/// Notification from the mesh to the layer above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The first `PeerList` arrived. The listed peers are live in the room.
    Joined {
        /// Live peers other than the local peer.
        peers: Vec<PeerId>,
    },
    /// The signaling server rejected the advertisement. The mesh is closed.
    JoinRejected(AdvertiseRejectReason),
    /// The peer became [`PeerStatus::Direct`].
    PeerDirect(PeerId),
    /// The peer became [`PeerStatus::Relayed`].
    PeerRelayed(PeerId),
    /// The peer became [`PeerStatus::Unreachable`].
    PeerUnreachable(PeerId),
    /// A signed topology snapshot changed for this peer.
    TopologyUpdated(PeerId),
    /// A peer's topology snapshot expired and is no longer used for routing.
    TopologyStale(PeerId),
    /// Opaque application bytes from `from`.
    Payload {
        /// Hello-bound sender, or `MsgRelay.origin` for a relayed payload.
        from: PeerId,
        /// Application bytes. The mesh does not interpret them.
        bytes: Vec<u8>,
    },
    /// The signaling WebSocket closed. Existing `sg` links stay up.
    SignalingClosed,
}
