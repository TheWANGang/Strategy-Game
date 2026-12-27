//! The browser half of the check that native and browser peers work together.
//!
//! Ignored unless asked for, as it needs `examples/interop.rs` running.
//! `scripts/test-transport-rtc-web.sh` runs both.
#![cfg(target_arch = "wasm32")]
#![allow(clippy::unwrap_used)]

mod common;

use bytes::Bytes;
use common::{ChannelEvent, Log, PeerEvent, Side, until};
use transport_rtc::{
    Channel, ChannelConfig, DataChannel, IceCandidate, MAX_MESSAGE_BYTES, PeerConnection,
    PeerState, Reliability, SessionDescription,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{MessageEvent, WebSocket};

wasm_bindgen_test_configure!(run_in_browser);

/// The same channels as in `examples/interop.rs`.
const TURNS: ChannelConfig = ChannelConfig::reliable(1, "turns");
const CURSORS: ChannelConfig =
    ChannelConfig::unordered(2, "cursors", Reliability::MaxRetransmits(3));

/// Send on both channels, whose messages the native peer returns.
async fn exchange_messages(
    turns: &Channel,
    turns_log: &Log<ChannelEvent>,
    cursors: &Channel,
    cursors_log: &Log<ChannelEvent>,
) {
    // Everything comes back, in order, up to the largest message.
    let mut expected = vec![ChannelEvent::Open];
    for n in 0..200_u32 {
        let message = Bytes::copy_from_slice(&n.to_be_bytes());
        turns.send(message.clone()).unwrap();
        expected.push(ChannelEvent::Message(message));
    }
    for size in [0, 1200, MAX_MESSAGE_BYTES] {
        let message = Bytes::from(vec![9; size]);
        turns.send(message.clone()).unwrap();
        expected.push(ChannelEvent::Message(message));
    }
    until("every echo", || turns_log.len() == expected.len()).await;
    assert_eq!(turns_log.all(), expected);

    let message = Bytes::from_static(b"here");
    cursors.send(message.clone()).unwrap();
    until("the other channel's echo", || {
        cursors_log.has(&ChannelEvent::Message(message.clone()))
    })
    .await;
}

async fn meet(path: &str, browser_offers: bool) {
    let socket = WebSocket::new(&format!("ws://127.0.0.1:9177{path}")).unwrap();
    let inbox = Log::<String>::new();
    let on_message = {
        let inbox = inbox.clone();
        Closure::wrap(Box::new(move |event: MessageEvent| {
            inbox.push(event.data().as_string().unwrap());
        }) as Box<dyn FnMut(_)>)
    };
    socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    until("examples/interop.rs to answer", || {
        socket.ready_state() == WebSocket::OPEN
    })
    .await;

    let side = Side::new().await;
    let (turns, turns_log) = side.open(TURNS).await;
    let (cursors, cursors_log) = side.open(CURSORS).await;
    if browser_offers {
        let offer = side.peer.create_offer().await.unwrap();
        socket
            .send_with_str(&format!("offer\n{}", offer.sdp))
            .unwrap();
    }

    let mut compared = false;
    let (mut read, mut sent) = (0, 0);
    for _ in 0..1000 {
        for text in inbox.all().into_iter().skip(read) {
            read += 1;
            let (kind, rest) = text.split_once('\n').unwrap();
            match kind {
                "offer" => {
                    let offer = SessionDescription::offer(rest);
                    let answer = side.peer.accept_offer(offer).await.unwrap();
                    socket
                        .send_with_str(&format!("answer\n{}", answer.sdp))
                        .unwrap();
                }
                "answer" => {
                    let answer = SessionDescription::answer(rest);
                    side.peer.accept_answer(answer).await.unwrap();
                }
                "fingerprints" => {
                    let own = side.peer.fingerprints().unwrap();
                    // The native peer's local one comes first.
                    assert_eq!(rest, format!("{:?}\n{:?}", own.remote, own.local));
                    compared = true;
                }
                _ => {
                    let fields: Vec<_> = rest.splitn(3, '\n').collect();
                    let candidate = IceCandidate {
                        candidate: fields[2].to_owned(),
                        sdp_mid: (!fields[0].is_empty()).then(|| fields[0].to_owned()),
                        sdp_mline_index: fields[1].parse().ok(),
                    };
                    side.peer.add_ice_candidate(candidate).await.unwrap();
                }
            }
        }
        for event in side.events.all().into_iter().skip(sent) {
            sent += 1;
            if let PeerEvent::Candidate(candidate) = event {
                let index = candidate
                    .sdp_mline_index
                    .map_or(String::new(), |index| index.to_string());
                let mid = candidate.sdp_mid.unwrap_or_default();
                let candidate = candidate.candidate;
                socket
                    .send_with_str(&format!("candidate\n{mid}\n{index}\n{candidate}"))
                    .unwrap();
            }
        }
        if compared && turns.is_open() && cursors.is_open() {
            break;
        }
        common::sleep_ms(10).await;
    }
    assert_eq!(
        side.peer.state(),
        PeerState::Connected,
        "{:?}",
        side.events.all()
    );

    assert!(compared, "the native peer reported no fingerprints");

    exchange_messages(&turns, &turns_log, &cursors, &cursors_log).await;

    // The native peer hangs up when the socket closes, and this side notices.
    socket.close().unwrap();
    until("the native peer to close", || {
        turns_log.has(&ChannelEvent::Close) && cursors_log.has(&ChannelEvent::Close)
    })
    .await;
}

#[wasm_bindgen_test]
#[ignore = "needs examples/interop.rs running"]
async fn the_browser_offers() {
    meet("/browser-offers", true).await;
}

#[wasm_bindgen_test]
#[ignore = "needs examples/interop.rs running"]
async fn the_native_peer_offers() {
    meet("/native-offers", false).await;
}
