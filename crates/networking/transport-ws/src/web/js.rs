//! Helpers for the browser's side of things.

use std::time::Duration;

use bytes::Bytes;
use js_sys::{ArrayBuffer, Function, Promise, Reflect, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// A promise, and the function that settles it.
pub(super) struct Signal {
    promise: Promise,
    settle: Function,
}

impl Signal {
    pub(super) fn new() -> Self {
        let mut settle = Function::default();
        let promise = Promise::new(&mut |resolve, _| settle = resolve);
        Self { promise, settle }
    }

    /// Settle it. Does nothing after the first time.
    pub(super) fn settle(&self) {
        let _ = self.settle.call0(&JsValue::UNDEFINED);
    }

    pub(super) async fn wait(&self) {
        let _ = JsFuture::from(self.promise.clone()).await;
    }
}

/// Wait. Works in a page and in a worker, which have no common type in `web-sys`.
pub(super) async fn sleep(time: Duration) {
    let global = js_sys::global();
    let ms = u32::try_from(time.as_millis()).unwrap_or(u32::MAX);
    let promise = Promise::new(&mut |resolve, _| {
        let set_timeout = Reflect::get(&global, &"setTimeout".into())
            .ok()
            .and_then(|function| function.dyn_into::<Function>().ok());
        if let Some(set_timeout) = set_timeout {
            let _ = set_timeout.call2(&global, &resolve, &ms.into());
        }
    });
    let _ = JsFuture::from(promise).await;
}

/// Make a callback for the browser.
pub(super) fn listen<E: wasm_bindgen::convert::FromWasmAbi + 'static>(
    callback: impl FnMut(E) + 'static,
) -> Closure<dyn FnMut(E)> {
    Closure::wrap(Box::new(callback) as Box<dyn FnMut(E)>)
}

/// The bytes of a binary message, or `None` for text.
pub(super) fn message_bytes(data: &JsValue) -> Option<Bytes> {
    let buffer = data.dyn_ref::<ArrayBuffer>()?;
    Some(Uint8Array::new(buffer).to_vec().into())
}

/// What a JavaScript exception says.
pub(super) fn error_message(error: &JsValue) -> String {
    Reflect::get(error, &"message".into())
        .ok()
        .and_then(|message| message.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}
