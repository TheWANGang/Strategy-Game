//! Settings for a connection.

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
}
