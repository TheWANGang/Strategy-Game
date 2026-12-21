//! Game-facing client crate.
//!
//! Networking session functionality lives in [`netclient`]. These
//! compatibility re-exports keep existing consumers working while this crate
//! remains the home for game-specific client logic.

pub use netclient::*;
