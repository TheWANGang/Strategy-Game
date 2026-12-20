//! Signaling and mesh framing.
//!
//! Signaling: one binary WebSocket message is one `Envelope`, with no length
//! prefix. Mesh: `u32` big-endian length, then protobuf `Envelope` bytes.
//! Details: [docs/net/wire.md](../../../../../docs/net/wire.md).

use crate::constants::MAX_FRAME_BYTES;

/// Errors from framing a signaling or mesh message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    /// The encoded message is larger than [`MAX_FRAME_BYTES`].
    TooLarge,
    /// A mesh frame is truncated, empty, or has a length mismatch.
    InvalidMeshFrame,
}

impl std::fmt::Display for FrameError {
    /// Format the framing error for logs and callers.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge => write!(f, "frame exceeds MAX_FRAME_BYTES ({MAX_FRAME_BYTES})"),
            Self::InvalidMeshFrame => write!(f, "invalid mesh frame"),
        }
    }
}

/// Marker impl; [`std::fmt::Display`] is the public message.
impl std::error::Error for FrameError {}

/// Prefix a protobuf `Envelope` with a big-endian `u32` length for the `sg`
/// data channel.
///
/// # Errors
///
/// [`FrameError::InvalidMeshFrame`] for an empty envelope,
/// [`FrameError::TooLarge`] when the frame would exceed `MAX_FRAME_BYTES`.
pub fn encode_mesh_frame(envelope: &[u8]) -> Result<Vec<u8>, FrameError> {
    let total = 4usize
        .checked_add(envelope.len())
        .ok_or(FrameError::TooLarge)?;
    if envelope.is_empty() || total > MAX_FRAME_BYTES {
        return Err(if envelope.is_empty() {
            FrameError::InvalidMeshFrame
        } else {
            FrameError::TooLarge
        });
    }

    let length = u32::try_from(envelope.len()).map_err(|_| FrameError::TooLarge)?;
    let mut frame = Vec::with_capacity(total);
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(envelope);
    Ok(frame)
}

/// Decode one `sg` data-channel message into the protobuf `Envelope` bytes.
///
/// # Errors
///
/// [`FrameError::TooLarge`] past `MAX_FRAME_BYTES`, otherwise
/// [`FrameError::InvalidMeshFrame`] when the length prefix does not match.
pub fn decode_mesh_frame(frame: &[u8]) -> Result<&[u8], FrameError> {
    if frame.len() > MAX_FRAME_BYTES || frame.len() < 4 {
        return Err(if frame.len() > MAX_FRAME_BYTES {
            FrameError::TooLarge
        } else {
            FrameError::InvalidMeshFrame
        });
    }

    let length = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    if length == 0 || frame.len() != 4 + length {
        return Err(FrameError::InvalidMeshFrame);
    }

    Ok(&frame[4..])
}

/// Check that a signaling WebSocket payload is a legal `Envelope` size.
///
/// # Errors
///
/// [`FrameError::TooLarge`] past `MAX_FRAME_BYTES`.
pub fn check_signaling_payload(bytes: &[u8]) -> Result<(), FrameError> {
    if bytes.len() > MAX_FRAME_BYTES {
        Err(FrameError::TooLarge)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_frame_roundtrip() {
        let envelope = [1, 2, 3, 4];
        let frame = encode_mesh_frame(&envelope).expect("encode");
        assert_eq!(decode_mesh_frame(&frame).expect("decode"), envelope);
    }

    #[test]
    fn empty_mesh_payload_is_rejected() {
        assert_eq!(encode_mesh_frame(&[]), Err(FrameError::InvalidMeshFrame));
    }

    #[test]
    fn truncated_mesh_frame_is_rejected() {
        assert_eq!(
            decode_mesh_frame(&[0, 0, 0, 4, 1, 2]),
            Err(FrameError::InvalidMeshFrame)
        );
    }

    #[test]
    fn oversized_signaling_payload_is_rejected() {
        let bytes = vec![0; MAX_FRAME_BYTES + 1];
        assert_eq!(check_signaling_payload(&bytes), Err(FrameError::TooLarge));
    }
}
