//! Networking for this presentation: a mesh driver and the shared-table protocol on top.

pub mod client;
pub mod driver;

#[cfg(all(test, feature = "net", not(target_arch = "wasm32")))]
mod tests;
