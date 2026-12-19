//! Transport-generic mesh client.
//!
//! Joins a signaling room, opens `sg` links, runs `Hello`, gossips neighbors,
//! and relays ICE and application bytes. Generic over [`transport::Transport`].
//! Spec: [docs/net](../../../../docs/net/README.md).

pub use protocol;
pub use transport;
