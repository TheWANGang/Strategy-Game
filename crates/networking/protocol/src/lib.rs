//! Protobuf signaling and mesh messages (`sg.net.v1`).
//!
//! Schema: [docs/net/proto/sg/net/v1/transport.proto](../../../../docs/net/proto/sg/net/v1/transport.proto).
//! Framing rules: [docs/net/wire.md](../../../../docs/net/wire.md).

#![warn(missing_docs)]

/// Spec names and values from `docs/net`.
pub mod constants;
/// Signaling size checks and mesh length-prefix framing.
pub mod frame;

/// Generated `sg.net.v1` types.
#[allow(
    clippy::all,
    clippy::pedantic,
    missing_debug_implementations,
    missing_docs
)]
pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/sg.net.v1.rs"));
}

pub use constants::*;

#[cfg(test)]
mod tests {
    use super::v1::{AppPayload, Envelope, envelope};
    use super::{PEER_ID_BYTES, PROTOCOL_VERSION};
    use prost::Message;

    #[test]
    fn envelope_roundtrip() {
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            from: vec![7; PEER_ID_BYTES],
            to: vec![9; PEER_ID_BYTES],
            msg_id: 1,
            signature: Vec::new(),
            body: Some(envelope::Body::AppPayload(AppPayload {
                payload: b"hello".to_vec(),
            })),
        };

        let bytes = envelope.encode_to_vec();
        let decoded = Envelope::decode(bytes.as_slice()).expect("decode envelope");
        assert_eq!(decoded, envelope);
    }
}
