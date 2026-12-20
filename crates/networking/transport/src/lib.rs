//! Transport abstraction for the mesh.
//!
//! `mesh` programs against this crate. It never names a WebRTC stack or a
//! WebSocket library. Native backends live in `transport-native`. Browser
//! backends live in `transport-web`. Those crates translate this API onto the
//! platform `RTCPeerConnection` and `WebSocket`.
//!
//! The abstraction has three parts:
//!
//! - [`Transport`]: open a signaling socket, or open a peer session.
//! - [`SignalingSocket`]: binary messages to the signaling server.
//! - [`PeerSession`]: run the offerer or answerer handshake through a
//!   [`HandshakePort`], then yield a [`MessageChannel`] for `sg` frames.
//!
//! Handshake payloads are [`HandshakeMessage`] values (offer, answer,
//! candidate). `mesh` moves those over signaling or `IceRelay`. Session
//! setup, ICE, and DTLS stay inside the backend.
//!
//! On native targets the traits require `Send` futures. On `wasm32` they omit
//! `Send`, because browser handles are local to the JS thread.
//!
//! Spec: [docs/net/transport.md](../../../../docs/net/transport.md).

#![warn(missing_docs)]

/// Reliable ordered message channel for one peer link.
mod channel;
/// STUN-only session configuration.
mod config;
/// Transport errors shared by every backend.
mod error;
/// Handshake payloads exchanged before a peer channel is usable.
mod handshake;
/// Peer sessions and the platform [`Transport`] entry point.
mod session;
/// Signaling socket.
mod signaling;

pub use channel::MessageChannel;
pub use config::{IceServer, RtcConfig};
pub use error::{Error, Result};
pub use handshake::{
    DtlsFingerprint, HandshakeMessage, HandshakePort, IceCandidate, SdpType, SessionDescription,
    fingerprint_from_sdp,
};
pub use session::{DATA_CHANNEL_LABEL, IceConnectionState, PeerSession, Transport};
pub use signaling::{SignalingMessage, SignalingSocket};
