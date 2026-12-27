//! One connection to the signaling server.

use std::fmt;
use std::sync::Arc;

use bytes::Bytes;
use signaling_protocol::prost::Message;
use signaling_protocol::v1;
use signaling_protocol::v1::client_message::Body;
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::sync::{oneshot, watch};
use transport_ws::{MaybeSend, MaybeSync, Socket, SocketConfig, SocketHandler, WebSocket};

use crate::driver::{Command, Driver, Event};
use crate::{
    ClientConfig, Error, Link, LinkHandler, PeerAddress, Result, Room, SignalingHandler, runtime,
};

/// Sends messages to the server. Hides which [`Socket`] does it.
pub trait Outbound: MaybeSend + MaybeSync {
    fn send(&self, body: Body) -> Result<()>;
}

impl<S: Socket + MaybeSend + MaybeSync> Outbound for S {
    fn send(&self, body: Body) -> Result<()> {
        let message = v1::ClientMessage { body: Some(body) };
        Ok(Socket::send(self, message.encode_to_vec().into())?)
    }
}

/// Passes what the socket reports on to the driver.
struct SocketEvents(UnboundedSender<Event>);

/// If the driver has ended, nobody wants to know.
impl SocketHandler for SocketEvents {
    fn on_message(&self, message: Bytes) {
        let _ = self.0.send(Event::Message(message));
    }

    fn on_error(&self, error: transport_ws::Error) {
        let _ = self.0.send(Event::SocketError(error));
    }

    fn on_close(&self) {
        let _ = self.0.send(Event::SocketClosed);
    }
}

/// One connection to the signaling server.
///
/// Dropping it closes the connection and all its links, as [`close`](Self::close) does
/// but without waiting.
pub struct Client {
    outbound: Arc<dyn Outbound>,
    events: UnboundedSender<Event>,
    /// Closes when the driver has ended.
    ended: watch::Receiver<()>,
}

impl Client {
    /// Connect to the server.
    ///
    /// Natively this must be called inside a Tokio runtime, which then drives the
    /// connection.
    ///
    /// # Errors
    ///
    /// If the settings are refused, or the server cannot be reached in time. The handler
    /// is then never called.
    pub async fn connect(config: &ClientConfig, handler: impl SignalingHandler) -> Result<Self> {
        Self::connect_over::<WebSocket>(config, handler).await
    }

    /// Connect to the server over another kind of socket, for example a fake in tests.
    ///
    /// # Errors
    ///
    /// Those of [`connect`](Self::connect).
    pub async fn connect_over<S>(
        config: &ClientConfig,
        handler: impl SignalingHandler,
    ) -> Result<Self>
    where
        S: Socket + MaybeSend + MaybeSync + 'static,
    {
        let host = config.host()?;
        let (events, queue) = mpsc::unbounded_channel();
        let socket_config = SocketConfig::new(&config.url);
        let socket = tokio::select! {
            socket = S::connect(&socket_config, SocketEvents(events.clone())) => socket?,
            () = runtime::sleep(config.reply_timeout) => return Err(Error::TimedOut),
        };
        // On the web everything stays on one thread.
        #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
        let socket = Arc::new(socket);
        let (running, ended) = watch::channel(());
        let driver = Driver::new(
            config,
            host,
            Arc::clone(&socket),
            events.clone(),
            Box::new(handler),
        );
        runtime::spawn(async move {
            driver.run(queue).await;
            drop(running);
        });
        Ok(Self {
            outbound: socket,
            events,
            ended,
        })
    }

    /// List this peer in a room, and keep it listed for as long as the client is
    /// connected. Returns once the server has accepted it.
    ///
    /// If the server refuses later, [`SignalingHandler::on_error`] says so. Dropping the
    /// future does not take it back.
    ///
    /// # Errors
    ///
    /// If the server refuses or does not answer, or the connection is closed.
    pub async fn advertise(&self, room: &Room) -> Result<()> {
        let room = room.clone();
        self.request(|reply| Command::Advertise { room, reply })
            .await
    }

    /// Ask who is in a room. The answer goes to [`SignalingHandler::on_peer_list`].
    ///
    /// This peer does not have to be there itself.
    ///
    /// # Errors
    ///
    /// If the request cannot be sent. A missing answer is not reported.
    pub fn request_peers(&self, room: &Room) -> Result<()> {
        self.outbound.send(Body::ListPeers(v1::ListPeers {
            room: room.as_str().into(),
        }))
    }

    /// Open a link to a peer in a room. Messages can be sent once this returns, but the
    /// other peer has not accepted yet.
    ///
    /// Dropping the future closes the link.
    ///
    /// # Errors
    ///
    /// [`Error::Inaccessible`] if the peer cannot be reached, [`Error::Limited`] if the
    /// server allows no more links, or if the server does not answer or the connection is
    /// closed. The handler is then never called.
    pub async fn dial(
        &self,
        room: &Room,
        address: PeerAddress,
        handler: impl LinkHandler,
    ) -> Result<Link> {
        let room = room.clone();
        let handler = Box::new(handler);
        self.request(|reply| Command::Dial {
            room,
            address,
            handler,
            reply,
        })
        .await
    }

    /// Whether the client is connected.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.events.is_closed()
    }

    /// Close every link and then the connection, and wait until all handlers have had
    /// their last call. What is queued is sent first.
    ///
    /// Do not wait for this inside a handler, as it waits for the handler to return.
    pub async fn close(&self) {
        let _ = self.events.send(Event::Command(Command::Shutdown));
        // Nothing is ever sent, so this returns when the driver has ended.
        let _ = self.ended.clone().changed().await;
    }

    /// Give the driver a command, and wait for its answer.
    async fn request<T>(
        &self,
        command: impl FnOnce(oneshot::Sender<Result<T>>) -> Command,
    ) -> Result<T> {
        let (reply, answer) = oneshot::channel();
        self.events
            .send(Event::Command(command(reply)))
            .map_err(|_| Error::Closed)?;
        answer.await.unwrap_or(Err(Error::Closed))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Command(Command::Shutdown));
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("open", &self.is_open())
            .finish_non_exhaustive()
    }
}
