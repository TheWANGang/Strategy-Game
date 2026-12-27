//! What the user of this crate implements.

use bytes::Bytes;
use transport_ws::{MaybeSend, MaybeSync};

use crate::{CloseReason, Error, IncomingLink, PeerAddress, Room};

/// Receives what happens on a [`Client`](crate::Client), apart from its links.
///
/// All calls of a client, to this and to every [`LinkHandler`], come one at a time and in
/// order. They must not block. None is made from inside a call to this crate.
pub trait SignalingHandler: MaybeSend + MaybeSync + 'static {
    /// Somebody dialed this peer. Who it is, is not known.
    ///
    /// Accept or reject it, now or later. Dropping it rejects it.
    fn on_incoming_link(&self, link: IncomingLink);

    /// The answer to [`Client::request_peers`](crate::Client::request_peers). It includes
    /// this peer, if it is advertised there.
    fn on_peer_list(&self, room: &Room, peers: Vec<PeerAddress>);

    /// Something went wrong that no call can return.
    ///
    /// After [`Error::Rejected`] this peer is no longer advertised in that room. If the
    /// connection cannot continue, [`on_close`](Self::on_close) follows.
    fn on_error(&self, _error: Error) {}

    /// The connection to the server closed, from either side. Called once, after every
    /// link has closed, and nothing follows it.
    fn on_close(&self) {}
}

/// Receives what happens on one [`Link`](crate::Link).
///
/// The rules for calls are those of [`SignalingHandler`].
pub trait LinkHandler: MaybeSend + MaybeSync + 'static {
    /// The other peer sent a message. The first can come just before
    /// [`Client::dial`](crate::Client::dial) returns.
    ///
    /// For the peer that dialed, the first one means that the link was accepted.
    fn on_message(&self, payload: Bytes);

    /// The link closed, from either side. Called once, and nothing follows it.
    fn on_close(&self, _reason: CloseReason) {}
}
