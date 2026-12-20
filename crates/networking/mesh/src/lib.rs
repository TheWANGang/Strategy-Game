//! Transport-generic mesh client.
//!
//! [`Mesh`] advertises into a signaling room, opens `sg` links, runs `Hello`, gossips
//! neighbors, and relays ICE and application bytes. It is generic over
//! [`transport::Transport`] and a [`Clock`].
//!
//! Spec: [docs/net](../../../../docs/net/README.md).

#![warn(missing_docs)]

/// Caller-provided message signing and verification.
mod auth;
/// Time source used for mesh timeouts.
mod clock;
/// Advertise and mesh configuration.
mod config;
/// Mesh errors reported to the layer above.
mod error;
/// Events and per-peer status reported to the layer above.
mod event;
/// Local Hello-complete link graph and shortest-path routing.
mod graph;
/// Handshake port that moves ICE messages through in-memory queues.
mod handshake;
/// Peer identity.
mod id;
/// Running mesh client.
mod mesh;
/// Duplicate caches for hop `msg_id` values and relay payloads.
mod seen;
/// Envelope helpers and handshake conversions.
mod wire;

pub use auth::{SignatureError, Signer, Verifier};
pub use clock::Clock;
#[cfg(not(target_arch = "wasm32"))]
pub use clock::StdClock;
pub use config::MeshConfig;
pub use error::{Error, Result};
pub use event::{Event, PeerStatus};
pub use id::PeerId;
pub use mesh::{Mesh, PeerTopology};
pub use protocol;
pub use transport;
