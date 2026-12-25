//! Signaling server contract tests.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use prost::Message;
use protocol::v1::{
    Advertise, AdvertiseRejectReason, Dial, Envelope, IceOffer, ListPeers, envelope,
};
use protocol::{MAX_PEERS, PEER_ID_BYTES, PROTOCOL_VERSION};
use signaling::{ServerConfig, serve};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Client = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

fn peer(byte: u8) -> Vec<u8> {
    vec![byte; PEER_ID_BYTES]
}

fn envelope_bytes(from: &[u8], to: &[u8], msg_id: u64, body: envelope::Body) -> Vec<u8> {
    Envelope {
        version: PROTOCOL_VERSION,
        from: from.to_vec(),
        to: to.to_vec(),
        msg_id,
        signature: Vec::new(),
        body: Some(body),
    }
    .encode_to_vec()
}

async fn start(config: ServerConfig) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        serve(listener, config).await.expect("serve");
    });
    format!("ws://{addr}")
}

async fn connect(url: &str) -> Client {
    connect_async(url).await.expect("connect").0
}

#[tokio::test]
async fn non_websocket_request_gets_upgrade_required() {
    let url = start(ServerConfig::default()).await;
    let address = url.strip_prefix("ws://").expect("websocket address");
    let mut stream = TcpStream::connect(address).await.expect("connect");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .expect("write request");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .await
        .expect("read response");

    let response = String::from_utf8(response).expect("HTTP response");
    assert!(response.starts_with("HTTP/1.1 426 Upgrade Required\r\n"));
    assert!(response.contains("Upgrade: websocket\r\n"));
    assert!(response.contains("This endpoint only accepts WebSocket connections."));
}

#[tokio::test]
async fn oversized_request_headers_get_request_header_fields_too_large() {
    let url = start(ServerConfig::default()).await;
    let address = url.strip_prefix("ws://").expect("websocket address");
    let mut stream = TcpStream::connect(address).await.expect("connect");
    let request = format!(
        "GET / HTTP/1.1\r\nHost: localhost\r\nX-Long: {}\r\n\r\n",
        "a".repeat(16 * 1024)
    );
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    let mut response = Vec::new();
    tokio::time::timeout(Duration::from_secs(2), stream.read_to_end(&mut response))
        .await
        .expect("response timeout")
        .expect("read response");

    let response = String::from_utf8(response).expect("HTTP response");
    assert!(response.starts_with("HTTP/1.1 431 Request Header Fields Too Large\r\n"));
    assert!(response.contains("Request headers are too large."));
}

async fn send(client: &mut Client, bytes: Vec<u8>) {
    client
        .send(WsMessage::Binary(bytes.into()))
        .await
        .expect("send");
}

async fn recv(client: &mut Client) -> Envelope {
    let message = tokio::time::timeout(Duration::from_secs(2), client.next())
        .await
        .expect("recv timeout")
        .expect("stream")
        .expect("ws");
    match message {
        WsMessage::Binary(bytes) => Envelope::decode(bytes.as_ref()).expect("envelope"),
        other => panic!("expected binary, got {other:?}"),
    }
}

async fn advertise(client: &mut Client, id: &[u8], room: &str) {
    send(
        client,
        envelope_bytes(
            id,
            &[],
            1,
            envelope::Body::Advertise(Advertise {
                room_id: room.into(),
                peer_id: id.to_vec(),
                public_key: id.to_vec(),
            }),
        ),
    )
    .await;
    let reply = recv(client).await;
    assert!(matches!(reply.body, Some(envelope::Body::AdvertiseOk(_))));
    assert!(reply.from.is_empty());
}

async fn list(client: &mut Client, id: &[u8], room: &str) -> Vec<Vec<u8>> {
    send(
        client,
        envelope_bytes(
            id,
            &[],
            2,
            envelope::Body::ListPeers(ListPeers {
                room_id: room.into(),
            }),
        ),
    )
    .await;
    let reply = recv(client).await;
    match reply.body {
        Some(envelope::Body::PeerList(list)) => {
            list.peers.into_iter().map(|peer| peer.peer_id).collect()
        }
        other => panic!("expected peer list, got {other:?}"),
    }
}

#[tokio::test]
async fn advertise_and_list_sees_the_other_peer() {
    let url = start(ServerConfig::default()).await;
    let a_id = peer(1);
    let b_id = peer(2);
    let mut a = connect(&url).await;
    let mut b = connect(&url).await;
    advertise(&mut a, &a_id, "table").await;
    advertise(&mut b, &b_id, "table").await;

    let listed = list(&mut a, &a_id, "table").await;
    assert_eq!(listed, vec![b_id]);
}

#[tokio::test]
async fn silent_peer_expires_after_ttl() {
    let url = start(ServerConfig {
        peer_ttl: Duration::from_millis(200),
        sweep_interval: Duration::from_millis(40),
    })
    .await;
    let a_id = peer(1);
    let b_id = peer(2);
    let mut a = connect(&url).await;
    let mut b = connect(&url).await;
    advertise(&mut a, &a_id, "table").await;
    advertise(&mut b, &b_id, "table").await;
    assert_eq!(list(&mut a, &a_id, "table").await, vec![b_id.clone()]);

    tokio::time::sleep(Duration::from_millis(350)).await;
    send(
        &mut a,
        envelope_bytes(
            &a_id,
            &[],
            3,
            envelope::Body::Advertise(Advertise {
                room_id: "table".into(),
                peer_id: a_id.clone(),
                public_key: a_id.clone(),
            }),
        ),
    )
    .await;
    assert!(matches!(
        recv(&mut a).await.body,
        Some(envelope::Body::AdvertiseOk(_))
    ));
    assert!(list(&mut a, &a_id, "table").await.is_empty());
}

#[tokio::test]
async fn dial_reaches_only_the_destination() {
    let url = start(ServerConfig::default()).await;
    let a_id = peer(1);
    let b_id = peer(2);
    let c_id = peer(3);
    let mut a = connect(&url).await;
    let mut b = connect(&url).await;
    let mut c = connect(&url).await;
    advertise(&mut a, &a_id, "table").await;
    advertise(&mut b, &b_id, "table").await;
    advertise(&mut c, &c_id, "table").await;

    send(
        &mut a,
        envelope_bytes(
            &a_id,
            &b_id,
            4,
            envelope::Body::Dial(Dial {
                offer: Some(IceOffer {
                    sdp: "v=0 offer".into(),
                }),
            }),
        ),
    )
    .await;

    let forwarded = recv(&mut b).await;
    assert_eq!(forwarded.from, a_id);
    assert_eq!(forwarded.to, b_id);
    match forwarded.body {
        Some(envelope::Body::Dial(dial)) => {
            assert_eq!(dial.offer.expect("offer").sdp, "v=0 offer");
        }
        other => panic!("expected dial, got {other:?}"),
    }

    let silent = tokio::time::timeout(Duration::from_millis(150), c.next()).await;
    assert!(silent.is_err());
}

#[tokio::test]
async fn room_full_duplicate_and_bad_key_are_rejected() {
    let url = start(ServerConfig::default()).await;
    let mut clients = Vec::new();
    for index in 1..=MAX_PEERS {
        let id = peer(u8::try_from(index).expect("peer index fits u8"));
        let mut client = connect(&url).await;
        advertise(&mut client, &id, "full").await;
        clients.push(client);
    }

    let extra = peer(99);
    let mut overflow = connect(&url).await;
    send(
        &mut overflow,
        envelope_bytes(
            &extra,
            &[],
            1,
            envelope::Body::Advertise(Advertise {
                room_id: "full".into(),
                peer_id: extra.clone(),
                public_key: extra.clone(),
            }),
        ),
    )
    .await;
    match recv(&mut overflow).await.body {
        Some(envelope::Body::AdvertiseReject(reject)) => {
            assert_eq!(
                reject.reason,
                AdvertiseRejectReason::AdvertiseRejectRoomFull as i32
            );
        }
        other => panic!("expected room full, got {other:?}"),
    }

    let taken = peer(1);
    let mut duplicate = connect(&url).await;
    send(
        &mut duplicate,
        envelope_bytes(
            &taken,
            &[],
            1,
            envelope::Body::Advertise(Advertise {
                room_id: "full".into(),
                peer_id: taken.clone(),
                public_key: taken.clone(),
            }),
        ),
    )
    .await;
    match recv(&mut duplicate).await.body {
        Some(envelope::Body::AdvertiseReject(reject)) => {
            assert_eq!(
                reject.reason,
                AdvertiseRejectReason::AdvertiseRejectDuplicatePeer as i32
            );
        }
        other => panic!("expected duplicate, got {other:?}"),
    }

    let mut bad = connect(&url).await;
    send(
        &mut bad,
        envelope_bytes(
            &[1, 2, 3],
            &[],
            1,
            envelope::Body::Advertise(Advertise {
                room_id: "full".into(),
                peer_id: vec![1, 2, 3],
                public_key: vec![1, 2, 3],
            }),
        ),
    )
    .await;
    match recv(&mut bad).await.body {
        Some(envelope::Body::AdvertiseReject(reject)) => {
            assert_eq!(
                reject.reason,
                AdvertiseRejectReason::AdvertiseRejectBadKey as i32
            );
        }
        other => panic!("expected bad key, got {other:?}"),
    }
}

#[tokio::test]
async fn first_message_must_be_advertise_and_text_closes() {
    let url = start(ServerConfig::default()).await;
    let id = peer(1);
    let mut client = connect(&url).await;
    send(
        &mut client,
        envelope_bytes(
            &id,
            &[],
            1,
            envelope::Body::ListPeers(ListPeers {
                room_id: "table".into(),
            }),
        ),
    )
    .await;
    let closed = tokio::time::timeout(Duration::from_secs(2), client.next())
        .await
        .expect("close timeout");
    assert!(matches!(
        closed,
        None | Some(Ok(WsMessage::Close(_)) | Err(_))
    ));

    let mut text = connect(&url).await;
    text.send(WsMessage::Text("nope".into()))
        .await
        .expect("text");
    let closed = tokio::time::timeout(Duration::from_secs(2), text.next())
        .await
        .expect("close timeout");
    assert!(matches!(
        closed,
        None | Some(Ok(WsMessage::Close(_)) | Err(_))
    ));
}

#[tokio::test]
async fn accept_finish_and_missing_destination() {
    let url = start(ServerConfig::default()).await;
    let a_id = peer(1);
    let b_id = peer(2);
    let mut a = connect(&url).await;
    let mut b = connect(&url).await;
    advertise(&mut a, &a_id, "table").await;
    advertise(&mut b, &b_id, "table").await;

    send(
        &mut a,
        envelope_bytes(
            &a_id,
            &peer(9),
            5,
            envelope::Body::Dial(Dial {
                offer: Some(IceOffer {
                    sdp: "missing".into(),
                }),
            }),
        ),
    )
    .await;
    let missed = tokio::time::timeout(Duration::from_millis(150), b.next()).await;
    assert!(missed.is_err());

    send(
        &mut b,
        envelope_bytes(
            &b_id,
            &a_id,
            6,
            envelope::Body::AcceptDial(protocol::v1::AcceptDial {
                answer: Some(protocol::v1::IceAnswer {
                    sdp: "v=0 answer".into(),
                }),
            }),
        ),
    )
    .await;
    assert!(matches!(
        recv(&mut a).await.body,
        Some(envelope::Body::AcceptDial(_))
    ));

    send(
        &mut a,
        envelope_bytes(
            &a_id,
            &b_id,
            7,
            envelope::Body::Finish(protocol::v1::Finish {}),
        ),
    )
    .await;
    assert!(matches!(
        recv(&mut b).await.body,
        Some(envelope::Body::Finish(_))
    ));

    send(
        &mut b,
        envelope_bytes(
            &b_id,
            &a_id,
            8,
            envelope::Body::HandshakeError(protocol::v1::HandshakeError {}),
        ),
    )
    .await;
    assert!(matches!(
        recv(&mut a).await.body,
        Some(envelope::Body::HandshakeError(_))
    ));
}
