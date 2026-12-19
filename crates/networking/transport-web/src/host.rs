//! Host stub so `transport-web` type-checks outside the browser.

use transport::{
    DtlsFingerprint, HandshakePort, IceConnectionState, MessageChannel, PeerSession, Result,
    RtcConfig, SignalingMessage, SignalingSocket, Transport,
};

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
    type Signaling = WebSignaling;
    type Session = WebSession;

    async fn connect_signaling(&self, _url: &str) -> Result<Self::Signaling> {
        Err(unavailable())
    }

    async fn open_session(&self, _config: &RtcConfig) -> Result<Self::Session> {
        Err(unavailable())
    }
}

impl SignalingSocket for WebSignaling {
    async fn send(&self, _bytes: &[u8]) -> Result<()> {
        Err(unavailable())
    }

    async fn recv(&self) -> Result<SignalingMessage> {
        Err(unavailable())
    }

    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

impl PeerSession for WebSession {
    type Channel = WebChannel;

    async fn offer<H: HandshakePort>(&self, _handshake: &mut H) -> Result<Self::Channel> {
        Err(unavailable())
    }

    async fn answer<H: HandshakePort>(&self, _handshake: &mut H) -> Result<Self::Channel> {
        Err(unavailable())
    }

    async fn local_fingerprint(&self) -> Result<DtlsFingerprint> {
        Err(unavailable())
    }

    async fn remote_fingerprint(&self) -> Result<DtlsFingerprint> {
        Err(unavailable())
    }

    async fn ice_connection_state(&self) -> IceConnectionState {
        IceConnectionState::Closed
    }

    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

impl MessageChannel for WebChannel {
    fn label(&self) -> &str {
        transport::DATA_CHANNEL_LABEL
    }

    async fn send(&self, _bytes: &[u8]) -> Result<()> {
        Err(unavailable())
    }

    async fn recv(&self) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }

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
