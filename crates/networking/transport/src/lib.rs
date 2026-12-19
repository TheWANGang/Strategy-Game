//! Transport abstraction: WebRTC peer connections and the signaling WebSocket.
//!
//! Implementations live in `transport-native` and `transport-web`. The mesh
//! client is generic over these traits. See [docs/net/transport.md](../../../../docs/net/transport.md).

pub mod webrtc;
pub mod websocket;
