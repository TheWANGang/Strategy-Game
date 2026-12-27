//! The interface both backends implement.

mod channel;
mod config;
mod description;
mod error;
mod peer;

pub use channel::{
    ChannelConfig, ChannelHandler, DataChannel, MAX_BUFFERED_BYTES, MAX_CHANNEL_ID,
    MAX_MESSAGE_BYTES, Reliability,
};
pub(crate) use channel::{LOW_BUFFERED_BYTES, check_message};
pub use config::{IceServer, PeerConfig};
pub use description::{FINGERPRINT_BYTES, Fingerprints, IceCandidate, SdpKind, SessionDescription};
pub use error::{Error, Result};
pub use peer::{PeerConnection, PeerHandler, PeerState};

/// `Send` natively, and no requirement on `wasm32`, where browser objects belong to
/// one thread.
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSend: Send {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + ?Sized> MaybeSend for T {}

/// `Send` natively, and no requirement on `wasm32`, where browser objects belong to
/// one thread.
#[cfg(target_arch = "wasm32")]
pub trait MaybeSend {}
#[cfg(target_arch = "wasm32")]
impl<T: ?Sized> MaybeSend for T {}

/// `Sync` natively, and no requirement on `wasm32`.
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSync: Sync {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Sync + ?Sized> MaybeSync for T {}

/// `Sync` natively, and no requirement on `wasm32`.
#[cfg(target_arch = "wasm32")]
pub trait MaybeSync {}
#[cfg(target_arch = "wasm32")]
impl<T: ?Sized> MaybeSync for T {}
