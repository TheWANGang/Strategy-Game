//! Browser backend for the `transport` abstraction.
//!
//! This crate is the shim between the browser `RtcPeerConnection` and
//! `WebSocket` APIs and the traits in `transport`. `mesh` never depends on
//! this crate; the web app constructs [`WebTransport`] and hands it over.
//!
//! On non-wasm targets the crate builds a stub so the workspace can type-check.
//! The stub methods return [`transport::Error::Backend`].

#![warn(missing_docs)]

#[cfg(not(target_arch = "wasm32"))]
mod host;
#[cfg(target_arch = "wasm32")]
mod wasm;

#[cfg(not(target_arch = "wasm32"))]
pub use host::{WebChannel, WebSession, WebSignaling, WebTransport};
#[cfg(target_arch = "wasm32")]
pub use wasm::{WebChannel, WebSession, WebSignaling, WebTransport};
