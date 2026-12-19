//! Duplicate caches for hop `msg_id` values and relay payloads.

use std::collections::HashMap;

use protocol::SEEN_CACHE_MS;

use crate::id::PeerId;

const EXPIRE_INTERVAL_MS: u64 = 1_000;

#[derive(Debug, Default)]
pub(crate) struct SeenCache {
    hops: HashMap<(PeerId, u64), u64>,
    relays: HashMap<u128, u64>,
    next_expire: u64,
}

impl SeenCache {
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

    pub(crate) fn relay_seen(&mut self, key: u128, now: u64) -> bool {
        self.expire(now);
        if let std::collections::hash_map::Entry::Vacant(entry) = self.relays.entry(key) {
            entry.insert(now + SEEN_CACHE_MS);
            false
        } else {
            true
        }
    }

    fn expire(&mut self, now: u64) {
        if now < self.next_expire {
            return;
        }
        self.hops.retain(|_, expiry| *expiry > now);
        self.relays.retain(|_, expiry| *expiry > now);
        self.next_expire = now.saturating_add(EXPIRE_INTERVAL_MS);
    }
}
