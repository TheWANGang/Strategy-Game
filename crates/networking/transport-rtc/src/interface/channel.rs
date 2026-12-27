//! Data channels.

use bytes::Bytes;

use super::{Error, MaybeSend, MaybeSync, Result};

/// Largest message a channel sends, in bytes. Every WebRTC implementation takes this
/// much.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;

/// How many bytes can wait to be sent on one channel.
pub const MAX_BUFFERED_BYTES: usize = 1024 * 1024;

/// A full channel is writable again once this little is waiting.
pub(crate) const LOW_BUFFERED_BYTES: usize = MAX_BUFFERED_BYTES / 4;

/// Highest channel id. Browsers differ in how many they allow; all allow this.
pub const MAX_CHANNEL_ID: u16 = 255;

/// What happens to a message that is lost on the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reliability {
    /// It is sent again until it arrives.
    Reliable,
    /// It is given up after being sent again this many times.
    MaxRetransmits(u16),
    /// It is given up after this many milliseconds.
    MaxLifetimeMs(u16),
}

/// Settings for a data channel. Both peers must use the same.
///
/// ```
/// use transport_rtc::{ChannelConfig, Reliability};
///
/// const TURNS: ChannelConfig = ChannelConfig::reliable(1, "turns");
/// const CURSORS: ChannelConfig =
///     ChannelConfig::unordered(2, "cursors", Reliability::MaxRetransmits(0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelConfig {
    /// Identifies the channel on its connection. At most [`MAX_CHANNEL_ID`].
    pub id: u16,
    /// Name, for people reading logs.
    pub label: &'static str,
    /// Whether messages arrive in the order they were sent.
    pub ordered: bool,
    /// What happens to lost messages.
    pub reliability: Reliability,
}

impl ChannelConfig {
    /// Every message arrives, in order.
    #[must_use]
    pub const fn reliable(id: u16, label: &'static str) -> Self {
        Self {
            id,
            label,
            ordered: true,
            reliability: Reliability::Reliable,
        }
    }

    /// Messages arrive in any order, so a lost one does not hold up the rest.
    #[must_use]
    pub const fn unordered(id: u16, label: &'static str, reliability: Reliability) -> Self {
        Self {
            id,
            label,
            ordered: false,
            reliability,
        }
    }
}

/// Receives what happens on a data channel.
///
/// The rules of [`PeerHandler`](crate::PeerHandler) apply. Calls for different channels
/// can come at the same time or in any order.
pub trait ChannelHandler: MaybeSend + MaybeSync + 'static {
    /// The channel can be used.
    fn on_open(&self) {}

    /// A message arrived.
    fn on_message(&self, message: Bytes);

    /// There is room again after [`DataChannel::send`] returned [`Error::BufferFull`].
    fn on_writable(&self) {}

    /// Something went wrong. If the channel cannot continue, [`on_close`](Self::on_close)
    /// follows.
    fn on_error(&self, _error: Error) {}

    /// The channel closed, from either side. Called once, and nothing follows it.
    /// Called even if the channel never opened.
    fn on_close(&self) {}
}

/// Sends on a data channel. Clones send on the same channel.
///
/// Dropping this does not close the channel.
pub trait DataChannel: Clone + MaybeSend + MaybeSync + 'static {
    /// Settings the channel was opened with.
    fn config(&self) -> &ChannelConfig;

    /// Whether messages can be sent.
    fn is_open(&self) -> bool;

    /// Queue a message. This never waits.
    ///
    /// # Errors
    ///
    /// The message is not sent if the channel is not open, the message is larger than
    /// [`MAX_MESSAGE_BYTES`], or the buffer is full.
    fn send(&self, message: Bytes) -> Result<()>;

    /// Bytes waiting to be sent. An approximation: each backend stops counting a
    /// message at a slightly different point.
    fn buffered_amount(&self) -> usize;

    /// Close this channel, on both sides, once what is queued has been sent. No more
    /// messages are received.
    fn close(&self);
}

/// Refuse a message over the size limit.
pub(crate) fn check_message(message: &Bytes) -> Result<()> {
    if message.len() > MAX_MESSAGE_BYTES {
        return Err(Error::MessageTooLarge {
            size: message.len(),
        });
    }
    Ok(())
}
