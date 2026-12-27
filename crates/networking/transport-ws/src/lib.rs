//! A WebSocket connection to a server, with one interface for native and web.
//!
//! [`WebSocket`] is the backend for the platform being built: the `tokio-tungstenite`
//! crate natively, and the browser's `WebSocket` on `wasm32`. It implements [`Socket`],
//! which code above this crate can be generic over, for example to use a fake in tests.
//!
//! Connecting is async and returns its result. What happens after that arrives on a
//! [`SocketHandler`].
//!
//! The rules both backends keep are in this crate's `README.md`.

#![warn(missing_docs)]

mod interface;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

pub use interface::{
    CLOSE_TIMEOUT, Error, MAX_BUFFERED_BYTES, MAX_MESSAGE_BYTES, MaybeSend, MaybeSync, Result,
    Socket, SocketConfig, SocketHandler,
};
#[cfg(not(target_arch = "wasm32"))]
pub use native::WebSocket;
#[cfg(target_arch = "wasm32")]
pub use web::WebSocket;
