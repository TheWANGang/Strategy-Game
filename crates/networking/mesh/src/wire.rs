//! Envelope helpers and handshake conversions.

use prost::Message;
use protocol::PROTOCOL_VERSION;
use protocol::frame::{check_signaling_payload, decode_mesh_frame};
use protocol::v1::{
    AcceptDial, Dial, Envelope, Finish, HandshakeError, IceAnswer, IceCandidate as ProtoCandidate,
    IceOffer, IceRelay, PeerAnnounce, PeerGone, envelope, ice_relay,
};
use transport::{HandshakeMessage, IceCandidate, SessionDescription};

use crate::error::{Error, Result};
use crate::id::PeerId;

/// Build a protocol-version envelope. `to` is empty for server-addressed bodies.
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
        signature: Vec::new(),
        body: Some(body),
    }
}

/// Domain-separated canonical bytes authenticated by a mesh message signature.
pub(crate) fn signature_message(envelope: &Envelope) -> Vec<u8> {
    const DOMAIN: &[u8] = b"sg.net.v1.mesh-envelope.signature\0";

    let mut unsigned = envelope.clone();
    unsigned.signature.clear();
    let encoded = unsigned.encode_to_vec();
    let mut message = Vec::with_capacity(DOMAIN.len() + encoded.len());
    message.extend_from_slice(DOMAIN);
    message.extend_from_slice(&encoded);
    message
}

/// Domain-separated canonical bytes for an origin-signed topology snapshot.
pub(crate) fn topology_announce_signature_message(announce: &PeerAnnounce) -> Vec<u8> {
    const DOMAIN: &[u8] = b"sg.net.v1.topology-announce.signature\0";

    let mut unsigned = announce.clone();
    unsigned.signature.clear();
    let encoded = unsigned.encode_to_vec();
    let mut message = Vec::with_capacity(DOMAIN.len() + encoded.len());
    message.extend_from_slice(DOMAIN);
    message.extend_from_slice(&encoded);
    message
}

/// Domain-separated canonical bytes for an origin-signed edge removal.
pub(crate) fn topology_gone_signature_message(gone: &PeerGone) -> Vec<u8> {
    const DOMAIN: &[u8] = b"sg.net.v1.topology-gone.signature\0";

    let mut unsigned = gone.clone();
    unsigned.signature.clear();
    let encoded = unsigned.encode_to_vec();
    let mut message = Vec::with_capacity(DOMAIN.len() + encoded.len());
    message.extend_from_slice(DOMAIN);
    message.extend_from_slice(&encoded);
    message
}

/// Protobuf-encode `envelope` into `buf`, replacing any previous contents.
pub(crate) fn encode_envelope_into(envelope: &Envelope, buf: &mut Vec<u8>) -> Result<()> {
    buf.clear();
    envelope
        .encode(buf)
        .map_err(|_| Error::Protocol("protobuf encode failed"))?;
    Ok(())
}

/// Encode a signaling envelope and reject payloads larger than the frame limit.
pub(crate) fn encode_signaling_into(envelope: &Envelope, buf: &mut Vec<u8>) -> Result<()> {
    encode_envelope_into(envelope, buf)?;
    check_signaling_payload(buf).map_err(|_| Error::PayloadTooLarge)?;
    Ok(())
}

/// Encode a Direct `AppPayload` mesh frame without building an intermediate
/// protobuf struct. The payload bytes are written once into `buf`.
pub(crate) fn encode_app_mesh_into(
    from: PeerId,
    to: PeerId,
    msg_id: u64,
    payload: &[u8],
    signature: &[u8],
    buf: &mut Vec<u8>,
) -> Result<()> {
    buf.clear();
    buf.extend_from_slice(&[0, 0, 0, 0]);
    encode_app_envelope(from, to, msg_id, payload, signature, buf);
    finish_mesh_frame(buf)
}

/// Encode the inner `AppPayload` envelope used as `MsgRelay.payload`.
pub(crate) fn encode_app_envelope_into(
    from: PeerId,
    to: PeerId,
    msg_id: u64,
    payload: &[u8],
    signature: &[u8],
    buf: &mut Vec<u8>,
) {
    buf.clear();
    encode_app_envelope(from, to, msg_id, payload, signature, buf);
}

/// Fields for one `MsgRelay` hop.
pub(crate) struct MsgRelayFrame<'a> {
    /// Hop sender written into the outer envelope.
    pub from: PeerId,
    /// Hop destination written into the outer envelope.
    pub to: PeerId,
    /// Outer envelope message id.
    pub msg_id: u64,
    /// Signature for this relay hop's outer envelope.
    pub signature: &'a [u8],
    /// End-to-end origin of the payload.
    pub origin: PeerId,
    /// End-to-end destination of the payload.
    pub dest: PeerId,
    /// Remaining relay hops.
    pub ttl: u32,
    /// Inner `AppPayload` envelope bytes.
    pub inner: &'a [u8],
}

/// Encode a `MsgRelay` mesh frame. `inner` is the protobuf `AppPayload`
/// envelope that the origin would have sent on a Direct channel.
pub(crate) fn encode_msg_relay_mesh_into(
    frame: &MsgRelayFrame<'_>,
    buf: &mut Vec<u8>,
) -> Result<()> {
    buf.clear();
    buf.extend_from_slice(&[0, 0, 0, 0]);
    put_envelope_header(frame.from, frame.to, frame.msg_id, buf);
    put_bytes(5, frame.signature, buf);
    let body_len = bytes_field_len(1, frame.origin.as_bytes())
        + bytes_field_len(2, frame.dest.as_bytes())
        + uint32_field_len(3, frame.ttl)
        + bytes_field_len(4, frame.inner);
    put_key(40, 2, buf);
    put_varint(body_len as u64, buf);
    put_bytes(1, frame.origin.as_bytes(), buf);
    put_bytes(2, frame.dest.as_bytes(), buf);
    put_uint32(3, frame.ttl, buf);
    put_bytes(4, frame.inner, buf);
    finish_mesh_frame(buf)
}

/// Encode `envelope` as a length-prefixed mesh frame in `buf`.
pub(crate) fn encode_mesh_into(envelope: &Envelope, buf: &mut Vec<u8>) -> Result<()> {
    buf.clear();
    buf.extend_from_slice(&[0, 0, 0, 0]);
    envelope
        .encode(buf)
        .map_err(|_| Error::Protocol("protobuf encode failed"))?;
    finish_mesh_frame(buf)
}

/// Append an `AppPayload` envelope without a mesh length prefix.
fn encode_app_envelope(
    from: PeerId,
    to: PeerId,
    msg_id: u64,
    payload: &[u8],
    signature: &[u8],
    buf: &mut Vec<u8>,
) {
    put_envelope_header(from, to, msg_id, buf);
    put_bytes(5, signature, buf);
    let body_len = bytes_field_len(1, payload);
    put_key(41, 2, buf);
    put_varint(body_len as u64, buf);
    put_bytes(1, payload, buf);
}

/// Write version, from, to, and `msg_id` fields.
fn put_envelope_header(from: PeerId, to: PeerId, msg_id: u64, buf: &mut Vec<u8>) {
    put_uint32(1, PROTOCOL_VERSION, buf);
    put_bytes(2, from.as_bytes(), buf);
    put_bytes(3, to.as_bytes(), buf);
    put_uint64(4, msg_id, buf);
}

/// Fill the leading length prefix and reject empty or oversized frames.
fn finish_mesh_frame(buf: &mut [u8]) -> Result<()> {
    let payload_len = buf.len().saturating_sub(4);
    if payload_len == 0 || buf.len() > protocol::MAX_FRAME_BYTES {
        return Err(if payload_len == 0 {
            Error::Protocol("empty mesh payload")
        } else {
            Error::PayloadTooLarge
        });
    }
    let length = u32::try_from(payload_len).map_err(|_| Error::PayloadTooLarge)?;
    buf[..4].copy_from_slice(&length.to_be_bytes());
    Ok(())
}

/// Write a protobuf field key.
fn put_key(field: u32, wire: u8, buf: &mut Vec<u8>) {
    put_varint(u64::from((field << 3) | u32::from(wire)), buf);
}

/// Write a protobuf varint.
#[allow(clippy::cast_possible_truncation)] // only the low 7 bits are kept
fn put_varint(mut value: u64, buf: &mut Vec<u8>) {
    while value >= 0x80 {
        buf.push((value as u8) | 0x80);
        value >>= 7;
    }
    buf.push(value as u8);
}

/// Write a non-zero `uint32` field.
fn put_uint32(field: u32, value: u32, buf: &mut Vec<u8>) {
    if value != 0 {
        put_key(field, 0, buf);
        put_varint(u64::from(value), buf);
    }
}

/// Write a non-zero `uint64` field.
fn put_uint64(field: u32, value: u64, buf: &mut Vec<u8>) {
    if value != 0 {
        put_key(field, 0, buf);
        put_varint(value, buf);
    }
}

/// Write a non-empty length-delimited field.
fn put_bytes(field: u32, bytes: &[u8], buf: &mut Vec<u8>) {
    if !bytes.is_empty() {
        put_key(field, 2, buf);
        put_varint(bytes.len() as u64, buf);
        buf.extend_from_slice(bytes);
    }
}

/// Encoded length of a protobuf varint.
fn varint_len(mut value: u64) -> usize {
    let mut len = 1;
    while value >= 0x80 {
        len += 1;
        value >>= 7;
    }
    len
}

/// Encoded length of a length-delimited field, or zero if `bytes` is empty.
fn bytes_field_len(field: u32, bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        0
    } else {
        varint_len(u64::from((field << 3) | 2)) + varint_len(bytes.len() as u64) + bytes.len()
    }
}

/// Encoded length of a `uint32` field, or zero if `value` is zero.
fn uint32_field_len(field: u32, value: u32) -> usize {
    if value == 0 {
        0
    } else {
        varint_len(u64::from(field << 3)) + varint_len(u64::from(value))
    }
}

/// Decode one signaling WebSocket payload into an envelope.
pub(crate) fn decode_signaling(bytes: &[u8]) -> Result<Envelope> {
    check_signaling_payload(bytes).map_err(|_| Error::Protocol("signaling payload too large"))?;
    decode_envelope(bytes)
}

/// Decode one length-prefixed mesh frame into an envelope.
pub(crate) fn decode_mesh(frame: &[u8]) -> Result<Envelope> {
    let bytes = decode_mesh_frame(frame).map_err(|_| Error::Protocol("invalid mesh frame"))?;
    decode_envelope(bytes)
}

/// Decode an envelope and reject the wrong version or a missing body.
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

/// Map a backend handshake message onto a signaling dial-path body.
///
/// An offer becomes `Dial`, an answer becomes `AcceptDial`, a trickle
/// candidate stays `IceCandidate`, and end-of-candidates becomes `Finish`.
pub(crate) fn handshake_to_signaling_body(message: &HandshakeMessage) -> envelope::Body {
    match message {
        HandshakeMessage::Offer(offer) => envelope::Body::Dial(Dial {
            offer: Some(IceOffer {
                sdp: offer.sdp().to_owned(),
            }),
        }),
        HandshakeMessage::Answer(answer) => envelope::Body::AcceptDial(AcceptDial {
            answer: Some(IceAnswer {
                sdp: answer.sdp().to_owned(),
            }),
        }),
        HandshakeMessage::Candidate(candidate) if candidate.is_end_of_candidates() => {
            envelope::Body::Finish(Finish {})
        }
        HandshakeMessage::Candidate(candidate) => {
            envelope::Body::Candidate(candidate_to_proto(candidate))
        }
    }
}

/// Signaling body sent when a local handshake fails.
pub(crate) fn handshake_error_body() -> envelope::Body {
    envelope::Body::HandshakeError(HandshakeError {})
}

/// Wrap a handshake message as an `IceRelay` body toward `dest`.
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

/// Convert an inbound `Dial` into a remote offer.
pub(crate) fn dial_to_handshake(dial: Dial) -> Result<HandshakeMessage> {
    let offer = dial.offer.ok_or(Error::Protocol("dial offer is missing"))?;
    Ok(HandshakeMessage::Offer(SessionDescription::offer(
        offer.sdp,
    )))
}

/// Convert an inbound `AcceptDial` into a remote answer.
pub(crate) fn accept_to_handshake(accept: AcceptDial) -> Result<HandshakeMessage> {
    let answer = accept
        .answer
        .ok_or(Error::Protocol("accept answer is missing"))?;
    Ok(HandshakeMessage::Answer(SessionDescription::answer(
        answer.sdp,
    )))
}

/// Convert an inbound signaling candidate into a handshake candidate.
pub(crate) fn candidate_to_handshake(candidate: ProtoCandidate) -> HandshakeMessage {
    HandshakeMessage::Candidate(candidate_from_proto(candidate))
}

/// Convert `Finish` into the end-of-candidates marker.
pub(crate) fn finish_to_handshake() -> HandshakeMessage {
    HandshakeMessage::Candidate(IceCandidate::end_of_candidates())
}

/// Convert an inbound `IceRelay` payload into a handshake message.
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

/// Convert a transport ICE candidate into the protobuf form.
fn candidate_to_proto(candidate: &IceCandidate) -> ProtoCandidate {
    ProtoCandidate {
        candidate: candidate.candidate().to_owned(),
        sdp_mid: candidate.sdp_mid().unwrap_or("").to_owned(),
        sdp_mline_index: u32::from(candidate.sdp_mline_index().unwrap_or(0)),
        end_of_candidates: candidate.is_end_of_candidates(),
    }
}

/// Convert a protobuf ICE candidate into the transport form.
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

/// Hash an `IceRelay` so duplicate relays can be dropped.
pub(crate) fn hash_ice_relay(origin: PeerId, dest: PeerId, ice: &ice_relay::Ice) -> u128 {
    let mut hash = Hash128::new();
    hash.write(origin.as_bytes());
    hash.write(dest.as_bytes());
    match ice {
        ice_relay::Ice::Offer(offer) => {
            hash.write(&[1]);
            hash.write(offer.sdp.as_bytes());
        }
        ice_relay::Ice::Answer(answer) => {
            hash.write(&[2]);
            hash.write(answer.sdp.as_bytes());
        }
        ice_relay::Ice::Candidate(candidate) => {
            hash.write(&[3]);
            hash.write(candidate.candidate.as_bytes());
            hash.write(candidate.sdp_mid.as_bytes());
            hash.write(&candidate.sdp_mline_index.to_be_bytes());
            hash.write(&[u8::from(candidate.end_of_candidates)]);
        }
    }
    hash.finish()
}

/// Hash a `MsgRelay` so duplicate relays can be dropped.
pub(crate) fn hash_msg_relay(origin: PeerId, dest: PeerId, payload: &[u8]) -> u128 {
    let mut hash = Hash128::new();
    hash.write(origin.as_bytes());
    hash.write(dest.as_bytes());
    hash.write(payload);
    hash.finish()
}

/// 128-bit FNV-style hasher used for relay duplicate detection.
struct Hash128 {
    /// First 64-bit mix.
    a: u64,
    /// Second 64-bit mix.
    b: u64,
}

impl Hash128 {
    /// Start from the FNV-1a 64-bit offset basis on both lanes.
    fn new() -> Self {
        Self {
            a: 0xcbf2_9ce4_8422_2325,
            b: 0x6c62_272e_07bb_0142,
        }
    }

    /// Mix `bytes` into both hash lanes.
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.a ^= u64::from(*byte);
            self.a = self.a.wrapping_mul(0x0100_0000_01b3);
            self.b ^= u64::from(*byte).wrapping_add(0x9e37_79b9_7f4a_7c15);
            self.b = self.b.wrapping_mul(0x0100_0000_01b3);
        }
    }

    /// Combine both lanes into a 128-bit key.
    fn finish(self) -> u128 {
        (u128::from(self.a) << 64) | u128::from(self.b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::v1::{AppPayload, MsgRelay, PeerAnnounce, PeerGone, envelope};

    fn peer(byte: u8) -> PeerId {
        PeerId::from([byte; 32])
    }

    #[test]
    fn app_mesh_matches_prost() {
        let from = peer(1);
        let to = peer(2);
        let payload = b"hello-b";
        let envelope = envelope(
            from,
            Some(to),
            7,
            envelope::Body::AppPayload(AppPayload {
                payload: payload.to_vec(),
            }),
        );
        let signature = b"signature";
        let mut signed = envelope.clone();
        signed.signature = signature.to_vec();
        let mut expected = Vec::new();
        encode_mesh_into(&signed, &mut expected).expect("prost");
        let mut actual = Vec::new();
        encode_app_mesh_into(from, to, 7, payload, signature, &mut actual).expect("direct");
        assert_eq!(actual, expected);
    }

    #[test]
    fn msg_relay_matches_prost() {
        let from = peer(1);
        let hop = peer(2);
        let dest = peer(3);
        let mut inner = Vec::new();
        let inner_signature = b"origin-signature";
        encode_app_envelope_into(from, dest, 8, b"via-b", inner_signature, &mut inner);
        let envelope = envelope(
            from,
            Some(hop),
            9,
            envelope::Body::MsgRelay(MsgRelay {
                origin: from.to_vec(),
                dest: dest.to_vec(),
                ttl: protocol::MSG_RELAY_TTL,
                payload: inner.clone(),
            }),
        );
        let hop_signature = b"hop-signature";
        let mut signed = envelope.clone();
        signed.signature = hop_signature.to_vec();
        let mut expected = Vec::new();
        encode_mesh_into(&signed, &mut expected).expect("prost");
        let mut actual = Vec::new();
        encode_msg_relay_mesh_into(
            &MsgRelayFrame {
                from,
                to: hop,
                msg_id: 9,
                signature: hop_signature,
                origin: from,
                dest,
                ttl: protocol::MSG_RELAY_TTL,
                inner: &inner,
            },
            &mut actual,
        )
        .expect("relay");
        assert_eq!(actual, expected);
    }

    #[test]
    fn signature_message_omits_signature_and_covers_envelope_fields() {
        let mut signed = envelope(
            peer(1),
            Some(peer(2)),
            7,
            envelope::Body::AppPayload(AppPayload {
                payload: b"payload".to_vec(),
            }),
        );
        let unsigned_message = signature_message(&signed);
        signed.signature = b"any signature".to_vec();
        assert_eq!(signature_message(&signed), unsigned_message);

        if let Some(envelope::Body::AppPayload(payload)) = signed.body.as_mut() {
            payload.payload.push(b'!');
        }
        assert_ne!(signature_message(&signed), unsigned_message);
    }

    #[test]
    fn topology_signatures_omit_signature_and_cover_snapshot_versions() {
        let mut announce = PeerAnnounce {
            subject_id: peer(1).to_vec(),
            subject_key: peer(1).to_vec(),
            neighbors: vec![peer(2).to_vec()],
            incarnation: vec![3; 16],
            revision: 4,
            reachable_peers: vec![peer(2).to_vec(), peer(5).to_vec()],
            signature: Vec::new(),
        };
        let unsigned = topology_announce_signature_message(&announce);
        announce.signature = vec![9; protocol::SIGNATURE_BYTES];
        assert_eq!(topology_announce_signature_message(&announce), unsigned);
        announce.revision += 1;
        assert_ne!(topology_announce_signature_message(&announce), unsigned);

        let mut gone = PeerGone {
            origin_id: peer(1).to_vec(),
            origin_key: peer(1).to_vec(),
            subject_id: peer(2).to_vec(),
            incarnation: vec![3; 16],
            revision: 5,
            signature: Vec::new(),
        };
        let unsigned = topology_gone_signature_message(&gone);
        gone.signature = vec![9; protocol::SIGNATURE_BYTES];
        assert_eq!(topology_gone_signature_message(&gone), unsigned);
        gone.subject_id = peer(4).to_vec();
        assert_ne!(topology_gone_signature_message(&gone), unsigned);
    }
}
