//! A socket whose other end is the test, which plays the server.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use crypto::peer_key::PeerKey;
use futures_util::future::{Either, select};
use signaling::{
    Client, ClientConfig, CloseReason, Error, IncomingLink, LinkHandler, PeerAddress, Room,
    SessionId, SignalingHandler,
};
use signaling_protocol::prost::Message;
use signaling_protocol::v1;
use signaling_protocol::v1::client_message::Body as FromClient;
use signaling_protocol::v1::server_message::Body as FromServer;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::watch;
use transport_ws::{MaybeSend, Socket, SocketConfig, SocketHandler};

/// How long the client under test waits for an answer.
const REPLY_TIMEOUT: Duration = Duration::from_millis(300);

/// Long enough that something that has not happened will not happen.
const QUIET: Duration = Duration::from_millis(50);

/// The server's end of each connection, by URL, until the test takes it.
static SERVERS: Mutex<Option<HashMap<String, Server>>> = Mutex::new(None);

/// The server's end of a connection. Dropping it loses the connection.
pub struct Server {
    received: UnboundedReceiver<Bytes>,
    to_client: UnboundedSender<Bytes>,
}

impl Server {
    /// The next message from the client.
    pub async fn next(&mut self) -> FromClient {
        let bytes = within(self.received.recv()).await.expect("a message");
        v1::ClientMessage::decode(bytes)
            .expect("a valid message")
            .body
            .expect("a body")
    }

    pub fn send(&self, body: FromServer) {
        let message = v1::ServerMessage { body: Some(body) };
        self.send_raw(message.encode_to_vec());
    }

    pub fn send_raw(&self, bytes: Vec<u8>) {
        self.to_client.send(bytes.into()).expect("a client");
    }

    /// Whether the client is silent for a while.
    pub async fn is_quiet(&mut self) -> bool {
        is_quiet(&mut self.received).await
    }

    /// Wait until the client closes the connection. Nothing else may arrive.
    pub async fn closed(&mut self) {
        assert_eq!(within(self.received.recv()).await, None);
    }
}

pub struct FakeSocket {
    /// Empty once closed.
    to_server: Arc<Mutex<Option<UnboundedSender<Bytes>>>>,
    /// Closes after the last call to the handler.
    ended: watch::Receiver<()>,
}

impl Socket for FakeSocket {
    fn connect(
        config: &SocketConfig,
        handler: impl SocketHandler,
    ) -> impl Future<Output = transport_ws::Result<Self>> + MaybeSend {
        let url = config.url.clone();
        async move {
            if url.contains("unreachable") {
                std::future::pending::<()>().await;
            }
            let (to_server, received) = mpsc::unbounded_channel();
            let (to_client, mut messages) = mpsc::unbounded_channel();
            let (running, ended) = watch::channel(());
            let closing = to_server.downgrade();
            let to_server = Arc::new(Mutex::new(Some(to_server)));
            let open = Arc::clone(&to_server);
            spawn(async move {
                loop {
                    tokio::select! {
                        message = messages.recv() => {
                            let Some(message) = message else {
                                handler.on_error(transport_ws::Error::Backend("lost".into()));
                                break;
                            };
                            handler.on_message(message);
                        }
                        // Closed from this side.
                        () = async {
                            while closing.upgrade().is_some() {
                                sleep(Duration::from_millis(1)).await;
                            }
                        } => break,
                    }
                }
                open.lock().unwrap().take();
                handler.on_close();
                drop(running);
            });
            let server = Server {
                received,
                to_client,
            };
            SERVERS
                .lock()
                .unwrap()
                .get_or_insert_default()
                .insert(url, server);
            Ok(Self { to_server, ended })
        }
    }

    fn is_open(&self) -> bool {
        self.to_server.lock().unwrap().is_some()
    }

    fn send(&self, message: Bytes) -> transport_ws::Result<()> {
        let to_server = self.to_server.lock().unwrap();
        let to_server = to_server.as_ref().ok_or(transport_ws::Error::Closed)?;
        // A server that is gone looks like this until the client is told.
        let _ = to_server.send(message);
        Ok(())
    }

    fn buffered_amount(&self) -> usize {
        0
    }

    fn close(&self) -> impl Future<Output = ()> + MaybeSend {
        self.to_server.lock().unwrap().take();
        let mut ended = self.ended.clone();
        async move {
            let _ = ended.changed().await;
        }
    }
}

/// What a [`SignalingHandler`] was told.
#[derive(Debug)]
pub enum Seen {
    Incoming(IncomingLink),
    Peers(Room, Vec<PeerAddress>),
    Error(Error),
    Closed,
}

/// What a [`LinkHandler`] was told.
#[derive(Debug, PartialEq)]
pub enum LinkSeen {
    Message(Bytes),
    Closed(CloseReason),
}

/// Writes down every call.
pub struct Recorder<T>(UnboundedSender<T>);

/// The calls to a [`Recorder`].
pub struct Record<T>(UnboundedReceiver<T>);

pub fn recorder<T>() -> (Recorder<T>, Record<T>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    (Recorder(sender), Record(receiver))
}

impl<T> Recorder<T> {
    fn add(&self, seen: T) {
        // Some tests do not look.
        let _ = self.0.send(seen);
    }
}

impl<T> Record<T> {
    pub async fn next(&mut self) -> T {
        within(self.0.recv()).await.expect("another call")
    }

    /// Whether there are no calls for a while.
    pub async fn is_quiet(&mut self) -> bool {
        is_quiet(&mut self.0).await
    }

    /// Wait until the handler is dropped. It may not be called again.
    pub async fn ended(&mut self) {
        assert!(
            within(self.0.recv()).await.is_none(),
            "a call after the last"
        );
    }
}

impl SignalingHandler for Recorder<Seen> {
    fn on_incoming_link(&self, link: IncomingLink) {
        self.add(Seen::Incoming(link));
    }

    fn on_peer_list(&self, room: &Room, peers: Vec<PeerAddress>) {
        self.add(Seen::Peers(room.clone(), peers));
    }

    fn on_error(&self, error: Error) {
        self.add(Seen::Error(error));
    }

    fn on_close(&self) {
        self.add(Seen::Closed);
    }
}

impl LinkHandler for Recorder<LinkSeen> {
    fn on_message(&self, payload: Bytes) {
        self.add(LinkSeen::Message(payload));
    }

    fn on_close(&self, reason: CloseReason) {
        self.add(LinkSeen::Closed(reason));
    }
}

pub fn key(seed: u8) -> Arc<PeerKey> {
    Arc::new(PeerKey::from_bytes(&[seed; PeerKey::BYTES]))
}

pub fn address(seed: u8, session: u64) -> PeerAddress {
    PeerAddress {
        peer: key(seed).id(),
        session: SessionId::from_millis(session),
    }
}

pub fn room() -> Room {
    Room::new("room").unwrap()
}

/// Settings for the peer at `address(1, 100)`.
pub fn config(url: &str) -> ClientConfig {
    ClientConfig {
        reply_timeout: REPLY_TIMEOUT,
        ..ClientConfig::new(url, key(1), SessionId::from_millis(100))
    }
}

/// A connected client, and the test's end of the connection.
pub async fn connect() -> (Client, Server, Record<Seen>) {
    // Natively, time jumps ahead when nothing else is left to do.
    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::pause();
    connect_another().await
}

/// A second client in the same test, as time can be paused only once.
pub async fn connect_another() -> (Client, Server, Record<Seen>) {
    static COUNT: AtomicU64 = AtomicU64::new(0);

    let count = COUNT.fetch_add(1, Ordering::SeqCst);
    let url = format!("wss://Example.org/{count}");
    let (handler, seen) = recorder();
    let client = Client::connect_over::<FakeSocket>(&config(&url), handler)
        .await
        .unwrap();
    let server = SERVERS.lock().unwrap().as_mut().unwrap().remove(&url);
    (client, server.unwrap(), seen)
}

async fn is_quiet<T>(receiver: &mut UnboundedReceiver<T>) -> bool {
    let next = std::pin::pin!(receiver.recv());
    let quiet = std::pin::pin!(sleep(QUIET));
    matches!(select(next, quiet).await, Either::Right(_))
}

/// Fail if this takes too long.
pub async fn within<T>(future: impl Future<Output = T>) -> T {
    let limit = std::pin::pin!(sleep(Duration::from_secs(5)));
    match select(std::pin::pin!(future), limit).await {
        Either::Left((output, _)) => output,
        Either::Right(_) => panic!("the test takes too long"),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use tokio::time::sleep;

#[cfg(target_arch = "wasm32")]
pub async fn sleep(time: Duration) {
    gloo_timers::future::sleep(time).await;
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn(task: impl Future<Output = ()> + Send + 'static) {
    tokio::spawn(task);
}

#[cfg(target_arch = "wasm32")]
fn spawn(task: impl Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(task);
}
