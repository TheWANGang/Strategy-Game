//! Client of the signaling server: find peers, and swap messages with them until there is
//! a connection.
//!
//! A [`Client`] is one connection to the server. It can advertise this peer in a room, ask
//! who is there, and dial a peer. A dial opens a [`Link`], which carries a few messages
//! for a short time.
//!
//! What happens later arrives on a [`SignalingHandler`], and on a [`LinkHandler`] for each
//! link.
//!
//! The rules are in this crate's `README.md`.

#![warn(missing_docs)]

mod client;
mod driver;
mod error;
mod handler;
mod link;
mod runtime;
mod types;

pub use client::Client;
pub use error::{Error, RejectReason, Result};
pub use handler::{LinkHandler, SignalingHandler};
pub use link::{IncomingLink, Link};
pub use peer::{PeerAddress, SessionId};
pub use signaling_protocol::{MAX_PAYLOAD_BYTES, MAX_REASON_BYTES, MAX_ROOM_BYTES};
pub use types::{ClientConfig, CloseCause, CloseReason, REPLY_TIMEOUT, Room};
