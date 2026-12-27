//! What can go wrong.

use std::fmt;

use crypto::peer_key::{self, PeerId};

/// Result of an identity operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Why the other peer's identity is not known. The connection should be closed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The channel closed first. The other peer may have refused this one.
    Closed,
    /// The other peer says it is somebody else than expected.
    WrongPeer {
        /// Who should be there.
        expected: PeerId,
        /// Who it says it is, which is not proven.
        actual: PeerId,
    },
    /// The other peer does not hold the key for its id, or somebody sits between the two.
    InvalidProof,
    /// The other peer sent something that makes no sense.
    Protocol(&'static str),
    /// The platform did not supply random bytes.
    Randomness(String),
    /// The connection failed, or is not ready for this call.
    Transport(transport_rtc::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => write!(f, "closed before the peer proved who it is"),
            Self::WrongPeer { expected, actual } => {
                write!(f, "expected peer {expected}, but {actual} answered")
            }
            Self::InvalidProof => write!(f, "the peer did not prove who it is"),
            Self::Protocol(reason) => write!(f, "invalid message from the peer: {reason}"),
            Self::Randomness(reason) => write!(f, "no random bytes: {reason}"),
            Self::Transport(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<transport_rtc::Error> for Error {
    fn from(error: transport_rtc::Error) -> Self {
        match error {
            transport_rtc::Error::Closed => Self::Closed,
            error => Self::Transport(error),
        }
    }
}

impl From<peer_key::Error> for Error {
    fn from(error: peer_key::Error) -> Self {
        match error {
            peer_key::Error::Randomness(reason) => Self::Randomness(reason),
            peer_key::Error::InvalidPeerId => Self::Protocol("the peer id is not valid"),
            // Also stands for errors this crate does not know, so that they never pass.
            _ => Self::InvalidProof,
        }
    }
}
