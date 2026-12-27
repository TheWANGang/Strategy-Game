//! The messages, between bytes and this crate's types.

use bytes::Bytes;
use crypto::peer_key::{PeerId, StatementSignature};
use prost::Message as _;
use signaling::{PeerAddress, SessionId};
use transport_rtc::IceCandidate;

use crate::MAX_PEERS;
use crate::controller::{Message, Refusal};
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

/// What two peers say to each other until they are connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Setup {
    Offer { from: PeerAddress, sdp: String },
    Answer { sdp: String },
    Candidate(IceCandidate),
    Refuse(Option<Refusal>),
}

impl Setup {
    pub fn encode(self) -> Bytes {
        use v1::setup::Body;

        let body = match self {
            Self::Offer { from, sdp } => Body::Offer(v1::Offer {
                from: Some(from.into()),
                sdp,
            }),
            Self::Answer { sdp } => Body::Answer(v1::Answer { sdp }),
            Self::Candidate(candidate) => Body::Candidate(v1::Candidate {
                candidate: candidate.candidate,
                sdp_mid: candidate.sdp_mid,
                sdp_mline_index: candidate.sdp_mline_index.map(Into::into),
            }),
            Self::Refuse(reason) => {
                let reason = match reason {
                    Some(Refusal::Full) => v1::RefuseReason::Full,
                    Some(Refusal::NotWelcome) => v1::RefuseReason::NotWelcome,
                    None => v1::RefuseReason::Unspecified,
                };
                Body::Refuse(v1::Refuse {
                    reason: reason.into(),
                })
            }
        };
        v1::Setup { body: Some(body) }.encode_to_vec().into()
    }

    /// `None` if it is of a kind that this version does not know.
    pub fn decode(bytes: Bytes) -> Result<Option<Self>> {
        use v1::setup::Body;

        let setup = v1::Setup::decode(bytes).map_err(|_| "it cannot be read")?;
        Ok(Some(match setup.body {
            Some(Body::Offer(offer)) => Self::Offer {
                from: address(offer.from)?,
                sdp: offer.sdp,
            },
            Some(Body::Answer(answer)) => Self::Answer { sdp: answer.sdp },
            Some(Body::Candidate(candidate)) => {
                let index = candidate.sdp_mline_index.map(u16::try_from).transpose();
                Self::Candidate(IceCandidate {
                    candidate: candidate.candidate,
                    sdp_mid: candidate.sdp_mid,
                    sdp_mline_index: index.map_err(|_| "a number is too large")?,
                })
            }
            Some(Body::Refuse(refuse)) => Self::Refuse(match refuse.reason() {
                v1::RefuseReason::Full => Some(Refusal::Full),
                v1::RefuseReason::NotWelcome => Some(Refusal::NotWelcome),
                v1::RefuseReason::Unspecified => None,
            }),
            None => return Ok(None),
        }))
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
    use crate::testing::{address, key, room, test};

    #[test]
    fn messages_arrive_as_they_were_sent() {
        let record = Record::sign(&key(1), &room(), address(1), 3, vec![address(2)]);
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
    fn setup_messages_arrive_as_they_were_sent() {
        for setup in [
            Setup::Offer {
                from: address(1),
                sdp: "offer".into(),
            },
            Setup::Answer {
                sdp: "answer".into(),
            },
            Setup::Candidate(IceCandidate {
                candidate: "candidate".into(),
                sdp_mid: Some(String::new()),
                sdp_mline_index: Some(0),
            }),
            Setup::Candidate(IceCandidate::end_of_candidates()),
            Setup::Refuse(Some(Refusal::Full)),
            Setup::Refuse(Some(Refusal::NotWelcome)),
            Setup::Refuse(None),
        ] {
            assert_eq!(Setup::decode(setup.clone().encode()), Ok(Some(setup)));
        }
    }

    #[test]
    fn unknown_kinds_are_ignored_and_nonsense_is_not() {
        // Field 15, with no content.
        let unknown = Bytes::from_static(&[15 << 3 | 2, 0]);
        assert_eq!(decode(unknown.clone(), |_, _| true), Ok(None));
        assert_eq!(Setup::decode(unknown), Ok(None));
        let nonsense = Bytes::from_static(&[0xff]);
        assert!(decode(nonsense.clone(), |_, _| true).is_err());
        assert!(Setup::decode(nonsense).is_err());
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
        let record = Record::sign(&key(1), &room(), longest, u64::MAX, peers);
        let known = vec![(longest, u64::MAX); MAX_PEERS];
        for message in [
            Message::Record(Arc::new(record)),
            Message::TableRequest(known),
        ] {
            assert!(encode(&message).len() <= transport_rtc::MAX_MESSAGE_BYTES);
        }
    }
}
