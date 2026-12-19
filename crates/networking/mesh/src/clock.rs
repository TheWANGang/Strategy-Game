//! Time source used for mesh timeouts.
//!
//! `mesh` does not assume a runtime. Native and browser apps supply a
//! [`Clock`]. Tests can supply a fake clock and advance it.

use std::future::Future;

/// Clock used for ICE, Hello, gossip, and retry timers.
///
/// [`crate::Mesh`] clones the clock so a stored timer future can own it
/// without borrowing the mesh.
#[cfg_attr(not(target_arch = "wasm32"), trait_variant::make(Send))]
pub trait Clock {
    /// Milliseconds from an arbitrary origin.
    fn now_ms(&self) -> u64;

    /// Complete when [`Self::now_ms`] is at least `deadline_ms`.
    fn sleep_until(&self, deadline_ms: u64) -> impl Future<Output = ()>;
}

/// Clock based on Tokio timers and [`std::time::Instant`].
///
/// Available on native targets. Browser builds should supply a clock that uses
/// the host timer.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct StdClock {
    /// Origin used to compute elapsed milliseconds.
    start: std::time::Instant,
}

#[cfg(not(target_arch = "wasm32"))]
impl StdClock {
    /// Start a clock at the current instant.
    #[must_use]
    pub fn new() -> Self {
        Self {
            start: std::time::Instant::now(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for StdClock {
    /// Same as [`StdClock::new`].
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Clock for StdClock {
    /// Elapsed milliseconds since the clock started.
    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Sleep with Tokio until `deadline_ms`, or return immediately if already due.
    async fn sleep_until(&self, deadline_ms: u64) {
        let now = self.now_ms();
        if deadline_ms > now {
            tokio::time::sleep(std::time::Duration::from_millis(deadline_ms - now)).await;
        }
    }
}
