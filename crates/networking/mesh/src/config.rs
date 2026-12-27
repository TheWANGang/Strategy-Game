//! Settings.

use std::sync::Arc;

use crypto::peer_key::{PeerId, PeerKey};
use peer::{PeerAddress, SessionId};

use crate::{Error, Result};

/// Settings for a [`Mesh`](crate::Mesh). [`Config::new`] has the usual ones.
#[derive(Debug, Clone)]
pub struct Config {
    /// What this mesh is called, the same for all its peers. What a peer says in one mesh
    /// counts for nothing in another.
    pub name: Arc<str>,
    /// This peer's key.
    pub key: Arc<PeerKey>,
    /// This run of the program.
    pub session: SessionId,
    /// Which connections to aim for.
    pub topology: Topology,
    /// How many paths to a peer [`PeerTable::paths`](crate::PeerTable::paths) returns at
    /// most.
    pub paths: usize,
}

impl Config {
    /// Take part in this mesh, as this peer, and connect to everybody.
    #[must_use]
    pub fn new(name: impl Into<Arc<str>>, key: Arc<PeerKey>, session: SessionId) -> Self {
        Self {
            name: name.into(),
            key,
            session,
            topology: Topology::full(),
            paths: 3,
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

/// Which connections a peer aims for. Peers of one mesh can have different ones.
///
/// The functions are shorthands for common settings, and any other mix works too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Topology {
    /// Reach this peer: directly, or through another peer if that does not work. `max`
    /// does not hold for a peer that is the leader itself.
    pub leader: Option<PeerId>,
    /// Dial peers until there are this many connections.
    pub min: usize,
    /// Refuse peers that call when there are this many connections. A peer that cannot be
    /// reached any other way, or has few connections itself, is still let in, and another
    /// connection closed if it is not needed. With 0, everybody is refused.
    ///
    /// At least twice `min` leaves room for newcomers.
    pub max: usize,
    /// Dial peers that no path leads to, even with `min` connections, so that the mesh does
    /// not stay in separate parts.
    pub heal: bool,
}

impl Topology {
    /// Connect to the leader, and to others only if the leader cannot be reached.
    ///
    /// Up to 4 connections are accepted, to help others reach the leader.
    #[must_use]
    pub const fn leader(leader: PeerId) -> Self {
        Self {
            leader: Some(leader),
            min: 0,
            max: 4,
            heal: false,
        }
    }

    /// Keep between `min` and `max` connections, and the mesh in one piece.
    #[must_use]
    pub const fn partial(min: usize, max: usize) -> Self {
        Self {
            leader: None,
            min,
            max,
            heal: true,
        }
    }

    /// Connect to everybody.
    #[must_use]
    pub const fn full() -> Self {
        Self::partial(usize::MAX, usize::MAX)
    }

    /// Also reach this leader.
    #[must_use]
    pub const fn with_leader(self, leader: PeerId) -> Self {
        Self {
            leader: Some(leader),
            ..self
        }
    }

    /// Whether these settings make sense.
    pub(crate) fn check(&self) -> Result<()> {
        if self.min > self.max {
            return Err(Error::InvalidConfig(
                "the topology has a minimum above its maximum".into(),
            ));
        }
        Ok(())
    }
}
