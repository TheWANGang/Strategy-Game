//! Convert browser `JsValue` failures into transport errors.

use js_sys::{ArrayBuffer, Uint8Array};
use transport::{Error, Result};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Convert a browser `JsValue` into a [`Error::Backend`] message.
#[allow(clippy::needless_pass_by_value)] // shaped for `map_err(js_error)`
pub(crate) fn js_error(err: JsValue) -> Error {
    let message = err
        .as_string()
        .or_else(|| {
            js_sys::Reflect::get(&err, &JsValue::from_str("message"))
                .ok()
                .and_then(|value| value.as_string())
        })
        .unwrap_or_else(|| format!("{err:?}"));
    Error::Backend(message)
}

/// Await a browser promise and map rejection to a transport error.
pub(crate) async fn promise(promise: js_sys::Promise) -> Result<JsValue> {
    JsFuture::from(promise).await.map_err(js_error)
}

/// Copy bytes from an `ArrayBuffer` or `Uint8Array` payload.
pub(crate) fn bytes_from_js(data: &JsValue) -> Result<Vec<u8>> {
    if let Some(buffer) = data.dyn_ref::<ArrayBuffer>() {
        return Ok(Uint8Array::new(buffer).to_vec());
    }
    if let Some(array) = data.dyn_ref::<Uint8Array>() {
        return Ok(array.to_vec());
    }
    Err(Error::Backend("expected a binary payload".into()))
}
