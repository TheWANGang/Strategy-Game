//! What can go wrong.

use std::fmt;

/// Result of a mesh operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a mesh operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The settings were refused.
    InvalidConfig(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(reason) => write!(f, "invalid mesh config: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

/// Why the mesh wants a connection closed, or the attempt to make it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CloseReason {
    /// It is not needed, took too long, or the mesh is closed. Nothing went wrong.
    Decided,
    /// The mesh's channel closed, so the connection is gone.
    Lost,
    /// The other peer sent something that makes no sense.
    Protocol(&'static str),
    /// The other peer sent more than there is room for.
    TooMuch,
}

impl fmt::Display for CloseReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decided => write!(f, "the mesh does not need the connection"),
            Self::Lost => write!(f, "the connection was lost"),
            Self::Protocol(reason) => write!(f, "invalid message: {reason}"),
            Self::TooMuch => write!(f, "it sent too much at once"),
        }
    }
}

impl std::fmt::Display for crate::Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full => write!(f, "this peer has enough connections"),
            Self::Myself => write!(f, "the caller claims to be this peer"),
            Self::Closed => write!(f, "the mesh is closed"),
        }
    }
}

impl std::error::Error for crate::Refusal {}
