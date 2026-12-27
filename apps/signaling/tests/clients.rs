//! Real clients on the server.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use common::start;
use crypto::peer_key::PeerKey;
use signaling::{
    Client, ClientConfig, CloseCause, CloseReason, Error, IncomingLink, LinkHandler, PeerAddress,
    Room, SessionId, SignalingHandler,
};
use signaling_server::Memory;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{sleep, timeout};

#[derive(Debug)]
enum Seen {
    Incoming(IncomingLink),
    Peers(Vec<PeerAddress>),
}

struct Recorder<T>(UnboundedSender<T>);

impl SignalingHandler for Recorder<Seen> {
    fn on_incoming_link(&self, link: IncomingLink) {
        let _ = self.0.send(Seen::Incoming(link));
    }

    fn on_peer_list(&self, _room: &Room, peers: Vec<PeerAddress>) {
        let _ = self.0.send(Seen::Peers(peers));
    }

    fn on_error(&self, error: Error) {
        panic!("{error}");
    }
}

#[derive(Debug, PartialEq)]
enum LinkSeen {
    Message(Bytes),
    Closed(CloseReason),
}

impl LinkHandler for Recorder<LinkSeen> {
    fn on_message(&self, payload: Bytes) {
        let _ = self.0.send(LinkSeen::Message(payload));
    }

    fn on_close(&self, reason: CloseReason) {
        let _ = self.0.send(LinkSeen::Closed(reason));
    }
}

fn recorder<T>() -> (Recorder<T>, UnboundedReceiver<T>) {
    let (sender, receiver) = unbounded_channel();
    (Recorder(sender), receiver)
}

async fn next<T>(seen: &mut UnboundedReceiver<T>) -> T {
    let next = timeout(Duration::from_secs(10), seen.recv());
    next.await.expect("it takes too long").unwrap()
}

async fn connect(host: &str, seed: u8) -> (Client, PeerAddress, UnboundedReceiver<Seen>) {
    let key = Arc::new(PeerKey::from_bytes(&[seed; 32]));
    let address = PeerAddress {
        peer: key.id(),
        session: SessionId::now(),
    };
    let config = ClientConfig::new(format!("ws://{host}"), key, address.session);
    let (handler, events) = recorder();
    let client = Client::connect(&config, handler).await.unwrap();
    (client, address, events)
}

/// Two peers find each other and talk, each through the instance at its host.
async fn meet(caller_host: &str, target_host: &str) {
    let room = Room::new("room").unwrap();
    let (target, address, mut dials) = connect(target_host, 1).await;
    target.advertise(&room).await.unwrap();

    let (caller, _, mut lists) = connect(caller_host, 2).await;
    caller.request_peers(&room).unwrap();
    let Seen::Peers(peers) = next(&mut lists).await else {
        panic!("not a list");
    };
    assert_eq!(peers, [address]);

    let (handler, mut answers) = recorder();
    let link = caller.dial(&room, address, handler).await.unwrap();
    link.send(Bytes::from_static(b"offer")).unwrap();
    let Seen::Incoming(incoming) = next(&mut dials).await else {
        panic!("not a link");
    };
    assert_eq!(incoming.room(), &room);
    let (handler, mut offers) = recorder();
    let accepted = incoming.accept(handler).unwrap();
    let offer = LinkSeen::Message(Bytes::from_static(b"offer"));
    assert_eq!(next(&mut offers).await, offer);
    accepted.send(Bytes::from_static(b"answer")).unwrap();
    accepted.close(Some("done"));
    let answer = LinkSeen::Message(Bytes::from_static(b"answer"));
    assert_eq!(next(&mut answers).await, answer);
    let reason = CloseReason {
        cause: CloseCause::Peer,
        message: Some("done".into()),
    };
    assert_eq!(next(&mut answers).await, LinkSeen::Closed(reason));

    target.close().await;
    let (handler, _answers) = recorder::<LinkSeen>();
    let error = caller.dial(&room, address, handler).await.unwrap_err();
    assert_eq!(error, Error::Inaccessible);
}

#[tokio::test]
async fn two_peers_meet() {
    let host = start(Memory::default(), |_| {}).await;
    meet(&host, &host).await;
}

/// The memory is shared here as a store would be.
#[tokio::test]
async fn two_peers_meet_on_different_instances() {
    let backend = Memory::default();
    let first = start(backend.clone(), |_| {}).await;
    let second = start(backend, |_| {}).await;
    meet(&first, &second).await;
}

#[tokio::test]
async fn an_advert_outlives_its_time_because_it_is_renewed() {
    let ttl = Duration::from_millis(400);
    let host = start(Memory::default(), |config| config.advert_ttl = ttl).await;
    let (client, address, mut seen) = connect(&host, 1).await;
    let room = Room::new("room").unwrap();
    client.advertise(&room).await.unwrap();
    sleep(ttl * 3).await;
    client.request_peers(&room).unwrap();
    let Seen::Peers(peers) = next(&mut seen).await else {
        panic!("not a list");
    };
    assert_eq!(peers, [address]);
}
