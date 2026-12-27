//! WebRTC peer connections and data channels, with one interface for native and web.
//!
//! [`Peer`] is one connection to one remote peer, and [`Channel`] is one data channel
//! on it. Both are the backend for the platform being built: the `webrtc` crate
//! natively, and the browser's `RTCPeerConnection` on `wasm32`. They implement
//! [`PeerConnection`] and [`DataChannel`], which code above this crate can be generic
//! over, for example to use a fake in tests.
//!
//! Calls that set a connection up are async and return their result. Everything that
//! happens on its own (candidates, state changes, messages) arrives on a
//! [`PeerHandler`] or a [`ChannelHandler`].
//!
//! The rules both backends keep are in this crate's `README.md`.

#![warn(missing_docs)]

mod fingerprint;
mod interface;
mod negotiation;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

pub use interface::{
    ChannelConfig, ChannelHandler, DataChannel, Error, FINGERPRINT_BYTES, Fingerprints,
    IceCandidate, IceServer, MAX_BUFFERED_BYTES, MAX_CHANNEL_ID, MAX_MESSAGE_BYTES, MaybeSend,
    MaybeSync, PeerConfig, PeerConnection, PeerHandler, PeerState, Reliability, Result, SdpKind,
    SessionDescription,
};
#[cfg(not(target_arch = "wasm32"))]
pub use native::{Channel, Peer};
#[cfg(target_arch = "wasm32")]
pub use web::{Channel, Peer};
