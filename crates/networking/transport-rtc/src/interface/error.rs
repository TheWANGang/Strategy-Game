//! Errors shared by both backends.

use std::fmt;

/// Result of a transport operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a transport operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// A configuration was refused.
    InvalidConfig(String),
    /// An offer or answer does not say clearly which certificate its peer uses.
    InvalidDescription(&'static str),
    /// The peer or channel is not in a state that allows this call.
    InvalidState(&'static str),
    /// The peer or channel is closed.
    Closed,
    /// The message is larger than [`MAX_MESSAGE_BYTES`](crate::MAX_MESSAGE_BYTES).
    MessageTooLarge {
        /// Size of the refused message in bytes.
        size: usize,
    },
    /// The channel's send buffer is full. The message was not sent.
    /// [`ChannelHandler::on_writable`](crate::ChannelHandler::on_writable) says when to
    /// try again.
    BufferFull,
    /// The WebRTC implementation reported a failure.
    Backend(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(reason) => write!(f, "invalid transport config: {reason}"),
            Self::InvalidDescription(reason) => write!(f, "invalid offer or answer: {reason}"),
            Self::InvalidState(reason) => write!(f, "invalid transport state: {reason}"),
            Self::Closed => write!(f, "transport is closed"),
            Self::MessageTooLarge { size } => write!(
                f,
                "message of {size} bytes is over the limit of {}",
                crate::MAX_MESSAGE_BYTES
            ),
            Self::BufferFull => write!(f, "send buffer is full"),
            Self::Backend(reason) => write!(f, "WebRTC error: {reason}"),
        }
    }
}

impl std::error::Error for Error {}
