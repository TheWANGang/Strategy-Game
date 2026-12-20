//! Application-level authentication interfaces.

use mesh::PeerId;

/// Failure reported by a caller-provided signature implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureError(String);

impl SignatureError {
    /// Create a signature error with a diagnostic message.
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

/// Signs canonical leadership statements with the local peer's private key.
pub trait Signer {
    /// Sign a canonical, domain-separated statement.
    ///
    /// Implementations must use the identity corresponding to the local peer
    /// supplied when constructing the leadership machine.
    ///
    /// # Errors
    /// Returns an error if the implementation cannot produce a valid signature.
    fn sign(&self, statement: &[u8]) -> Result<Vec<u8>, SignatureError>;
}

/// Verifies a canonical leadership statement against a roster member.
pub trait Verifier {
    /// Verify that `signature` authenticates `statement` as `signer`.
    ///
    /// # Errors
    /// Returns an error if the signature is invalid or cannot be verified.
    fn verify(
        &self,
        signer: PeerId,
        statement: &[u8],
        signature: &[u8],
    ) -> Result<(), SignatureError>;
}
