//! Errors shared by both backends.

use std::fmt;

/// Result of a socket operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a socket operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// This crate cannot do that yet.
    NotImplemented,
    /// The connection is closed.
    Closed,
    /// The send buffer is full. The message was not sent.
    /// [`SocketHandler::on_writable`](crate::SocketHandler::on_writable) says when to
    /// try again.
    BufferFull,
    /// The WebSocket implementation reported a failure.
    Backend(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotImplemented => write!(f, "not implemented"),
            Self::Closed => write!(f, "socket is closed"),
            Self::BufferFull => write!(f, "send buffer is full"),
            Self::Backend(reason) => write!(f, "WebSocket error: {reason}"),
        }
    }
}

impl std::error::Error for Error {}
