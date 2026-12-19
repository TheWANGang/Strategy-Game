//! Handshake port that moves ICE messages through in-memory queues.

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt;
use transport::{Error, HandshakeMessage, HandshakePort, Result};

/// Mesh-side handle for one in-flight handshake.
pub(crate) struct HandshakeHandle {
    pub outbound: UnboundedReceiver<HandshakeMessage>,
    pub inbound: UnboundedSender<HandshakeMessage>,
}

/// Backend-facing [`HandshakePort`] for one peer session.
pub(crate) struct ChannelPort {
    outbound: UnboundedSender<HandshakeMessage>,
    inbound: UnboundedReceiver<HandshakeMessage>,
}

impl ChannelPort {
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
    async fn send(&mut self, message: HandshakeMessage) -> Result<()> {
        self.outbound
            .unbounded_send(message)
            .map_err(|_| Error::Closed)
    }

    async fn recv(&mut self) -> Result<HandshakeMessage> {
        self.inbound.next().await.ok_or(Error::Closed)
    }
}
