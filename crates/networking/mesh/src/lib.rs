//! Keeps the connections between the peers of a room.
//!
//! A [`Mesh`] decides whom to connect to, when to try again, and when to give up. What it
//! aims for is a [`Topology`]: reach a leader, keep a few connections, or connect to
//! everybody. Peers tell each other whom they are connected to, so each has a
//! [`PeerTable`] with the paths to all others.
//!
//! What happens arrives on a [`MeshHandler`], and messages on a [`ChannelHandler`] for each
//! channel.
//!
//! # Example
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use bytes::Bytes;
//! use crypto::peer_key::PeerKey;
//! use mesh::{ChannelConfig, ChannelHandler, Config, Mesh, MeshHandler, PeerAddress};
//! use signaling::{Room, SessionId};
//!
//! const CHAT: ChannelConfig = ChannelConfig::reliable(100, "chat");
//!
//! struct Chat;
//!
//! impl MeshHandler for Chat {
//!     fn on_connected(&self, peer: PeerAddress) {
//!         println!("{} is here", peer.peer);
//!     }
//! }
//!
//! impl ChannelHandler for Chat {
//!     fn on_message(&self, peer: PeerAddress, message: Bytes) {
//!         println!("{}: {message:?}", peer.peer);
//!     }
//! }
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let key = Arc::new(PeerKey::generate()?);
//! let config = Config::new("wss://example.org", Room::new("room")?, key, SessionId::now());
//! let mesh = Mesh::builder(config).channel(&CHAT, Chat).start(Chat)?;
//! // Later:
//! for peer in mesh.table().peers() {
//!     let _ = mesh.send(peer, CHAT.id, Bytes::from_static(b"hello"));
//! }
//! # Ok(())
//! # }
//! ```
//!
//! The rules are in this crate's `README.md`.

#![warn(missing_docs)]
// On the web everything stays on one thread.
#![cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod config;
mod connection;
mod controller;
mod driver;
mod error;
mod gate;
mod handler;
mod introduction;
mod mesh;
mod random;
mod record;
mod runtime;
mod table;
#[cfg(test)]
mod testing;
mod wire;

pub use config::{Config, Topology};
pub use error::{Error, PeerError, Result};
pub use handler::{ChannelHandler, MeshHandler};
pub use mesh::{Builder, Mesh, MeshSender};
pub use signaling::PeerAddress;
pub use table::{Path, PeerTable};
pub use transport_rtc::{ChannelConfig, IceServer, Reliability};

/// The data channel this crate uses. No other subsystem may use its id.
///
/// The label is not sent to the other peer. A version that cannot talk to this one needs
/// another id too.
pub const CHANNEL: ChannelConfig = ChannelConfig::reliable(1, "mesh/v1");

/// How many peers a table holds at most. A room of the signaling server has as many.
pub const MAX_PEERS: usize = 256;
