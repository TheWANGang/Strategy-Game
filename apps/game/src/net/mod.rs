//! Networking for this presentation: a mesh driver and the shared-table protocol on top.

pub mod client;
#[cfg_attr(not(feature = "net"), allow(dead_code))]
pub mod driver;

#[cfg(all(test, feature = "net", not(target_arch = "wasm32")))]
mod tests;
