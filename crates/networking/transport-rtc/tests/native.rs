//! Two native peers connected to each other.
#![allow(clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::future::Future as _;
use std::time::Duration;

use bytes::Bytes;
use common::{CHAT, ChannelEvent, Log, Side, TURNS, connect, until};
use transport_rtc::{ChannelHandler, DataChannel, Peer, PeerConfig, PeerConnection, PeerState};

common::all_scenarios!(#[tokio::test(flavor = "multi_thread")]);

/// Takes far too long over every message.
struct Slow(Log<ChannelEvent>);

impl ChannelHandler for Slow {
    fn on_message(&self, message: Bytes) {
        std::thread::sleep(Duration::from_secs(3));
        self.0.push(ChannelEvent::Message(message));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_handler_holds_up_only_its_own_channel() {
    let (mut a, mut b) = (Side::new().await, Side::new().await);
    let (turns, _) = a.open(TURNS).await;
    let (chat, _) = a.open(CHAT).await;
    let slow = Log::new();
    b.peer
        .open_channel(&TURNS, Slow(slow.clone()))
        .await
        .unwrap();
    let (_, chat_log) = b.open(CHAT).await;
    connect(&mut a, &mut b).await;
    until("the channels to open", || turns.is_open() && chat.is_open()).await;

    // More than any queue on the way holds.
    for _ in 0..600 {
        turns.send(Bytes::from_static(b"slow")).unwrap();
    }
    chat.send(Bytes::from_static(b"quick")).unwrap();
    until("the other channel's message", || {
        chat_log.has(&ChannelEvent::Message(Bytes::from_static(b"quick")))
    })
    .await;
    assert_eq!(slow.len(), 0);
    assert_eq!(b.peer.state(), PeerState::Connected);

    // Closing waits for the message being handled, not for the hundreds behind it.
    b.peer.close().await;
    assert!(slow.len() <= 2, "{} messages", slow.len());
}

#[test]
fn connecting_needs_a_runtime() {
    let config = PeerConfig::default();
    let connect = std::pin::pin!(Peer::connect(&config, Log::new()));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let result = connect.poll(&mut context);
    assert!(
        matches!(
            result,
            std::task::Poll::Ready(Err(transport_rtc::Error::InvalidState(_)))
        ),
        "{result:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_can_be_dropped_outside_the_runtime() {
    let side = Side::new().await;
    let (_, log) = side.open(TURNS).await;
    let peer = side.peer;
    std::thread::spawn(move || drop(peer)).join().unwrap();
    until("the channel to close", || log.has(&ChannelEvent::Close)).await;
}
