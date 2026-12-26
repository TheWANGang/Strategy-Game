//! One connection to a server.

use std::future::Future;

use bytes::Bytes;

use super::{Error, MaybeSend, MaybeSync, Result, SocketConfig};

/// Receives what happens on a connection.
///
/// Calls come one at a time and in order. They must not block. No call is made from
/// inside a method of [`Socket`], so a handler may use those, or drop the socket.
pub trait SocketHandler: MaybeSend + MaybeSync + 'static {
    /// A message arrived.
    fn on_message(&self, message: Bytes);

    /// There is room again after [`Socket::send`] returned [`Error::BufferFull`].
    fn on_writable(&self) {}

    /// Something went wrong. If the connection cannot continue,
    /// [`on_close`](Self::on_close) follows.
    fn on_error(&self, _error: Error) {}

    /// The connection closed, from either side. Called once, and nothing follows it.
    fn on_close(&self) {}
}

/// A connection to a server. Dropping it closes the connection.
pub trait Socket: Sized {
    /// Connect to a server. Messages can be sent once this returns.
    ///
    /// # Errors
    ///
    /// If the settings are refused, or the server cannot be reached. The handler is
    /// then never called.
    fn connect(
        config: &SocketConfig,
        handler: impl SocketHandler,
    ) -> impl Future<Output = Result<Self>> + MaybeSend;

    /// Whether messages can be sent.
    fn is_open(&self) -> bool;

    /// Queue a message. This never waits.
    ///
    /// # Errors
    ///
    /// The message is not sent if the connection is closed or the buffer is full.
    fn send(&self, message: Bytes) -> Result<()>;

    /// Bytes waiting to be sent.
    fn buffered_amount(&self) -> usize;

    /// Close the connection, and wait until the handler has had its last call.
    ///
    /// Do not wait for this inside a handler, as it waits for the handler to return.
    fn close(&self) -> impl Future<Output = ()> + MaybeSend;
}
