//! The client over a real WebSocket, which the other tests replace.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use bytes::Bytes;
use crypto::peer_key::PeerKey;
use futures_util::{SinkExt, StreamExt};
use signaling::{
    Client, ClientConfig, Error, IncomingLink, LinkHandler, PeerAddress, Room, SessionId,
    SignalingHandler,
};
use signaling_protocol::prost::Message as _;
use signaling_protocol::v1;
use signaling_protocol::v1::client_message::Body as FromClient;
use signaling_protocol::v1::server_message::Body as FromServer;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

struct Ignore;

impl SignalingHandler for Ignore {
    fn on_incoming_link(&self, _link: IncomingLink) {}
    fn on_peer_list(&self, _room: &Room, _peers: Vec<PeerAddress>) {}
}

struct Messages(mpsc::UnboundedSender<Bytes>);

impl LinkHandler for Messages {
    fn on_message(&self, payload: Bytes) {
        self.0.send(payload).unwrap();
    }
}

/// Accepts every dial, and sends back what arrives on the link. Returns when the client
/// has closed.
async fn serve(listener: TcpListener) {
    let (tcp, _) = listener.accept().await.unwrap();
    let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
    while let Some(Ok(message)) = socket.next().await {
        let Message::Binary(bytes) = message else {
            continue;
        };
        let answer = match v1::ClientMessage::decode(bytes).unwrap().body.unwrap() {
            FromClient::Dial(dial) => FromServer::Dialed(v1::Dialed {
                nonce: dial.nonce,
                link_id: 7,
                ttl_ms: 20_000,
            }),
            FromClient::LinkMessage(message) => FromServer::LinkMessage(message),
            other => panic!("unexpected: {other:?}"),
        };
        let answer = v1::ServerMessage { body: Some(answer) };
        let answer = Message::Binary(answer.encode_to_vec().into());
        socket.send(answer).await.unwrap();
    }
}

fn config(url: String) -> ClientConfig {
    let key = Arc::new(PeerKey::generate().unwrap());
    ClientConfig::new(url, key, SessionId::now())
}

#[tokio::test]
async fn a_link_works_over_a_real_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = config(format!("ws://{}", listener.local_addr().unwrap()));
    let server = tokio::spawn(serve(listener));

    let client = Client::connect(&config, Ignore).await.unwrap();
    let (sender, mut messages) = mpsc::unbounded_channel();
    let address = PeerAddress {
        peer: config.key.id(),
        session: config.session,
    };
    let room = Room::new("room").unwrap();
    let link = client.dial(&room, address, Messages(sender)).await.unwrap();
    link.send(Bytes::from_static(b"hello")).unwrap();
    assert_eq!(messages.recv().await.unwrap(), "hello");

    client.close().await;
    server.await.unwrap();
}

#[tokio::test]
async fn failing_to_connect_is_an_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    drop(listener);
    let error = Client::connect(&config(url), Ignore).await.unwrap_err();
    assert!(matches!(error, Error::Connection(_)), "{error}");
}
