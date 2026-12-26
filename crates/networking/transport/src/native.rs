//! Native backend, on the `webrtc` crate and Tokio.

mod channel;
mod peer;

pub use channel::Channel;
pub use peer::Peer;

/// Wrap a failure of the `webrtc` crate.
#[allow(clippy::needless_pass_by_value)] // shaped for `map_err(backend)`
fn backend(error: webrtc::error::Error) -> crate::Error {
    crate::Error::Backend(error.to_string())
}

/// Lock a mutex. No code panics while holding one of ours, so poisoning means nothing.
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
