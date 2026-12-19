//! Signaling WebSocket.
//!
//! Each binary WebSocket message is one protobuf `Envelope`. There is no length
//! prefix. Gameplay never uses this channel.
