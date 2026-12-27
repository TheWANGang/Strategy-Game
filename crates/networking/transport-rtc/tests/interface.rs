//! Code above this crate can be generic over the interface, and tested with a fake.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use bytes::Bytes;
use transport_rtc::{
    ChannelConfig, ChannelHandler, DataChannel, Error, Fingerprints, IceCandidate, PeerConfig,
    PeerConnection, PeerHandler, PeerState, Result, SessionDescription,
};

/// A peer whose channels return every message at once.
struct FakePeer;

#[derive(Clone)]
struct FakeChannel {
    config: ChannelConfig,
    handler: Arc<dyn ChannelHandler>,
}

impl PeerConnection for FakePeer {
    type Channel = FakeChannel;

    async fn connect(_: &PeerConfig, handler: impl PeerHandler) -> Result<Self> {
        handler.on_state(PeerState::Connected);
        Ok(Self)
    }

    async fn open_channel(
        &self,
        config: &ChannelConfig,
        handler: impl ChannelHandler,
    ) -> Result<FakeChannel> {
        Ok(FakeChannel {
            config: *config,
            handler: Arc::new(handler),
        })
    }

    async fn create_offer(&self) -> Result<SessionDescription> {
        Ok(SessionDescription::offer("fake"))
    }

    async fn accept_offer(&self, _: SessionDescription) -> Result<SessionDescription> {
        Ok(SessionDescription::answer("fake"))
    }

    async fn accept_answer(&self, _: SessionDescription) -> Result<()> {
        Ok(())
    }

    async fn add_ice_candidate(&self, _: IceCandidate) -> Result<()> {
        Err(Error::Closed)
    }

    fn fingerprints(&self) -> Result<Fingerprints> {
        Ok(Fingerprints {
            local: [1; 32],
            remote: [2; 32],
        })
    }

    fn state(&self) -> PeerState {
        PeerState::Connected
    }

    async fn close(&self) {}
}

impl DataChannel for FakeChannel {
    fn config(&self) -> &ChannelConfig {
        &self.config
    }

    fn is_open(&self) -> bool {
        true
    }

    fn send(&self, message: Bytes) -> Result<()> {
        self.handler.on_message(message);
        Ok(())
    }

    fn buffered_amount(&self) -> usize {
        0
    }

    fn close(&self) {}
}

#[derive(Clone, Default)]
struct Received(Arc<Mutex<Vec<Bytes>>>);

impl ChannelHandler for Received {
    fn on_message(&self, message: Bytes) {
        self.0.lock().unwrap().push(message);
    }
}

impl PeerHandler for Received {
    fn on_ice_candidate(&self, _: IceCandidate) {}
    fn on_state(&self, _: PeerState) {}
}

/// Stands for a layer above, which does not name a backend.
async fn greet<P: PeerConnection>(received: Received) -> Result<P::Channel> {
    let peer = P::connect(&PeerConfig::default(), received.clone()).await?;
    let channel = peer
        .open_channel(&ChannelConfig::reliable(1, "greetings"), received)
        .await?;
    channel.send(Bytes::from_static(b"hello"))?;
    Ok(channel)
}

#[tokio::test]
async fn a_fake_can_stand_in() {
    let received = Received::default();
    // Spawning also checks that the futures are `Send`.
    let channel = tokio::spawn(greet::<FakePeer>(received.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(channel.config().label, "greetings");
    assert_eq!(*received.0.lock().unwrap(), ["hello"]);
}

#[tokio::test]
async fn the_real_peer_fits_the_same_code() {
    let result = tokio::spawn(greet::<transport_rtc::Peer>(Received::default())).await;
    // Its channel is not open yet, so the greeting is refused.
    assert!(matches!(
        result.unwrap().map(|_| ()),
        Err(Error::InvalidState(_))
    ));
}
