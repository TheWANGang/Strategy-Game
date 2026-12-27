//! What can go wrong.

use std::fmt;

use crate::Room;

/// Result of a signaling operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a signaling operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The settings were refused. Trying again will not help.
    InvalidConfig(String),
    /// The name of a room is empty, or longer than
    /// [`MAX_ROOM_BYTES`](crate::MAX_ROOM_BYTES).
    InvalidRoom,
    /// The connection or the link is closed.
    Closed,
    /// The payload is larger than [`MAX_PAYLOAD_BYTES`](crate::MAX_PAYLOAD_BYTES).
    PayloadTooLarge {
        /// Size of the payload in bytes.
        size: usize,
    },
    /// Too much is waiting to be sent. The message was not sent.
    BufferFull,
    /// The server did not answer in time.
    TimedOut,
    /// The server does not list this peer in the room.
    Rejected {
        /// The room.
        room: Room,
        /// Why not.
        reason: RejectReason,
    },
    /// The dialed peer is not in the room, or cannot be reached.
    Inaccessible,
    /// The server allows no more links for now.
    Limited,
    /// The server sent something that makes no sense.
    Protocol(String),
    /// The connection failed.
    Connection(String),
}

/// Why the server does not list a peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RejectReason {
    /// The server did not accept the proof of this peer's identity.
    BadProof,
    /// The room has no space.
    RoomFull,
    /// The server does not accept the room or the address.
    Invalid,
    /// This client advertises in too many rooms.
    Limited,
    /// The server gave no reason that this version knows.
    Unknown,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(reason) => write!(f, "invalid signaling config: {reason}"),
            Self::InvalidRoom => write!(f, "invalid room name"),
            Self::Closed => write!(f, "closed"),
            Self::PayloadTooLarge { size } => write!(
                f,
                "payload of {size} bytes is over the limit of {}",
                crate::MAX_PAYLOAD_BYTES
            ),
            Self::BufferFull => write!(f, "send buffer is full"),
            Self::TimedOut => write!(f, "the signaling server did not answer"),
            Self::Rejected { room, reason } => {
                write!(f, "not advertised in room {room}: {reason}")
            }
            Self::Inaccessible => write!(f, "the peer cannot be reached"),
            Self::Limited => write!(f, "too many links"),
            Self::Protocol(reason) => write!(f, "invalid message from the server: {reason}"),
            Self::Connection(reason) => write!(f, "signaling connection failed: {reason}"),
        }
    }
}

impl fmt::Display for RejectReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadProof => "the proof of identity was not accepted",
            Self::RoomFull => "the room is full",
            Self::Invalid => "the room or address is not valid",
            Self::Limited => "too many rooms",
            Self::Unknown => "no known reason",
        })
    }
}

impl std::error::Error for Error {}

impl From<transport_ws::Error> for Error {
    fn from(error: transport_ws::Error) -> Self {
        match error {
            transport_ws::Error::InvalidConfig(reason) => Self::InvalidConfig(reason),
            transport_ws::Error::Closed => Self::Closed,
            transport_ws::Error::BufferFull => Self::BufferFull,
            transport_ws::Error::Backend(reason) => Self::Connection(reason),
            other => Self::Connection(other.to_string()),
        }
    }
}
