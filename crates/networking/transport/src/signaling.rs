//! Signaling socket.
//!
//! Each binary message is one encoded signaling payload. There is no length
//! prefix. A text frame is a protocol error: the caller closes the socket.
//! Gameplay never uses this channel.

use std::future::Future;

use crate::error::Result;

/// One message read from the signaling socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignalingMessage {
    /// Binary payload. The mesh treats this as one protobuf `Envelope`.
    Binary(Vec<u8>),
    /// The peer or the server closed the socket.
    Closed,
}

/// Signaling socket that sends and receives binary messages.
///
/// Methods take `&self` so a reader task and a writer task can share the
/// socket. Only one task should poll [`Self::recv`].
#[cfg_attr(not(target_arch = "wasm32"), trait_variant::make(Send))]
pub trait SignalingSocket {
    /// Send one binary message.
    fn send(&self, bytes: &[u8]) -> impl Future<Output = Result<()>>;

    /// Receive the next binary message, or [`SignalingMessage::Closed`].
    ///
    /// # Errors
    ///
    /// Returns [`crate::Error::TextFrame`] if the server sends a text frame.
    fn recv(&self) -> impl Future<Output = Result<SignalingMessage>>;

    /// Close the socket. Closing an already closed socket succeeds.
    fn close(&self) -> impl Future<Output = Result<()>>;
}
