//! Browser signaling WebSocket.

use std::cell::RefCell;
use std::rc::Rc;

use futures::lock::Mutex;
use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt;
use transport::{Error, Result, SignalingMessage, SignalingSocket};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, MessageEvent, WebSocket};

use crate::wasm::error::{bytes_from_js, js_error};

/// Signaling WebSocket backed by the browser `WebSocket` API.
pub struct WebSignaling {
    /// Browser WebSocket.
    socket: WebSocket,
    /// Inbound signaling messages and socket errors.
    incoming: Mutex<mpsc::UnboundedReceiver<Result<SignalingMessage>>>,
    /// Message callback kept alive for the lifetime of the socket.
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    /// Close callback kept alive for the lifetime of the socket.
    _on_close: Closure<dyn FnMut(web_sys::Event)>,
    /// Error callback kept alive for the lifetime of the socket.
    _on_error: Closure<dyn FnMut(web_sys::Event)>,
}

impl std::fmt::Debug for WebSignaling {
    /// Format the WebSocket ready state.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebSignaling")
            .field("ready_state", &self.socket.ready_state())
            .finish_non_exhaustive()
    }
}

impl WebSignaling {
    /// Open a `ws:` or `wss:` signaling socket and wait until it is ready.
    pub(crate) async fn connect(url: &str) -> Result<Self> {
        if !(url.starts_with("ws://") || url.starts_with("wss://")) {
            return Err(Error::InvalidConfig(format!(
                "signaling URL `{url}` must start with ws: or wss:"
            )));
        }

        let socket = WebSocket::new(url).map_err(js_error)?;
        socket.set_binary_type(BinaryType::Arraybuffer);

        let (open_tx, open_rx) = oneshot::channel();
        let open_tx = Rc::new(RefCell::new(Some(open_tx)));
        let fail_tx = Rc::clone(&open_tx);

        let on_open = {
            let open_tx = Rc::clone(&open_tx);
            Closure::wrap(Box::new(move |_event: web_sys::Event| {
                if let Some(tx) = open_tx.borrow_mut().take() {
                    let _ = tx.send(Ok(()));
                }
            }) as Box<dyn FnMut(_)>)
        };
        let on_open_error = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            if let Some(tx) = fail_tx.borrow_mut().take() {
                let _ = tx.send(Err(Error::Backend(
                    "signaling WebSocket failed to open".into(),
                )));
            }
        }) as Box<dyn FnMut(_)>);

        socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        socket.set_onerror(Some(on_open_error.as_ref().unchecked_ref()));

        open_rx
            .await
            .map_err(|_| Error::Closed)
            .and_then(|result| result)?;

        drop(on_open);
        drop(on_open_error);
        socket.set_onopen(None);
        socket.set_onerror(None);

        let (tx, rx) = mpsc::unbounded();
        let message_tx = tx.clone();
        let on_message = Closure::wrap(Box::new(move |event: MessageEvent| {
            let data = event.data();
            if data.is_string() {
                let _ = message_tx.unbounded_send(Err(Error::TextFrame));
                return;
            }
            match bytes_from_js(&data) {
                Ok(bytes) => {
                    let _ = message_tx.unbounded_send(Ok(SignalingMessage::Binary(bytes)));
                }
                Err(err) => {
                    let _ = message_tx.unbounded_send(Err(err));
                }
            }
        }) as Box<dyn FnMut(_)>);

        let close_tx = tx.clone();
        let on_close = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            let _ = close_tx.unbounded_send(Ok(SignalingMessage::Closed));
        }) as Box<dyn FnMut(_)>);

        let error_tx = tx;
        let on_error = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            let _ = error_tx.unbounded_send(Err(Error::Backend(
                "signaling WebSocket reported an error".into(),
            )));
        }) as Box<dyn FnMut(_)>);

        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        socket.set_onerror(Some(on_error.as_ref().unchecked_ref()));

        Ok(Self {
            socket,
            incoming: Mutex::new(rx),
            _on_message: on_message,
            _on_close: on_close,
            _on_error: on_error,
        })
    }
}

impl SignalingSocket for WebSignaling {
    /// Send one binary WebSocket message.
    async fn send(&self, bytes: &[u8]) -> Result<()> {
        self.socket.send_with_u8_array(bytes).map_err(js_error)
    }

    /// Receive the next binary message, or an error from the socket callbacks.
    async fn recv(&self) -> Result<SignalingMessage> {
        let mut incoming = self.incoming.lock().await;
        match incoming.next().await {
            Some(Ok(message)) => Ok(message),
            Some(Err(err)) => Err(err),
            None => Ok(SignalingMessage::Closed),
        }
    }

    /// Close the signaling WebSocket.
    async fn close(&self) -> Result<()> {
        self.socket.close().map_err(js_error)
    }
}
