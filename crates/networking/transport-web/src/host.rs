//! Host stub so `transport-web` type-checks outside the browser.

use transport::{
    DtlsFingerprint, HandshakePort, IceConnectionState, MessageChannel, PeerSession, Result,
    RtcConfig, SignalingMessage, SignalingSocket, Transport,
};

/// Error returned by every host stub method that needs a browser.
fn unavailable() -> transport::Error {
    transport::Error::Backend("transport-web requires wasm32".into())
}

/// Browser [`Transport`] stub used when the crate is built for a host target.
#[derive(Debug, Default, Clone, Copy)]
pub struct WebTransport;

/// Host stub for a browser signaling socket.
#[derive(Debug)]
pub struct WebSignaling;

/// Host stub for a browser peer session.
#[derive(Debug)]
pub struct WebSession;

/// Host stub for a browser data channel.
#[derive(Debug)]
pub struct WebChannel;

impl Transport for WebTransport {
    /// Host stub signaling socket.
    type Signaling = WebSignaling;
    /// Host stub peer session.
    type Session = WebSession;

    /// Host stub: the browser backend is unavailable.
    async fn connect_signaling(&self, _url: &str) -> Result<Self::Signaling> {
        Err(unavailable())
    }

    /// Host stub: the browser backend is unavailable.
    async fn open_session(&self, _config: &RtcConfig) -> Result<Self::Session> {
        Err(unavailable())
    }
}

impl SignalingSocket for WebSignaling {
    /// Host stub: the browser backend is unavailable.
    async fn send(&self, _bytes: &[u8]) -> Result<()> {
        Err(unavailable())
    }

    /// Host stub: the browser backend is unavailable.
    async fn recv(&self) -> Result<SignalingMessage> {
        Err(unavailable())
    }

    /// Host stub close succeeds without a socket.
    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

impl PeerSession for WebSession {
    /// Host stub data channel.
    type Channel = WebChannel;

    /// Host stub: the browser backend is unavailable.
    async fn offer<H: HandshakePort>(&self, _handshake: &mut H) -> Result<Self::Channel> {
        Err(unavailable())
    }

    /// Host stub: the browser backend is unavailable.
    async fn answer<H: HandshakePort>(&self, _handshake: &mut H) -> Result<Self::Channel> {
        Err(unavailable())
    }

    /// Host stub: the browser backend is unavailable.
    async fn local_fingerprint(&self) -> Result<DtlsFingerprint> {
        Err(unavailable())
    }

    /// Host stub: the browser backend is unavailable.
    async fn remote_fingerprint(&self) -> Result<DtlsFingerprint> {
        Err(unavailable())
    }

    /// Host stub sessions are always closed.
    async fn ice_connection_state(&self) -> IceConnectionState {
        IceConnectionState::Closed
    }

    /// Host stub close succeeds without a session.
    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

impl MessageChannel for WebChannel {
    /// Mesh data channel label.
    fn label(&self) -> &str {
        transport::DATA_CHANNEL_LABEL
    }

    /// Host stub: the browser backend is unavailable.
    async fn send(&self, _bytes: &[u8]) -> Result<()> {
        Err(unavailable())
    }

    /// Host stub channels are already closed.
    async fn recv(&self) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }

    /// Host stub close succeeds without a channel.
    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_stub_types_exist() {
        let _ = WebTransport;
        let _ = IceConnectionState::Closed;
    }
}
