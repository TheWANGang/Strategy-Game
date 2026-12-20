//! Native backend for the `transport` abstraction.
//!
//! This crate is the shim between the native `webrtc` stack, a native
//! WebSocket client, and the traits in `transport`. `mesh` never depends on
//! this crate; the native app constructs [`NativeTransport`] and hands it over.

#![warn(missing_docs)]

/// Native `sg` data channel.
mod channel;
/// Native peer sessions and the [`NativeTransport`] entry point.
mod session;
/// Native signaling WebSocket.
mod signaling;

pub use session::{NativeSession, NativeTransport};
pub use signaling::NativeSignaling;
