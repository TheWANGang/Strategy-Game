//! Errors of the peer key.

use std::fmt;

/// Result of a peer key operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a peer key operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The platform did not supply random bytes.
    Randomness(String),
    /// The bytes are not a public key that can identify a peer.
    InvalidPeerId,
    /// The proof was not made by this peer for this challenge. Which part is wrong is
    /// not known.
    InvalidProof,
    /// The statement was not signed by this peer in this context.
    InvalidSignature,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Randomness(reason) => write!(f, "no random bytes: {reason}"),
            Self::InvalidPeerId => write!(f, "invalid peer id"),
            Self::InvalidProof => write!(f, "invalid proof of identity"),
            Self::InvalidSignature => write!(f, "invalid signature"),
        }
    }
}

impl std::error::Error for Error {}
