//! What connections share: who is listed, and a way to reach each other.
//!
//! This is all that several instances of the server would have in common. Everything else,
//! such as links and limits, belongs to one connection and stays with it.

mod memory;

use std::fmt;
use std::future::Future;
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::mpsc;

use crate::{LinkId, PeerAddress, Room};

pub use memory::Memory;

/// How many events can wait for a connection.
pub const MAILBOX_SIZE: usize = 128;

/// Names a connection, on whichever instance it is. Random.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnectionId(pub u128);

impl ConnectionId {
    /// A new one.
    ///
    /// # Errors
    ///
    /// If the platform supplies no random bytes.
    pub fn random() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes)?;
        Ok(Self(u128::from_ne_bytes(bytes)))
    }
}

/// Shown as in the logs.
impl fmt::Display for ConnectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

/// From one end of a link to the other. Plain data, so that it can cross a network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Somebody dials the peer.
    Dialed {
        /// The new link.
        link: LinkId,
        /// The connection that dials.
        from: ConnectionId,
        /// The room it dials in.
        room: Room,
    },
    /// The other end sent something.
    Message {
        /// The link.
        link: LinkId,
        /// What it sent.
        payload: Bytes,
    },
    /// The other end is closed.
    Closed {
        /// The link.
        link: LinkId,
        /// Why.
        cause: Cause,
        /// What the other peer said about it.
        reason: Option<String>,
    },
}

/// Why the other end of a link closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The peer there closed or rejected it.
    Peer,
    /// The peer there sent too much, or has too many links.
    Limit,
    /// The connection there closed.
    Gone,
}

/// The state that connections share.
///
/// [`Memory`] keeps it in this process. A backend for several instances keeps the
/// directory in a store that all of them use, and delivers events by publishing them.
///
/// Links still work out if a backend loses events or whole instances: each end closes by
/// itself when its time is up, and ignores events for links it does not have.
pub trait Backend: Clone + Send + Sync + 'static {
    /// Why the shared state cannot be used. The connection that sees this is closed.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Add a connection, which gets its events from the receiver, in the order each sender
    /// sent them.
    fn connect(
        &self,
        connection: ConnectionId,
    ) -> impl Future<Output = Result<mpsc::Receiver<Event>, Self::Error>> + Send;

    /// Remove a connection. It has withdrawn its adverts already.
    fn disconnect(
        &self,
        connection: ConnectionId,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// List an address in a room for some time, or renew it. Whichever connection did so
    /// last has the address.
    ///
    /// Returns `false` if it is not listed yet and the room already has `capacity`
    /// addresses.
    fn advertise(
        &self,
        room: &Room,
        address: PeerAddress,
        connection: ConnectionId,
        ttl: Duration,
        capacity: usize,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;

    /// Take an address off a room's list, if this connection still has it.
    fn withdraw(
        &self,
        room: &Room,
        address: PeerAddress,
        connection: ConnectionId,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Everybody in a room.
    fn list(
        &self,
        room: &Room,
    ) -> impl Future<Output = Result<Vec<PeerAddress>, Self::Error>> + Send;

    /// The connection that has an address in a room.
    fn find(
        &self,
        room: &Room,
        address: PeerAddress,
    ) -> impl Future<Output = Result<Option<ConnectionId>, Self::Error>> + Send;

    /// Hand an event to a connection. This must not wait for the connection to take it.
    ///
    /// Returns `false` if the connection is gone, or has [`MAILBOX_SIZE`] events waiting.
    fn deliver(
        &self,
        to: ConnectionId,
        event: Event,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
}
