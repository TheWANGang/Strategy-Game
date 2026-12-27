//! The messages, between bytes and the types of `crypto`.

use bytes::Bytes;
use crypto::peer_key::{Nonce, PeerId, Proof};
use prost::Message as _;

use crate::{Error, Result};

#[allow(clippy::all, clippy::pedantic)]
mod v1 {
    include!(concat!(env!("OUT_DIR"), "/identity.v1.rs"));
}

use v1::message::Body;

/// A message of the exchange.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Message {
    /// Who the sender says it is, and what the receiver has to sign.
    Hello { id: PeerId, nonce: Nonce },
    /// The answer to the receiver's nonce.
    Proof(Proof),
}

impl Message {
    pub(crate) fn encode(&self) -> Bytes {
        let body = match self {
            Self::Hello { id, nonce } => Body::Hello(v1::Hello {
                peer_id: Bytes::copy_from_slice(&id.to_bytes()),
                nonce: Bytes::copy_from_slice(&nonce.to_bytes()),
            }),
            Self::Proof(proof) => Body::Proof(v1::Proof {
                signature: Bytes::copy_from_slice(&proof.to_bytes()),
            }),
        };
        v1::Message { body: Some(body) }.encode_to_vec().into()
    }

    pub(crate) fn decode(bytes: Bytes) -> Result<Self> {
        let message =
            v1::Message::decode(bytes).map_err(|_| Error::Protocol("it cannot be read"))?;
        match message.body {
            Some(Body::Hello(hello)) => Ok(Self::Hello {
                id: PeerId::from_bytes(array(&hello.peer_id)?)?,
                nonce: Nonce::from_bytes(array(&hello.nonce)?),
            }),
            Some(Body::Proof(proof)) => {
                Ok(Self::Proof(Proof::from_bytes(array(&proof.signature)?)))
            }
            None => Err(Error::Protocol("it is of an unknown kind")),
        }
    }
}

fn array<const N: usize>(bytes: &[u8]) -> Result<[u8; N]> {
    bytes
        .try_into()
        .map_err(|_| Error::Protocol("a field has the wrong length"))
}
