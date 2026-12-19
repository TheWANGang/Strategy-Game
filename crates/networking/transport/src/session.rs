//! Peer sessions and the platform [`Transport`] entry point.
//!
//! A session owns one handshake toward one remote peer. `mesh` chooses
//! offerer or answerer, supplies a [`HandshakePort`], and receives a
//! [`MessageChannel`] when the `sg` channel is open. ICE gathering, SDP, and
//! DTLS run inside the backend.

use std::future::Future;

use crate::channel::MessageChannel;
use crate::config::RtcConfig;
use crate::error::Result;
use crate::handshake::{DtlsFingerprint, HandshakePort};
use crate::signaling::SignalingSocket;

pub use crate::channel::DATA_CHANNEL_LABEL;

/// ICE connection state for a peer session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IceConnectionState {
    /// Gathering has not started.
    New,
    /// Checks are in progress.
    Checking,
    /// A usable pair has been found.
    Connected,
    /// Checks finished and a usable pair remains.
    Completed,
    /// No usable pair was found.
    Failed,
    /// The connection was lost after connecting.
    Disconnected,
    /// The session is closed.
    Closed,
}

impl IceConnectionState {
    /// Whether ICE is connected or completed.
    ///
    /// The mesh treats a remote peer as Direct only when this is true, the
    /// `sg` channel is open, and `Hello` has succeeded.
    #[must_use]
    pub fn is_connected(self) -> bool {
        matches!(self, Self::Connected | Self::Completed)
    }

    /// Whether ICE can no longer become connected without a new handshake.
    #[must_use]
    pub fn is_failed(self) -> bool {
        matches!(self, Self::Failed | Self::Closed)
    }
}

/// Platform transport used by `mesh`.
///
/// Native and browser crates each provide one implementation. `mesh` is
/// generic over this trait.
#[cfg_attr(not(target_arch = "wasm32"), trait_variant::make(Send))]
pub trait Transport {
    /// Signaling socket type produced by this backend.
    type Signaling: SignalingSocket;
    /// Peer session type produced by this backend.
    type Session: PeerSession;

    /// Connect to the signaling server at `url` (`ws:` or `wss:`).
    fn connect_signaling(&self, url: &str) -> impl Future<Output = Result<Self::Signaling>>;

    /// Open a peer session configured with `config`.
    ///
    /// The session has not started a handshake. `mesh` calls
    /// [`PeerSession::offer`] or [`PeerSession::answer`] next.
    fn open_session(&self, config: &RtcConfig) -> impl Future<Output = Result<Self::Session>>;
}

/// One handshake and `sg` channel toward a single remote peer.
///
/// The offerer creates the data channel as part of [`Self::offer`]. The
/// answerer accepts the remote channel as part of [`Self::answer`]. Both
/// methods exchange handshake messages through `handshake` until the channel
/// is open, or until ICE fails.
///
/// Candidates that arrive before the remote description is applied are
/// buffered by the backend.
#[cfg_attr(not(target_arch = "wasm32"), trait_variant::make(Send))]
pub trait PeerSession {
    /// Channel type yielded when the handshake succeeds.
    type Channel: MessageChannel;

    /// Run the offerer handshake and return the open `sg` channel.
    ///
    /// The backend creates the reliable ordered `sg` channel, emits an offer
    /// and trickle candidates on `handshake`, and applies the remote answer
    /// and candidates from `handshake`.
    fn offer<H: HandshakePort>(
        &self,
        handshake: &mut H,
    ) -> impl Future<Output = Result<Self::Channel>>;

    /// Run the answerer handshake and return the open `sg` channel.
    ///
    /// The backend waits for a remote offer on `handshake`, emits an answer
    /// and trickle candidates, and accepts the remote `sg` channel. A channel
    /// whose label is not [`DATA_CHANNEL_LABEL`] fails with
    /// [`crate::Error::UnexpectedDataChannel`].
    fn answer<H: HandshakePort>(
        &self,
        handshake: &mut H,
    ) -> impl Future<Output = Result<Self::Channel>>;

    /// SHA-256 fingerprint of the local DTLS certificate.
    ///
    /// Available after the local description exists. `Hello` sends this value.
    fn local_fingerprint(&self) -> impl Future<Output = Result<DtlsFingerprint>>;

    /// SHA-256 fingerprint of the remote DTLS certificate negotiated on this
    /// session.
    ///
    /// `Hello` is accepted only when the claimed fingerprint matches this
    /// value.
    fn remote_fingerprint(&self) -> impl Future<Output = Result<DtlsFingerprint>>;

    /// Current ICE connection state.
    fn ice_connection_state(&self) -> impl Future<Output = IceConnectionState>;

    /// Close the session and its channel.
    ///
    /// Closing an already closed session succeeds.
    fn close(&self) -> impl Future<Output = Result<()>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ice_connected_states() {
        assert!(IceConnectionState::Connected.is_connected());
        assert!(IceConnectionState::Completed.is_connected());
        assert!(!IceConnectionState::Checking.is_connected());
        assert!(IceConnectionState::Failed.is_failed());
        assert!(IceConnectionState::Closed.is_failed());
    }
}
