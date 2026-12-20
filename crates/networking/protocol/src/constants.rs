//! Names and values from [docs/net/README.md](../../../../../docs/net/README.md).

/// Required `Envelope.version` and `Hello.protocol_version`.
pub const PROTOCOL_VERSION: u32 = 1;

/// Maximum mesh frame size, including the 4-byte length prefix.
pub const MAX_FRAME_BYTES: usize = 65_536;

/// Maximum peers in one signaling room.
pub const MAX_PEERS: usize = 8;

/// Length of a peer id and of a public key.
pub const PEER_ID_BYTES: usize = 32;

/// Length of an Ed25519 signature.
pub const SIGNATURE_BYTES: usize = 64;

/// Time to receive a valid remote `Hello` after `sg` opens.
pub const HELLO_TIMEOUT_MS: u64 = 10_000;

/// Time from local offer or answer start until `sg` is open and `Hello` completes.
pub const ICE_TIMEOUT_MS: u64 = 20_000;

/// Period for re-sending a self `PeerAnnounce` to each direct peer.
pub const GOSSIP_INTERVAL_MS: u64 = 15_000;

/// Initial TTL on `IceRelay`.
pub const ICE_RELAY_TTL: u32 = 3;

/// Initial TTL on `MsgRelay`.
pub const MSG_RELAY_TTL: u32 = 8;

/// Window for dropping duplicate ids.
pub const SEEN_CACHE_MS: u64 = 60_000;

/// Interval for retrying direct ICE while a peer is only relay-reachable.
pub const ICE_RETRY_MS: u64 = 30_000;

/// Period for re-advertising presence to the signaling server.
pub const SIGNALING_ADVERTISE_MS: u64 = 30_000;

/// Period for polling the signaling peer list. Shorter than `ICE_TIMEOUT_MS`
/// so a seated peer learns a newcomer before the answerer's ICE timer fires.
pub const SIGNALING_LIST_MS: u64 = 5_000;

/// Time after the last advertisement before the server drops a peer.
pub const SIGNALING_PEER_TTL_MS: u64 = 60_000;

/// The only mesh data channel label.
pub const DATA_CHANNEL_LABEL: &str = "sg";
