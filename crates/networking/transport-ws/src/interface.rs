//! The interface both backends implement.

mod config;
mod error;
mod socket;

pub use config::SocketConfig;
pub use error::{Error, Result};
pub use socket::{CLOSE_TIMEOUT, MAX_BUFFERED_BYTES, MAX_MESSAGE_BYTES, Socket, SocketHandler};
pub(crate) use socket::{LOW_BUFFERED_BYTES, check_message};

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
