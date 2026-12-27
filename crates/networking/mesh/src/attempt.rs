//! One connection, as the mesh and the code that makes it share it.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use peer::PeerAddress;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch;
use transport_rtc::{ChannelHandler, DataChannel, MaybeSend, MaybeSync, PeerConnection};

use crate::driver::Event;
use crate::{AttemptId, CHANNEL, CloseReason};

/// How many bytes can wait for the driver, for each connection.
const MAX_BACKLOG_BYTES: usize = 4 * 1024 * 1024;

/// An attempt to connect to a peer, and the connection if it succeeds.
///
/// The mesh decides that there should be one, and whoever holds this makes it:
///
/// 1. [`open`](Self::open) the mesh's channel, before the offer or answer.
/// 2. Connect, and find out who the other peer is.
/// 3. Call [`proven`](Self::proven) if it is [`peer`](Self::peer).
/// 4. Close the connection when [`closed`](Self::closed) returns. This can be at any time,
///    also before the other steps.
///
/// Dropping this tells the mesh that the attempt failed or the connection is gone.
#[must_use = "dropping an attempt means that it failed"]
pub struct Attempt {
    id: AttemptId,
    peer: PeerAddress,
    events: UnboundedSender<Event>,
    end: End,
}

impl Attempt {
    pub(crate) fn new(
        id: AttemptId,
        peer: PeerAddress,
        events: UnboundedSender<Event>,
        end: End,
    ) -> Self {
        Self {
            id,
            peer,
            events,
            end,
        }
    }

    /// Names this attempt in [`on_connected`](crate::MeshHandler::on_connected).
    #[must_use]
    pub fn id(&self) -> AttemptId {
        self.id
    }

    /// Whom to connect to. If this peer called, this is who it said it is.
    #[must_use]
    pub fn peer(&self) -> PeerAddress {
        self.peer
    }

    /// Open the mesh's [`CHANNEL`] on a connection. As with any channel, both peers do
    /// this before the offer or answer.
    ///
    /// # Errors
    ///
    /// If the channel cannot be opened.
    pub async fn open(&self, connection: &impl PeerConnection) -> transport_rtc::Result<()> {
        let handler = Incoming {
            id: self.id,
            events: self.events.clone(),
            end: self.end.clone(),
            backlog: Arc::default(),
        };
        let channel = connection.open_channel(&CHANNEL, handler).await?;
        let _ = self.events.send(Event::Channel {
            id: self.id,
            channel: Box::new(channel),
        });
        Ok(())
    }

    /// The other peer has proven to be [`peer`](Self::peer), and the connection is ready
    /// for use. Until then, the mesh takes nothing that arrives for true.
    ///
    /// The mesh then decides whether to keep the connection, as there can be two to the
    /// same peer.
    pub fn proven(&self) {
        let _ = self.events.send(Event::Proven { id: self.id });
    }

    /// Wait until the mesh wants this closed.
    pub async fn closed(&self) -> CloseReason {
        self.end.wait().await
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Ended { id: self.id });
    }
}

impl fmt::Debug for Attempt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Attempt")
            .field("id", &self.id)
            .field("peer", &self.peer)
            .finish_non_exhaustive()
    }
}

/// Whether the mesh wants an attempt closed. The first reason counts.
#[derive(Clone)]
pub(crate) struct End(watch::Sender<Option<CloseReason>>);

impl End {
    pub fn new() -> Self {
        Self(watch::Sender::new(None))
    }

    pub fn set(&self, reason: CloseReason) {
        self.0.send_if_modified(|current| {
            let first = current.is_none();
            current.get_or_insert(reason);
            first
        });
    }

    async fn wait(&self) -> CloseReason {
        let mut end = self.0.subscribe();
        let reason = end.wait_for(Option::is_some).await;
        // It cannot fail, as `self` holds a sender.
        reason.ok().and_then(|r| *r).unwrap_or(CloseReason::Lost)
    }
}

/// The sending half of any kind of channel.
pub(crate) trait Outlet: MaybeSend + MaybeSync {
    fn send(&self, message: Bytes) -> transport_rtc::Result<()>;
}

impl<C: DataChannel> Outlet for C {
    fn send(&self, message: Bytes) -> transport_rtc::Result<()> {
        DataChannel::send(self, message)
    }
}

/// Events of the mesh's channel, which go to the driver.
struct Incoming {
    id: AttemptId,
    events: UnboundedSender<Event>,
    end: End,
    backlog: Arc<AtomicUsize>,
}

/// Counts a message as waiting until it is dropped.
pub(crate) struct Waiting {
    backlog: Arc<AtomicUsize>,
    bytes: usize,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.backlog.fetch_sub(self.bytes, Ordering::SeqCst);
    }
}

impl ChannelHandler for Incoming {
    fn on_open(&self) {
        let _ = self.events.send(Event::Opened { id: self.id });
    }

    fn on_message(&self, message: Bytes) {
        // Empty ones take room too.
        let bytes = message.len() + size_of::<Event>();
        let waiting = Waiting {
            backlog: Arc::clone(&self.backlog),
            bytes,
        };
        if self.backlog.fetch_add(bytes, Ordering::SeqCst) + bytes > MAX_BACKLOG_BYTES {
            self.end.set(CloseReason::TooMuch);
            return;
        }
        let _ = self.events.send(Event::Message {
            id: self.id,
            message,
            waiting,
        });
    }

    fn on_writable(&self) {
        let _ = self.events.send(Event::Writable { id: self.id });
    }

    fn on_close(&self) {
        self.end.set(CloseReason::Lost);
    }
}
