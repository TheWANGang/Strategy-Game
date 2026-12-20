//! wasm32 implementation of the browser transport shim.

/// Browser `sg` data channel.
mod channel;
/// Convert browser `JsValue` failures into transport errors.
mod error;
/// Browser peer sessions and the [`WebTransport`] entry point.
mod session;
/// Browser signaling WebSocket.
mod signaling;

pub use channel::WebChannel;
pub use session::{WebSession, WebTransport};
pub use signaling::WebSignaling;
