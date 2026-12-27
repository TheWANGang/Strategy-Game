//! The rules in the README of `signaling-protocol`, with clients that also break them.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use bytes::Bytes;
use common::start;
use crypto::peer_key::{Audience, Nonce, PeerKey};
use futures_util::{SinkExt, StreamExt};
use signaling_protocol::prost::Message as _;
use signaling_protocol::v1;
use signaling_protocol::v1::client_message::Body as Request;
use signaling_protocol::v1::server_message::Body as Reply;
use signaling_protocol::{MAX_PAYLOAD_BYTES, MAX_REASON_BYTES, MAX_ROOM_BYTES};
use signaling_server::{Config, Memory};
use tokio::net::TcpStream;
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use v1::{AdvertiseRejectReason as RejectReason, DialFailReason, LinkCloseCause as CloseCause};

const SESSION: u64 = 1;

/// Long enough that an answer that has not come will not come.
const QUIET: Duration = Duration::from_millis(100);

async fn server(change: impl FnOnce(&mut Config)) -> String {
    start(Memory::default(), change).await
}

fn key(seed: u8) -> PeerKey {
    PeerKey::from_bytes(&[seed; 32])
}

fn address(seed: u8, session: u64) -> v1::PeerAddress {
    v1::PeerAddress {
        peer_id: key(seed).id().to_bytes().to_vec().into(),
        session_id: session,
    }
}

fn rejected(room: &str, reason: RejectReason) -> Reply {
    Reply::AdvertiseRejected(v1::AdvertiseRejected {
        room: room.into(),
        reason: reason.into(),
    })
}

fn message(link_id: u64, payload: impl Into<Bytes>) -> v1::LinkMessage {
    v1::LinkMessage {
        link_id,
        payload: payload.into(),
    }
}

fn link_closed(link_id: u64, cause: CloseCause) -> Reply {
    Reply::LinkClosed(v1::LinkClosed {
        link_id,
        cause: cause.into(),
        reason: None,
    })
}

struct Client {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    host: String,
}

impl Client {
    async fn connect(host: &str) -> Self {
        let (socket, _) = connect_async(format!("ws://{host}")).await.unwrap();
        Self {
            socket,
            host: host.into(),
        }
    }

    /// A client that is listed in `room`.
    async fn listed(host: &str, seed: u8, session: u64) -> Self {
        let mut client = Self::connect(host).await;
        client.join("room", seed, session).await;
        client
    }

    async fn send(&mut self, request: Request) {
        let message = v1::ClientMessage {
            body: Some(request),
        };
        self.send_raw(Message::Binary(message.encode_to_vec().into()))
            .await;
    }

    async fn send_raw(&mut self, message: Message) {
        self.socket.send(message).await.unwrap();
    }

    /// The next message that is not a ping.
    async fn next_raw(&mut self) -> Option<Message> {
        let next = async {
            loop {
                match self.socket.next().await {
                    Some(Ok(Message::Ping(_))) => {}
                    Some(Ok(message)) => return Some(message),
                    Some(Err(_)) | None => return None,
                }
            }
        };
        timeout(Duration::from_secs(10), next)
            .await
            .expect("the server takes too long")
    }

    async fn next(&mut self) -> Reply {
        let Some(Message::Binary(bytes)) = self.next_raw().await else {
            panic!("not a message");
        };
        v1::ServerMessage::decode(bytes).unwrap().body.unwrap()
    }

    async fn is_quiet(&mut self) -> bool {
        timeout(QUIET, self.next()).await.is_err()
    }

    async fn is_refused(&mut self) -> bool {
        matches!(
            self.next_raw().await,
            Some(Message::Close(Some(frame))) if frame.code == CloseCode::Policy
        )
    }

    async fn advertise(&mut self, room: &str, address: v1::PeerAddress) {
        self.send(Request::Advertise(v1::Advertise {
            room: room.into(),
            address: Some(address),
        }))
        .await;
    }

    async fn challenge(&mut self, room: &str) -> Nonce {
        let Reply::Challenge(challenge) = self.next().await else {
            panic!("not a challenge");
        };
        assert_eq!(challenge.room, room);
        Nonce::from_bytes(challenge.nonce[..].try_into().unwrap())
    }

    async fn prove(&mut self, room: &str, nonce: Nonce, seed: u8, host: &str) {
        let audience = Audience::Server { host: host.into() };
        let proof = key(seed).prove(&nonce, &audience);
        self.send(Request::Prove(v1::Prove {
            room: room.into(),
            proof: proof.to_bytes().to_vec().into(),
        }))
        .await;
    }

    async fn expect_advertised(&mut self, room: &str) {
        let Reply::Advertised(advertised) = self.next().await else {
            panic!("not advertised");
        };
        assert_eq!(advertised.room, room);
    }

    async fn join(&mut self, room: &str, seed: u8, session: u64) {
        self.advertise(room, address(seed, session)).await;
        let nonce = self.challenge(room).await;
        let host = self.host.clone();
        self.prove(room, nonce, seed, &host).await;
        self.expect_advertised(room).await;
    }

    /// The sessions listed in `room`, in order.
    async fn sessions(&mut self) -> Vec<u64> {
        self.send(Request::ListPeers(v1::ListPeers {
            room: "room".into(),
        }))
        .await;
        let Reply::PeerList(list) = self.next().await else {
            panic!("not a list");
        };
        assert_eq!(list.room, "room");
        let mut sessions: Vec<u64> = list.peers.iter().map(|peer| peer.session_id).collect();
        sessions.sort_unstable();
        sessions
    }

    async fn dial(&mut self, address: v1::PeerAddress) -> Result<u64, DialFailReason> {
        self.send(Request::Dial(v1::Dial {
            nonce: 42,
            room: "room".into(),
            address: Some(address),
        }))
        .await;
        match self.next().await {
            Reply::Dialed(dialed) => {
                assert_eq!(dialed.nonce, 42);
                Ok(dialed.link_id)
            }
            Reply::DialFailed(failed) => {
                assert_eq!(failed.nonce, 42);
                Err(failed.reason())
            }
            other => panic!("not an answer: {other:?}"),
        }
    }

    async fn incoming(&mut self) -> u64 {
        let Reply::IncomingLink(incoming) = self.next().await else {
            panic!("not a link");
        };
        assert_eq!(incoming.room, "room");
        incoming.link_id
    }

    async fn say(&mut self, link: u64, payload: impl Into<Bytes>) {
        self.send(Request::LinkMessage(message(link, payload)))
            .await;
    }

    async fn close_link(&mut self, link_id: u64, reason: Option<&str>) {
        self.send(Request::CloseLink(v1::CloseLink {
            link_id,
            reason: reason.map(Into::into),
        }))
        .await;
    }
}

/// Two clients with a link between them: the caller, the target, and their ids for it.
async fn linked(host: &str) -> (Client, Client, u64, u64) {
    let mut target = Client::listed(host, 1, SESSION).await;
    let mut caller = Client::connect(host).await;
    let link = caller.dial(address(1, SESSION)).await.unwrap();
    let incoming = target.incoming().await;
    (caller, target, link, incoming)
}

// Advertising

#[tokio::test]
async fn a_proof_has_to_be_by_the_peer_for_this_server() {
    let host = server(|_| {}).await;
    let mut client = Client::connect(&host).await;
    for (seed, audience) in [(2, host.as_str()), (1, "elsewhere.example.org")] {
        client.advertise("room", address(1, SESSION)).await;
        let nonce = client.challenge("room").await;
        client.prove("room", nonce, seed, audience).await;
        assert_eq!(
            client.next().await,
            rejected("room", RejectReason::BadProof)
        );
    }
    assert!(client.sessions().await.is_empty());
    client.join("room", 1, SESSION).await;
    assert_eq!(client.sessions().await, [SESSION]);
}

#[tokio::test]
async fn a_challenge_works_once_and_not_for_long() {
    let host = server(|config| config.challenge_timeout = QUIET).await;
    let mut client = Client::connect(&host).await;
    client.advertise("room", address(1, SESSION)).await;
    let nonce = client.challenge("room").await;
    sleep(QUIET * 2).await;
    for _ in 0..2 {
        client.prove("room", nonce, 1, &host).await;
        assert_eq!(
            client.next().await,
            rejected("room", RejectReason::BadProof)
        );
    }
}

#[tokio::test]
async fn a_peer_proves_itself_once_for_each_connection() {
    let host = server(|_| {}).await;
    let mut client = Client::listed(&host, 1, SESSION).await;
    for room in ["room", "another"] {
        client.advertise(room, address(1, SESSION)).await;
        client.expect_advertised(room).await;
    }
    // Another peer needs a proof of its own, and replaces the first in the room.
    client.join("room", 2, 7).await;
    assert_eq!(client.sessions().await, [7]);
}

#[tokio::test]
async fn an_advert_ends_with_its_time_or_its_connection() {
    let host = server(|config| config.advert_ttl = Duration::from_millis(500)).await;
    let mut client = Client::connect(&host).await;
    let mut first = Client::listed(&host, 1, 1).await;
    let second = Client::listed(&host, 1, 2).await;
    assert_eq!(client.sessions().await, [1, 2]);

    drop(second);
    sleep(QUIET).await;
    assert_eq!(client.sessions().await, [1]);

    sleep(Duration::from_millis(500)).await;
    assert!(client.sessions().await.is_empty());
    assert_eq!(
        client.dial(address(1, 1)).await,
        Err(DialFailReason::Inaccessible)
    );
    assert!(first.is_quiet().await);
}

#[tokio::test]
async fn rooms_and_adverts_are_limited() {
    let host = server(|config| {
        config.max_room_size = 1;
        config.max_rooms = 2;
    })
    .await;
    let mut first = Client::listed(&host, 1, 1).await;
    let mut second = Client::connect(&host).await;
    second.advertise("room", address(1, 2)).await;
    let nonce = second.challenge("room").await;
    second.prove("room", nonce, 1, &host).await;
    assert_eq!(
        second.next().await,
        rejected("room", RejectReason::RoomFull)
    );

    // Renewing needs no new space.
    first.advertise("room", address(1, 1)).await;
    first.expect_advertised("room").await;
    first.advertise("another", address(1, 1)).await;
    first.expect_advertised("another").await;
    first.advertise("third", address(1, 1)).await;
    assert_eq!(first.next().await, rejected("third", RejectReason::Limited));

    let invalid = v1::PeerAddress {
        peer_id: vec![1; 3].into(),
        session_id: 1,
    };
    first.advertise("room", invalid).await;
    assert_eq!(first.next().await, rejected("room", RejectReason::Invalid));
    assert!(first.sessions().await.is_empty());
}

// Dialing

#[tokio::test]
async fn a_dial_reaches_one_session() {
    let host = server(|_| {}).await;
    let mut first = Client::listed(&host, 1, 1).await;
    let mut second = Client::listed(&host, 1, 2).await;
    let mut caller = Client::connect(&host).await;
    caller.dial(address(1, 2)).await.unwrap();
    second.incoming().await;
    assert!(first.is_quiet().await);

    for (seed, session) in [(1, 3), (2, 1)] {
        let result = caller.dial(address(seed, session)).await;
        assert_eq!(result, Err(DialFailReason::Inaccessible));
    }
    // Itself.
    let result = first.dial(address(1, 1)).await;
    assert_eq!(result, Err(DialFailReason::Inaccessible));
}

#[tokio::test]
async fn links_are_limited_at_both_ends() {
    let host = server(|config| config.max_links = 1).await;
    let (mut caller, mut target, link, incoming) = linked(&host).await;
    let result = caller.dial(address(1, SESSION)).await;
    assert_eq!(result, Err(DialFailReason::Limited));

    let mut other = Client::connect(&host).await;
    let refused = other.dial(address(1, SESSION)).await.unwrap();
    assert_eq!(other.next().await, link_closed(refused, CloseCause::Limit));

    // Closing makes space.
    target.close_link(incoming, None).await;
    assert_eq!(caller.next().await, link_closed(link, CloseCause::Peer));
    caller.dial(address(1, SESSION)).await.unwrap();
    target.incoming().await;
}

// Links

#[tokio::test]
async fn a_link_carries_messages_in_order_until_it_is_closed() {
    let host = server(|_| {}).await;
    let (mut caller, mut target, link, incoming) = linked(&host).await;
    for number in 0..20 {
        caller.say(link, vec![number]).await;
    }
    for number in 0..20 {
        let expected = Reply::LinkMessage(message(incoming, vec![number]));
        assert_eq!(target.next().await, expected);
    }
    target.say(incoming, vec![1; MAX_PAYLOAD_BYTES]).await;
    target.close_link(incoming, Some("done")).await;
    let expected = Reply::LinkMessage(message(link, vec![1; MAX_PAYLOAD_BYTES]));
    assert_eq!(caller.next().await, expected);
    let expected = Reply::LinkClosed(v1::LinkClosed {
        link_id: link,
        cause: CloseCause::Peer.into(),
        reason: Some("done".into()),
    });
    assert_eq!(caller.next().await, expected);

    // Too late, but not a mistake.
    caller.say(link, "hello?").await;
    caller.close_link(link, None).await;
    assert!(caller.is_quiet().await);
    assert!(target.is_quiet().await);
}

#[tokio::test]
async fn nobody_else_can_use_a_link() {
    let host = server(|_| {}).await;
    let (mut caller, mut target, link, incoming) = linked(&host).await;
    let mut stranger = Client::connect(&host).await;
    for id in [link, incoming] {
        stranger.say(id, "hello").await;
        stranger.close_link(id, None).await;
    }
    assert!(stranger.is_quiet().await);
    assert!(caller.is_quiet().await);
    caller.say(link, "still here").await;
    let expected = Reply::LinkMessage(message(incoming, "still here"));
    assert_eq!(target.next().await, expected);
}

#[tokio::test]
async fn a_link_expires_whether_it_is_used_or_not() {
    let ttl = Duration::from_millis(400);
    let host = server(|config| config.link_ttl = ttl).await;
    let started = Instant::now();
    let (mut caller, mut target, link, incoming) = linked(&host).await;
    target.say(incoming, "accepted").await;
    caller.next().await;
    assert_eq!(caller.next().await, link_closed(link, CloseCause::Expired));
    assert!(started.elapsed() >= ttl);
    let expired = link_closed(incoming, CloseCause::Expired);
    assert_eq!(target.next().await, expired);
}

#[tokio::test]
async fn a_link_carries_only_so_much() {
    let host = server(|config| config.max_link_bytes = 10).await;
    let (mut caller, mut target, link, incoming) = linked(&host).await;
    caller.say(link, "0123456789").await;
    target.next().await;
    // Each end has a limit of its own.
    target.say(incoming, "0123456789").await;
    caller.next().await;
    caller.say(link, "x").await;
    assert_eq!(caller.next().await, link_closed(link, CloseCause::Limit));
    let closed = link_closed(incoming, CloseCause::Limit);
    assert_eq!(target.next().await, closed);
}

#[tokio::test]
async fn a_link_closes_when_a_peer_is_gone() {
    let host = server(|_| {}).await;
    let (mut caller, target, link, _) = linked(&host).await;
    drop(target);
    let gone = link_closed(link, CloseCause::PeerGone);
    assert_eq!(caller.next().await, gone);
}

// Clients that misbehave

#[tokio::test]
async fn breaking_the_protocol_ends_the_connection() {
    let host = server(|_| {}).await;
    let encode = |request| {
        let message = v1::ClientMessage {
            body: Some(request),
        };
        Message::Binary(message.encode_to_vec().into())
    };
    let list = |room: String| encode(Request::ListPeers(v1::ListPeers { room }));
    let no_address = Request::Dial(v1::Dial {
        nonce: 1,
        room: "room".into(),
        address: None,
    });
    let long_reason = Request::CloseLink(v1::CloseLink {
        link_id: 1,
        reason: Some("x".repeat(MAX_REASON_BYTES + 1)),
    });
    let large_payload = Request::LinkMessage(message(1, vec![0; MAX_PAYLOAD_BYTES + 1]));
    for broken in [
        Message::text("hello"),
        Message::Binary(vec![0xff; 5].into()),
        list(String::new()),
        list("x".repeat(MAX_ROOM_BYTES + 1)),
        encode(no_address),
        encode(long_reason),
        encode(large_payload),
    ] {
        let mut client = Client::connect(&host).await;
        client.send_raw(broken.clone()).await;
        assert!(client.is_refused().await, "{broken:?}");
    }
}

#[tokio::test]
async fn a_kind_of_message_that_does_not_exist_yet_is_ignored() {
    let host = server(|_| {}).await;
    let mut client = Client::connect(&host).await;
    client
        .send_raw(Message::Binary(vec![0xfa, 0x01, 0x00].into()))
        .await;
    assert!(client.sessions().await.is_empty());
}

#[tokio::test]
async fn a_client_can_only_send_so_fast() {
    let host = server(|config| {
        config.message_rate = 10;
        config.message_burst = 5;
    })
    .await;
    let mut client = Client::connect(&host).await;
    for _ in 0..5 {
        client.sessions().await;
    }
    // One more is allowed after a tenth of a second.
    sleep(Duration::from_millis(150)).await;
    client.sessions().await;
    for _ in 0..6 {
        client.close_link(1, None).await;
    }
    assert!(client.is_refused().await);
}

#[tokio::test]
async fn a_client_without_a_sign_of_life_is_dropped() {
    let host = server(|config| config.heartbeat = Duration::from_millis(200)).await;
    let mut watcher = Client::connect(&host).await;
    // It answers pings only while it is read from, which nobody does.
    let _silent = Client::listed(&host, 1, SESSION).await;
    assert_eq!(watcher.sessions().await, [SESSION]);
    for _ in 0..8 {
        assert!(watcher.is_quiet().await);
    }
    // The watcher sent nothing either, but it did answer pings.
    assert!(watcher.sessions().await.is_empty());
}

#[tokio::test]
async fn plain_http_is_refused() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let host = server(|_| {}).await;
    let mut tcp = TcpStream::connect(&host).await.unwrap();
    let request = format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    tcp.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    tcp.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 4"), "{response}");
}
