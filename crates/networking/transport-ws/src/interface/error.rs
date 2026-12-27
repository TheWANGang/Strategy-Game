//! Errors shared by both backends.

use std::fmt;

/// Result of a socket operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a socket operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The settings were refused. Trying again will not help.
    InvalidConfig(String),
    /// The connection is closed.
    Closed,
    /// The message is larger than [`MAX_MESSAGE_BYTES`](crate::MAX_MESSAGE_BYTES).
    MessageTooLarge {
        /// Size of the message in bytes.
        size: usize,
    },
    /// The send buffer is full. The message was not sent.
    /// [`SocketHandler::on_writable`](crate::SocketHandler::on_writable) says when to
    /// try again.
    BufferFull,
    /// The connection failed, or the server did something this crate does not accept.
    Backend(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(reason) => write!(f, "invalid socket config: {reason}"),
            Self::Closed => write!(f, "socket is closed"),
            Self::MessageTooLarge { size } => write!(
                f,
                "message of {size} bytes is over the limit of {}",
                crate::MAX_MESSAGE_BYTES
            ),
            Self::BufferFull => write!(f, "send buffer is full"),
            Self::Backend(reason) => write!(f, "WebSocket error: {reason}"),
        }
    }
}

impl std::error::Error for Error {}
