//! Connects this peer to the others in a room.
//!
//! A [`Network`] finds peers with the signaling server, connects to them, learns who they
//! are, and passes messages. Which peers it connects to is up to its [`mesh`], and depends
//! on the [`Topology`].
//!
//! What happens arrives on a [`NetworkHandler`], and messages on a [`ChannelHandler`] for each
//! channel.
//!
//! # Example
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use bytes::Bytes;
//! use crypto::peer_key::PeerKey;
//! use network::{
//!     ChannelConfig, ChannelHandler, Config, Network, NetworkHandler, PeerAddress, Room, SessionId,
//! };
//!
//! const CHAT: ChannelConfig = ChannelConfig::reliable(100, "chat");
//!
//! struct Chat;
//!
//! impl NetworkHandler for Chat {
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
//! let network = Network::builder(config).channel(&CHAT, Chat).start(Chat)?;
//! // Later:
//! for peer in network.table().peers() {
//!     let _ = network.send(peer, CHAT.id, Bytes::from_static(b"hello"));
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
mod driver;
mod error;
mod gate;
mod handler;
mod introduction;
mod network;
mod runtime;
#[cfg(test)]
mod testing;
mod wire;

pub use config::Config;
pub use error::{Error, PeerError, Result};
pub use handler::{ChannelHandler, NetworkHandler};
pub use mesh::{Path, PeerTable, Topology};
pub use network::{Builder, Network, NetworkSender};
pub use peer::{PeerAddress, SessionId};
pub use signaling::Room;
pub use transport_rtc::{ChannelConfig, IceServer, Reliability};
