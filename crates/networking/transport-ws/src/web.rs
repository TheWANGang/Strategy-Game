//! Browser backend, on the browser's `WebSocket`.

mod js;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use bytes::Bytes;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::spawn_local;
use web_sys::{BinaryType, CloseEvent, Event, MessageEvent, WebSocket as JsSocket};

use crate::interface::{LOW_BUFFERED_BYTES, check_message};
use crate::{
    CLOSE_TIMEOUT, Error, MAX_BUFFERED_BYTES, Result, Socket, SocketConfig, SocketHandler,
};
use js::{Signal, error_message, listen, message_bytes, sleep};

/// How often to look whether a full buffer has room, as browsers do not report it.
const DRAIN_CHECK: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Connecting,
    Open,
    /// Closed by this side, or gone.
    Closed,
}

struct Shared {
    js: JsSocket,
    status: Cell<Status>,
    /// Whether connecting succeeded, even if the connection has closed since.
    opened: Cell<bool>,
    /// Whether a send was refused since the socket was last writable.
    blocked: Cell<bool>,
    /// Taken for its last call.
    handler: RefCell<Option<Rc<dyn SocketHandler>>>,
    /// What the browser calls. Each holds this `Shared`, so it lives until they go.
    callbacks: RefCell<Option<Callbacks>>,
    /// Settles when connecting has succeeded or failed.
    connected: Signal,
    /// Settles after the handler's last call.
    ended: Signal,
}

struct Callbacks {
    _open: Closure<dyn FnMut(Event)>,
    _message: Closure<dyn FnMut(MessageEvent)>,
    _close: Closure<dyn FnMut(CloseEvent)>,
}

impl Shared {
    /// Call the handler, unless it has had its last call.
    fn handle(&self, call: impl FnOnce(&dyn SocketHandler)) {
        // Not borrowed during the call, which may use the socket.
        let handler = self.handler.borrow().clone();
        if let Some(handler) = handler {
            call(&*handler);
        }
    }

    fn listen(self: &Rc<Self>) {
        let on_open = {
            let shared = Rc::clone(self);
            listen(move |_: Event| {
                shared.status.set(Status::Open);
                shared.opened.set(true);
                shared.connected.settle();
            })
        };
        let on_message = {
            let shared = Rc::clone(self);
            listen(move |event: MessageEvent| shared.receive(&event))
        };
        let on_close = {
            let shared = Rc::clone(self);
            listen(move |event: CloseEvent| {
                if shared.status.get() == Status::Open && !event.was_clean() {
                    shared.status.set(Status::Closed);
                    let reason = format!("the connection was lost (code {})", event.code());
                    shared.handle(|handler| handler.on_error(Error::Backend(reason)));
                }
                shared.finish();
            })
        };
        self.js.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        self.js
            .set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        self.js.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        self.callbacks.replace(Some(Callbacks {
            _open: on_open,
            _message: on_message,
            _close: on_close,
        }));
    }

    fn receive(self: &Rc<Self>, event: &MessageEvent) {
        if self.status.get() != Status::Open {
            return;
        }
        let Some(message) = message_bytes(&event.data()) else {
            let error = Error::Backend("received a text message".into());
            self.handle(|handler| handler.on_error(error));
            return;
        };
        if let Err(error) = check_message(message.len()) {
            self.start_closing();
            self.handle(|handler| handler.on_error(error));
            return;
        }
        self.handle(|handler| handler.on_message(message));
    }

    /// Start closing, once. The handler's last call comes later, as this can run inside
    /// one of its calls.
    fn start_closing(self: &Rc<Self>) {
        let before = self.status.replace(Status::Closed);
        if before == Status::Closed {
            return;
        }
        // Sends what is queued first. Fails only for a bad code, and none is given.
        let _ = self.js.close();
        if before == Status::Connecting {
            self.finish();
            return;
        }
        let shared = Rc::clone(self);
        spawn_local(async move {
            sleep(CLOSE_TIMEOUT).await;
            shared.finish();
        });
    }

    /// Make the handler's last call, if it has not had it, and let go of everything.
    fn finish(&self) {
        self.status.set(Status::Closed);
        self.js.set_onopen(None);
        self.js.set_onmessage(None);
        self.js.set_onclose(None);
        if let Some(callbacks) = self.callbacks.take() {
            // Later, as this can run inside one of them.
            spawn_local(async move { drop(callbacks) });
        }
        let handler = self.handler.take();
        if let Some(handler) = handler
            && self.opened.get()
        {
            handler.on_close();
        }
        self.connected.settle();
        self.ended.settle();
    }

    /// Tell the handler when a full buffer has room.
    async fn watch_buffer(self: Rc<Self>) {
        while self.status.get() == Status::Open {
            if self.js.buffered_amount() as usize <= LOW_BUFFERED_BYTES {
                self.blocked.set(false);
                self.handle(SocketHandler::on_writable);
                return;
            }
            sleep(DRAIN_CHECK).await;
        }
    }
}

/// A connection to a server.
pub struct WebSocket {
    shared: Rc<Shared>,
}

impl fmt::Debug for WebSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSocket")
            .field("status", &self.shared.status.get())
            .finish_non_exhaustive()
    }
}

impl Socket for WebSocket {
    async fn connect(config: &SocketConfig, handler: impl SocketHandler) -> Result<Self> {
        config.check()?;
        let js = JsSocket::new(&config.url)
            .map_err(|error| Error::InvalidConfig(error_message(&error)))?;
        js.set_binary_type(BinaryType::Arraybuffer);
        // Made before waiting, so that giving up on this future closes the connection.
        let socket = Self {
            shared: Rc::new(Shared {
                js,
                status: Cell::new(Status::Connecting),
                opened: Cell::new(false),
                blocked: Cell::new(false),
                handler: RefCell::new(Some(Rc::new(handler))),
                callbacks: RefCell::new(None),
                connected: Signal::new(),
                ended: Signal::new(),
            }),
        };
        socket.shared.listen();
        socket.shared.connected.wait().await;
        if socket.shared.opened.get() {
            Ok(socket)
        } else {
            // Browsers do not tell a page why.
            Err(Error::Backend("could not connect to the server".into()))
        }
    }

    fn is_open(&self) -> bool {
        self.shared.status.get() == Status::Open && self.shared.js.ready_state() == JsSocket::OPEN
    }

    fn send(&self, message: Bytes) -> Result<()> {
        check_message(message.len())?;
        if !self.is_open() {
            return Err(Error::Closed);
        }
        if self.buffered_amount() + message.len() > MAX_BUFFERED_BYTES {
            if !self.shared.blocked.replace(true) {
                spawn_local(Rc::clone(&self.shared).watch_buffer());
            }
            return Err(Error::BufferFull);
        }
        self.shared
            .js
            .send_with_u8_array(&message)
            .map_err(|error| Error::Backend(error_message(&error)))
    }

    fn buffered_amount(&self) -> usize {
        self.shared.js.buffered_amount() as usize
    }

    async fn close(&self) {
        self.shared.start_closing();
        self.shared.ended.wait().await;
    }
}

impl Drop for WebSocket {
    fn drop(&mut self) {
        self.shared.start_closing();
    }
}
