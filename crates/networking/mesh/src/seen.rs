//! Duplicate caches for hop `msg_id` values and relay payloads.

use std::collections::HashMap;

use protocol::SEEN_CACHE_MS;

use crate::id::PeerId;

/// Minimum interval between expiry sweeps.
const EXPIRE_INTERVAL_MS: u64 = 1_000;

/// Duplicate cache for inbound hop ids and relay payload hashes.
#[derive(Debug, Default)]
pub(crate) struct SeenCache {
    /// `(from, msg_id)` to expiry timestamp.
    hops: HashMap<(PeerId, u64), u64>,
    /// Relay payload hash to expiry timestamp.
    relays: HashMap<u128, u64>,
    /// Next time [`Self::expire`] should sweep.
    next_expire: u64,
}

impl SeenCache {
    /// Record a hop `msg_id`. Returns `true` if this pair was already seen.
    pub(crate) fn hop_seen(&mut self, from: PeerId, msg_id: u64, now: u64) -> bool {
        self.expire(now);
        let key = (from, msg_id);
        if let std::collections::hash_map::Entry::Vacant(entry) = self.hops.entry(key) {
            entry.insert(now + SEEN_CACHE_MS);
            false
        } else {
            true
        }
    }

    /// Record a relay hash. Returns `true` if this hash was already seen.
    pub(crate) fn relay_seen(&mut self, key: u128, now: u64) -> bool {
        self.expire(now);
        if let std::collections::hash_map::Entry::Vacant(entry) = self.relays.entry(key) {
            entry.insert(now + SEEN_CACHE_MS);
            false
        } else {
            true
        }
    }

    /// Forget hop ids from an earlier connection to the same peer.
    pub(crate) fn forget_peer(&mut self, peer: PeerId) {
        self.hops.retain(|(from, _), _| *from != peer);
    }

    /// Drop entries whose expiry is at or before `now`.
    fn expire(&mut self, now: u64) {
        if now < self.next_expire {
            return;
        }
        self.hops.retain(|_, expiry| *expiry > now);
        self.relays.retain(|_, expiry| *expiry > now);
        self.next_expire = now.saturating_add(EXPIRE_INTERVAL_MS);
    }
}
