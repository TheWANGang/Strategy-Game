//! Native data channels.
//!
//! Two tasks run per channel. The writer takes queued messages to the network. The
//! reader makes every handler call, so they come one at a time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use bytes::{Bytes, BytesMut};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use webrtc::data_channel::{DataChannel as RtcChannel, DataChannelEvent, RTCDataChannelInit};

use super::backend;
use crate::interface::{LOW_BUFFERED_BYTES, check_message};
use crate::{
    ChannelConfig, ChannelHandler, DataChannel, Error, MAX_BUFFERED_BYTES, Reliability, Result,
};

/// Values of [`Shared::status`].
const CONNECTING: u8 = 0;
const OPEN: u8 = 1;
const CLOSED: u8 = 2;

/// From a [`Channel`] to its writer.
enum Command {
    Send(Bytes),
    Close { opened: bool },
}

/// From the writer to the reader.
enum Notice {
    Writable,
    Error(Error),
    Closed,
}

#[derive(Debug)]
struct Shared {
    config: ChannelConfig,
    status: AtomicU8,
    /// Bytes queued and not yet taken by the `webrtc` crate.
    buffered: AtomicUsize,
    /// Whether a send was refused since the channel was last writable.
    blocked: AtomicBool,
}

impl Shared {
    /// Whether a refused sender should be told there is room. True once per refusal.
    fn unblock(&self) -> bool {
        self.buffered.load(Ordering::SeqCst) <= LOW_BUFFERED_BYTES
            && self.blocked.swap(false, Ordering::SeqCst)
    }
}

/// A data channel of a [`Peer`](crate::Peer).
#[derive(Debug, Clone)]
pub struct Channel {
    shared: Arc<Shared>,
    commands: mpsc::UnboundedSender<Command>,
}

impl Channel {
    /// Run the tasks for `rtc`. The returned task ends after the handler's last call.
    pub(super) fn start(
        runtime: &Handle,
        config: ChannelConfig,
        rtc: Arc<dyn RtcChannel>,
        handler: impl ChannelHandler,
    ) -> (Self, JoinHandle<()>) {
        let shared = Arc::new(Shared {
            config,
            status: AtomicU8::new(CONNECTING),
            buffered: AtomicUsize::new(0),
            blocked: AtomicBool::new(false),
        });
        let (commands, command_queue) = mpsc::unbounded_channel();
        let (notices, notice_queue) = mpsc::unbounded_channel();
        let writer = runtime.spawn(write(
            Arc::clone(&rtc),
            Arc::clone(&shared),
            command_queue,
            notices,
        ));
        let reader = runtime.spawn(read(
            rtc,
            Arc::clone(&shared),
            handler,
            notice_queue,
            writer,
        ));
        (Self { shared, commands }, reader)
    }

    /// Refuse further sends, as the connection is closing.
    pub(super) fn mark_closed(&self) {
        self.shared.status.store(CLOSED, Ordering::SeqCst);
    }
}

impl DataChannel for Channel {
    fn config(&self) -> &ChannelConfig {
        &self.shared.config
    }

    fn is_open(&self) -> bool {
        self.shared.status.load(Ordering::SeqCst) == OPEN
    }

    fn send(&self, message: Bytes) -> Result<()> {
        check_message(&message)?;
        match self.shared.status.load(Ordering::SeqCst) {
            OPEN => {}
            CONNECTING => return Err(Error::InvalidState("the channel is not open yet")),
            _ => return Err(Error::Closed),
        }
        let size = message.len();
        let reserve = || {
            self.shared
                .buffered
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |buffered| {
                    (buffered + size <= MAX_BUFFERED_BYTES).then_some(buffered + size)
                })
                .is_ok()
        };
        while !reserve() {
            self.shared.blocked.store(true, Ordering::SeqCst);
            // The writer may have drained the buffer just before `blocked` was set, and
            // would then never report it.
            if !self.shared.unblock() {
                return Err(Error::BufferFull);
            }
        }
        self.commands
            .send(Command::Send(message))
            .map_err(|_| Error::Closed)
    }

    fn buffered_amount(&self) -> usize {
        self.shared.buffered.load(Ordering::SeqCst)
    }

    fn close(&self) {
        let before = self.shared.status.swap(CLOSED, Ordering::SeqCst);
        if before != CLOSED {
            let _ = self.commands.send(Command::Close {
                opened: before == OPEN,
            });
        }
    }
}

/// Take queued messages to the network, in order.
async fn write(
    rtc: Arc<dyn RtcChannel>,
    shared: Arc<Shared>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    notices: mpsc::UnboundedSender<Notice>,
) {
    while let Some(command) = commands.recv().await {
        match command {
            Command::Send(message) => {
                let size = message.len();
                // Waits while the `webrtc` crate's own buffer is full.
                let sent = rtc.send(BytesMut::from(message)).await;
                shared.buffered.fetch_sub(size, Ordering::SeqCst);
                // The other side closing first is not a failure: `on_close` follows.
                if let Err(error) = sent
                    && !matches!(error, webrtc::error::Error::ErrDataChannelClosed)
                    && shared.status.load(Ordering::SeqCst) != CLOSED
                {
                    let _ = notices.send(Notice::Error(backend(error)));
                }
                if shared.unblock() {
                    let _ = notices.send(Notice::Writable);
                }
            }
            Command::Close { opened } => {
                // Fails only if the channel is already gone.
                let closed = rtc.close().await;
                // Without a remote end there is no close event to wait for.
                if !opened || closed.is_err() {
                    let _ = notices.send(Notice::Closed);
                }
            }
        }
    }
}

/// Make every handler call for one channel.
async fn read(
    rtc: Arc<dyn RtcChannel>,
    shared: Arc<Shared>,
    handler: impl ChannelHandler,
    mut notices: mpsc::UnboundedReceiver<Notice>,
    writer: JoinHandle<()>,
) {
    loop {
        tokio::select! {
            event = rtc.poll() => match event {
                Some(DataChannelEvent::OnOpen) => {
                    let opened = shared.status.compare_exchange(
                        CONNECTING,
                        OPEN,
                        Ordering::SeqCst,
                        Ordering::SeqCst,
                    );
                    if opened.is_ok() {
                        handler.on_open();
                    }
                }
                // Closed by this side: what is still queued is dropped, as in a browser.
                Some(DataChannelEvent::OnMessage(_))
                    if shared.status.load(Ordering::SeqCst) == CLOSED => {}
                Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                    handler.on_error(Error::Backend("received a text message".into()));
                }
                Some(DataChannelEvent::OnMessage(message)) => {
                    handler.on_message(message.data.freeze());
                }
                Some(DataChannelEvent::OnError) => {
                    handler.on_error(Error::Backend("the data channel failed".into()));
                }
                Some(DataChannelEvent::OnClose) | None => break,
                Some(_) => {}
            },
            Some(notice) = notices.recv() => match notice {
                Notice::Writable => handler.on_writable(),
                Notice::Error(error) => handler.on_error(error),
                Notice::Closed => break,
            },
        }
    }
    shared.status.store(CLOSED, Ordering::SeqCst);
    writer.abort();
    handler.on_close();
}

/// Settings for the `webrtc` crate.
pub(super) fn rtc_config(config: &ChannelConfig) -> RTCDataChannelInit {
    let (max_retransmits, max_packet_life_time) = match config.reliability {
        Reliability::Reliable => (None, None),
        Reliability::MaxRetransmits(times) => (Some(times), None),
        Reliability::MaxLifetimeMs(ms) => (None, Some(ms)),
    };
    RTCDataChannelInit {
        ordered: config.ordered,
        max_retransmits,
        max_packet_life_time,
        negotiated: Some(config.id),
        ..Default::default()
    }
}
