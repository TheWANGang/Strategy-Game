//! Peer identity.

use protocol::PEER_ID_BYTES;

/// A 32-byte peer id. The id is the peer's public key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerId(
    /// Raw 32-byte id, equal to the public key.
    [u8; PEER_ID_BYTES],
);

impl PeerId {
    /// Build a peer id from raw bytes.
    ///
    /// # Errors
    ///
    /// Returns [`crate::Error::InvalidPeerId`] if `bytes` is not 32 bytes.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, crate::Error> {
        let array: [u8; PEER_ID_BYTES] =
            bytes.try_into().map_err(|_| crate::Error::InvalidPeerId)?;
        Ok(Self(array))
    }

    /// Raw 32-byte id.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; PEER_ID_BYTES] {
        &self.0
    }

    /// Copy of the raw id as a `Vec` for protobuf fields.
    #[must_use]
    pub fn to_vec(self) -> Vec<u8> {
        self.0.to_vec()
    }
}

impl From<[u8; PEER_ID_BYTES]> for PeerId {
    /// Wrap a 32-byte array as a peer id.
    fn from(value: [u8; PEER_ID_BYTES]) -> Self {
        Self(value)
    }
}

impl std::fmt::Debug for PeerId {
    /// Format a short hex prefix of the peer id.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PeerId(")?;
        for byte in self.0.iter().take(4) {
            write!(f, "{byte:02x}")?;
        }
        write!(f, "…)")
    }
}

impl std::fmt::Display for PeerId {
    /// Write the full hex peer id.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl AsRef<[u8]> for PeerId {
    /// Borrow the raw 32-byte id.
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}
