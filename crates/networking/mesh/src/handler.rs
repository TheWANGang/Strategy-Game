//! What the user of this crate implements.

use bytes::Bytes;
use crypto::peer_key::PeerId;
use signaling::PeerAddress;
use transport_rtc::{MaybeSend, MaybeSync};

use crate::{Error, PeerTable};

/// Receives what happens to a [`Mesh`](crate::Mesh).
///
/// Calls come one at a time and in order. They must not block, and none is made from
/// inside a call to this crate.
pub trait MeshHandler: MaybeSend + MaybeSync + 'static {
    /// Whether this peer may be connected to. Asked before each attempt, and again once
    /// the peer has proven who it is.
    fn admits(&self, _peer: PeerId) -> bool {
        true
    }

    /// There is a direct connection to this peer, which has proven who it is. Messages can
    /// be sent.
    fn on_connected(&self, _peer: PeerAddress) {}

    /// The direct connection to this peer is gone. The mesh makes another one if the
    /// topology asks for it.
    fn on_disconnected(&self, _peer: PeerAddress) {}

    /// Who is there, or who is connected to whom, has changed.
    fn on_table_changed(&self, _table: &PeerTable) {}

    /// The signaling server can be used, or no longer. Without it, connections stay, but
    /// no new ones are made. The mesh connects to it again by itself.
    fn on_signaling(&self, _up: bool) {}

    /// Something went wrong. The mesh deals with it, so this is for logs.
    fn on_error(&self, _error: Error) {}
}

/// Receives the messages of one channel, from every peer.
///
/// Calls about one peer come one at a time and in order, between
/// [`on_connected`](MeshHandler::on_connected) and
/// [`on_disconnected`](MeshHandler::on_disconnected). Calls about different peers can come
/// at the same time. They must not block.
pub trait ChannelHandler: MaybeSend + MaybeSync + 'static {
    /// A peer sent a message.
    fn on_message(&self, peer: PeerAddress, message: Bytes);

    /// There is room again, after sending to this peer failed because the buffer was full.
    fn on_writable(&self, _peer: PeerAddress) {}
}
