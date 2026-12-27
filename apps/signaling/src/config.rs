//! Settings and limits.

use std::time::Duration;

/// Settings of the server. [`Config::new`] has the usual limits.
#[derive(Debug, Clone)]
pub struct Config {
    /// The host name that clients connect to, with the port if that is not the default.
    /// Proofs of identity are made for it, and it is the same on every instance.
    pub host: String,
    /// How long a peer stays listed without advertising again.
    pub advert_ttl: Duration,
    /// How long a peer has to answer a challenge.
    pub challenge_timeout: Duration,
    /// How long a link lives, accepted or not.
    pub link_ttl: Duration,
    /// How many bytes each end can send over a link.
    pub max_link_bytes: usize,
    /// How many links a connection can have, in both directions together.
    pub max_links: usize,
    /// How many rooms a connection can advertise in.
    pub max_rooms: usize,
    /// How many addresses can be listed in a room.
    pub max_room_size: usize,
    /// How many messages a connection can send each second, on average. Not zero.
    pub message_rate: u32,
    /// How many messages a connection can send at once, after a silence.
    pub message_burst: u32,
    /// How often a client is asked for a sign of life. One that gives none until the next
    /// time is disconnected.
    pub heartbeat: Duration,
    /// How long a client can take to read a message.
    pub send_timeout: Duration,
}

impl Config {
    /// The usual limits, for a server at this host.
    #[must_use]
    pub fn new(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            advert_ttl: Duration::from_mins(1),
            challenge_timeout: Duration::from_secs(10),
            link_ttl: Duration::from_secs(20),
            max_link_bytes: 128 * 1024,
            max_links: 32,
            max_rooms: 8,
            max_room_size: 256,
            message_rate: 32,
            message_burst: 256,
            heartbeat: Duration::from_secs(30),
            send_timeout: Duration::from_secs(10),
        }
    }
}
