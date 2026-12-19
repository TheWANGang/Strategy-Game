//! Envelope helpers and handshake conversions.

use prost::Message;
use protocol::PROTOCOL_VERSION;
use protocol::frame::{check_signaling_payload, decode_mesh_frame, encode_mesh_frame};
use protocol::v1::{
    Envelope, IceAnswer, IceCandidate as ProtoCandidate, IceOffer, IceRelay, Signal, envelope,
    ice_relay, signal,
};
use transport::{HandshakeMessage, IceCandidate, SessionDescription};

use crate::error::{Error, Result};
use crate::id::PeerId;

pub(crate) fn envelope(
    from: PeerId,
    to: Option<PeerId>,
    msg_id: u64,
    body: envelope::Body,
) -> Envelope {
    Envelope {
        version: PROTOCOL_VERSION,
        from: from.to_vec(),
        to: to.map(PeerId::to_vec).unwrap_or_default(),
        msg_id,
        body: Some(body),
    }
}

pub(crate) fn encode_signaling(envelope: &Envelope) -> Result<Vec<u8>> {
    let bytes = envelope.encode_to_vec();
    check_signaling_payload(&bytes).map_err(|_| Error::PayloadTooLarge)?;
    Ok(bytes)
}

pub(crate) fn encode_mesh(envelope: &Envelope) -> Result<Vec<u8>> {
    let bytes = envelope.encode_to_vec();
    encode_mesh_frame(&bytes).map_err(|_| Error::PayloadTooLarge)
}

pub(crate) fn decode_signaling(bytes: &[u8]) -> Result<Envelope> {
    check_signaling_payload(bytes).map_err(|_| Error::Protocol("signaling payload too large"))?;
    decode_envelope(bytes)
}

pub(crate) fn decode_mesh(frame: &[u8]) -> Result<Envelope> {
    let bytes = decode_mesh_frame(frame).map_err(|_| Error::Protocol("invalid mesh frame"))?;
    decode_envelope(bytes)
}

fn decode_envelope(bytes: &[u8]) -> Result<Envelope> {
    let envelope =
        Envelope::decode(bytes).map_err(|_| Error::Protocol("protobuf decode failed"))?;
    if envelope.version != PROTOCOL_VERSION {
        return Err(Error::Protocol("unsupported protocol version"));
    }
    if envelope.body.is_none() {
        return Err(Error::Protocol("envelope body is missing"));
    }
    Ok(envelope)
}

pub(crate) fn handshake_to_signal(message: &HandshakeMessage) -> Signal {
    Signal {
        ice: Some(match message {
            HandshakeMessage::Offer(offer) => signal::Ice::Offer(IceOffer {
                sdp: offer.sdp().to_owned(),
            }),
            HandshakeMessage::Answer(answer) => signal::Ice::Answer(IceAnswer {
                sdp: answer.sdp().to_owned(),
            }),
            HandshakeMessage::Candidate(candidate) => {
                signal::Ice::Candidate(candidate_to_proto(candidate))
            }
        }),
    }
}

pub(crate) fn handshake_to_ice_relay(
    origin: PeerId,
    dest: PeerId,
    message: &HandshakeMessage,
) -> IceRelay {
    IceRelay {
        origin: origin.to_vec(),
        dest: dest.to_vec(),
        ttl: protocol::ICE_RELAY_TTL,
        ice: Some(match message {
            HandshakeMessage::Offer(offer) => ice_relay::Ice::Offer(IceOffer {
                sdp: offer.sdp().to_owned(),
            }),
            HandshakeMessage::Answer(answer) => ice_relay::Ice::Answer(IceAnswer {
                sdp: answer.sdp().to_owned(),
            }),
            HandshakeMessage::Candidate(candidate) => {
                ice_relay::Ice::Candidate(candidate_to_proto(candidate))
            }
        }),
    }
}

pub(crate) fn signal_to_handshake(signal: Signal) -> Result<HandshakeMessage> {
    match signal.ice {
        Some(signal::Ice::Offer(offer)) => Ok(HandshakeMessage::Offer(SessionDescription::offer(
            offer.sdp,
        ))),
        Some(signal::Ice::Answer(answer)) => Ok(HandshakeMessage::Answer(
            SessionDescription::answer(answer.sdp),
        )),
        Some(signal::Ice::Candidate(candidate)) => {
            Ok(HandshakeMessage::Candidate(candidate_from_proto(candidate)))
        }
        None => Err(Error::Protocol("signal ICE body is missing")),
    }
}

pub(crate) fn ice_relay_to_handshake(ice: ice_relay::Ice) -> HandshakeMessage {
    match ice {
        ice_relay::Ice::Offer(offer) => {
            HandshakeMessage::Offer(SessionDescription::offer(offer.sdp))
        }
        ice_relay::Ice::Answer(answer) => {
            HandshakeMessage::Answer(SessionDescription::answer(answer.sdp))
        }
        ice_relay::Ice::Candidate(candidate) => {
            HandshakeMessage::Candidate(candidate_from_proto(candidate))
        }
    }
}

fn candidate_to_proto(candidate: &IceCandidate) -> ProtoCandidate {
    ProtoCandidate {
        candidate: candidate.candidate().to_owned(),
        sdp_mid: candidate.sdp_mid().unwrap_or("").to_owned(),
        sdp_mline_index: u32::from(candidate.sdp_mline_index().unwrap_or(0)),
        end_of_candidates: candidate.is_end_of_candidates(),
    }
}

fn candidate_from_proto(candidate: ProtoCandidate) -> IceCandidate {
    if candidate.end_of_candidates {
        IceCandidate::end_of_candidates()
    } else {
        IceCandidate::new(
            candidate.candidate,
            if candidate.sdp_mid.is_empty() {
                None
            } else {
                Some(candidate.sdp_mid)
            },
            u16::try_from(candidate.sdp_mline_index).ok(),
        )
    }
}

pub(crate) fn ice_fingerprint(ice: &ice_relay::Ice) -> Vec<u8> {
    let mut bytes = Vec::new();
    match ice {
        ice_relay::Ice::Offer(offer) => {
            bytes.push(1);
            bytes.extend_from_slice(offer.sdp.as_bytes());
        }
        ice_relay::Ice::Answer(answer) => {
            bytes.push(2);
            bytes.extend_from_slice(answer.sdp.as_bytes());
        }
        ice_relay::Ice::Candidate(candidate) => {
            bytes.push(3);
            bytes.extend_from_slice(candidate.candidate.as_bytes());
            bytes.extend_from_slice(candidate.sdp_mid.as_bytes());
            bytes.extend_from_slice(&candidate.sdp_mline_index.to_be_bytes());
            bytes.push(u8::from(candidate.end_of_candidates));
        }
    }
    bytes
}
