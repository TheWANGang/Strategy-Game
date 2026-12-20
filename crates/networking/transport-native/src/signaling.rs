//! Native signaling WebSocket.

use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use transport::{Error, Result, SignalingMessage, SignalingSocket};

/// Native WebSocket stream used for signaling.
type NativeSocket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// Signaling WebSocket backed by `tokio-tungstenite`.
#[derive(Debug)]
pub struct NativeSignaling {
    /// Write half of the WebSocket.
    write: Arc<Mutex<futures_util::stream::SplitSink<NativeSocket, Message>>>,
    /// Read half of the WebSocket.
    read: Mutex<futures_util::stream::SplitStream<NativeSocket>>,
}

impl NativeSignaling {
    /// Open a `ws:` or `wss:` signaling socket.
    pub(crate) async fn connect(url: &str) -> Result<Self> {
        if !(url.starts_with("ws://") || url.starts_with("wss://")) {
            return Err(Error::InvalidConfig(format!(
                "signaling URL `{url}` must start with ws: or wss:"
            )));
        }

        let (stream, _) = connect_async(url)
            .await
            .map_err(|err| Error::Backend(err.to_string()))?;
        let (write, read) = stream.split();
        Ok(Self {
            write: Arc::new(Mutex::new(write)),
            read: Mutex::new(read),
        })
    }
}

impl SignalingSocket for NativeSignaling {
    /// Send one binary WebSocket message.
    async fn send(&self, bytes: &[u8]) -> Result<()> {
        let mut write = self.write.lock().await;
        write
            .send(Message::binary(bytes::Bytes::copy_from_slice(bytes)))
            .await
            .map_err(|err| Error::Backend(err.to_string()))
    }

    /// Receive the next binary message, skipping ping and pong frames.
    async fn recv(&self) -> Result<SignalingMessage> {
        let mut read = self.read.lock().await;
        loop {
            match read.next().await {
                Some(Ok(Message::Binary(bytes))) => {
                    return Ok(SignalingMessage::Binary(Vec::from(bytes)));
                }
                Some(Ok(Message::Text(_))) => return Err(Error::TextFrame),
                Some(Ok(Message::Close(_))) | None => return Ok(SignalingMessage::Closed),
                Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
                Some(Err(err)) => return Err(Error::Backend(err.to_string())),
            }
        }
    }

    /// Close the signaling WebSocket. An already closed socket succeeds.
    async fn close(&self) -> Result<()> {
        let mut write = self.write.lock().await;
        match write.close().await {
            Ok(()) => Ok(()),
            Err(err) => {
                let message = err.to_string();
                if message.contains("closed") {
                    Ok(())
                } else {
                    Err(Error::Backend(message))
                }
            }
        }
    }
}
