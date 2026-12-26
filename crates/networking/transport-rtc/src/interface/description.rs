//! What two peers exchange, over some other route, to connect.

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
