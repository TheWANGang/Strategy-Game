//! Confirms the public traits can be implemented by a local backend.

use transport::{
    DtlsFingerprint, HandshakeMessage, HandshakePort, IceConnectionState, IceServer,
    MessageChannel, PeerSession, Result, RtcConfig, SessionDescription, SignalingMessage,
    SignalingSocket, Transport,
};

#[derive(Debug)]
struct FakeTransport;

#[derive(Debug)]
struct FakeSession;

#[derive(Debug)]
struct FakeChannel;

#[derive(Debug)]
struct FakeSocket;

#[derive(Debug)]
struct FakeHandshake;

impl Transport for FakeTransport {
    type Signaling = FakeSocket;
    type Session = FakeSession;

    async fn connect_signaling(&self, _url: &str) -> Result<Self::Signaling> {
        Ok(FakeSocket)
    }

    async fn open_session(&self, _config: &RtcConfig) -> Result<Self::Session> {
        Ok(FakeSession)
    }
}

impl PeerSession for FakeSession {
    type Channel = FakeChannel;

    async fn offer<H: HandshakePort>(&self, handshake: &mut H) -> Result<Self::Channel> {
        handshake
            .send(HandshakeMessage::Offer(SessionDescription::offer("v=0")))
            .await?;
        Ok(FakeChannel)
    }

    async fn answer<H: HandshakePort>(&self, handshake: &mut H) -> Result<Self::Channel> {
        let _ = handshake.recv().await?;
        handshake
            .send(HandshakeMessage::Answer(SessionDescription::answer("v=0")))
            .await?;
        Ok(FakeChannel)
    }

    async fn local_fingerprint(&self) -> Result<DtlsFingerprint> {
        Ok(DtlsFingerprint::new("sha-256 00"))
    }

    async fn remote_fingerprint(&self) -> Result<DtlsFingerprint> {
        Ok(DtlsFingerprint::new("sha-256 11"))
    }

    async fn ice_connection_state(&self) -> IceConnectionState {
        IceConnectionState::Connected
    }

    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

impl MessageChannel for FakeChannel {
    fn label(&self) -> &str {
        transport::DATA_CHANNEL_LABEL
    }

    async fn send(&self, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }

    async fn recv(&self) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }

    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

impl SignalingSocket for FakeSocket {
    async fn send(&self, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }

    async fn recv(&self) -> Result<SignalingMessage> {
        Ok(SignalingMessage::Closed)
    }

    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

impl HandshakePort for FakeHandshake {
    async fn send(&mut self, _message: HandshakeMessage) -> Result<()> {
        Ok(())
    }

    async fn recv(&mut self) -> Result<HandshakeMessage> {
        Ok(HandshakeMessage::Offer(SessionDescription::offer("v=0")))
    }
}

#[test]
fn fake_backend_implements_transport() {
    fn assert_transport<T: Transport>() {}
    fn assert_handshake<T: HandshakePort>() {}
    assert_transport::<FakeTransport>();
    assert_handshake::<FakeHandshake>();
    let _ = IceServer::stun(["stun:stun.example:3478"]).expect("stun");
}
