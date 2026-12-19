//! Browser `sg` data channel.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::lock::Mutex;
use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt;
use transport::{DATA_CHANNEL_LABEL, Error, MessageChannel, Result};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{MessageEvent, RtcDataChannel, RtcDataChannelState, RtcDataChannelType};

use crate::wasm::error::{bytes_from_js, js_error};

struct ChannelState {
    open: Cell<bool>,
    closed: Cell<bool>,
    waiters: RefCell<Vec<oneshot::Sender<()>>>,
}

impl ChannelState {
    fn notify(&self) {
        for waiter in self.waiters.borrow_mut().drain(..) {
            let _ = waiter.send(());
        }
    }
}

/// Reliable ordered data channel backed by the browser `RtcDataChannel`.
pub struct WebChannel {
    inner: RtcDataChannel,
    label: String,
    state: Rc<ChannelState>,
    incoming: Mutex<mpsc::UnboundedReceiver<Option<Vec<u8>>>>,
    _on_open: Closure<dyn FnMut(web_sys::Event)>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_close: Closure<dyn FnMut(web_sys::Event)>,
    _on_error: Closure<dyn FnMut(web_sys::Event)>,
}

impl std::fmt::Debug for WebChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebChannel")
            .field("label", &self.label)
            .field("open", &self.state.open.get())
            .field("closed", &self.state.closed.get())
            .finish_non_exhaustive()
    }
}

impl WebChannel {
    pub(crate) fn attach(inner: RtcDataChannel) -> Result<Self> {
        let label = inner.label();
        if label != DATA_CHANNEL_LABEL {
            inner.close();
            return Err(Error::UnexpectedDataChannel { label });
        }

        inner.set_binary_type(RtcDataChannelType::Arraybuffer);

        let (tx, rx) = mpsc::unbounded();
        let state = Rc::new(ChannelState {
            open: Cell::new(inner.ready_state() == RtcDataChannelState::Open),
            closed: Cell::new(matches!(
                inner.ready_state(),
                RtcDataChannelState::Closing | RtcDataChannelState::Closed
            )),
            waiters: RefCell::new(Vec::new()),
        });

        let open_state = Rc::clone(&state);
        let on_open = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            open_state.open.set(true);
            open_state.notify();
        }) as Box<dyn FnMut(_)>);

        let message_tx = tx.clone();
        let on_message = Closure::wrap(Box::new(move |event: MessageEvent| {
            if let Ok(bytes) = bytes_from_js(&event.data()) {
                let _ = message_tx.unbounded_send(Some(bytes));
            }
        }) as Box<dyn FnMut(_)>);

        let close_state = Rc::clone(&state);
        let close_tx = tx.clone();
        let on_close = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            close_state.closed.set(true);
            close_state.notify();
            let _ = close_tx.unbounded_send(None);
        }) as Box<dyn FnMut(_)>);

        let error_state = Rc::clone(&state);
        let error_tx = tx;
        let on_error = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            error_state.closed.set(true);
            error_state.notify();
            let _ = error_tx.unbounded_send(None);
        }) as Box<dyn FnMut(_)>);

        inner.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        inner.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        inner.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        inner.set_onerror(Some(on_error.as_ref().unchecked_ref()));

        Ok(Self {
            inner,
            label,
            state,
            incoming: Mutex::new(rx),
            _on_open: on_open,
            _on_message: on_message,
            _on_close: on_close,
            _on_error: on_error,
        })
    }

    pub(crate) fn is_open(&self) -> bool {
        self.state.open.get() && !self.state.closed.get()
    }

    pub(crate) async fn wait_open(&self) -> Result<()> {
        loop {
            if self.is_open() {
                return Ok(());
            }
            if self.state.closed.get() {
                return Err(Error::Closed);
            }
            let (tx, rx) = oneshot::channel();
            self.state.waiters.borrow_mut().push(tx);
            if self.is_open() {
                return Ok(());
            }
            if self.state.closed.get() {
                return Err(Error::Closed);
            }
            let _ = rx.await;
        }
    }
}

impl MessageChannel for WebChannel {
    fn label(&self) -> &str {
        &self.label
    }

    async fn send(&self, bytes: &[u8]) -> Result<()> {
        if !self.is_open() {
            return Err(Error::Closed);
        }
        self.inner.send_with_u8_array(bytes).map_err(js_error)
    }

    async fn recv(&self) -> Result<Option<Vec<u8>>> {
        let mut incoming = self.incoming.lock().await;
        match incoming.next().await {
            Some(Some(bytes)) => Ok(Some(bytes)),
            Some(None) | None => Ok(None),
        }
    }

    async fn close(&self) -> Result<()> {
        self.state.closed.set(true);
        self.state.notify();
        self.inner.close();
        Ok(())
    }
}
