//! Two connected peers prove to each other who they are.
//!
//! Each peer has a key, and its public half is the peer's id (see [`crypto::peer_key`]).
//! Over a data channel of their own, [`CHANNEL`], the two exchange ids, and each signs a
//! challenge from the other. The signatures cover the certificates of the connection, so
//! nobody can sit between them unnoticed.
//!
//! # Example
//!
//! ```
//! use crypto::peer_key::{PeerId, PeerKey};
//! use identity::Identity;
//! use transport_rtc::PeerConnection;
//!
//! async fn meet(peer: &impl PeerConnection, key: &PeerKey, dialed: PeerId) -> identity::Result<()> {
//!     // Like every channel, it is opened before the offer or answer.
//!     let identity = Identity::open(peer).await?;
//!
//!     // ... swap the offer, the answer and the candidates ...
//!
//!     let remote = identity.exchange(peer, key, Some(dialed)).await?;
//!     println!("connected to {remote}");
//!     Ok(())
//! }
//! ```
//!
//! The rules are in this crate's `README.md`.

#![warn(missing_docs)]

mod error;
mod exchange;
mod inbox;
mod wire;

use transport_rtc::ChannelConfig;

pub use error::{Error, Result};
pub use exchange::Identity;

/// The data channel this crate uses. No other subsystem may use its id.
///
/// The label is not sent to the other peer. A version that cannot talk to this one needs
/// another id too.
pub const CHANNEL: ChannelConfig = ChannelConfig::reliable(0, "identity/v1");
