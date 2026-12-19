//! Advertise and mesh configuration.

use transport::RtcConfig;

use crate::error::{Error, Result};
use crate::id::PeerId;

/// Settings for [`crate::Mesh::join`].
#[derive(Debug, Clone)]
pub struct MeshConfig {
    /// Signaling WebSocket URL (`ws:` or `wss:`).
    pub signaling_url: String,
    /// Shared room secret.
    pub room_id: String,
    /// Local peer id. Must equal `public_key`.
    pub peer_id: PeerId,
    /// Local public key. Must equal `peer_id`.
    pub public_key: PeerId,
    /// STUN-only WebRTC configuration.
    pub rtc: RtcConfig,
}

impl MeshConfig {
    /// Validate identity fields.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidConfig`] if the room id is empty or the key does
    /// not match the peer id.
    pub fn validate(&self) -> Result<()> {
        if self.room_id.is_empty() {
            return Err(Error::InvalidConfig("room_id must not be empty"));
        }
        if self.signaling_url.is_empty() {
            return Err(Error::InvalidConfig("signaling_url must not be empty"));
        }
        if self.peer_id != self.public_key {
            return Err(Error::InvalidConfig("public_key must equal peer_id"));
        }
        Ok(())
    }
}
