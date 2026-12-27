//! Helpers for the unit tests, which run natively and as wasm.

use std::sync::Arc;

use crypto::peer_key::PeerKey;
use peer::{PeerAddress, SessionId};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use std::prelude::v1::test;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm_bindgen_test::wasm_bindgen_test as test;

pub(crate) fn key(seed: u8) -> PeerKey {
    PeerKey::from_bytes(&[seed; PeerKey::BYTES])
}

pub(crate) fn address(seed: u8) -> PeerAddress {
    PeerAddress {
        peer: key(seed).id(),
        session: SessionId::from_millis(1),
    }
}

/// What the mesh is called.
pub(crate) fn name() -> Arc<str> {
    "mesh".into()
}
