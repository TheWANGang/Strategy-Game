//! The cryptography of the networking stack.
//!
//! Each part is a module behind a feature of its own:
//!
//! | Feature | Default | Module |
//! |---|---|---|
//! | `peer-key` | yes | `peer_key`: a signing key for each peer, and the challenge that proves who holds it. |
//!
//! The rules for using them are in this crate's `README.md`.

#![warn(missing_docs)]

#[cfg(feature = "peer-key")]
pub mod peer_key;
