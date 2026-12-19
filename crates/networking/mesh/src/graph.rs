//! Local Hello-complete link graph and shortest-path routing.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::id::PeerId;

/// Undirected adjacency map built from local Direct links and gossip.
#[derive(Debug, Default, Clone)]
pub(crate) struct Graph {
    /// Neighbors of each peer. Edges are stored in both directions.
    edges: BTreeMap<PeerId, BTreeSet<PeerId>>,
}

impl Graph {
    /// Replace `subject`'s neighbor set and keep the reverse edges consistent.
    pub(crate) fn set_neighbors(
        &mut self,
        subject: PeerId,
        neighbors: impl IntoIterator<Item = PeerId>,
    ) {
        if let Some(previous) = self.edges.remove(&subject) {
            for neighbor in previous {
                if let Some(set) = self.edges.get_mut(&neighbor) {
                    set.remove(&subject);
                }
            }
        }
        let neighbors: BTreeSet<PeerId> =
            neighbors.into_iter().filter(|id| *id != subject).collect();
        for neighbor in &neighbors {
            self.edges.entry(*neighbor).or_default().insert(subject);
        }
        self.edges.insert(subject, neighbors);
    }

    /// Drop the undirected edge between `a` and `b`.
    pub(crate) fn remove_edge(&mut self, a: PeerId, b: PeerId) {
        if let Some(set) = self.edges.get_mut(&a) {
            set.remove(&b);
        }
        if let Some(set) = self.edges.get_mut(&b) {
            set.remove(&a);
        }
    }

    /// Neighbors of `peer`, or an empty iterator if the peer is unknown.
    fn neighbors(&self, peer: PeerId) -> impl Iterator<Item = PeerId> + '_ {
        self.edges.get(&peer).into_iter().flatten().copied()
    }

    /// First hop on a shortest path from `from` to `to`.
    ///
    /// Equal-length paths prefer the lexicographically smaller next hop.
    pub(crate) fn next_hop(&self, from: PeerId, to: PeerId) -> Option<PeerId> {
        if from == to {
            return None;
        }
        let mut parent: BTreeMap<PeerId, PeerId> = BTreeMap::new();
        let mut queue = VecDeque::new();
        queue.push_back(from);
        parent.insert(from, from);

        while let Some(node) = queue.pop_front() {
            for neighbor in self.neighbors(node) {
                if parent.contains_key(&neighbor) {
                    continue;
                }
                parent.insert(neighbor, node);
                if neighbor == to {
                    let mut hop = to;
                    while parent[&hop] != from {
                        hop = parent[&hop];
                    }
                    return Some(hop);
                }
                queue.push_back(neighbor);
            }
        }
        None
    }

    /// Whether an undirected path exists from `from` to `to`.
    pub(crate) fn has_path(&self, from: PeerId, to: PeerId) -> bool {
        if from == to {
            return false;
        }
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        queue.push_back(from);
        seen.insert(from);
        while let Some(node) = queue.pop_front() {
            for neighbor in self.neighbors(node) {
                if !seen.insert(neighbor) {
                    continue;
                }
                if neighbor == to {
                    return true;
                }
                queue.push_back(neighbor);
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(byte: u8) -> PeerId {
        PeerId::from([byte; 32])
    }

    #[test]
    fn prefers_smaller_next_hop_on_equal_paths() {
        let mut graph = Graph::default();
        let me = id(1);
        let a = id(2);
        let b = id(3);
        let dest = id(4);
        graph.set_neighbors(me, [a, b]);
        graph.set_neighbors(a, [me, dest]);
        graph.set_neighbors(b, [me, dest]);
        graph.set_neighbors(dest, [a, b]);
        assert_eq!(graph.next_hop(me, dest), Some(a));
    }
}
