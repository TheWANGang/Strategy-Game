//! What this peer knows of the mesh.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use signaling::PeerAddress;

use crate::MAX_PEERS;
use crate::record::Record;

/// How long a peer is remembered that is neither listed nor reachable.
const FORGET_AFTER: Duration = Duration::from_mins(1);

struct Entry {
    /// Whether the signaling server listed it last time.
    listed: bool,
    /// What it last said.
    record: Option<Arc<Record>>,
    /// When it was last listed or reachable.
    seen: Duration,
}

/// Everything heard about other peers, and this peer's own record.
pub(crate) struct Table {
    me: PeerAddress,
    entries: BTreeMap<PeerAddress, Entry>,
}

impl Table {
    pub fn new(me: PeerAddress) -> Self {
        Self {
            me,
            entries: BTreeMap::new(),
        }
    }

    pub fn contains(&self, peer: PeerAddress) -> bool {
        self.entries.contains_key(&peer)
    }

    pub fn is_listed(&self, peer: PeerAddress) -> bool {
        self.entries.get(&peer).is_some_and(|entry| entry.listed)
    }

    /// The peers the signaling server knows, which can therefore be dialed.
    pub fn listed(&self) -> impl Iterator<Item = PeerAddress> {
        let listed = self.entries.iter().filter(|(_, entry)| entry.listed);
        listed.map(|(peer, _)| *peer)
    }

    pub fn record(&self, peer: PeerAddress) -> Option<&Arc<Record>> {
        self.entries.get(&peer)?.record.as_ref()
    }

    pub fn records(&self) -> impl Iterator<Item = &Arc<Record>> {
        self.entries
            .values()
            .filter_map(|entry| entry.record.as_ref())
    }

    /// The version of the last record, or 0.
    pub fn version(&self, peer: PeerAddress) -> u64 {
        self.record(peer).map_or(0, |record| record.version)
    }

    /// Replace the list of the signaling server.
    pub fn set_listed(&mut self, peers: &[PeerAddress], view: &PeerTable, now: Duration) {
        for entry in self.entries.values_mut() {
            entry.listed = false;
        }
        let me = self.me;
        for peer in peers.iter().filter(|peer| **peer != me) {
            if let Some(entry) = self.add(*peer, view, now) {
                entry.listed = true;
                entry.seen = now;
            }
        }
    }

    /// Take a record, if it is newer. Returns whether it was taken.
    pub fn update(&mut self, record: Arc<Record>, view: &PeerTable, now: Duration) -> bool {
        if record.version <= self.version(record.author) {
            return false;
        }
        let Some(entry) = self.add(record.author, view, now) else {
            return false;
        };
        entry.record = Some(record);
        true
    }

    /// The entry of a peer. If the table is full, a new one takes the place of a peer that
    /// is neither listed nor reachable. `None` if there is none.
    fn add(&mut self, peer: PeerAddress, view: &PeerTable, now: Duration) -> Option<&mut Entry> {
        if self.entries.len() >= MAX_PEERS && !self.contains(peer) {
            let useless = self.entries.iter().find(|(peer, entry)| {
                !entry.listed && **peer != self.me && view.hops(**peer).is_none()
            });
            let useless = *useless?.0;
            self.entries.remove(&useless);
        }
        Some(self.entries.entry(peer).or_insert(Entry {
            listed: false,
            record: None,
            seen: now,
        }))
    }

    /// Drop peers that have been gone for a while. Returns whether there were any.
    pub fn forget(&mut self, view: &PeerTable, now: Duration) -> bool {
        let before = self.entries.len();
        let me = self.me;
        self.entries.retain(|peer, entry| {
            if *peer == me || entry.listed || view.hops(*peer).is_some() {
                entry.seen = now;
            }
            now.saturating_sub(entry.seen) < FORGET_AFTER
        });
        self.entries.len() != before
    }

    /// Work out who is connected to whom.
    pub fn view(&self, connected: impl Iterator<Item = PeerAddress>, paths: usize) -> PeerTable {
        let mut links: BTreeMap<PeerAddress, BTreeSet<PeerAddress>> = self
            .entries
            .keys()
            .map(|peer| (*peer, BTreeSet::new()))
            .collect();
        // Both ends have to say so. This peer knows its own connections better.
        for record in self.records().filter(|record| record.author != self.me) {
            for peer in record.peers.iter().filter(|peer| **peer != self.me) {
                if self
                    .record(*peer)
                    .is_some_and(|other| other.lists(record.author))
                {
                    links.entry(record.author).or_default().insert(*peer);
                }
            }
        }
        links.entry(self.me).or_default();
        for peer in connected {
            links.entry(self.me).or_default().insert(peer);
            links.entry(peer).or_default().insert(self.me);
        }
        PeerTable::new(self.me, links, paths)
    }
}

/// A way to another peer: every peer after this one, up to and including the other.
pub type Path = Vec<PeerAddress>;

/// What this peer knows of the mesh at one moment: who is there, and who is directly
/// connected to whom.
///
/// Connections between others are counted if both ends say that they have them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerTable {
    me: PeerAddress,
    links: BTreeMap<PeerAddress, BTreeSet<PeerAddress>>,
    hops: BTreeMap<PeerAddress, usize>,
    paths: usize,
}

impl PeerTable {
    fn new(
        me: PeerAddress,
        links: BTreeMap<PeerAddress, BTreeSet<PeerAddress>>,
        paths: usize,
    ) -> Self {
        let mut table = Self {
            me,
            links,
            hops: BTreeMap::new(),
            paths,
        };
        table.hops = table.distances(&[me], None);
        table
    }

    /// This peer.
    #[must_use]
    pub fn me(&self) -> PeerAddress {
        self.me
    }

    /// Every other peer that is known, whether or not it can be reached.
    pub fn peers(&self) -> impl Iterator<Item = PeerAddress> {
        self.links.keys().copied().filter(|peer| *peer != self.me)
    }

    /// The peers that a peer is directly connected to. It can be this one.
    pub fn connections(&self, peer: PeerAddress) -> impl Iterator<Item = PeerAddress> {
        self.links.get(&peer).into_iter().flatten().copied()
    }

    /// Whether this peer is directly connected to that one.
    #[must_use]
    pub fn is_connected(&self, peer: PeerAddress) -> bool {
        self.hops(peer) == Some(1)
    }

    /// How many connections the shortest path to a peer has, or `None` if there is no
    /// path.
    #[must_use]
    pub fn hops(&self, peer: PeerAddress) -> Option<usize> {
        self.hops.get(&peer).copied()
    }

    /// The shortest paths to a peer, best first, and none with a peer in it twice. There
    /// are at most as many as [`Config::paths`](crate::Config::paths) says.
    #[must_use]
    pub fn paths(&self, to: PeerAddress) -> Vec<Path> {
        // Yen's algorithm. Paths start with this peer until they are returned.
        let mut found: Vec<Path> = Vec::new();
        let mut candidates: BTreeSet<(usize, Path)> = BTreeSet::new();
        if to != self.me && self.paths > 0 {
            candidates.extend(self.shortest(&[], self.me, to, &BTreeSet::new()));
        }
        while let Some((_, path)) = candidates.pop_first() {
            for turn in 0..path.len() - 1 {
                let (before, spur) = (&path[..turn], path[turn]);
                // Leave the known paths that start alike by another connection.
                let taken = found
                    .iter()
                    .chain([&path])
                    .filter(|other| other.starts_with(&path[..=turn]))
                    .map(|other| other[turn + 1])
                    .collect();
                candidates.extend(self.shortest(before, spur, to, &taken));
            }
            found.push(path);
            if found.len() == self.paths {
                break;
            }
        }
        for path in &mut found {
            path.remove(0);
        }
        found
    }

    /// The shortest path that starts with `before` and `from`, and does not go from there
    /// to a peer in `taken`. Among equals, the one with the smallest addresses. Returned
    /// with its length.
    fn shortest(
        &self,
        before: &[PeerAddress],
        from: PeerAddress,
        to: PeerAddress,
        taken: &BTreeSet<PeerAddress>,
    ) -> Option<(usize, Path)> {
        let mut previous = BTreeMap::from([(from, from)]);
        let mut queue = VecDeque::from([from]);
        while let Some(peer) = queue.pop_front() {
            for next in self.connections(peer) {
                let allowed = !before.contains(&next) && (peer != from || !taken.contains(&next));
                if !allowed || previous.contains_key(&next) {
                    continue;
                }
                previous.insert(next, peer);
                if next == to {
                    let mut path = vec![to];
                    let mut at = to;
                    while at != from {
                        at = previous[&at];
                        path.push(at);
                    }
                    path.extend(before.iter().rev());
                    path.reverse();
                    return Some((path.len(), path));
                }
                queue.push_back(next);
            }
        }
        None
    }

    /// How far every peer is from the nearest of `from`, without going through `without`.
    pub(crate) fn distances(
        &self,
        from: &[PeerAddress],
        without: Option<PeerAddress>,
    ) -> BTreeMap<PeerAddress, usize> {
        let mut distances: BTreeMap<_, _> = from.iter().map(|peer| (*peer, 0)).collect();
        let mut queue: VecDeque<_> = from.iter().copied().collect();
        while let Some(peer) = queue.pop_front() {
            let next_distance = distances[&peer] + 1;
            for next in self.connections(peer) {
                if Some(next) != without && !distances.contains_key(&next) {
                    distances.insert(next, next_distance);
                    queue.push_back(next);
                }
            }
        }
        distances
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{address, key, room, test};

    const NOW: Duration = Duration::ZERO;

    /// The table of peer 1, which is connected to `connected` and has heard `records`.
    struct Fixture {
        table: Table,
        connected: Vec<PeerAddress>,
    }

    fn sorted(peers: &[u8]) -> Vec<PeerAddress> {
        let mut peers: Vec<_> = peers.iter().copied().map(address).collect();
        peers.sort_unstable();
        peers
    }

    fn record(author: u8, version: u64, peers: &[u8]) -> Arc<Record> {
        let (key, author) = (key(author), address(author));
        Arc::new(Record::sign(&key, &room(), author, version, sorted(peers)))
    }

    impl Fixture {
        fn new(connected: &[u8], records: &[(u8, &[u8])]) -> Self {
            let mut fixture = Self {
                table: Table::new(address(1)),
                connected: sorted(connected),
            };
            for (author, peers) in records {
                assert!(fixture.update(record(*author, 1, peers)));
            }
            fixture
        }

        fn update(&mut self, record: Arc<Record>) -> bool {
            let view = self.view();
            self.table.update(record, &view, NOW)
        }

        fn view(&self) -> PeerTable {
            self.table.view(self.connected.iter().copied(), 3)
        }
    }

    fn paths(view: &PeerTable, to: u8) -> Vec<Path> {
        view.paths(address(to))
    }

    #[test]
    fn a_connection_counts_if_both_ends_list_it() {
        let mut fixture = Fixture::new(&[2], &[(2, &[1, 3])]);
        assert_eq!(fixture.view().hops(address(3)), None);
        assert!(fixture.update(record(3, 1, &[2])));
        assert_eq!(fixture.view().hops(address(3)), Some(2));
        // Only one end notices that it is gone, as if the other had crashed.
        assert!(fixture.update(record(2, 2, &[1])));
        assert_eq!(fixture.view().hops(address(3)), None);
    }

    #[test]
    fn nobody_else_can_give_this_peer_a_connection() {
        let fixture = Fixture::new(&[2], &[(2, &[1]), (3, &[1, 2])]);
        let view = fixture.view();
        assert_eq!(
            view.connections(address(1)).collect::<Vec<_>>(),
            sorted(&[2])
        );
        assert_eq!(view.hops(address(3)), None);
    }

    #[test]
    fn an_old_record_changes_nothing() {
        let mut fixture = Fixture::new(&[2], &[]);
        assert!(fixture.update(record(2, 5, &[1])));
        assert!(!fixture.update(record(2, 5, &[1, 3])));
        assert!(!fixture.update(record(2, 4, &[1, 3])));
        assert_eq!(fixture.table.version(address(2)), 5);
    }

    #[test]
    fn paths_are_the_shortest_ones_without_loops() {
        // 1 - 2 - 5 and 1 - 3 - 5, and 1 - 3 - 4 - 5.
        let fixture = Fixture::new(
            &[2, 3],
            &[(2, &[1, 5]), (3, &[1, 4, 5]), (4, &[3, 5]), (5, &[2, 3, 4])],
        );
        let view = fixture.view();
        let mut short = [vec![address(2), address(5)], vec![address(3), address(5)]];
        short.sort();
        let [first, second] = short;
        let long = vec![address(3), address(4), address(5)];
        assert_eq!(paths(&view, 5), [first, second, long]);

        assert_eq!(paths(&view, 2)[0], [address(2)]);
        assert_eq!(paths(&view, 1), [] as [Path; 0]);
        assert_eq!(paths(&view, 9), [] as [Path; 0]);
    }

    #[test]
    fn there_are_no_more_paths_than_asked_for() {
        // Everybody is connected to everybody, so there are very many.
        let everybody = [1, 2, 3, 4, 5, 6, 7];
        let others = |me: u8| everybody.into_iter().filter(move |peer| *peer != me);
        let lists: Vec<(u8, Vec<u8>)> = others(1).map(|me| (me, others(me).collect())).collect();
        let records: Vec<(u8, &[u8])> = lists.iter().map(|(me, list)| (*me, &**list)).collect();
        let found = paths(
            &Fixture::new(&others(1).collect::<Vec<_>>(), &records).view(),
            7,
        );
        assert_eq!(found.iter().map(Vec::len).collect::<Vec<_>>(), [1, 2, 2]);
    }

    #[test]
    fn peers_that_are_gone_are_forgotten_after_a_while() {
        // 3 and 4 say they are connected to each other, but nobody can reach them.
        let mut fixture = Fixture::new(&[2], &[(2, &[1]), (3, &[4]), (4, &[3])]);
        let view = fixture.view();
        fixture.table.set_listed(&sorted(&[1, 5]), &view, NOW);
        assert!(!fixture.table.forget(&view, FORGET_AFTER / 2));
        assert!(fixture.table.forget(&view, FORGET_AFTER));
        assert_eq!(fixture.view().peers().collect::<Vec<_>>(), sorted(&[2, 5]));
    }

    #[test]
    fn a_full_table_makes_room_only_from_peers_that_are_gone() {
        let mut fixture = Fixture::new(&[], &[]);
        let view = fixture.view();
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(all.len(), MAX_PEERS);
        let list: Vec<_> = all.iter().map(|seed| other_session(*seed)).collect();
        fixture.table.set_listed(&list, &view, NOW);
        assert!(!fixture.update(record(2, 1, &[])));
        fixture.table.set_listed(&list[1..], &view, NOW);
        assert!(fixture.update(record(2, 1, &[])));
    }

    fn other_session(seed: u8) -> PeerAddress {
        PeerAddress {
            session: signaling::SessionId::from_millis(2),
            ..address(seed)
        }
    }
}
