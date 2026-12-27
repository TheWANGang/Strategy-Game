//! The secret half of a peer's key.

use std::fmt;

use ed25519_dalek::{Signer, SigningKey};
use zeroize::Zeroizing;

use super::{Audience, Nonce, PeerId, Proof, Result, StatementSignature, random_bytes, statement};

/// A peer's signing key. Whoever holds it is that peer.
///
/// It is wiped from memory when dropped, and cannot be cloned, so that copies are not
/// made by accident. Share it with an [`Arc`](std::sync::Arc).
pub struct PeerKey(SigningKey);

impl PeerKey {
    /// Size of an exported key in bytes.
    pub const BYTES: usize = 32;

    /// Make a new key.
    ///
    /// # Errors
    ///
    /// [`Error::Randomness`](super::Error::Randomness) if the platform supplies no
    /// random bytes.
    pub fn generate() -> Result<Self> {
        let secret = Zeroizing::new(random_bytes()?);
        Ok(Self::from_bytes(&secret))
    }

    /// Load a key that [`to_bytes`](Self::to_bytes) exported.
    ///
    /// Any bytes are a valid key, so damaged ones give a different peer, not an error.
    /// To notice that, keep the [`PeerId`] next to the key and compare.
    #[must_use]
    pub fn from_bytes(bytes: &[u8; Self::BYTES]) -> Self {
        Self(SigningKey::from_bytes(bytes))
    }

    /// Export the key, to load it again later.
    ///
    /// The bytes are the secret itself, not encrypted: anyone who reads them can be this
    /// peer. This copy is wiped when dropped. Copies made from it are not.
    #[must_use]
    pub fn to_bytes(&self) -> Zeroizing<[u8; Self::BYTES]> {
        Zeroizing::new(self.0.to_bytes())
    }

    /// The public half, which others know this peer by.
    #[must_use]
    pub fn id(&self) -> PeerId {
        PeerId::from_key(self.0.as_ref())
    }

    /// Answer a challenge, to prove that this peer holds the key for [`id`](Self::id).
    ///
    /// Build the audience from what this peer knows itself, never from what the verifier
    /// sent. Otherwise a dishonest verifier can use the proof to pose as this peer
    /// somewhere else.
    #[must_use]
    pub fn prove(&self, nonce: &Nonce, audience: &Audience) -> Proof {
        Proof::new(self.0.sign(&audience.message(nonce, &self.id())))
    }

    /// Sign a statement that others can pass on, and still check who made it.
    ///
    /// `context` says what kind of statement it is, for example `mesh/v1/record`. Each
    /// kind has its own, so that one cannot pass as another. Nothing here says when it
    /// was signed or for whom, so the statement has to, if that matters.
    #[must_use]
    pub fn sign_statement(&self, context: &str, statement: &[u8]) -> StatementSignature {
        StatementSignature(
            self.0
                .sign(&statement::message(&self.id(), context, statement)),
        )
    }
}

/// Shows only the id, so that the secret does not end up in a log.
impl fmt::Debug for PeerKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PeerKey")
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}
