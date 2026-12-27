//! Helpers for the unit tests, which run natively and as wasm.

use crypto::peer_key::PeerKey;
use signaling::{PeerAddress, Room, SessionId};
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

pub(crate) fn room() -> Room {
    Room::new("room").unwrap()
}
