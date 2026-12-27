//! From the channel's handler to the exchange that waits for it.

use std::sync::{Mutex, PoisonError};

use bytes::Bytes;
use tokio::sync::mpsc;
use transport_rtc::ChannelHandler;

use crate::{Error, Result};

/// Room for everything an honest peer causes: the opening, and two messages.
const CAPACITY: usize = 3;

/// What happened on the channel.
#[derive(Debug)]
enum Event {
    Open,
    Message(Bytes),
    Failed(transport_rtc::Error),
}

/// Make the two ends.
pub(crate) fn inbox() -> (Handler, Inbox) {
    let (sender, receiver) = mpsc::channel(CAPACITY);
    (Handler(Mutex::new(Some(sender))), Inbox(receiver))
}

/// Queues events. Those with no room, or after the exchange, are dropped, so the other
/// peer cannot fill the memory.
pub(crate) struct Handler(Mutex<Option<mpsc::Sender<Event>>>);

impl Handler {
    fn sender(&self) -> std::sync::MutexGuard<'_, Option<mpsc::Sender<Event>>> {
        // Nothing panics while holding it.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, event: Event) {
        if let Some(sender) = &*self.sender() {
            let _ = sender.try_send(event);
        }
    }
}

impl ChannelHandler for Handler {
    fn on_open(&self) {
        self.push(Event::Open);
    }

    fn on_message(&self, message: Bytes) {
        self.push(Event::Message(message));
    }

    fn on_error(&self, error: transport_rtc::Error) {
        self.push(Event::Failed(error));
    }

    /// Without a sender, the inbox ends after what is queued.
    fn on_close(&self) {
        self.sender().take();
    }
}

/// Waits for events.
#[derive(Debug)]
pub(crate) struct Inbox(mpsc::Receiver<Event>);

impl Inbox {
    /// Wait until the channel can be used.
    pub(crate) async fn opened(&mut self) -> Result<()> {
        match self.next().await? {
            Event::Open => Ok(()),
            _ => Err(Error::Protocol("it came before the channel opened")),
        }
    }

    /// Wait for a message.
    pub(crate) async fn message(&mut self) -> Result<Bytes> {
        match self.next().await? {
            Event::Message(message) => Ok(message),
            _ => Err(Error::Protocol("the channel opened twice")),
        }
    }

    async fn next(&mut self) -> Result<Event> {
        match self.0.recv().await {
            Some(Event::Failed(error)) => Err(error.into()),
            Some(event) => Ok(event),
            None => Err(Error::Closed),
        }
    }
}
