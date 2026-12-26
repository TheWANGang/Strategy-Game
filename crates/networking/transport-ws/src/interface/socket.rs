//! One connection to a server.

use std::future::Future;
use std::time::Duration;

use bytes::Bytes;

use super::{Error, MaybeSend, MaybeSync, Result, SocketConfig};

/// Largest message that is sent or accepted, in bytes.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;

/// How many bytes can wait to be sent.
pub const MAX_BUFFERED_BYTES: usize = 1024 * 1024;

/// A full buffer is writable again once this little is waiting.
pub(crate) const LOW_BUFFERED_BYTES: usize = MAX_BUFFERED_BYTES / 4;

/// How long closing can take. After this the connection is dropped, with whatever is
/// still waiting to be sent.
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Receives what happens on a connection.
///
/// Calls come one at a time and in order. They must not block. No call is made from
/// inside a method of [`Socket`], so a handler may use those, or drop the socket.
pub trait SocketHandler: MaybeSend + MaybeSync + 'static {
    /// A message arrived. The first can come just before [`Socket::connect`] returns.
    fn on_message(&self, message: Bytes);

    /// There is room again after [`Socket::send`] returned [`Error::BufferFull`].
    fn on_writable(&self) {}

    /// Something went wrong. If the connection cannot continue,
    /// [`on_close`](Self::on_close) follows.
    fn on_error(&self, _error: Error) {}

    /// The connection closed, from either side. Called once, and nothing follows it.
    fn on_close(&self) {}
}

/// A connection to a server.
///
/// Dropping it closes the connection, as [`close`](Self::close) does but without
/// waiting.
pub trait Socket: Sized {
    /// Connect to a server. Messages can be sent once this returns.
    ///
    /// There is no time limit beyond the platform's own. Dropping the future gives up.
    ///
    /// Natively this must be called inside a Tokio runtime, which then drives the
    /// connection.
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
    /// The message is not sent if the connection is closed, the message is larger than
    /// [`MAX_MESSAGE_BYTES`], or the buffer is full.
    fn send(&self, message: Bytes) -> Result<()>;

    /// Bytes waiting to be sent. An approximation: each backend stops counting a
    /// message at a slightly different point.
    fn buffered_amount(&self) -> usize;

    /// Close the connection once what is queued has been sent, and wait until the
    /// handler has had its last call. No more messages are received. Takes at most
    /// [`CLOSE_TIMEOUT`].
    ///
    /// Do not wait for this inside a handler, as it waits for the handler to return.
    fn close(&self) -> impl Future<Output = ()> + MaybeSend;
}

/// Refuse a message over the size limit.
pub(crate) fn check_message(size: usize) -> Result<()> {
    if size > MAX_MESSAGE_BYTES {
        return Err(Error::MessageTooLarge { size });
    }
    Ok(())
}
