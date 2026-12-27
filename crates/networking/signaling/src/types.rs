//! Settings, names and addresses.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crypto::peer_key::{PeerId, PeerKey};
use peer::{PeerAddress, SessionId};
use signaling_protocol::{MAX_ROOM_BYTES, v1};

use crate::{Error, Result};

/// How long the server has to answer, unless [`ClientConfig::reply_timeout`] says
/// otherwise.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// Settings for a connection to the signaling server.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// `wss:` URL of the server. Over `ws:`, which is for testing, the proof of this
    /// peer's identity is worth nothing.
    pub url: String,
    /// This peer's key.
    pub key: Arc<PeerKey>,
    /// This run of the program. Use the same one for every connection it makes.
    pub session: SessionId,
    /// How long the server has to answer.
    pub reply_timeout: Duration,
}

impl ClientConfig {
    /// Connect to this URL as this peer.
    #[must_use]
    pub fn new(url: impl Into<String>, key: Arc<PeerKey>, session: SessionId) -> Self {
        Self {
            url: url.into(),
            key,
            session,
            reply_timeout: REPLY_TIMEOUT,
        }
    }

    /// The server's host as the proof has it: in lower case, with the port if that is not
    /// the default.
    pub(crate) fn host(&self) -> Result<String> {
        let url = self.url.to_ascii_lowercase();
        let (rest, default_port) = if let Some(rest) = url.strip_prefix("wss://") {
            (rest, ":443")
        } else if let Some(rest) = url.strip_prefix("ws://") {
            (rest, ":80")
        } else {
            return Err(Error::InvalidConfig(
                "the URL must start with ws:// or wss://".into(),
            ));
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host = authority.rsplit('@').next().unwrap_or_default();
        let host = host.strip_suffix(default_port).unwrap_or(host);
        if host.is_empty() {
            return Err(Error::InvalidConfig("the URL has no host".into()));
        }
        Ok(host.into())
    }
}

/// The name of a room. Whoever knows it can see who is there, and dial them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Room(Arc<str>);

impl Room {
    /// Use this name.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidRoom`] if it is empty or longer than [`MAX_ROOM_BYTES`].
    pub fn new(name: impl Into<Arc<str>>) -> Result<Self> {
        let name = name.into();
        if name.is_empty() || name.len() > MAX_ROOM_BYTES {
            return Err(Error::InvalidRoom);
        }
        Ok(Self(name))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Room {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An address, as the protocol has it.
pub(crate) fn to_wire(address: PeerAddress) -> v1::PeerAddress {
    v1::PeerAddress {
        peer_id: address.peer.to_bytes().to_vec().into(),
        session_id: address.session.as_millis(),
    }
}

/// Read an address from the server.
pub(crate) fn from_wire(address: &v1::PeerAddress) -> Result<PeerAddress> {
    let peer = <[u8; PeerId::BYTES]>::try_from(&address.peer_id[..])
        .ok()
        .and_then(|bytes| PeerId::from_bytes(bytes).ok())
        .ok_or_else(|| Error::Protocol("invalid peer id".into()))?;
    Ok(PeerAddress {
        peer,
        session: SessionId::from_millis(address.session_id),
    })
}

/// Why a link closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseReason {
    /// What closed it.
    pub cause: CloseCause,
    /// What the other peer said about it. Anything can be in here.
    pub message: Option<String>,
}

impl From<CloseCause> for CloseReason {
    fn from(cause: CloseCause) -> Self {
        Self {
            cause,
            message: None,
        }
    }
}

/// What closed a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CloseCause {
    /// This side closed it.
    Local,
    /// The other peer closed or rejected it.
    Peer,
    /// Its time is up.
    Expired,
    /// It carried too much, or the dialed peer has too many links.
    Limit,
    /// The other peer lost its connection to the server.
    PeerGone,
    /// The connection to the server closed.
    Disconnected,
    /// The server gave no cause that this version knows.
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(url: &str) -> Result<String> {
        let key = Arc::new(PeerKey::from_bytes(&[1; 32]));
        ClientConfig::new(url, key, SessionId::from_millis(0)).host()
    }

    #[test]
    fn the_host_is_what_a_server_would_call_itself() {
        for (url, expected) in [
            ("wss://Play.Example.org", "play.example.org"),
            ("wss://example.org:443/signaling?x=a@b", "example.org"),
            ("ws://example.org:80#x", "example.org"),
            ("wss://example.org:80", "example.org:80"),
            ("ws://user:pass@localhost:9000/", "localhost:9000"),
            ("ws://[::1]:9000", "[::1]:9000"),
        ] {
            assert_eq!(host(url).as_deref(), Ok(expected), "{url}");
        }
        for url in ["https://example.org", "wss://", "wss:///path"] {
            assert!(matches!(host(url), Err(Error::InvalidConfig(_))), "{url}");
        }
    }
}
