//! WebRTC peer connections and the reliable ordered `sg` data channel.
//!
//! Each seated player opens one `RTCPeerConnection` toward every other seated
//! player they can reach. STUN is configured; TURN is not. Trickle ICE is
//! required. The offerer creates the `sg` data channel before `createOffer`.
