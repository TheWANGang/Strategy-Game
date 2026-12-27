//! The client against a server played by the test. The same tests run natively and on
//! `wasm32`.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use bytes::Bytes;
use common::{
    FakeSocket, LinkSeen, Record, Seen, Server, address, config, connect, connect_another,
    recorder, room, sleep, within,
};
use crypto::peer_key::{Audience, Challenge, Proof};
use futures_util::FutureExt;
use futures_util::future::join;
use signaling::{
    Client, CloseCause, CloseReason, Error, IncomingLink, Link, MAX_PAYLOAD_BYTES,
    MAX_REASON_BYTES, MAX_ROOM_BYTES, RejectReason, Room,
};
use signaling_protocol::v1;
use signaling_protocol::v1::client_message::Body as FromClient;
use signaling_protocol::v1::server_message::Body as FromServer;
#[cfg(not(target_arch = "wasm32"))]
use tokio::test;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

const TTL_MS: u32 = 20_000;

/// An address, as the protocol has it.
fn wire(address: signaling::PeerAddress) -> v1::PeerAddress {
    v1::PeerAddress {
        peer_id: address.peer.to_bytes().to_vec().into(),
        session_id: address.session.as_millis(),
    }
}

fn advertised(ttl_ms: u32) -> FromServer {
    FromServer::Advertised(v1::Advertised {
        room: "room".into(),
        ttl_ms,
    })
}

fn rejected(reason: v1::AdvertiseRejectReason) -> FromServer {
    FromServer::AdvertiseRejected(v1::AdvertiseRejected {
        room: "room".into(),
        reason: reason.into(),
    })
}

fn message(link_id: u64, payload: &'static [u8]) -> v1::LinkMessage {
    v1::LinkMessage {
        link_id,
        payload: Bytes::from_static(payload),
    }
}

fn link_closed(link_id: u64, cause: v1::LinkCloseCause, reason: Option<&str>) -> FromServer {
    FromServer::LinkClosed(v1::LinkClosed {
        link_id,
        cause: cause.into(),
        reason: reason.map(Into::into),
    })
}

fn close(link_id: u64, reason: Option<&str>) -> FromClient {
    FromClient::CloseLink(v1::CloseLink {
        link_id,
        reason: reason.map(Into::into),
    })
}

fn closed(cause: CloseCause) -> LinkSeen {
    LinkSeen::Closed(CloseReason {
        cause,
        message: None,
    })
}

async fn expect_advert(server: &mut Server) {
    let expected = FromClient::Advertise(v1::Advertise {
        room: "room".into(),
        address: Some(wire(address(1, 100))),
    });
    assert_eq!(server.next().await, expected);
}

async fn advertise(client: &Client, server: &mut Server, ttl_ms: u32) {
    let room = room();
    let (result, ()) = join(client.advertise(&room), async {
        expect_advert(server).await;
        server.send(advertised(ttl_ms));
    })
    .await;
    result.unwrap();
}

/// Answer the next dial, and return what was asked for.
async fn answer_dial(server: &mut Server, link_id: u64) -> v1::Dial {
    let FromClient::Dial(dial) = server.next().await else {
        panic!("not a dial");
    };
    server.send(FromServer::Dialed(v1::Dialed {
        nonce: dial.nonce,
        link_id,
        ttl_ms: TTL_MS,
    }));
    dial
}

async fn dial(client: &Client, server: &mut Server, link_id: u64) -> (Link, Record<LinkSeen>) {
    let (handler, seen) = recorder();
    let room = room();
    let dialing = client.dial(&room, address(2, 200), handler);
    let (link, _) = join(dialing, answer_dial(server, link_id)).await;
    (link.unwrap(), seen)
}

async fn incoming(server: &Server, seen: &mut Record<Seen>, link_id: u64) -> IncomingLink {
    server.send(FromServer::IncomingLink(v1::IncomingLink {
        link_id,
        room: "room".into(),
        ttl_ms: TTL_MS,
    }));
    match seen.next().await {
        Seen::Incoming(link) => link,
        other => panic!("not a link: {other:?}"),
    }
}

// Connecting

#[test]
async fn a_server_that_cannot_be_reached_is_given_up_on() {
    let (handler, mut seen) = recorder();
    let config = config("wss://unreachable");
    let result = within(Client::connect_over::<FakeSocket>(&config, handler)).await;
    assert_eq!(result.unwrap_err(), Error::TimedOut);
    seen.ended().await;
}

#[test]
async fn closing_ends_everything_once() {
    let (client, mut server, mut seen) = connect().await;
    let (link, mut link_seen) = dial(&client, &mut server, 7).await;
    let waiting = incoming(&server, &mut seen, 8).await;
    link.send(Bytes::from_static(b"last")).unwrap();

    within(client.close()).await;
    assert!(!client.is_open());
    assert!(!link.is_open());
    assert_eq!(link_seen.next().await, closed(CloseCause::Local));
    link_seen.ended().await;
    assert!(matches!(seen.next().await, Seen::Closed));
    seen.ended().await;
    assert_eq!(
        server.next().await,
        FromClient::LinkMessage(message(7, b"last"))
    );
    server.closed().await;

    let (handler, mut unused) = recorder::<LinkSeen>();
    assert_eq!(waiting.accept(handler).unwrap_err(), Error::Closed);
    unused.ended().await;
    assert_eq!(client.advertise(&room()).await, Err(Error::Closed));
    assert_eq!(client.request_peers(&room()), Err(Error::Closed));
    assert_eq!(link.send(Bytes::new()), Err(Error::Closed));
}

#[test]
async fn dropping_the_client_closes_it() {
    let (client, mut server, mut seen) = connect().await;
    let (_link, mut link_seen) = dial(&client, &mut server, 7).await;
    drop(client);
    assert_eq!(link_seen.next().await, closed(CloseCause::Local));
    assert!(matches!(seen.next().await, Seen::Closed));
    server.closed().await;
}

#[test]
async fn a_lost_connection_ends_everything_once() {
    let (client, mut server, mut seen) = connect().await;
    let (link, mut link_seen) = dial(&client, &mut server, 7).await;
    let (handler, mut unused) = recorder::<LinkSeen>();
    let room = room();
    let requests = join(
        client.advertise(&room),
        client.dial(&room, address(2, 200), handler),
    );
    let ((advertised, dialed), ()) = join(requests, async {
        server.next().await;
        server.next().await;
        drop(server);
    })
    .await;

    assert_eq!(advertised, Err(Error::Closed));
    assert_eq!(dialed.unwrap_err(), Error::Closed);
    unused.ended().await;
    assert!(!link.is_open());
    assert_eq!(link_seen.next().await, closed(CloseCause::Disconnected));
    link_seen.ended().await;
    assert!(matches!(
        seen.next().await,
        Seen::Error(Error::Connection(_))
    ));
    assert!(matches!(seen.next().await, Seen::Closed));
    seen.ended().await;
    within(client.close()).await;
}

#[test]
async fn nonsense_from_the_server_is_reported_and_the_connection_goes_on() {
    let (client, mut server, mut seen) = connect().await;
    server.send_raw(vec![0xff; 5]);
    assert!(matches!(seen.next().await, Seen::Error(Error::Protocol(_))));

    // A kind of message that does not exist yet, and links that never did.
    server.send_raw(vec![0xfa, 0x01, 0x00]);
    server.send(FromServer::LinkMessage(message(9, b"?")));
    server.send(link_closed(9, v1::LinkCloseCause::Peer, None));
    assert!(seen.is_quiet().await);

    advertise(&client, &mut server, TTL_MS).await;
}

// Advertising

#[test]
async fn advertising_proves_who_this_is() {
    let (client, mut server, _seen) = connect().await;
    let room = room();
    let (result, ()) = join(client.advertise(&room), async {
        expect_advert(&mut server).await;
        let challenge = Challenge::new(Audience::Server {
            host: "example.org".into(),
        })
        .unwrap();
        server.send(FromServer::Challenge(v1::Challenge {
            room: "room".into(),
            nonce: challenge.nonce().to_bytes().to_vec().into(),
        }));
        let FromClient::Prove(prove) = server.next().await else {
            panic!("not a proof");
        };
        assert_eq!(prove.room, "room");
        let proof = Proof::from_bytes(prove.proof[..].try_into().unwrap());
        challenge.verify(&address(1, 100).peer, &proof).unwrap();
        server.send(advertised(TTL_MS));
    })
    .await;
    assert_eq!(result, Ok(()));
}

#[test]
async fn a_challenge_nobody_asked_for_gets_no_proof() {
    let (client, mut server, mut seen) = connect().await;
    let challenge = |room: &str| {
        FromServer::Challenge(v1::Challenge {
            room: room.into(),
            nonce: vec![1; 32].into(),
        })
    };
    server.send(challenge("room"));
    assert!(matches!(seen.next().await, Seen::Error(Error::Protocol(_))));

    advertise(&client, &mut server, TTL_MS).await;
    server.send(challenge("room"));
    assert!(matches!(seen.next().await, Seen::Error(Error::Protocol(_))));
    assert!(server.is_quiet().await);
}

#[test]
async fn an_advert_is_renewed_before_it_ends() {
    let (client, mut server, mut seen) = connect().await;
    advertise(&client, &mut server, 400).await;
    // Already advertised, so this does not ask again.
    assert_eq!(client.advertise(&room()).await, Ok(()));
    for _ in 0..3 {
        assert!(server.is_quiet().await);
        let in_time = tokio::select! {
            () = expect_advert(&mut server) => true,
            () = sleep(Duration::from_millis(340)) => false,
        };
        assert!(in_time);
        server.send(advertised(400));
    }
    assert!(seen.is_quiet().await);
}

#[test]
async fn a_refused_advert_can_be_tried_again() {
    let (client, mut server, mut seen) = connect().await;
    let room = room();
    let error = |reason| Error::Rejected {
        room: room.clone(),
        reason,
    };
    let (result, ()) = join(client.advertise(&room), async {
        expect_advert(&mut server).await;
        server.send(rejected(v1::AdvertiseRejectReason::RoomFull));
    })
    .await;
    assert_eq!(result, Err(error(RejectReason::RoomFull)));

    advertise(&client, &mut server, 400).await;
    // Nobody waits for the answer to a renewal.
    expect_advert(&mut server).await;
    server.send(rejected(v1::AdvertiseRejectReason::BadProof));
    let Seen::Error(refused) = seen.next().await else {
        panic!("not an error");
    };
    assert_eq!(refused, error(RejectReason::BadProof));
    sleep(Duration::from_millis(400)).await;
    assert!(server.is_quiet().await);
}

#[test]
async fn a_first_advert_without_an_answer_fails() {
    let (client, mut server, mut seen) = connect().await;
    let room = room();
    let both = join(client.advertise(&room), client.advertise(&room));
    let timed_out = Err(Error::TimedOut);
    assert_eq!(within(both).await, (timed_out.clone(), timed_out));
    expect_advert(&mut server).await;
    assert!(server.is_quiet().await);
    assert!(seen.is_quiet().await);
    assert!(client.is_open());
}

#[test]
async fn a_renewal_without_an_answer_ends_the_connection() {
    let (client, mut server, mut seen) = connect().await;
    let (_link, mut link_seen) = dial(&client, &mut server, 7).await;
    advertise(&client, &mut server, 200).await;
    expect_advert(&mut server).await;
    assert!(matches!(seen.next().await, Seen::Error(Error::TimedOut)));
    assert_eq!(link_seen.next().await, closed(CloseCause::Disconnected));
    assert!(matches!(seen.next().await, Seen::Closed));
    server.closed().await;
}

// Listing

#[test]
async fn listing_needs_no_advert_and_tells_sessions_apart() {
    let (client, mut server, mut seen) = connect().await;
    client.request_peers(&room()).unwrap();
    let request = FromClient::ListPeers(v1::ListPeers {
        room: "room".into(),
    });
    assert_eq!(server.next().await, request);

    let peers = vec![address(2, 200), address(2, 201), address(3, 300)];
    server.send(FromServer::PeerList(v1::PeerList {
        room: "room".into(),
        peers: peers.iter().copied().map(wire).collect(),
    }));
    let Seen::Peers(listed, found) = seen.next().await else {
        panic!("not a list");
    };
    assert_eq!((listed, found), (room(), peers));
}

#[test]
async fn a_bad_entry_does_not_spoil_a_list() {
    let (_client, server, mut seen) = connect().await;
    let bad = v1::PeerAddress {
        peer_id: vec![1; 3].into(),
        session_id: 1,
    };
    server.send(FromServer::PeerList(v1::PeerList {
        room: "room".into(),
        peers: vec![bad, wire(address(2, 200))],
    }));
    let Seen::Peers(_, found) = seen.next().await else {
        panic!("not a list");
    };
    assert_eq!(found, [address(2, 200)]);
    assert!(matches!(seen.next().await, Seen::Error(Error::Protocol(_))));
}

// Dialing

#[test]
async fn two_clients_talk_over_a_link() {
    let (caller, mut caller_server, _caller_seen) = connect().await;
    let (_other, mut other_server, mut other_seen) = connect_another().await;

    let (handler, mut caller_link_seen) = recorder();
    let room = room();
    let dialing = caller.dial(&room, address(2, 201), handler);
    let (link, dial) = join(dialing, answer_dial(&mut caller_server, 7)).await;
    let link = link.unwrap();
    assert_eq!(dial.room, "room");
    assert_eq!(dial.address, Some(wire(address(2, 201))));
    assert_eq!(link.lifetime(), Duration::from_secs(20));

    // The first message is there before the link is accepted.
    link.send(Bytes::from_static(b"offer")).unwrap();
    let offer = message(7, b"offer");
    assert_eq!(caller_server.next().await, FromClient::LinkMessage(offer));
    let incoming = incoming(&other_server, &mut other_seen, 8).await;
    assert_eq!(incoming.room(), &room);
    other_server.send(FromServer::LinkMessage(message(8, b"offer")));
    assert!(other_seen.is_quiet().await);

    let (handler, mut other_link_seen) = recorder();
    let accepted = incoming.accept(handler).unwrap();
    let offer = LinkSeen::Message(Bytes::from_static(b"offer"));
    assert_eq!(other_link_seen.next().await, offer);
    accepted.send(Bytes::from_static(b"answer")).unwrap();
    let answer = message(8, b"answer");
    assert_eq!(other_server.next().await, FromClient::LinkMessage(answer));
    caller_server.send(FromServer::LinkMessage(message(7, b"answer")));
    let answer = LinkSeen::Message(Bytes::from_static(b"answer"));
    assert_eq!(caller_link_seen.next().await, answer);

    accepted.close(Some("done"));
    assert!(!accepted.is_open());
    assert_eq!(other_server.next().await, close(8, Some("done")));
    assert_eq!(other_link_seen.next().await, closed(CloseCause::Local));
    other_link_seen.ended().await;
    drop(accepted);
    assert!(other_server.is_quiet().await);

    caller_server.send(link_closed(7, v1::LinkCloseCause::Peer, Some("done")));
    let reason = CloseReason {
        cause: CloseCause::Peer,
        message: Some("done".into()),
    };
    assert_eq!(caller_link_seen.next().await, LinkSeen::Closed(reason));
    caller_link_seen.ended().await;
    assert_eq!(link.send(Bytes::new()), Err(Error::Closed));
    drop(link);
    assert!(caller_server.is_quiet().await);
}

#[test]
async fn a_dial_can_fail() {
    use v1::DialFailReason as Reason;

    let (client, mut server, _seen) = connect().await;
    let room = room();
    for (reason, error) in [
        (Reason::Inaccessible, Error::Inaccessible),
        (Reason::Limited, Error::Limited),
    ] {
        let (handler, mut unused) = recorder::<LinkSeen>();
        let (result, ()) = join(client.dial(&room, address(2, 200), handler), async {
            let FromClient::Dial(dial) = server.next().await else {
                panic!("not a dial");
            };
            server.send(FromServer::DialFailed(v1::DialFailed {
                nonce: dial.nonce,
                reason: reason.into(),
            }));
        })
        .await;
        assert_eq!(result.unwrap_err(), error);
        unused.ended().await;
    }
}

#[test]
async fn a_dial_answered_too_late_is_closed() {
    let (client, mut server, _seen) = connect().await;
    let (handler, mut unused) = recorder::<LinkSeen>();
    let result = within(client.dial(&room(), address(2, 200), handler)).await;
    assert_eq!(result.unwrap_err(), Error::TimedOut);
    unused.ended().await;
    answer_dial(&mut server, 7).await;
    assert_eq!(server.next().await, close(7, None));
}

#[test]
async fn giving_up_on_a_dial_closes_the_link() {
    let (client, mut server, _seen) = connect().await;
    let (handler, mut unused) = recorder::<LinkSeen>();
    let room = room();
    // Polled once, then dropped.
    let dialing = client.dial(&room, address(2, 200), handler).now_or_never();
    assert!(dialing.is_none());
    answer_dial(&mut server, 7).await;
    assert_eq!(server.next().await, close(7, None));
    unused.ended().await;
    assert!(server.is_quiet().await);
}

#[test]
async fn dials_at_the_same_time_are_told_apart() {
    let (client, mut server, _seen) = connect().await;
    let room = room();
    let (first_handler, mut first_seen) = recorder();
    let (second_handler, mut second_seen) = recorder();
    let dials = join(
        client.dial(&room, address(2, 200), first_handler),
        client.dial(&room, address(3, 300), second_handler),
    );
    let ((first, second), ()) = join(dials, async {
        let mut nonces = Vec::new();
        for _ in 0..2 {
            let FromClient::Dial(dial) = server.next().await else {
                panic!("not a dial");
            };
            nonces.push(dial.nonce);
        }
        // In the other order.
        for (nonce, link_id) in [(nonces[1], 22), (nonces[0], 11)] {
            server.send(FromServer::Dialed(v1::Dialed {
                nonce,
                link_id,
                ttl_ms: TTL_MS,
            }));
        }
    })
    .await;
    let _links = (first.unwrap(), second.unwrap());
    server.send(FromServer::LinkMessage(message(11, b"first")));
    server.send(FromServer::LinkMessage(message(22, b"second")));
    let message = |text: &'static [u8]| LinkSeen::Message(Bytes::from_static(text));
    assert_eq!(first_seen.next().await, message(b"first"));
    assert_eq!(second_seen.next().await, message(b"second"));
}

// Links

#[test]
async fn an_incoming_link_can_be_rejected() {
    let (_client, mut server, mut seen) = connect().await;
    incoming(&server, &mut seen, 7).await.reject(Some("busy"));
    assert_eq!(server.next().await, close(7, Some("busy")));

    drop(incoming(&server, &mut seen, 8).await);
    assert_eq!(server.next().await, close(8, None));
    assert!(server.is_quiet().await);
}

#[test]
async fn a_link_that_closed_before_it_was_accepted_says_so() {
    let (_client, mut server, mut seen) = connect().await;
    let link = incoming(&server, &mut seen, 7).await;
    server.send(FromServer::LinkMessage(message(7, b"offer")));
    server.send(link_closed(7, v1::LinkCloseCause::Expired, None));
    assert!(seen.is_quiet().await);

    let (handler, mut link_seen) = recorder();
    let link = link.accept(handler).unwrap();
    assert!(!link.is_open());
    let offer = LinkSeen::Message(Bytes::from_static(b"offer"));
    assert_eq!(link_seen.next().await, offer);
    assert_eq!(link_seen.next().await, closed(CloseCause::Expired));
    link_seen.ended().await;
    drop(link);
    assert!(server.is_quiet().await);
}

#[test]
async fn too_many_messages_before_accepting_close_the_link() {
    let (_client, mut server, mut seen) = connect().await;
    let link = incoming(&server, &mut seen, 7).await;
    for _ in 0..65 {
        server.send(FromServer::LinkMessage(message(7, b"spam")));
    }
    assert!(matches!(server.next().await, FromClient::CloseLink(close) if close.link_id == 7));

    let (handler, mut link_seen) = recorder();
    let _link = link.accept(handler).unwrap();
    for _ in 0..64 {
        assert!(matches!(link_seen.next().await, LinkSeen::Message(_)));
    }
    assert_eq!(link_seen.next().await, closed(CloseCause::Limit));
    assert!(server.is_quiet().await);
}

#[test]
async fn sizes_are_limited() {
    let (client, mut server, _seen) = connect().await;
    let (link, _link_seen) = dial(&client, &mut server, 7).await;
    let size = MAX_PAYLOAD_BYTES + 1;
    assert_eq!(
        link.send(vec![0; size].into()),
        Err(Error::PayloadTooLarge { size })
    );
    link.send(vec![0; size - 1].into()).unwrap();
    assert!(matches!(server.next().await, FromClient::LinkMessage(_)));

    // One byte, then two for each letter, so that the limit falls inside a letter.
    let reason = format!("x{}", "é".repeat(MAX_REASON_BYTES));
    link.close(Some(&reason));
    let expected = &reason[..MAX_REASON_BYTES - 1];
    assert_eq!(server.next().await, close(7, Some(expected)));

    assert_eq!(Room::new(""), Err(Error::InvalidRoom));
    assert!(Room::new("x".repeat(MAX_ROOM_BYTES)).is_ok());
    assert_eq!(
        Room::new("x".repeat(MAX_ROOM_BYTES + 1)),
        Err(Error::InvalidRoom)
    );
}
