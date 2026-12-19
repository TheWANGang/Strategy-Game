//! Transport errors shared by every backend.

use std::fmt;

/// Result alias for transport operations.
pub type Result<T> = std::result::Result<T, Error>;

/// Failure while configuring or using a transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// [`crate::RtcConfig`] was empty, or named a TURN server.
    InvalidConfig(String),
    /// The session is not in a state that allows this operation.
    InvalidState(&'static str),
    /// The session, channel, or signaling socket is closed.
    Closed,
    /// ICE failed, or the session otherwise cannot continue.
    IceFailed,
    /// The remote data channel label was not [`crate::DATA_CHANNEL_LABEL`].
    UnexpectedDataChannel {
        /// Label the remote peer opened.
        label: String,
    },
    /// A signaling socket delivered a text frame.
    TextFrame,
    /// SDP did not contain a SHA-256 DTLS fingerprint.
    FingerprintMissing,
    /// The backend reported a failure that does not map to a more specific
    /// variant.
    Backend(String),
}

impl fmt::Display for Error {
    /// Format the transport error for logs and callers.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(reason) => write!(f, "invalid transport config: {reason}"),
            Self::InvalidState(reason) => write!(f, "invalid transport state: {reason}"),
            Self::Closed => write!(f, "transport is closed"),
            Self::IceFailed => write!(f, "ICE failed"),
            Self::UnexpectedDataChannel { label } => {
                write!(f, "unexpected data channel label `{label}`")
            }
            Self::TextFrame => write!(f, "signaling socket delivered a text frame"),
            Self::FingerprintMissing => {
                write!(f, "SDP does not contain a SHA-256 DTLS fingerprint")
            }
            Self::Backend(reason) => write!(f, "transport backend error: {reason}"),
        }
    }
}

/// Marker impl; [`fmt::Display`] is the public message.
impl std::error::Error for Error {}
