//! The challenge that proves who holds a key.

use ed25519_dalek::Signature;

use super::{PeerId, Result, random_bytes};

/// Size of a certificate fingerprint in bytes. It is a SHA-256 hash.
pub const FINGERPRINT_BYTES: usize = 32;

/// Starts every signed message. Nothing else may be signed with a peer's key under this
/// label, and a change to the layout of the message needs a new one.
const LABEL: &[u8] = b"strategy-game/peer-key/v1\0";

/// Who is asking for proof, and over which connection.
///
/// The prover and the verifier each build this from what they know themselves. The proof
/// is only accepted if they agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    /// The signaling server.
    ///
    /// The connection to it has to be `wss:`, as TLS is what tells the client that it
    /// reached this host.
    Server {
        /// The server's host name, with `:port` if that is not the default. The client
        /// takes it from the URL it connected to, and the server from its settings.
        /// Upper and lower case are the same.
        host: String,
    },
    /// Another peer, at the other end of a WebRTC connection.
    ///
    /// The fingerprints are the SHA-256 hashes of the DTLS certificates that the two ends
    /// use. If somebody sits in the middle, the ends see different ones.
    Peer {
        /// The peer that is asking.
        verifier: PeerId,
        /// Fingerprint of the certificate of the peer that answers.
        prover_fingerprint: [u8; FINGERPRINT_BYTES],
        /// Fingerprint of the certificate of the peer that is asking.
        verifier_fingerprint: [u8; FINGERPRINT_BYTES],
    },
}

impl Audience {
    /// The bytes that `prover` signs.
    ///
    /// Everything has a fixed length except the host, which comes last, so two different
    /// challenges never give the same bytes.
    pub(super) fn message(&self, nonce: &Nonce, prover: &PeerId) -> Vec<u8> {
        let kind = match self {
            Self::Server { .. } => 0,
            Self::Peer { .. } => 1,
        };
        let mut message = LABEL.to_vec();
        message.push(kind);
        message.extend(nonce.0);
        message.extend(prover.to_bytes());
        match self {
            Self::Server { host } => message.extend(host.to_ascii_lowercase().bytes()),
            Self::Peer {
                verifier,
                prover_fingerprint,
                verifier_fingerprint,
            } => {
                message.extend(verifier.to_bytes());
                message.extend(prover_fingerprint);
                message.extend(verifier_fingerprint);
            }
        }
        message
    }
}

/// A question that only the holder of a key can answer. The verifier keeps it, and sends
/// the [`nonce`](Self::nonce).
///
/// It can be used once: [`verify`](Self::verify) consumes it. It does not expire by
/// itself, so drop it if the answer takes too long.
#[derive(Debug)]
#[must_use = "a challenge does nothing until a proof is verified"]
pub struct Challenge {
    nonce: Nonce,
    audience: Audience,
}

impl Challenge {
    /// Make a challenge, where `audience` describes the verifier itself.
    ///
    /// # Errors
    ///
    /// [`Error::Randomness`](super::Error::Randomness) if the platform supplies no random bytes.
    pub fn new(audience: Audience) -> Result<Self> {
        Ok(Self {
            nonce: Nonce(random_bytes()?),
            audience,
        })
    }

    /// The part to send to the prover.
    #[must_use]
    pub fn nonce(&self) -> Nonce {
        self.nonce
    }

    /// Check that the peer called `prover` made this proof, for this challenge.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidProof`](super::Error::InvalidProof) if it did not. To try again, make a new challenge.
    pub fn verify(self, prover: &PeerId, proof: &Proof) -> Result<()> {
        prover.verify(&self.audience.message(&self.nonce, prover), &proof.0)
    }
}

/// The random part of a [`Challenge`], which makes each one different. Not a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nonce([u8; Self::BYTES]);

impl Nonce {
    /// Size of a nonce in bytes.
    pub const BYTES: usize = 32;

    /// Read a nonce from a message.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; Self::BYTES]) -> Self {
        Self(bytes)
    }

    /// The bytes to send to the prover.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; Self::BYTES] {
        self.0
    }
}

/// The answer to a [`Challenge`]. Not a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proof(Signature);

impl Proof {
    /// Size of a proof in bytes.
    pub const BYTES: usize = Signature::BYTE_SIZE;

    /// Read a proof from a message. Only [`Challenge::verify`] says whether it is valid.
    #[must_use]
    pub fn from_bytes(bytes: [u8; Self::BYTES]) -> Self {
        Self(Signature::from_bytes(&bytes))
    }

    /// The bytes to send to the verifier.
    #[must_use]
    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        self.0.to_bytes()
    }

    /// Wrap a signature over [`Audience::message`].
    pub(super) fn new(signature: Signature) -> Self {
        Self(signature)
    }
}
