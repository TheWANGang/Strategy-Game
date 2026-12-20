//! STUN-only session configuration.

use crate::error::{Error, Result};

/// One STUN server used for ICE host and server-reflexive candidates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IceServer {
    /// STUN URLs, in the order they were given.
    urls: Vec<String>,
}

impl IceServer {
    /// Build a STUN server from one or more `stun:` or `stuns:` URLs.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidConfig`] if `urls` is empty or any URL is not a
    /// STUN URL.
    pub fn stun(urls: impl IntoIterator<Item = impl Into<String>>) -> Result<Self> {
        let urls: Vec<String> = urls.into_iter().map(Into::into).collect();
        if urls.is_empty() {
            return Err(Error::InvalidConfig(
                "STUN server must have at least one URL".into(),
            ));
        }
        for url in &urls {
            validate_stun_url(url)?;
        }
        Ok(Self { urls })
    }

    /// STUN URLs for this server, in the order they were given.
    #[must_use]
    pub fn urls(&self) -> &[String] {
        &self.urls
    }
}

/// Configuration applied to every [`crate::PeerSession`].
///
/// ICE uses host and server-reflexive candidates only. TURN is not supported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtcConfig {
    /// STUN servers used for ICE gathering.
    ice_servers: Vec<IceServer>,
}

impl RtcConfig {
    /// Build a configuration from one or more STUN servers.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidConfig`] if `ice_servers` is empty.
    pub fn new(ice_servers: impl IntoIterator<Item = IceServer>) -> Result<Self> {
        let ice_servers: Vec<IceServer> = ice_servers.into_iter().collect();
        if ice_servers.is_empty() {
            return Err(Error::InvalidConfig(
                "RtcConfig requires at least one STUN server".into(),
            ));
        }
        Ok(Self { ice_servers })
    }

    /// STUN servers used for ICE gathering.
    #[must_use]
    pub fn ice_servers(&self) -> &[IceServer] {
        &self.ice_servers
    }
}

/// Reject TURN URLs and STUN URLs that lack a host.
fn validate_stun_url(url: &str) -> Result<()> {
    let lower = url.to_ascii_lowercase();
    let host = if let Some(rest) = lower.strip_prefix("stuns:") {
        rest
    } else if let Some(rest) = lower.strip_prefix("stun:") {
        rest
    } else if lower.starts_with("turns:") || lower.starts_with("turn:") {
        return Err(Error::InvalidConfig(format!(
            "TURN URL `{url}` is not allowed"
        )));
    } else {
        return Err(Error::InvalidConfig(format!(
            "ICE server URL `{url}` must start with stun: or stuns:"
        )));
    };

    if host.is_empty() {
        return Err(Error::InvalidConfig(format!(
            "STUN URL `{url}` is missing a host"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_stun_urls() {
        let stun = IceServer::stun(["stun:stun.example:3478", "stuns:stun.example:5349"])
            .expect("stun urls");
        let config = RtcConfig::new([stun]).expect("config");
        assert_eq!(config.ice_servers().len(), 1);
        assert_eq!(config.ice_servers()[0].urls().len(), 2);
    }

    #[test]
    fn rejects_turn_urls() {
        let err = IceServer::stun(["turn:turn.example:3478"]).expect_err("turn");
        assert!(matches!(err, Error::InvalidConfig(_)));
    }

    #[test]
    fn rejects_empty_config() {
        let err = RtcConfig::new([]).expect_err("empty");
        assert!(matches!(err, Error::InvalidConfig(_)));
    }

    #[test]
    fn rejects_stun_url_without_host() {
        let err = IceServer::stun(["stuns:"]).expect_err("missing host");
        assert!(matches!(err, Error::InvalidConfig(_)));
    }
}
