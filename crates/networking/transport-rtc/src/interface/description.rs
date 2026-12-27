//! What two peers exchange, over some other route, to connect.

/// Size of a certificate fingerprint in bytes. It is a SHA-256 hash.
pub const FINGERPRINT_BYTES: usize = 32;

/// Fingerprints of the certificates that encrypt a connection.
///
/// The two peers see the same values the other way round. If somebody sits between them,
/// they do not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprints {
    /// Of this peer's certificate.
    pub local: [u8; FINGERPRINT_BYTES],
    /// Of the remote peer's certificate. The connection only works with that one.
    pub remote: [u8; FINGERPRINT_BYTES],
}

/// Whether a description is an offer or an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdpKind {
    /// Sent by the peer that starts.
    Offer,
    /// Sent in reply to an offer.
    Answer,
}

/// An SDP offer or answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionDescription {
    /// Offer or answer.
    pub kind: SdpKind,
    /// SDP text.
    pub sdp: String,
}

impl SessionDescription {
    /// An offer.
    #[must_use]
    pub fn offer(sdp: impl Into<String>) -> Self {
        Self {
            kind: SdpKind::Offer,
            sdp: sdp.into(),
        }
    }

    /// An answer.
    #[must_use]
    pub fn answer(sdp: impl Into<String>) -> Self {
        Self {
            kind: SdpKind::Answer,
            sdp: sdp.into(),
        }
    }
}

/// An address the peer may be reachable at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IceCandidate {
    /// Candidate attribute. Empty means there are no more candidates.
    pub candidate: String,
    /// Media section this belongs to, by name.
    pub sdp_mid: Option<String>,
    /// Media section this belongs to, by position.
    pub sdp_mline_index: Option<u16>,
}

impl IceCandidate {
    /// The marker that no more candidates will follow.
    #[must_use]
    pub fn end_of_candidates() -> Self {
        Self {
            candidate: String::new(),
            sdp_mid: None,
            sdp_mline_index: None,
        }
    }

    /// Whether this is the marker that no more candidates will follow.
    #[must_use]
    pub fn is_end_of_candidates(&self) -> bool {
        self.candidate.is_empty()
    }
}
