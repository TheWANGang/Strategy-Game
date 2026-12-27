//! A connection without a network, whose far end the test can play itself.
#![allow(clippy::unwrap_used)]

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Waker};

use bytes::Bytes;
use crypto::peer_key::{PeerId, PeerKey};
use identity::Identity;
use transport_rtc::{
    ChannelConfig, ChannelHandler, DataChannel, Error, Fingerprints, IceCandidate, PeerConfig,
    PeerConnection, PeerHandler, PeerState, Result, SessionDescription,
};

/// One end of a connection with one channel. Nothing in it waits.
#[derive(Clone)]
pub struct FakePeer {
    fingerprints: Result<Fingerprints>,
    channel: FakeChannel,
}

#[derive(Clone, Default)]
pub struct FakeChannel(Arc<State>);

#[derive(Default)]
struct State {
    config: OnceLock<ChannelConfig>,
    handler: OnceLock<Box<dyn ChannelHandler>>,
    open: AtomicBool,
    sent: Mutex<Vec<Bytes>>,
    /// Gets what is sent. Without one, only `sent` does.
    other: OnceLock<FakePeer>,
}

impl FakePeer {
    pub fn new(local: u8, remote: u8) -> Self {
        Self::with(Ok(Fingerprints {
            local: [local; 32],
            remote: [remote; 32],
        }))
    }

    pub fn with(fingerprints: Result<Fingerprints>) -> Self {
        Self {
            fingerprints,
            channel: FakeChannel::default(),
        }
    }

    /// Pass messages between two peers from now on.
    pub fn join(&self, other: &Self) {
        assert!(self.channel.0.other.set(other.clone()).is_ok());
        assert!(other.channel.0.other.set(self.clone()).is_ok());
    }

    fn handler(&self) -> &dyn ChannelHandler {
        &**self.channel.0.handler.get().unwrap()
    }

    pub fn open(&self) {
        self.channel.0.open.store(true, Ordering::SeqCst);
        self.handler().on_open();
    }

    pub fn receive(&self, message: impl Into<Bytes>) {
        self.handler().on_message(message.into());
    }

    pub fn fail(&self, error: Error) {
        self.handler().on_error(error);
    }

    pub fn lose(&self) {
        self.channel.0.open.store(false, Ordering::SeqCst);
        self.handler().on_close();
    }

    pub fn config(&self) -> ChannelConfig {
        *self.channel.0.config.get().unwrap()
    }

    pub fn sent(&self) -> Vec<Bytes> {
        self.channel.0.sent.lock().unwrap().clone()
    }
}

impl PeerConnection for FakePeer {
    type Channel = FakeChannel;

    async fn connect(_: &PeerConfig, _: impl PeerHandler) -> Result<Self> {
        unimplemented!()
    }

    async fn open_channel(
        &self,
        config: &ChannelConfig,
        handler: impl ChannelHandler,
    ) -> Result<FakeChannel> {
        let state = &self.channel.0;
        assert!(state.config.set(*config).is_ok());
        assert!(state.handler.set(Box::new(handler)).is_ok());
        Ok(self.channel.clone())
    }

    async fn create_offer(&self) -> Result<SessionDescription> {
        unimplemented!()
    }

    async fn accept_offer(&self, _: SessionDescription) -> Result<SessionDescription> {
        unimplemented!()
    }

    async fn accept_answer(&self, _: SessionDescription) -> Result<()> {
        unimplemented!()
    }

    async fn add_ice_candidate(&self, _: IceCandidate) -> Result<()> {
        unimplemented!()
    }

    fn fingerprints(&self) -> Result<Fingerprints> {
        self.fingerprints.clone()
    }

    fn state(&self) -> PeerState {
        PeerState::Connected
    }

    async fn close(&self) {}
}

impl DataChannel for FakeChannel {
    fn config(&self) -> &ChannelConfig {
        self.0.config.get().unwrap()
    }

    fn is_open(&self) -> bool {
        self.0.open.load(Ordering::SeqCst)
    }

    fn send(&self, message: Bytes) -> Result<()> {
        if !self.is_open() {
            return Err(Error::Closed);
        }
        self.0.sent.lock().unwrap().push(message.clone());
        if let Some(other) = self.0.other.get() {
            other.receive(message);
        }
        Ok(())
    }

    fn buffered_amount(&self) -> usize {
        0
    }

    fn close(&self) {}
}

/// An exchange that is started, and goes on each time it is polled.
pub struct Exchange<'a>(Pin<Box<dyn Future<Output = identity::Result<PeerId>> + 'a>>);

impl<'a> Exchange<'a> {
    pub fn new(peer: &'a FakePeer, key: &'a PeerKey, expected: Option<PeerId>) -> Self {
        Self::of(open(peer), peer, key, expected)
    }

    pub fn of(
        identity: Identity<FakeChannel>,
        peer: &'a FakePeer,
        key: &'a PeerKey,
        expected: Option<PeerId>,
    ) -> Self {
        Self(Box::pin(identity.exchange(peer, key, expected)))
    }

    /// Go on as far as possible. `None` if it waits for the other peer.
    pub fn go_on(&mut self) -> Option<identity::Result<PeerId>> {
        match self
            .0
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(result) => Some(result),
            Poll::Pending => None,
        }
    }
}

pub fn open(peer: &FakePeer) -> Identity<FakeChannel> {
    let opening = std::pin::pin!(Identity::open(peer));
    match opening.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(identity) => identity.unwrap(),
        Poll::Pending => panic!("opening waits"),
    }
}

/// The bytes of a `Hello`, written out so that a change to the format is noticed.
pub fn hello(id: &[u8], nonce: &[u8]) -> Vec<u8> {
    message(1, &[field(1, id), field(2, nonce)].concat())
}

/// The bytes of a `Proof`.
pub fn proof(signature: &[u8]) -> Vec<u8> {
    message(2, &field(1, signature))
}

fn message(kind: u8, body: &[u8]) -> Vec<u8> {
    field(kind, body)
}

/// A protobuf field that holds bytes. All lengths here fit in one byte.
fn field(number: u8, bytes: &[u8]) -> Vec<u8> {
    let length = u8::try_from(bytes.len()).unwrap();
    assert!(length < 128);
    [&[number << 3 | 2, length], bytes].concat()
}

/// The nonce in a `Hello` that a peer sent.
pub fn nonce_of(hello: &[u8]) -> [u8; 32] {
    hello[hello.len() - 32..].try_into().unwrap()
}
