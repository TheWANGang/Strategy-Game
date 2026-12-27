//! Messages a peer signs so that others can pass them on.

use ed25519_dalek::Signature;

use super::PeerId;

/// Starts every signed statement. It differs from the label of a challenge, so neither
/// can pass as the other. A change to the layout needs a new one.
const LABEL: &[u8] = b"strategy-game/peer-statement/v1\0";

/// A peer's signature under a statement. Not a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatementSignature(pub(super) Signature);

impl StatementSignature {
    /// Size of a signature in bytes.
    pub const BYTES: usize = Signature::BYTE_SIZE;

    /// Read a signature from a message. Only
    /// [`PeerId::verify_statement`](super::PeerId::verify_statement) says whether it is
    /// valid.
    #[must_use]
    pub fn from_bytes(bytes: [u8; Self::BYTES]) -> Self {
        Self(Signature::from_bytes(&bytes))
    }

    /// The bytes to send to others.
    #[must_use]
    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        self.0.to_bytes()
    }
}

/// The bytes that `author` signs. The context has its length in front, so it cannot run
/// into the statement.
pub(super) fn message(author: &PeerId, context: &str, statement: &[u8]) -> Vec<u8> {
    let mut message = LABEL.to_vec();
    message.extend(author.to_bytes());
    message.extend((context.len() as u64).to_be_bytes());
    message.extend(context.as_bytes());
    message.extend(statement);
    message
}
