//! Reliable ordered message channel for one peer link.
//!
//! After the handshake, `mesh` sends and receives opaque frames on this
//! channel. Each `send` is one message; the receiver observes the same
//! boundaries.

use std::future::Future;

use crate::error::Result;

/// Data channel label required by the mesh spec.
pub const DATA_CHANNEL_LABEL: &str = "sg";

/// Bidirectional reliable ordered channel that carries mesh frames.
#[cfg_attr(not(target_arch = "wasm32"), trait_variant::make(Send))]
pub trait MessageChannel {
    /// Channel label. Mesh sessions use [`DATA_CHANNEL_LABEL`].
    fn label(&self) -> &str;

    /// Send one binary message.
    ///
    /// # Errors
    ///
    /// Returns [`crate::Error::Closed`] if the channel is not open.
    fn send(&self, bytes: &[u8]) -> impl Future<Output = Result<()>>;

    /// Receive one binary message.
    ///
    /// Returns `Ok(None)` when the channel has closed. Only one task should
    /// poll this method on a given channel.
    fn recv(&self) -> impl Future<Output = Result<Option<Vec<u8>>>>;

    /// Close the channel. Closing an already closed channel succeeds.
    fn close(&self) -> impl Future<Output = Result<()>>;
}
