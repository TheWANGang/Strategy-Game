//! Settings for a connection.

use super::{Error, Result};

/// Settings for one connection to a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketConfig {
    /// `ws:` or `wss:` URL of the server.
    pub url: String,
}

impl SocketConfig {
    /// Connect to this URL.
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }

    /// Refuse what only some backends would accept. They check the rest of the URL.
    pub(crate) fn check(&self) -> Result<()> {
        if self.url.starts_with("ws://") || self.url.starts_with("wss://") {
            return Ok(());
        }
        Err(Error::InvalidConfig(
            "the URL must start with ws:// or wss://".into(),
        ))
    }
}
