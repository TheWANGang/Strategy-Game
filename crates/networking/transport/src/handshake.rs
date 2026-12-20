//! Handshake payloads exchanged before a peer channel is usable.
//!
//! `mesh` carries these over the signaling socket or `IceRelay`. The backend
//! produces and consumes them while it runs ICE. This module does not talk to
//! a WebRTC stack.

use std::future::Future;

use crate::error::{Error, Result};

/// SDP offer or answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdpType {
    /// Offer.
    Offer,
    /// Answer.
    Answer,
}

/// Session description carried in a handshake offer or answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionDescription {
    /// Whether this description is an offer or an answer.
    kind: SdpType,
    /// SDP text.
    sdp: String,
}

impl SessionDescription {
    /// Offer carrying `sdp`.
    #[must_use]
    pub fn offer(sdp: impl Into<String>) -> Self {
        Self {
            kind: SdpType::Offer,
            sdp: sdp.into(),
        }
    }

    /// Answer carrying `sdp`.
    #[must_use]
    pub fn answer(sdp: impl Into<String>) -> Self {
        Self {
            kind: SdpType::Answer,
            sdp: sdp.into(),
        }
    }

    /// Whether this description is an offer or an answer.
    #[must_use]
    pub fn kind(&self) -> SdpType {
        self.kind
    }

    /// SDP text.
    #[must_use]
    pub fn sdp(&self) -> &str {
        &self.sdp
    }

    /// SHA-256 DTLS fingerprint from this description.
    ///
    /// # Errors
    ///
    /// Returns [`Error::FingerprintMissing`] if the SDP has no SHA-256
    /// fingerprint line.
    pub fn fingerprint(&self) -> Result<DtlsFingerprint> {
        fingerprint_from_sdp(&self.sdp)
    }
}

/// Trickle ICE candidate, or the end-of-candidates marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IceCandidate {
    /// Candidate attribute, or empty for the end-of-candidates marker.
    candidate: String,
    /// SDP media stream identification, if present.
    sdp_mid: Option<String>,
    /// SDP m-line index, if present.
    sdp_mline_index: Option<u16>,
    /// Whether this value is the end-of-candidates marker.
    end_of_candidates: bool,
}

impl IceCandidate {
    /// Candidate gathered for a session.
    #[must_use]
    pub fn new(
        candidate: impl Into<String>,
        sdp_mid: Option<String>,
        sdp_mline_index: Option<u16>,
    ) -> Self {
        Self {
            candidate: candidate.into(),
            sdp_mid,
            sdp_mline_index,
            end_of_candidates: false,
        }
    }

    /// End-of-candidates marker. The candidate string is empty.
    #[must_use]
    pub fn end_of_candidates() -> Self {
        Self {
            candidate: String::new(),
            sdp_mid: None,
            sdp_mline_index: None,
            end_of_candidates: true,
        }
    }

    /// Candidate attribute, or empty for the end-of-candidates marker.
    #[must_use]
    pub fn candidate(&self) -> &str {
        &self.candidate
    }

    /// SDP media stream identification, if present.
    #[must_use]
    pub fn sdp_mid(&self) -> Option<&str> {
        self.sdp_mid.as_deref()
    }

    /// SDP m-line index, if present.
    #[must_use]
    pub fn sdp_mline_index(&self) -> Option<u16> {
        self.sdp_mline_index
    }

    /// Whether this value is the end-of-candidates marker.
    #[must_use]
    pub fn is_end_of_candidates(&self) -> bool {
        self.end_of_candidates
    }
}

/// One handshake message for a single remote peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandshakeMessage {
    /// SDP offer.
    Offer(SessionDescription),
    /// SDP answer.
    Answer(SessionDescription),
    /// Trickle candidate or end-of-candidates marker.
    Candidate(IceCandidate),
}

/// SHA-256 fingerprint of a DTLS certificate, in the form WebRTC puts in SDP.
///
/// Example: `sha-256 D7:2A:4B:...`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DtlsFingerprint(
    /// Fingerprint text, for example `sha-256 D7:2A:4B:...`.
    String,
);

impl DtlsFingerprint {
    /// Wrap a fingerprint string. Callers that parse SDP should use
    /// [`fingerprint_from_sdp`].
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Fingerprint text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for DtlsFingerprint {
    /// Borrow the fingerprint text.
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::fmt::Display for DtlsFingerprint {
    /// Write the fingerprint text.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Read the first SHA-256 fingerprint from SDP.
///
/// The returned value is `sha-256` plus the hex bytes, matching the form used
/// in `Hello.dtls_fingerprint`.
///
/// # Errors
///
/// Returns [`Error::FingerprintMissing`] if no SHA-256 fingerprint is present.
pub fn fingerprint_from_sdp(sdp: &str) -> Result<DtlsFingerprint> {
    for line in sdp.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("a=fingerprint:") else {
            continue;
        };
        let rest = rest.trim();
        let Some((algorithm, bytes)) = rest.split_once(char::is_whitespace) else {
            continue;
        };
        if algorithm.eq_ignore_ascii_case("sha-256") {
            let bytes = bytes.trim();
            if !bytes.is_empty() {
                return Ok(DtlsFingerprint::new(format!("sha-256 {bytes}")));
            }
        }
    }
    Err(Error::FingerprintMissing)
}

/// Port `mesh` provides so a [`crate::PeerSession`] can exchange handshake
/// messages without knowing whether they travel on signaling or `IceRelay`.
///
/// The session calls [`Self::send`] for each local offer, answer, or
/// candidate, and [`Self::recv`] until the remote handshake completes.
#[cfg_attr(not(target_arch = "wasm32"), trait_variant::make(Send))]
pub trait HandshakePort {
    /// Deliver a local handshake message toward the remote peer.
    fn send(&mut self, message: HandshakeMessage) -> impl Future<Output = Result<()>>;

    /// Wait for the next remote handshake message.
    fn recv(&mut self) -> impl Future<Output = Result<HandshakeMessage>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SDP: &str = "\
v=0\r
o=- 0 0 IN IP4 127.0.0.1\r
s=-\r
t=0 0\r
a=fingerprint:sha-256 D7:2A:4B:C1\r
a=fingerprint:sha-384 00:11\r
";

    #[test]
    fn reads_sha256_fingerprint() {
        let fingerprint = fingerprint_from_sdp(SDP).expect("fingerprint");
        assert_eq!(fingerprint.as_str(), "sha-256 D7:2A:4B:C1");
        let offer = SessionDescription::offer(SDP);
        assert_eq!(offer.fingerprint().expect("from offer"), fingerprint);
    }

    #[test]
    fn missing_fingerprint_is_an_error() {
        let err = fingerprint_from_sdp("v=0\r\n").expect_err("missing");
        assert_eq!(err, Error::FingerprintMissing);
    }

    #[test]
    fn end_of_candidates_marker() {
        let marker = IceCandidate::end_of_candidates();
        assert!(marker.is_end_of_candidates());
        assert!(marker.candidate().is_empty());
    }
}
