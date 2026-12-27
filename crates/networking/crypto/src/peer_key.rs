//! Who a peer is, and how it proves it.
//!
//! Each peer has a [`PeerKey`], which it keeps secret. The public half is its
//! [`PeerId`], which is also its name on the network.
//!
//! Anyone can claim an id, so the claim is checked with a [`Challenge`]. The *verifier*
//! sends a random [`Nonce`], and the *prover* signs it and returns a [`Proof`]. The
//! signature also covers the [`Audience`]: who is asking, and over which connection. A
//! proof is therefore no use to anyone but the verifier it was made for.
//!
//! The challenge is the same whether the verifier is the signaling server or another
//! peer. Two peers check each other by doing it once in each direction.
//!
//! A peer can also sign statements, which others pass on. See
//! [`PeerKey::sign_statement`].
//!
//! # Example
//!
//! ```
//! use crypto::peer_key::{Audience, Challenge, PeerKey};
//!
//! # fn main() -> crypto::peer_key::Result<()> {
//! // The server makes a challenge, and sends the nonce to the client.
//! let challenge = Challenge::new(Audience::Server { host: "play.example.org".into() })?;
//! let nonce = challenge.nonce();
//!
//! // The client answers with its id and a proof. It takes the host from the URL it
//! // connected to, not from the server's message.
//! let key = PeerKey::generate()?;
//! let proof = key.prove(&nonce, &Audience::Server { host: "play.example.org".into() });
//!
//! // The server now knows that the client holds the key for this id.
//! challenge.verify(&key.id(), &proof)?;
//! # Ok(())
//! # }
//! ```

mod challenge;
mod error;
mod id;
mod key;
mod statement;

pub use challenge::{Audience, Challenge, FINGERPRINT_BYTES, Nonce, Proof};
pub use error::{Error, Result};
pub use id::PeerId;
pub use key::PeerKey;
pub use statement::StatementSignature;

/// Fill an array with random bytes that are fit for keys.
fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|error| Error::Randomness(error.to_string()))?;
    Ok(bytes)
}
