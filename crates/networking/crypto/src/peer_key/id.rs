//! The public half of a peer's key.

use std::fmt;

use ed25519_dalek::{Signature, VerifyingKey};

use super::{Error, Result, StatementSignature, statement};

/// A peer's public key, which is also its name on the network.
///
/// Holding a `PeerId` says nothing about who sent it. A [`Challenge`](super::Challenge)
/// does.
///
/// It is displayed as 64 hexadecimal digits, and shortened in debug output.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerId([u8; Self::BYTES]);

impl PeerId {
    /// Size of an id in bytes.
    pub const BYTES: usize = 32;

    /// Read an id, for example from a message.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPeerId`] if the bytes are not an Ed25519 public key, or are one
    /// of the few weak ones that anybody can make signatures for.
    pub fn from_bytes(bytes: [u8; Self::BYTES]) -> Result<Self> {
        match VerifyingKey::from_bytes(&bytes) {
            Ok(key) if !key.is_weak() => Ok(Self(bytes)),
            _ => Err(Error::InvalidPeerId),
        }
    }

    /// The bytes to send to others.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; Self::BYTES] {
        self.0
    }

    /// Check that this peer signed a statement, with
    /// [`PeerKey::sign_statement`](super::PeerKey::sign_statement).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidSignature`] if it did not, or did so in another context.
    pub fn verify_statement(
        &self,
        context: &str,
        statement: &[u8],
        signature: &StatementSignature,
    ) -> Result<()> {
        self.verify(&statement::message(self, context, statement), &signature.0)
            .map_err(|_| Error::InvalidSignature)
    }

    /// The id for a key pair's public half, which is always valid.
    pub(super) fn from_key(key: &VerifyingKey) -> Self {
        Self(key.to_bytes())
    }

    /// Check that this peer signed the message.
    pub(super) fn verify(&self, message: &[u8], signature: &Signature) -> Result<()> {
        VerifyingKey::from_bytes(&self.0)
            .and_then(|key| key.verify_strict(message, signature))
            .map_err(|_| Error::InvalidProof)
    }
}

impl fmt::Display for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PeerId(")?;
        for byte in &self.0[..4] {
            write!(f, "{byte:02x}")?;
        }
        write!(f, "…)")
    }
}
