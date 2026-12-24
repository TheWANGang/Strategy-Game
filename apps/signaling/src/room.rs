//! Live room membership.
//!
//! The server stores only currently advertised peers. Handshake messages are
//! forwarded and not retained.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use protocol::MAX_PEERS;
use protocol::v1::PeerInfo;
use tokio::sync::mpsc::UnboundedSender;

/// 32-byte peer id.
pub(crate) type PeerKey = [u8; protocol::PEER_ID_BYTES];

/// Why the first advertisement was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdmitError {
    /// `peer_id` or `public_key` is not 32 bytes, or the two differ.
    BadKey,
    /// The room already has [`MAX_PEERS`] live members.
    RoomFull,
    /// `peer_id` is already live in the room on another socket.
    DuplicatePeer,
}

/// One live advertisement.
struct Member {
    /// Advertised public key. Equal to the peer id.
    public_key: PeerKey,
    /// Time of the last accepted `Advertise`.
    last_seen: Instant,
    /// Queue of encoded envelopes destined for this socket.
    outbound: UnboundedSender<Vec<u8>>,
    /// Connection that owns this advertisement.
    conn_id: u64,
}

/// Rooms keyed by `room_id`. Handshake state is not stored.
#[derive(Default)]
pub(crate) struct Rooms {
    /// Last allocated connection id.
    next_conn: u64,
    /// Live advertisements keyed by room id, then peer id.
    rooms: HashMap<String, HashMap<PeerKey, Member>>,
}

impl Rooms {
    /// Allocate an id for a newly accepted socket.
    pub(crate) fn alloc_conn(&mut self) -> u64 {
        self.next_conn = self.next_conn.saturating_add(1);
        self.next_conn
    }

    /// Insert or refresh a peer advertisement.
    ///
    /// Returns `Ok(true)` when the peer was newly admitted and `Ok(false)` when
    /// an existing advertisement on the same connection was refreshed.
    pub(crate) fn advertise(
        &mut self,
        conn_id: u64,
        room_id: &str,
        peer_id: PeerKey,
        public_key: PeerKey,
        outbound: UnboundedSender<Vec<u8>>,
        now: Instant,
    ) -> Result<bool, AdmitError> {
        if peer_id != public_key {
            return Err(AdmitError::BadKey);
        }
        let room = self.rooms.entry(room_id.to_owned()).or_default();
        if let Some(member) = room.get_mut(&peer_id) {
            if member.conn_id != conn_id {
                return Err(AdmitError::DuplicatePeer);
            }
            member.last_seen = now;
            return Ok(false);
        }
        if room.len() >= MAX_PEERS {
            return Err(AdmitError::RoomFull);
        }
        room.insert(
            peer_id,
            Member {
                public_key,
                last_seen: now,
                outbound,
                conn_id,
            },
        );
        Ok(true)
    }

    /// Live members of `room_id`, excluding `requester`.
    pub(crate) fn list(&self, room_id: &str, requester: PeerKey) -> Vec<PeerInfo> {
        self.rooms
            .get(room_id)
            .map(|room| {
                room.iter()
                    .filter(|(id, _)| **id != requester)
                    .map(|(id, member)| PeerInfo {
                        peer_id: id.to_vec(),
                        public_key: member.public_key.to_vec(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Queue `bytes` for `to` when both peers are live in `room_id`.
    ///
    /// Returns `false` when the destination is missing or its socket is gone.
    /// The envelope is not rewritten and SDP is not stored.
    pub(crate) fn forward(
        &self,
        room_id: &str,
        from: PeerKey,
        to: PeerKey,
        bytes: Vec<u8>,
    ) -> bool {
        let Some(room) = self.rooms.get(room_id) else {
            return false;
        };
        if !room.contains_key(&from) {
            return false;
        }
        let Some(member) = room.get(&to) else {
            return false;
        };
        member.outbound.send(bytes).is_ok()
    }

    /// Drop every advertisement owned by `conn_id` and remove empty rooms.
    pub(crate) fn remove_conn(&mut self, conn_id: u64) -> usize {
        let mut removed = 0;
        self.rooms.retain(|_, room| {
            room.retain(|_, member| {
                let keep = member.conn_id != conn_id;
                if !keep {
                    removed += 1;
                }
                keep
            });
            !room.is_empty()
        });
        removed
    }

    /// Drop advertisements whose last `Advertise` is at least `ttl` old.
    pub(crate) fn expire(&mut self, ttl: Duration) -> usize {
        let now = Instant::now();
        let mut expired = 0;
        self.rooms.retain(|_, room| {
            room.retain(|_, member| {
                let keep = now.duration_since(member.last_seen) < ttl;
                if !keep {
                    expired += 1;
                }
                keep
            });
            !room.is_empty()
        });
        expired
    }

    /// Room and peer currently bound to `conn_id`, if the advertisement is live.
    pub(crate) fn room_of(&self, conn_id: u64) -> Option<(String, PeerKey)> {
        for (room_id, room) in &self.rooms {
            for (peer_id, member) in room {
                if member.conn_id == conn_id {
                    return Some((room_id.clone(), *peer_id));
                }
            }
        }
        None
    }
}
