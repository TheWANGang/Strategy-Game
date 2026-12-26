//! A WebSocket connection to a server, with one interface for native and web.
//!
//! **This is a skeleton:** [`WebSocket::connect`](Socket::connect) always returns
//! [`Error::NotImplemented`].
//!
//! [`WebSocket`] is the backend for the platform being built. It implements [`Socket`],
//! which code above this crate can be generic over, for example to use a fake in tests.
//! What happens on the connection arrives on a [`SocketHandler`].

#![warn(missing_docs)]

mod interface;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

pub use interface::{Error, MaybeSend, MaybeSync, Result, Socket, SocketConfig, SocketHandler};
#[cfg(not(target_arch = "wasm32"))]
pub use native::WebSocket;
#[cfg(target_arch = "wasm32")]
pub use web::WebSocket;
