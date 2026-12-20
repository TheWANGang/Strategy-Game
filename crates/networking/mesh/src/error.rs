//! Mesh errors reported to the layer above.

use protocol::v1::AdvertiseRejectReason;

use crate::auth::SignatureError;
use crate::id::PeerId;

/// Result alias for mesh operations.
pub type Result<T> = std::result::Result<T, Error>;

/// Failure while joining or using the mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Local configuration was incomplete or the key did not match the peer id.
    InvalidConfig(&'static str),
    /// A peer id or public key was not 32 bytes.
    InvalidPeerId,
    /// The signaling server rejected `Advertise`.
    JoinRejected(AdvertiseRejectReason),
    /// The destination is not `Direct` or `Relayed`.
    Unreachable(PeerId),
    /// The destination is known but still in ICE or `Hello`.
    NotReady(PeerId),
    /// The encoded frame would exceed [`protocol::MAX_FRAME_BYTES`].
    PayloadTooLarge,
    /// The mesh is closed.
    Closed,
    /// A protocol check failed.
    Protocol(&'static str),
    /// The operating system or browser could not provide random bytes.
    Entropy,
    /// A caller-provided signing or verification operation failed.
    Authentication(SignatureError),
    /// The transport backend failed.
    Transport(transport::Error),
}

impl std::fmt::Display for Error {
    /// Format the mesh error for logs and callers.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig(reason) => write!(f, "invalid mesh config: {reason}"),
            Self::InvalidPeerId => write!(f, "peer id must be {0} bytes", protocol::PEER_ID_BYTES),
            Self::JoinRejected(reason) => write!(f, "join rejected: {reason:?}"),
            Self::Unreachable(peer) => write!(f, "peer {peer} is unreachable"),
            Self::NotReady(peer) => write!(f, "peer {peer} is not ready for application bytes"),
            Self::PayloadTooLarge => write!(f, "payload exceeds MAX_FRAME_BYTES"),
            Self::Closed => write!(f, "mesh is closed"),
            Self::Protocol(reason) => write!(f, "mesh protocol error: {reason}"),
            Self::Entropy => f.write_str("could not generate a mesh incarnation id"),
            Self::Authentication(err) => write!(f, "mesh authentication failed: {err}"),
            Self::Transport(err) => write!(f, "{err}"),
        }
    }
}

/// Marker impl; [`std::fmt::Display`] is the public message.
impl std::error::Error for Error {}

impl From<transport::Error> for Error {
    /// Wrap a transport backend error.
    fn from(value: transport::Error) -> Self {
        Self::Transport(value)
    }
}
