//! Two native sessions complete a loopback handshake and exchange a frame.

use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::accept_async;
use transport::{
    HandshakeMessage, HandshakePort, IceServer, MessageChannel, PeerSession, Result, RtcConfig,
    SignalingMessage, SignalingSocket, Transport,
};
use transport_native::NativeTransport;

struct Port {
    tx: mpsc::UnboundedSender<HandshakeMessage>,
    rx: mpsc::UnboundedReceiver<HandshakeMessage>,
}

impl HandshakePort for Port {
    async fn send(&mut self, message: HandshakeMessage) -> Result<()> {
        self.tx.send(message).map_err(|_| transport::Error::Closed)
    }

    async fn recv(&mut self) -> Result<HandshakeMessage> {
        self.rx.recv().await.ok_or(transport::Error::Closed)
    }
}

fn pipe() -> (Port, Port) {
    let (a_tx, a_rx) = mpsc::unbounded_channel();
    let (b_tx, b_rx) = mpsc::unbounded_channel();
    (Port { tx: a_tx, rx: b_rx }, Port { tx: b_tx, rx: a_rx })
}

fn stun_config() -> RtcConfig {
    let stun = IceServer::stun(["stun:127.0.0.1:9"]).expect("stun");
    RtcConfig::new([stun]).expect("config")
}

#[tokio::test(flavor = "multi_thread")]
async fn loopback_offer_answer_exchanges_bytes() {
    let config = stun_config();
    let transport = NativeTransport;

    let offerer = transport.open_session(&config).await.expect("offerer");
    let answerer = transport.open_session(&config).await.expect("answerer");
    let (mut offer_port, mut answer_port) = pipe();

    let handshake = async {
        let offer = offerer.offer(&mut offer_port);
        let answer = answerer.answer(&mut answer_port);
        tokio::join!(offer, answer)
    };
    let (offer_channel, answer_channel) = tokio::time::timeout(Duration::from_secs(15), handshake)
        .await
        .expect("handshake timed out");
    let offer_channel = offer_channel.expect("offer");
    let answer_channel = answer_channel.expect("answer");

    offer_channel.send(b"ping").await.expect("send");
    let received = tokio::time::timeout(Duration::from_secs(5), answer_channel.recv())
        .await
        .expect("recv timed out")
        .expect("recv");
    assert_eq!(received.as_deref(), Some(&b"ping"[..]));

    offer_channel.close().await.expect("close offer");
    answer_channel.close().await.expect("close answer");
    offerer.close().await.expect("close offerer");
    answerer.close().await.expect("close answerer");
}

#[tokio::test(flavor = "multi_thread")]
async fn signaling_exchanges_binary_frames() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = accept_async(stream).await.expect("websocket");
        use futures_util::{SinkExt, StreamExt};
        while let Some(Ok(message)) = socket.next().await {
            if message.is_binary() {
                socket.send(message).await.expect("echo");
            }
        }
    });

    let socket = NativeTransport
        .connect_signaling(&format!("ws://{addr}"))
        .await
        .expect("connect");
    socket.send(b"hello").await.expect("send");
    let received = tokio::time::timeout(Duration::from_secs(5), socket.recv())
        .await
        .expect("recv timed out")
        .expect("recv");
    assert_eq!(received, SignalingMessage::Binary(b"hello".to_vec()));
    socket.close().await.expect("close");
    server.abort();
}
