//! Tasks and timers, which differ between native and web.

use std::future::Future;
use std::time::Duration;

/// Run a task to its end.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn(task: impl Future<Output = ()> + Send + 'static) {
    tokio::spawn(task);
}

/// Run a task to its end.
#[cfg(target_arch = "wasm32")]
pub fn spawn(task: impl Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(task);
}

/// Wait for some time.
#[cfg(not(target_arch = "wasm32"))]
pub async fn sleep(time: Duration) {
    tokio::time::sleep(time).await;
}

/// Wait for some time.
#[cfg(target_arch = "wasm32")]
pub async fn sleep(time: Duration) {
    // Browsers count in an `i32`, and fire at once if it overflows.
    let millis = time.as_millis().min(i32::MAX as u128);
    let millis = u32::try_from(millis).unwrap_or(u32::MAX);
    gloo_timers::future::TimeoutFuture::new(millis).await;
}
