//! Decides which peers this one connects to, and knows who is connected to whom.
//!
//! What a [`Mesh`] aims for is a [`Topology`]: reach a leader, keep a few connections, or
//! connect to everybody. Peers tell each other whom they are connected to, so each has a
//! [`PeerTable`] with the paths to all others.
//!
//! **It does not make connections.** It asks its [`MeshHandler`] for them, with an
//! [`Attempt`] for each, and uses only its own [`CHANNEL`] on them. How peers find each
//! other, connect and prove who they are is up to the code that uses this crate.
//!
//! # Example
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use crypto::peer_key::PeerKey;
//! use mesh::{Attempt, Config, Mesh, MeshHandler};
//! use peer::SessionId;
//! # async fn connect_to(_: peer::PeerAddress) -> transport_rtc::Peer { unimplemented!() }
//! # async fn negotiate(_: &transport_rtc::Peer) {}
//!
//! struct Connector;
//!
//! impl MeshHandler for Connector {
//!     fn on_dial(&self, attempt: Attempt) {
//!         tokio::spawn(async move {
//!             let connection = connect_to(attempt.peer()).await;
//!             attempt.open(&connection).await?;
//!             // Offer, answer, candidates, and who the other peer is.
//!             negotiate(&connection).await;
//!             attempt.proven();
//!             attempt.closed().await;
//!             Ok::<_, transport_rtc::Error>(())
//!         });
//!     }
//! }
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let key = Arc::new(PeerKey::generate()?);
//! let mesh = Mesh::start(Config::new("room", key, SessionId::now()), Connector)?;
//! mesh.set_online(true);
//! mesh.set_peers(vec![/* from wherever peers are found */]);
//! # Ok(())
//! # }
//! ```
//!
//! The rules are in this crate's `README.md`.

#![warn(missing_docs)]
// On the web everything stays on one thread.
#![cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod attempt;
mod config;
mod controller;
mod driver;
mod error;
mod handler;
mod mesh;
mod random;
mod record;
mod runtime;
mod table;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod wire;

pub use attempt::Attempt;
pub use config::{Config, Topology};
pub use controller::{AttemptId, Refusal};
pub use error::{CloseReason, Error, Result};
pub use handler::MeshHandler;
pub use mesh::{Mesh, MeshHandle};
pub use table::{Path, PeerTable};

use transport_rtc::ChannelConfig;

/// The data channel this crate uses. No other subsystem may use its id.
///
/// The label is not sent to the other peer. A version that cannot talk to this one needs
/// another id too.
pub const CHANNEL: ChannelConfig = ChannelConfig::reliable(1, "mesh/v1");

/// How many peers a table holds at most.
pub const MAX_PEERS: usize = 256;
