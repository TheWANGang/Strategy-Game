//! How two peers that are not connected yet talk to each other.
//!
//! Only this module knows that it goes through the signaling server. When peers can
//! introduce others over the connections they have, that becomes a second way to make a
//! [`Conversation`], and nothing after that changes.

use bytes::Bytes;
use peer::PeerAddress;
use signaling::{Client, CloseReason, IncomingLink, Link, LinkHandler, Room};
use tokio::sync::mpsc;
use transport_rtc::{MaybeSend, MaybeSync};

use crate::PeerError;
use crate::wire::Setup;

/// How many messages can wait to be read. An honest peer sends fewer.
const CAPACITY: usize = 64;

/// Carries messages to the other peer. Dropping it ends the conversation.
trait Carrier: MaybeSend + MaybeSync {
    fn send(&self, message: Bytes) -> Result<(), PeerError>;
}

impl Carrier for Link {
    fn send(&self, message: Bytes) -> Result<(), PeerError> {
        Ok(Link::send(self, message)?)
    }
}

/// Messages both ways between two peers, for a short time.
pub(crate) struct Conversation {
    carrier: Box<dyn Carrier>,
    /// Ends when the conversation does.
    inbox: mpsc::Receiver<Bytes>,
}

struct Inbox(std::sync::Mutex<Option<mpsc::Sender<Bytes>>>);

impl Inbox {
    fn new() -> (Self, mpsc::Receiver<Bytes>) {
        let (sender, receiver) = mpsc::channel(CAPACITY);
        (Self(std::sync::Mutex::new(Some(sender))), receiver)
    }

    fn sender(&self) -> std::sync::MutexGuard<'_, Option<mpsc::Sender<Bytes>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl LinkHandler for Inbox {
    fn on_message(&self, payload: Bytes) {
        if let Some(sender) = &*self.sender() {
            // Too many are dropped.
            let _ = sender.try_send(payload);
        }
    }

    fn on_close(&self, _: CloseReason) {
        self.sender().take();
    }
}

impl Conversation {
    /// Call a peer through the signaling server.
    pub async fn dial(client: &Client, room: &Room, to: PeerAddress) -> Result<Self, PeerError> {
        let (handler, inbox) = Inbox::new();
        let link = client.dial(room, to, handler).await?;
        Ok(Self {
            carrier: Box::new(link),
            inbox,
        })
    }

    /// Take a call that came through the signaling server.
    pub fn accept(link: IncomingLink) -> Result<Self, PeerError> {
        let (handler, inbox) = Inbox::new();
        let link = link.accept(handler)?;
        Ok(Self {
            carrier: Box::new(link),
            inbox,
        })
    }

    pub fn send(&self, message: Setup) -> Result<(), PeerError> {
        self.carrier.send(message.encode())
    }

    /// The next message. Fails when the conversation has ended.
    pub async fn next(&mut self) -> Result<Setup, PeerError> {
        loop {
            let bytes = self.inbox.recv().await.ok_or(PeerError::HungUp)?;
            // Unknown kinds are skipped.
            if let Some(message) = Setup::decode(bytes).map_err(PeerError::Protocol)? {
                return Ok(message);
            }
        }
    }
}
