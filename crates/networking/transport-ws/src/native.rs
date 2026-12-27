//! Native backend, on the `tokio-tungstenite` crate.
//!
//! Two tasks run per connection. The writer takes queued messages to the network. The
//! reader makes every handler call, so they come one at a time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bytes::Bytes;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::error::{CapacityError, ProtocolError, UrlError};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
};

use crate::interface::{LOW_BUFFERED_BYTES, check_message};
use crate::{
    CLOSE_TIMEOUT, Error, MAX_BUFFERED_BYTES, MAX_MESSAGE_BYTES, Result, Socket, SocketConfig,
    SocketHandler,
};

#[cfg(test)]
mod tests;

type Stream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// From a [`WebSocket`] to its writer.
enum Command {
    Send(Bytes),
    Close,
}

/// To the reader.
enum Notice {
    Writable,
    /// This side is closing.
    Closing,
    /// The writer cannot go on.
    Failed(Error),
}

#[derive(Debug)]
struct Shared {
    open: AtomicBool,
    /// Bytes queued and not yet handed to the operating system.
    buffered: AtomicUsize,
    /// Whether a send was refused since the socket was last writable.
    blocked: AtomicBool,
}

impl Shared {
    /// Whether a refused sender should be told there is room. True once per refusal.
    fn unblock(&self) -> bool {
        self.buffered.load(Ordering::SeqCst) <= LOW_BUFFERED_BYTES
            && self.blocked.swap(false, Ordering::SeqCst)
    }

    fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }

    /// Refuse further sends. Returns whether the socket was open until now.
    fn mark_closed(&self) -> bool {
        self.open.swap(false, Ordering::SeqCst)
    }
}

/// A connection to a server.
#[derive(Debug)]
pub struct WebSocket {
    shared: Arc<Shared>,
    commands: mpsc::UnboundedSender<Command>,
    notices: mpsc::UnboundedSender<Notice>,
    /// Turns true after the handler's last call.
    ended: watch::Receiver<bool>,
}

impl WebSocket {
    async fn connect_trusting(
        roots: RootCertStore,
        config: &SocketConfig,
        handler: impl SocketHandler,
    ) -> Result<Self> {
        config.check()?;
        let runtime = Handle::try_current()
            .map_err(|_| Error::Backend("connecting needs a Tokio runtime".into()))?;
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        // Messages are small and often wanted at once, so do not let TCP collect them.
        let disable_nagle = true;
        let (stream, _) = connect_async_tls_with_config(
            config.url.as_str(),
            Some(limits),
            disable_nagle,
            Some(tls(roots)?),
        )
        .await
        .map_err(|error| connect_error(&error))?;
        Ok(Self::start(&runtime, stream, handler))
    }

    fn start(runtime: &Handle, stream: Stream, handler: impl SocketHandler) -> Self {
        let shared = Arc::new(Shared {
            open: AtomicBool::new(true),
            buffered: AtomicUsize::new(0),
            blocked: AtomicBool::new(false),
        });
        let (commands, command_queue) = mpsc::unbounded_channel();
        let (notices, notice_queue) = mpsc::unbounded_channel();
        let (ended_sender, ended) = watch::channel(false);
        let (sink, stream) = stream.split();
        let writer = runtime.spawn(write(
            sink,
            Arc::clone(&shared),
            command_queue,
            notices.clone(),
        ));
        let reader = read(stream, Arc::clone(&shared), handler, notice_queue, writer);
        runtime.spawn(async move {
            reader.await;
            let _ = ended_sender.send(true);
        });
        Self {
            shared,
            commands,
            notices,
            ended,
        }
    }

    fn start_closing(&self) {
        if self.shared.mark_closed() {
            let _ = self.commands.send(Command::Close);
            let _ = self.notices.send(Notice::Closing);
        }
    }
}

impl Socket for WebSocket {
    async fn connect(config: &SocketConfig, handler: impl SocketHandler) -> Result<Self> {
        let roots = webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect();
        Self::connect_trusting(roots, config, handler).await
    }

    fn is_open(&self) -> bool {
        self.shared.is_open()
    }

    fn send(&self, message: Bytes) -> Result<()> {
        let size = message.len();
        check_message(size)?;
        if !self.is_open() {
            return Err(Error::Closed);
        }
        let reserve = || {
            self.shared
                .buffered
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |buffered| {
                    (buffered + size <= MAX_BUFFERED_BYTES).then_some(buffered + size)
                })
                .is_ok()
        };
        while !reserve() {
            self.shared.blocked.store(true, Ordering::SeqCst);
            // The writer may have drained the buffer just before `blocked` was set, and
            // would then never report it.
            if !self.shared.unblock() {
                return Err(Error::BufferFull);
            }
        }
        self.commands
            .send(Command::Send(message))
            .map_err(|_| Error::Closed)
    }

    fn buffered_amount(&self) -> usize {
        self.shared.buffered.load(Ordering::SeqCst)
    }

    async fn close(&self) {
        self.start_closing();
        // An error means the reader is gone, which is an end too.
        let _ = self.ended.clone().wait_for(|ended| *ended).await;
    }
}

impl Drop for WebSocket {
    fn drop(&mut self) {
        self.start_closing();
    }
}

/// Take queued messages to the network, in order.
async fn write(
    mut sink: SplitSink<Stream, Message>,
    shared: Arc<Shared>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    notices: mpsc::UnboundedSender<Notice>,
) {
    while let Some(command) = commands.recv().await {
        let Command::Send(message) = command else {
            // The reader sees how it ends.
            let _ = sink.close().await;
            return;
        };
        let size = message.len();
        // Waits while the operating system's buffer is full.
        let sent = sink.send(Message::Binary(message)).await;
        shared.buffered.fetch_sub(size, Ordering::SeqCst);
        match sent {
            Ok(()) => {
                if shared.unblock() {
                    let _ = notices.send(Notice::Writable);
                }
            }
            // The server is closing, which the reader sees too.
            Err(
                WsError::ConnectionClosed
                | WsError::AlreadyClosed
                | WsError::Protocol(ProtocolError::SendAfterClosing),
            ) => return,
            Err(error) => {
                let _ = notices.send(Notice::Failed(backend(&error)));
                return;
            }
        }
    }
}

/// Make every handler call for one connection.
async fn read(
    mut stream: SplitStream<Stream>,
    shared: Arc<Shared>,
    handler: impl SocketHandler,
    mut notices: mpsc::UnboundedReceiver<Notice>,
    writer: JoinHandle<()>,
) {
    let deadline = tokio::time::sleep(CLOSE_TIMEOUT);
    tokio::pin!(deadline);
    let mut closing = false;
    let failure = loop {
        let mut start_deadline = false;
        tokio::select! {
            message = stream.next() => match message {
                Some(Ok(Message::Close(_))) => {
                    shared.mark_closed();
                    start_deadline = true;
                }
                // Closed by this side: what still arrives is dropped, as in a browser.
                Some(Ok(_)) if !shared.is_open() => {}
                Some(Ok(Message::Binary(message))) => handler.on_message(message),
                Some(Ok(Message::Text(_))) => {
                    handler.on_error(Error::Backend("received a text message".into()));
                }
                // The crate answers pings itself.
                Some(Ok(_)) => {}
                Some(Err(error)) => break Some(backend(&error)),
                None => break None,
            },
            Some(notice) = notices.recv() => match notice {
                Notice::Writable if shared.is_open() => handler.on_writable(),
                Notice::Writable => {}
                Notice::Closing => start_deadline = true,
                Notice::Failed(error) => break Some(error),
            },
            () = &mut deadline, if closing => break None,
        }
        if start_deadline && !closing {
            closing = true;
            deadline
                .as_mut()
                .reset(tokio::time::Instant::now() + CLOSE_TIMEOUT);
        }
    };
    writer.abort();
    // Once closing has started, how the connection ends no longer matters.
    if shared.mark_closed()
        && let Some(error) = failure
    {
        handler.on_error(error);
    }
    handler.on_close();
}

/// Encryption for `wss:` URLs, trusting servers that `roots` vouch for.
fn tls(roots: RootCertStore) -> Result<Connector> {
    let provider = Arc::new(cryptography());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| Error::Backend(error.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Connector::Rustls(Arc::new(config)))
}

/// Named here, as rustls otherwise panics unless the program has picked one.
#[expect(
    deprecated,
    reason = "only for lacking post-quantum algorithms, which `webrtc` does not use either"
)]
fn cryptography() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

fn connect_error(error: &WsError) -> Error {
    match error {
        WsError::Url(UrlError::UnableToConnect(_)) => backend(error),
        WsError::Url(_) | WsError::HttpFormat(_) => Error::InvalidConfig(error.to_string()),
        _ => backend(error),
    }
}

fn backend(error: &WsError) -> Error {
    match error {
        WsError::Capacity(CapacityError::MessageTooLong { size, .. }) => {
            Error::MessageTooLarge { size: *size }
        }
        _ => Error::Backend(error.to_string()),
    }
}
