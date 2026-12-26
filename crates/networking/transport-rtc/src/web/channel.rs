//! Browser data channels.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use bytes::Bytes;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Event, MessageEvent, RtcDataChannel, RtcDataChannelState, RtcDataChannelType};

use super::convert::{js_error, message_bytes};
use crate::interface::{LOW_BUFFERED_BYTES, check_message};
use crate::{ChannelConfig, ChannelHandler, DataChannel, Error, MAX_BUFFERED_BYTES, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Connecting,
    Open,
    /// Closed by this side, or gone.
    Closed,
}

struct Shared {
    config: ChannelConfig,
    rtc: RtcDataChannel,
    status: Cell<Status>,
    /// Whether a send was refused since the channel was last writable.
    blocked: Cell<bool>,
    /// Ends the channel without the browser's help. Taken when used.
    end: Cell<Option<Box<dyn FnOnce()>>>,
}

/// A data channel of a [`Peer`](crate::Peer).
#[derive(Clone)]
pub struct Channel {
    shared: Rc<Shared>,
}

impl fmt::Debug for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Channel")
            .field("config", &self.shared.config)
            .field("status", &self.shared.status.get())
            .finish_non_exhaustive()
    }
}

impl DataChannel for Channel {
    fn config(&self) -> &ChannelConfig {
        &self.shared.config
    }

    fn is_open(&self) -> bool {
        self.shared.status.get() == Status::Open
            && self.shared.rtc.ready_state() == RtcDataChannelState::Open
    }

    fn send(&self, message: Bytes) -> Result<()> {
        check_message(&message)?;
        if self.shared.status.get() == Status::Connecting {
            return Err(Error::InvalidState("the channel is not open yet"));
        }
        if !self.is_open() {
            return Err(Error::Closed);
        }
        if self.buffered_amount() + message.len() > MAX_BUFFERED_BYTES {
            // The buffer is over the low mark now, so the browser will report when it
            // falls to it.
            self.shared.blocked.set(true);
            return Err(Error::BufferFull);
        }
        self.shared
            .rtc
            .send_with_u8_array(&message)
            .map_err(js_error)
    }

    fn buffered_amount(&self) -> usize {
        self.shared.rtc.buffered_amount() as usize
    }

    fn close(&self) {
        let before = self.shared.status.replace(Status::Closed);
        if before == Status::Closed {
            return;
        }
        self.shared.rtc.close();
        // Without a remote end there may be no close event to wait for.
        if before == Status::Connecting
            && let Some(end) = self.shared.end.take()
        {
            spawn_local(async move { end() });
        }
    }
}

/// The peer's side of a channel: its handler, and what the browser calls.
///
/// A [`Channel`] does not hold its handler, so a handler can hold its own [`Channel`].
pub(super) struct Attached {
    channel: Channel,
    handler: Rc<dyn ChannelHandler>,
    /// Whether the handler has had its last call.
    ended: Rc<Cell<bool>>,
    _on_event: [Closure<dyn FnMut(Event)>; 4],
    _on_message: Closure<dyn FnMut(MessageEvent)>,
}

impl Attached {
    pub(super) fn new(
        config: ChannelConfig,
        rtc: &RtcDataChannel,
        handler: impl ChannelHandler,
    ) -> Self {
        rtc.set_binary_type(RtcDataChannelType::Arraybuffer);
        rtc.set_buffered_amount_low_threshold(
            u32::try_from(LOW_BUFFERED_BYTES).unwrap_or(u32::MAX),
        );
        let handler: Rc<dyn ChannelHandler> = Rc::new(handler);
        let ended = Rc::new(Cell::new(false));
        let shared = Rc::new(Shared {
            config,
            rtc: rtc.clone(),
            status: Cell::new(Status::Connecting),
            blocked: Cell::new(false),
            end: Cell::new(None),
        });

        let end = {
            let (shared, handler, ended) = (
                Rc::downgrade(&shared),
                Rc::clone(&handler),
                Rc::clone(&ended),
            );
            move || {
                if let Some(shared) = shared.upgrade() {
                    shared.status.set(Status::Closed);
                }
                if !ended.replace(true) {
                    handler.on_close();
                }
            }
        };
        shared.end.set(Some(Box::new(end.clone())));

        let on_open = {
            let (shared, handler) = (Rc::clone(&shared), Rc::clone(&handler));
            listen(move |_: Event| {
                if shared.status.get() == Status::Connecting {
                    shared.status.set(Status::Open);
                    handler.on_open();
                }
            })
        };
        let on_message = {
            let (shared, handler) = (Rc::clone(&shared), Rc::clone(&handler));
            listen(move |event: MessageEvent| {
                if shared.status.get() == Status::Closed {
                    return;
                }
                match message_bytes(&event.data()) {
                    Some(message) => handler.on_message(message),
                    None => handler.on_error(Error::Backend("received a text message".into())),
                }
            })
        };
        let on_low = {
            let (shared, handler) = (Rc::clone(&shared), Rc::clone(&handler));
            listen(move |_: Event| {
                if shared.blocked.replace(false) && shared.status.get() == Status::Open {
                    handler.on_writable();
                }
            })
        };
        let on_error = {
            let (ended, handler) = (Rc::clone(&ended), Rc::clone(&handler));
            listen(move |event: Event| {
                if !ended.get() {
                    let error = js_sys::Reflect::get(&event, &"error".into());
                    handler.on_error(js_error(error.unwrap_or_default()));
                }
            })
        };
        let on_close = listen(move |_: Event| end());

        rtc.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        rtc.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        rtc.set_onbufferedamountlow(Some(on_low.as_ref().unchecked_ref()));
        rtc.set_onerror(Some(on_error.as_ref().unchecked_ref()));
        rtc.set_onclose(Some(on_close.as_ref().unchecked_ref()));

        Self {
            channel: Channel { shared },
            handler,
            ended,
            _on_event: [on_open, on_low, on_error, on_close],
            _on_message: on_message,
        }
    }

    pub(super) fn channel(&self) -> Channel {
        self.channel.clone()
    }

    /// Refuse further sends and stop the browser's calls, as the connection is closing.
    pub(super) fn detach(&self) {
        let shared = &self.channel.shared;
        shared.status.set(Status::Closed);
        shared.end.take();
        shared.rtc.set_onopen(None);
        shared.rtc.set_onmessage(None);
        shared.rtc.set_onbufferedamountlow(None);
        shared.rtc.set_onerror(None);
        shared.rtc.set_onclose(None);
    }

    /// Make the handler's last call, if it has not had it.
    pub(super) fn finish(self) {
        if !self.ended.replace(true) {
            self.handler.on_close();
        }
    }
}

/// Make a callback for the browser.
pub(super) fn listen<E: wasm_bindgen::convert::FromWasmAbi + 'static>(
    callback: impl FnMut(E) + 'static,
) -> Closure<dyn FnMut(E)> {
    Closure::wrap(Box::new(callback) as Box<dyn FnMut(E)>)
}
