//! Native backend for the `transport` abstraction.
//!
//! This crate is the shim between the native `webrtc` stack, a native
//! WebSocket client, and the traits in `transport`. `mesh` never depends on
//! this crate; the native app constructs [`NativeTransport`] and hands it over.

#![warn(missing_docs)]

mod channel;
mod session;
mod signaling;

pub use session::{NativeSession, NativeTransport};
pub use signaling::NativeSignaling;
