//! Native `sg` data channel.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bytes::BytesMut;
use tokio::sync::{Mutex, Notify, mpsc};
use transport::{DATA_CHANNEL_LABEL, Error, MessageChannel, Result};
use webrtc::data_channel::{DataChannel, DataChannelEvent};

/// Reliable ordered data channel backed by the native WebRTC stack.
pub struct NativeChannel {
    /// Native data channel.
    inner: Arc<dyn DataChannel>,
    /// Channel label. Mesh sessions require `sg`.
    label: String,
    /// Whether the channel has opened.
    open: Arc<AtomicBool>,
    /// Whether the channel has closed or failed.
    closed: Arc<AtomicBool>,
    /// Wake waiters when the channel opens or closes.
    open_notify: Arc<Notify>,
    /// Inbound binary messages. `None` means the channel closed.
    incoming: Mutex<mpsc::UnboundedReceiver<Option<Vec<u8>>>>,
}

impl std::fmt::Debug for NativeChannel {
    /// Format label and open/closed flags.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeChannel")
            .field("label", &self.label)
            .field("open", &self.open.load(Ordering::SeqCst))
            .field("closed", &self.closed.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

impl NativeChannel {
    /// Require label `sg` and start polling channel events.
    pub(crate) async fn attach(inner: Arc<dyn DataChannel>) -> Result<Self> {
        let label = inner
            .label()
            .await
            .map_err(|err| Error::Backend(err.to_string()))?;
        if label != DATA_CHANNEL_LABEL {
            let _ = inner.close().await;
            return Err(Error::UnexpectedDataChannel { label });
        }

        let (tx, rx) = mpsc::unbounded_channel();
        let open = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let open_notify = Arc::new(Notify::new());

        let poll_inner = Arc::clone(&inner);
        let poll_open = Arc::clone(&open);
        let poll_closed = Arc::clone(&closed);
        let poll_notify = Arc::clone(&open_notify);
        tokio::spawn(async move {
            while let Some(event) = poll_inner.poll().await {
                match event {
                    DataChannelEvent::OnOpen => {
                        poll_open.store(true, Ordering::SeqCst);
                        poll_notify.notify_waiters();
                    }
                    DataChannelEvent::OnMessage(message) => {
                        if !message.is_string {
                            let _ = tx.send(Some(Vec::from(message.data)));
                        }
                    }
                    DataChannelEvent::OnClose | DataChannelEvent::OnError => {
                        poll_closed.store(true, Ordering::SeqCst);
                        poll_notify.notify_waiters();
                        let _ = tx.send(None);
                        break;
                    }
                    _ => {}
                }
            }
            poll_closed.store(true, Ordering::SeqCst);
            poll_notify.notify_waiters();
            let _ = tx.send(None);
        });

        Ok(Self {
            inner,
            label,
            open,
            closed,
            open_notify,
            incoming: Mutex::new(rx),
        })
    }

    /// Whether the channel is open and not closed.
    pub(crate) fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst) && !self.closed.load(Ordering::SeqCst)
    }

    /// Wait until the channel opens, or return [`Error::Closed`].
    pub(crate) async fn wait_open(&self) -> Result<()> {
        loop {
            if self.is_open() {
                return Ok(());
            }
            if self.closed.load(Ordering::SeqCst) {
                return Err(Error::Closed);
            }
            let notified = self.open_notify.notified();
            if self.is_open() {
                return Ok(());
            }
            if self.closed.load(Ordering::SeqCst) {
                return Err(Error::Closed);
            }
            notified.await;
        }
    }
}

impl MessageChannel for NativeChannel {
    /// Channel label. Mesh sessions use `sg`.
    fn label(&self) -> &str {
        &self.label
    }

    /// Send one binary message on the open channel.
    async fn send(&self, bytes: &[u8]) -> Result<()> {
        if !self.is_open() {
            return Err(Error::Closed);
        }
        self.inner
            .send(BytesMut::from(bytes))
            .await
            .map_err(|err| Error::Backend(err.to_string()))
    }

    /// Receive one binary message, or `None` if the channel closed.
    async fn recv(&self) -> Result<Option<Vec<u8>>> {
        let mut incoming = self.incoming.lock().await;
        match incoming.recv().await {
            Some(Some(bytes)) => Ok(Some(bytes)),
            Some(None) | None => Ok(None),
        }
    }

    /// Close the native data channel.
    async fn close(&self) -> Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        self.open_notify.notify_waiters();
        match self.inner.close().await {
            Ok(()) => Ok(()),
            Err(err) => Err(Error::Backend(err.to_string())),
        }
    }
}
