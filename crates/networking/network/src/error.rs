//! What can go wrong.

use std::fmt;

use peer::PeerAddress;

/// Result of a network operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a network operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The settings were refused.
    InvalidConfig(String),
    /// There is no direct connection to the peer.
    NotConnected,
    /// The network was not started with a channel that has this id.
    UnknownChannel(u16),
    /// The message was not sent.
    Send(transport_rtc::Error),
    /// The connection to the signaling server failed. It is tried again.
    Signaling(signaling::Error),
    /// An attempt to connect to a peer failed, or the connection was lost.
    Peer {
        /// The other peer. If it called, and the attempt failed early, this is only who it
        /// said it was.
        peer: PeerAddress,
        /// What happened.
        reason: PeerError,
    },
}

/// What went wrong with one connection, or the attempt to make it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PeerError {
    /// The signaling server could not introduce the peers.
    Signaling(signaling::Error),
    /// The other peer ended the conversation before there was a connection.
    HungUp,
    /// The other peer has as many connections as it wants.
    Full,
    /// The other peer does not want this one.
    NotWelcome,
    /// This side does not want the other peer.
    NotAdmitted,
    /// The other peer did not prove who it is.
    Identity(identity::Error),
    /// The connection could not be made.
    Transport(transport_rtc::Error),
    /// Contact was lost, or the other peer closed the connection.
    Lost,
    /// The other peer sent something that makes no sense.
    Protocol(&'static str),
    /// The other peer sent more than there is room for.
    TooMuch,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(reason) => write!(f, "invalid network config: {reason}"),
            Self::NotConnected => write!(f, "not directly connected to the peer"),
            Self::UnknownChannel(id) => write!(f, "the network has no channel {id}"),
            Self::Send(error) => error.fmt(f),
            Self::Signaling(error) => write!(f, "signaling: {error}"),
            Self::Peer { peer, reason } => write!(f, "peer {}: {reason}", peer.peer),
        }
    }
}

impl fmt::Display for PeerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Signaling(error) => write!(f, "cannot be called: {error}"),
            Self::HungUp => write!(f, "it ended the call"),
            Self::Full => write!(f, "it has enough connections"),
            Self::NotWelcome => write!(f, "it does not want this peer"),
            Self::NotAdmitted => write!(f, "not admitted"),
            Self::Identity(error) => error.fmt(f),
            Self::Transport(error) => error.fmt(f),
            Self::Lost => write!(f, "the connection was lost"),
            Self::Protocol(reason) => write!(f, "invalid message: {reason}"),
            Self::TooMuch => write!(f, "it sent too much at once"),
        }
    }
}

impl std::error::Error for Error {}
impl std::error::Error for PeerError {}

impl From<signaling::Error> for PeerError {
    fn from(error: signaling::Error) -> Self {
        Self::Signaling(error)
    }
}

impl From<identity::Error> for PeerError {
    fn from(error: identity::Error) -> Self {
        Self::Identity(error)
    }
}

impl From<transport_rtc::Error> for PeerError {
    fn from(error: transport_rtc::Error) -> Self {
        Self::Transport(error)
    }
}

impl From<mesh::Error> for Error {
    fn from(error: mesh::Error) -> Self {
        match error {
            mesh::Error::InvalidConfig(reason) => Self::InvalidConfig(reason),
            other => Self::InvalidConfig(other.to_string()),
        }
    }
}
