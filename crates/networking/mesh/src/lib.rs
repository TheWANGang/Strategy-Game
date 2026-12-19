//! Transport-generic mesh client.
//!
//! [`Mesh`] advertises into a signaling room, opens `sg` links, runs `Hello`, gossips
//! neighbors, and relays ICE and application bytes. It is generic over
//! [`transport::Transport`] and a [`Clock`].
//!
//! Spec: [docs/net](../../../../docs/net/README.md).

#![warn(missing_docs)]

mod clock;
mod config;
mod error;
mod event;
mod graph;
mod handshake;
mod id;
mod mesh;
mod seen;
mod wire;

pub use clock::Clock;
#[cfg(not(target_arch = "wasm32"))]
pub use clock::StdClock;
pub use config::MeshConfig;
pub use error::{Error, Result};
pub use event::{Event, PeerStatus};
pub use id::PeerId;
pub use mesh::Mesh;
pub use protocol;
pub use transport;
