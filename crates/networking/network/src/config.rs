//! Settings.

use std::sync::Arc;

use crypto::peer_key::PeerKey;
use mesh::Topology;
use peer::{PeerAddress, SessionId};
use signaling::Room;
use transport_rtc::IceServer;

/// Settings for a [`Network`](crate::Network). [`Config::new`] has the usual ones.
#[derive(Debug, Clone)]
pub struct Config {
    /// `wss:` URL of the signaling server.
    pub server: String,
    /// The room to meet the other peers in.
    pub room: Room,
    /// This peer's key.
    pub key: Arc<PeerKey>,
    /// This run of the program.
    pub session: SessionId,
    /// STUN and TURN servers.
    pub ice_servers: Vec<IceServer>,
    /// Which connections to aim for.
    pub topology: Topology,
    /// How many paths to a peer [`PeerTable::paths`](crate::PeerTable::paths) returns at
    /// most.
    pub paths: usize,
}

impl Config {
    /// Meet in this room, as this peer, and connect to everybody.
    #[must_use]
    pub fn new(
        server: impl Into<String>,
        room: Room,
        key: Arc<PeerKey>,
        session: SessionId,
    ) -> Self {
        Self {
            server: server.into(),
            room,
            key,
            session,
            ice_servers: Vec::new(),
            topology: Topology::full(),
            paths: 3,
        }
    }

    /// The settings for the mesh. It is named after the room.
    pub(crate) fn mesh(&self) -> mesh::Config {
        mesh::Config {
            name: self.room.as_str().into(),
            key: Arc::clone(&self.key),
            session: self.session,
            topology: self.topology,
            paths: self.paths,
        }
    }

    /// How others know this peer.
    #[must_use]
    pub fn address(&self) -> PeerAddress {
        PeerAddress {
            peer: self.key.id(),
            session: self.session,
        }
    }
}
