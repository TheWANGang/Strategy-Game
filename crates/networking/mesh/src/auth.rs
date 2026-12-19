//! Caller-provided message signing and verification.

use crate::PeerId;

/// Failure reported by a caller-provided signature implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureError(String);

impl SignatureError {
    /// Create a signature operation error with a diagnostic message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for SignatureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SignatureError {}

/// Signs mesh messages with the local peer's Ed25519 identity.
pub trait Signer {
    /// Peer ID corresponding to the private key used by [`Self::sign`].
    fn peer_id(&self) -> PeerId;

    /// Sign domain-separated canonical mesh message bytes.
    ///
    /// # Errors
    ///
    /// Returns [`SignatureError`] if the signing operation fails.
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, SignatureError>;
}

/// Verifies Ed25519 signatures using the public key represented by a peer ID.
pub trait Verifier {
    /// Verify a signature for `signer`. Return `Ok(false)` for an invalid
    /// signature and an error only when the verification implementation fails.
    ///
    /// # Errors
    ///
    /// Returns [`SignatureError`] if the verification operation fails.
    fn verify(
        &self,
        signer: PeerId,
        message: &[u8],
        signature: &[u8],
    ) -> Result<bool, SignatureError>;
}
