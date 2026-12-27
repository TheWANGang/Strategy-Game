//! What a peer says about its own connections.

use crypto::peer_key::{PeerKey, StatementSignature};
use signaling::{PeerAddress, Room};

use crate::MAX_PEERS;

/// Which kind of statement a record is, for its signature.
const CONTEXT: &str = "mesh/v1/record";

/// A record as it arrived. Anybody can have written it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnverifiedRecord {
    pub author: PeerAddress,
    pub version: u64,
    pub peers: Vec<PeerAddress>,
    pub signature: StatementSignature,
}

/// The direct connections of one peer, signed by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record(UnverifiedRecord);

impl Record {
    /// Make a record of this peer. `peers` are in ascending order.
    pub fn sign(
        key: &PeerKey,
        room: &Room,
        author: PeerAddress,
        version: u64,
        peers: Vec<PeerAddress>,
    ) -> Self {
        let signature = key.sign_statement(CONTEXT, &statement(room, author, version, &peers));
        Self(UnverifiedRecord {
            author,
            version,
            peers,
            signature,
        })
    }

    /// Check that the author wrote this, for this room.
    pub fn verify(record: UnverifiedRecord, room: &Room) -> Option<Self> {
        let sorted = record.peers.is_sorted_by(|a, b| a < b);
        if !sorted || record.peers.len() > MAX_PEERS || record.lists(record.author) {
            return None;
        }
        let statement = statement(room, record.author, record.version, &record.peers);
        record
            .author
            .peer
            .verify_statement(CONTEXT, &statement, &record.signature)
            .ok()?;
        Some(Self(record))
    }
}

impl UnverifiedRecord {
    /// Whether the author says it is connected to this peer.
    pub fn lists(&self, peer: PeerAddress) -> bool {
        self.peers.binary_search(&peer).is_ok()
    }
}

impl std::ops::Deref for Record {
    type Target = UnverifiedRecord;

    fn deref(&self) -> &UnverifiedRecord {
        &self.0
    }
}

/// The bytes that are signed. Only the last part has no fixed or given length.
fn statement(room: &Room, author: PeerAddress, version: u64, peers: &[PeerAddress]) -> Vec<u8> {
    let room = room.as_str().as_bytes();
    let mut statement = (room.len() as u64).to_be_bytes().to_vec();
    statement.extend(room);
    statement.extend(address(author));
    statement.extend(version.to_be_bytes());
    statement.extend(peers.iter().copied().flat_map(address));
    statement
}

fn address(address: PeerAddress) -> impl Iterator<Item = u8> {
    let session = address.session.as_millis().to_be_bytes();
    address.peer.to_bytes().into_iter().chain(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{address, key, room, test};

    fn record() -> Record {
        let mut peers = vec![address(2), address(3)];
        peers.sort_unstable();
        Record::sign(&key(1), &room(), address(1), 7, peers)
    }

    #[test]
    fn a_signed_record_is_accepted() {
        let record = record();
        let unverified = UnverifiedRecord::clone(&record);
        assert_eq!(Record::verify(unverified, &room()), Some(record));
    }

    #[test]
    fn a_record_that_was_changed_is_not() {
        let changes: [fn(&mut UnverifiedRecord); 6] = [
            |record| record.version += 1,
            |record| record.author = address(4),
            |record| record.author.session = signaling::SessionId::from_millis(9),
            |record| record.peers.truncate(1),
            |record| record.peers.reverse(),
            |record| record.peers.push(record.peers[1]),
        ];
        for change in changes {
            let mut unverified = UnverifiedRecord::clone(&record());
            change(&mut unverified);
            assert_eq!(Record::verify(unverified, &room()), None);
        }
    }

    #[test]
    fn a_record_belongs_to_its_room() {
        let other = Room::new("other").unwrap();
        assert_eq!(
            Record::verify(UnverifiedRecord::clone(&record()), &other),
            None
        );
    }
}
