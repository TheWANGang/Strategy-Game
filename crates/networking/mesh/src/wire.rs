//! The messages, between bytes and this crate's types.

use bytes::Bytes;
use crypto::peer_key::{PeerId, StatementSignature};
use peer::{PeerAddress, SessionId};
use prost::Message as _;

use crate::MAX_PEERS;
use crate::controller::Message;
use crate::record::UnverifiedRecord;

#[allow(clippy::all, clippy::pedantic)]
mod v1 {
    include!(concat!(env!("OUT_DIR"), "/mesh.v1.rs"));
}

type Result<T> = std::result::Result<T, &'static str>;

/// A message from a connected peer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Received {
    Record(UnverifiedRecord),
    TableRequest(Vec<(PeerAddress, u64)>),
}

pub(crate) fn encode(message: &Message) -> Bytes {
    use v1::message::Body;

    let body = match message {
        Message::Record(record) => Body::Record(v1::Record {
            author: Some(record.author.into()),
            version: record.version,
            peers: record.peers.iter().copied().map(Into::into).collect(),
            signature: Bytes::copy_from_slice(&record.signature.to_bytes()),
        }),
        Message::TableRequest(known) => Body::TableRequest(v1::TableRequest {
            known: known
                .iter()
                .map(|(author, version)| v1::KnownRecord {
                    author: Some((*author).into()),
                    version: *version,
                })
                .collect(),
        }),
    };
    v1::Message { body: Some(body) }.encode_to_vec().into()
}

/// Read a message. `None` if it is of a kind that this version does not know, or a record
/// that `wants` has no use for.
pub(crate) fn decode(
    bytes: Bytes,
    wants: impl FnOnce(PeerAddress, u64) -> bool,
) -> Result<Option<Received>> {
    use v1::message::Body;

    let message = v1::Message::decode(bytes).map_err(|_| "it cannot be read")?;
    match message.body {
        Some(Body::Record(record)) => {
            let author = address(record.author)?;
            // Before the expensive part, as most records arrive more than once.
            if !wants(author, record.version) {
                return Ok(None);
            }
            check_count(record.peers.len())?;
            let peers = record.peers.into_iter().map(|peer| address(Some(peer)));
            Ok(Some(Received::Record(UnverifiedRecord {
                author,
                version: record.version,
                peers: peers.collect::<Result<_>>()?,
                signature: StatementSignature::from_bytes(array(&record.signature)?),
            })))
        }
        Some(Body::TableRequest(request)) => {
            check_count(request.known.len())?;
            let known = request.known.into_iter();
            let known = known.map(|known| Ok((address(known.author)?, known.version)));
            Ok(Some(Received::TableRequest(known.collect::<Result<_>>()?)))
        }
        None => Ok(None),
    }
}

impl From<PeerAddress> for v1::Address {
    fn from(address: PeerAddress) -> Self {
        Self {
            peer_id: Bytes::copy_from_slice(&address.peer.to_bytes()),
            session_id: address.session.as_millis(),
        }
    }
}

fn address(address: Option<v1::Address>) -> Result<PeerAddress> {
    let address = address.ok_or("an address is missing")?;
    Ok(PeerAddress {
        peer: PeerId::from_bytes(array(&address.peer_id)?).map_err(|_| "invalid peer id")?,
        session: SessionId::from_millis(address.session_id),
    })
}

fn array<const N: usize>(bytes: &[u8]) -> Result<[u8; N]> {
    bytes.try_into().map_err(|_| "a field has the wrong length")
}

fn check_count(count: usize) -> Result<()> {
    if count > MAX_PEERS {
        return Err("it lists too many peers");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::record::Record;
    use crate::testing::{address, key, name, test};

    #[test]
    fn messages_arrive_as_they_were_sent() {
        let record = Record::sign(&key(1), &name(), address(1), 3, vec![address(2)]);
        let bytes = encode(&Message::Record(Arc::new(record.clone())));
        let received = Received::Record(UnverifiedRecord::clone(&record));
        assert_eq!(decode(bytes.clone(), |_, _| true), Ok(Some(received)));
        let unwanted = |author, version| {
            assert_eq!((author, version), (address(1), 3));
            false
        };
        assert_eq!(decode(bytes, unwanted), Ok(None));

        let known = vec![(address(1), 3), (address(2), 9)];
        let bytes = encode(&Message::TableRequest(known.clone()));
        let received = Received::TableRequest(known);
        assert_eq!(decode(bytes, |_, _| true), Ok(Some(received)));
    }

    #[test]
    fn unknown_kinds_are_ignored_and_nonsense_is_not() {
        // Field 15, with no content.
        let unknown = Bytes::from_static(&[15 << 3 | 2, 0]);
        assert_eq!(decode(unknown, |_, _| true), Ok(None));
        let nonsense = Bytes::from_static(&[0xff]);
        assert!(decode(nonsense, |_, _| true).is_err());
        // A record without an author.
        let empty = Bytes::from_static(&[1 << 3 | 2, 0]);
        assert!(decode(empty, |_, _| true).is_err());
    }

    /// The largest messages have to fit in one message of the channel.
    #[test]
    fn a_full_table_fits() {
        let longest = PeerAddress {
            session: SessionId::from_millis(u64::MAX),
            ..address(1)
        };
        let peers = vec![longest; MAX_PEERS];
        let record = Record::sign(&key(1), &name(), longest, u64::MAX, peers);
        let known = vec![(longest, u64::MAX); MAX_PEERS];
        for message in [
            Message::Record(Arc::new(record)),
            Message::TableRequest(known),
        ] {
            assert!(encode(&message).len() <= transport_rtc::MAX_MESSAGE_BYTES);
        }
    }
}
