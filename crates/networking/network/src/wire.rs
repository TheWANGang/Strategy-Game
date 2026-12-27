//! The messages with which two peers connect, between bytes and this crate's types.

use bytes::Bytes;
use crypto::peer_key::PeerId;
use peer::{PeerAddress, SessionId};
use prost::Message as _;
use transport_rtc::IceCandidate;

#[allow(clippy::all, clippy::pedantic)]
mod v1 {
    include!(concat!(env!("OUT_DIR"), "/network.v1.rs"));
}

type Result<T> = std::result::Result<T, &'static str>;

/// Why a call is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    Full,
    NotWelcome,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{address, test};

    #[test]
    fn messages_arrive_as_they_were_sent() {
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
        assert_eq!(Setup::decode(unknown), Ok(None));
        assert!(Setup::decode(Bytes::from_static(&[0xff])).is_err());
        // An offer from nobody.
        let empty = Bytes::from_static(&[1 << 3 | 2, 0]);
        assert!(Setup::decode(empty).is_err());
    }
}
