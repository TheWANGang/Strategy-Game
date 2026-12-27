//! Links to other peers.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bytes::Bytes;
use signaling_protocol::v1;
use signaling_protocol::v1::client_message::Body;
use tokio::sync::mpsc::UnboundedSender;

use crate::client::Outbound;
use crate::driver::{Command, Event};
use crate::{Error, LinkHandler, MAX_PAYLOAD_BYTES, MAX_REASON_BYTES, Result, Room};

/// A way to send messages to another peer through the server, for a short time.
///
/// Dropping it closes it.
pub struct Link {
    pub(crate) id: u64,
    pub(crate) lifetime: Duration,
    /// Shared with the driver.
    pub(crate) open: Arc<AtomicBool>,
    pub(crate) outbound: Arc<dyn Outbound>,
    pub(crate) events: UnboundedSender<Event>,
}

impl Link {
    /// Queue a message to the other peer. This never waits.
    ///
    /// The server can read it, and could change it.
    ///
    /// # Errors
    ///
    /// The message is not sent if the link is closed, the payload is larger than
    /// [`MAX_PAYLOAD_BYTES`], or too much is waiting to be sent.
    pub fn send(&self, payload: Bytes) -> Result<()> {
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(Error::PayloadTooLarge {
                size: payload.len(),
            });
        }
        if !self.is_open() {
            return Err(Error::Closed);
        }
        self.outbound.send(Body::LinkMessage(v1::LinkMessage {
            link_id: self.id,
            payload,
        }))
    }

    /// Whether messages can be sent.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }

    /// How long the link lives, counted from when it was opened.
    #[must_use]
    pub fn lifetime(&self) -> Duration {
        self.lifetime
    }

    /// Close the link once what is queued has been sent, and tell the other peer why.
    ///
    /// A reason longer than [`MAX_REASON_BYTES`] is cut off. Messages that have already
    /// arrived can still reach the handler, before its `on_close`.
    pub fn close(&self, reason: Option<&str>) {
        self.open.store(false, Ordering::SeqCst);
        let reason = reason.map(|reason| {
            let end = reason.floor_char_boundary(MAX_REASON_BYTES);
            reason[..end].to_owned()
        });
        // If the driver has ended, the link is closed already.
        let _ = self.events.send(Event::Command(Command::CloseLink {
            id: self.id,
            reason,
        }));
    }
}

/// The driver ignores this if the link is closed already.
impl Drop for Link {
    fn drop(&mut self) {
        self.close(None);
    }
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link")
            .field("id", &self.id)
            .field("open", &self.is_open())
            .finish_non_exhaustive()
    }
}

/// A link that another peer opened, and that waits for an answer.
///
/// Dropping it rejects it.
#[derive(Debug)]
#[must_use = "dropping an incoming link rejects it"]
pub struct IncomingLink {
    pub(crate) link: Link,
    pub(crate) room: Room,
}

impl IncomingLink {
    /// The room this peer was dialed in.
    #[must_use]
    pub fn room(&self) -> &Room {
        &self.room
    }

    /// How long the link lives, counted from when it arrived.
    #[must_use]
    pub fn lifetime(&self) -> Duration {
        self.link.lifetime
    }

    /// Take the link. Messages that came before this go to the handler too.
    ///
    /// The other peer only notices once a message is sent.
    ///
    /// # Errors
    ///
    /// [`Error::Closed`] if the connection to the server is closed. The handler is then
    /// never called. If only the link is closed, the handler is told.
    pub fn accept(self, handler: impl LinkHandler) -> Result<Link> {
        let command = Command::Accept {
            id: self.link.id,
            handler: Box::new(handler),
        };
        self.link
            .events
            .send(Event::Command(command))
            .map_err(|_| Error::Closed)?;
        Ok(self.link)
    }

    /// Refuse the link, and tell the other peer why.
    pub fn reject(self, reason: Option<&str>) {
        self.link.close(reason);
    }
}
