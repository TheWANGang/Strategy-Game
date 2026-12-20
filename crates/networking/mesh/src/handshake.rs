//! Handshake port that moves ICE messages through in-memory queues.

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt;
use transport::{Error, HandshakeMessage, HandshakePort, Result};

/// Mesh-side handle for one in-flight handshake.
pub(crate) struct HandshakeHandle {
    /// Local handshake messages produced by the backend.
    pub outbound: UnboundedReceiver<HandshakeMessage>,
    /// Remote handshake messages delivered by the mesh.
    pub inbound: UnboundedSender<HandshakeMessage>,
}

/// Backend-facing [`HandshakePort`] for one peer session.
pub(crate) struct ChannelPort {
    /// Destination for local handshake messages.
    outbound: UnboundedSender<HandshakeMessage>,
    /// Source of remote handshake messages.
    inbound: UnboundedReceiver<HandshakeMessage>,
}

impl ChannelPort {
    /// Create a backend port and the matching mesh handle.
    pub(crate) fn pair() -> (Self, HandshakeHandle) {
        let (out_tx, out_rx) = futures_channel::mpsc::unbounded();
        let (in_tx, in_rx) = futures_channel::mpsc::unbounded();
        (
            Self {
                outbound: out_tx,
                inbound: in_rx,
            },
            HandshakeHandle {
                outbound: out_rx,
                inbound: in_tx,
            },
        )
    }
}

impl HandshakePort for ChannelPort {
    /// Queue a local handshake message for the mesh.
    async fn send(&mut self, message: HandshakeMessage) -> Result<()> {
        self.outbound
            .unbounded_send(message)
            .map_err(|_| Error::Closed)
    }

    /// Wait for the next remote handshake message from the mesh.
    async fn recv(&mut self) -> Result<HandshakeMessage> {
        self.inbound.next().await.ok_or(Error::Closed)
    }
}
