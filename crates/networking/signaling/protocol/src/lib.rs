//! The messages between a peer and the signaling server.
//!
//! [`v1`] is generated from `proto/signaling/v1/signaling.proto`. Each binary WebSocket
//! message is one [`v1::ClientMessage`] or [`v1::ServerMessage`].
//!
//! The rules for both sides are in this crate's `README.md`.

#![warn(missing_docs)]

pub use prost;

/// Largest payload of a link message, in bytes.
pub const MAX_PAYLOAD_BYTES: usize = 16 * 1024;

/// Longest reason for closing a link, in bytes.
pub const MAX_REASON_BYTES: usize = 256;

/// Longest name of a room, in bytes. The shortest is one byte.
pub const MAX_ROOM_BYTES: usize = 128;

/// Version 1 of the messages.
#[allow(clippy::all, clippy::pedantic, missing_docs)]
pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/signaling.v1.rs"));
}
