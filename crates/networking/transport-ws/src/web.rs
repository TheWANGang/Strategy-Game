//! Browser backend, on the browser's `WebSocket`. Not written yet.

use std::convert::Infallible;
use std::future::{Future, ready};

use bytes::Bytes;

use crate::{Error, MaybeSend, Result, Socket, SocketConfig, SocketHandler};

/// A connection to a server.
///
/// None can exist until this backend is written.
#[derive(Debug)]
pub struct WebSocket {
    never: Infallible,
}

impl Socket for WebSocket {
    fn connect(
        _config: &SocketConfig,
        _handler: impl SocketHandler,
    ) -> impl Future<Output = Result<Self>> + MaybeSend {
        ready(Err(Error::NotImplemented))
    }

    fn is_open(&self) -> bool {
        match self.never {}
    }

    fn send(&self, _message: Bytes) -> Result<()> {
        match self.never {}
    }

    fn buffered_amount(&self) -> usize {
        match self.never {}
    }

    async fn close(&self) {
        match self.never {}
    }
}
