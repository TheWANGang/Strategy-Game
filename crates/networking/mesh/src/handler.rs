//! What the user of this crate implements.

use std::sync::Arc;

use peer::PeerAddress;
use transport_rtc::{MaybeSend, MaybeSync};

use crate::{Attempt, AttemptId, PeerTable};

/// Carries out what a [`Mesh`](crate::Mesh) decides, and hears what becomes of it.
///
/// Calls come one at a time and in order. They must not block.
pub trait MeshHandler: MaybeSend + MaybeSync + 'static {
    /// Connect to this peer. [`Attempt`] says how to go on. Dropping it means that it
    /// failed, and the mesh tries again later.
    fn on_dial(&self, attempt: Attempt);

    /// Find out which peers can be dialed, and pass them to
    /// [`set_peers`](crate::MeshHandle::set_peers). This comes again from time to time.
    fn on_peers_wanted(&self) {}

    /// This attempt is now the connection to the peer, which has proven who it is.
    fn on_connected(&self, _peer: PeerAddress, _attempt: AttemptId) {}

    /// The connection to this peer is gone, or replaced: then
    /// [`on_connected`](Self::on_connected) follows.
    fn on_disconnected(&self, _peer: PeerAddress) {}

    /// Who is there, or who is connected to whom, has changed.
    fn on_table_changed(&self, _table: &Arc<PeerTable>) {}
}
