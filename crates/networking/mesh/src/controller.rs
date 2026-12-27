//! Decides whom to connect to, when to try again, and when to give up.
//!
//! This does no IO and has no clock. It is told what happens and what time it is, and
//! answers with [`Action`]s, which the driver passes on. After every call, the driver
//! takes the actions, and sends what [`Controller::next_message`] returns.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use crypto::peer_key::PeerKey;
use peer::PeerAddress;

use crate::random::Random;
use crate::record::Record;
use crate::table::{PeerTable, Table};
use crate::{MAX_PEERS, Topology};

/// How long an attempt can take. Whoever introduces the two peers may stop a
/// little later.
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(15);

/// How many peers are dialed at once.
const MAX_DIALS: usize = 4;

/// The wait after a first failure. It doubles with each further one.
const FIRST_RETRY: Duration = Duration::from_secs(1);

/// The longest wait between two attempts, before it is spread out.
const LAST_RETRY: Duration = Duration::from_mins(1);

/// A connection that lasted this long shows that the peer can be reached.
const LASTING: Duration = Duration::from_secs(10);

/// How long to wait for a peer that called, instead of dialing it too.
const HOLD: Duration = Duration::from_secs(3);

/// After this many failures, the leader is reached through another peer.
const LEADER_FAILURES: u32 = 3;

/// How long new connections are collected before others are told.
const PUBLISH_DELAY: Duration = Duration::from_millis(100);

/// How long a new connection has to bring news of others.
const TABLE_WAIT: Duration = Duration::from_secs(1);

/// How long to wait between closing two connections that are too many, so that others hear
/// of the first.
const SHED_INTERVAL: Duration = Duration::from_secs(1);

/// How long a peer that had to make room is not dialed.
const SHED_PAUSE: Duration = Duration::from_secs(10);

/// How often to ask who is there, while connections are missing and
/// otherwise.
const LIST_INTERVAL: (Duration, Duration) = (Duration::from_secs(10), Duration::from_mins(1));

/// How often [`Controller::tick`] should be called at least.
const TICK: Duration = Duration::from_millis(250);

/// One attempt to connect, and the connection if it succeeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttemptId(u64);

/// What the driver has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Call this peer.
    Dial { attempt: AttemptId, to: PeerAddress },
    /// Close the attempt or connection. It is not reported back.
    Close { attempt: AttemptId },
    /// The attempt is now the connection to this peer.
    Up {
        attempt: AttemptId,
        peer: PeerAddress,
    },
    /// There is no connection to this peer any more.
    Down { peer: PeerAddress },
    /// Find out who can be dialed.
    RequestPeers,
    /// The view changed.
    TableChanged,
}

/// What to send on a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Message {
    Record(Arc<Record>),
    /// The authors and versions of the records this peer has.
    TableRequest(Vec<(PeerAddress, u64)>),
}

/// Why a call is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// This peer has as many connections as it wants.
    Full,
    /// The caller has the address of this peer itself.
    Myself,
    /// The mesh is closed.
    Closed,
}

struct Attempt {
    peer: PeerAddress,
    /// Whether this peer dialed.
    outgoing: bool,
    started: Duration,
    /// Whether the other peer has proven who it is.
    proven: bool,
}

struct Connection {
    attempt: AttemptId,
    since: Duration,
    /// Authors of the records to send.
    owed: BTreeSet<PeerAddress>,
    /// Whether to ask for the other peer's table.
    request: bool,
}

/// What dialing a peer has taught.
#[derive(Default)]
struct Contact {
    failures: u32,
    /// Do not dial before this.
    retry_at: Duration,
    /// Set when the peer calls, until there is a connection.
    held_until: Option<Duration>,
}

pub(crate) struct Controller {
    key: Arc<PeerKey>,
    /// The name of the mesh, which records are signed for.
    name: Arc<str>,
    me: PeerAddress,
    topology: Topology,
    /// How many paths the view returns.
    paths: usize,
    random: Random,
    table: Table,
    view: Arc<PeerTable>,
    /// Those that became a connection too.
    attempts: BTreeMap<AttemptId, Attempt>,
    last_attempt: u64,
    connections: BTreeMap<PeerAddress, Connection>,
    contacts: BTreeMap<PeerAddress, Contact>,
    /// Whether peers can be dialed.
    online: bool,
    list_at: Duration,
    /// When to publish this peer's record, if it is not up to date.
    publish_at: Option<Duration>,
    /// When to dial a peer that cannot be reached, if there is one.
    heal_at: Option<Duration>,
    shed_at: Duration,
    actions: Vec<Action>,
}

impl Controller {
    pub fn new(
        key: Arc<PeerKey>,
        name: Arc<str>,
        me: PeerAddress,
        topology: Topology,
        paths: usize,
        seed: u64,
    ) -> Self {
        let mut table = Table::new(me);
        let empty = table.view(std::iter::empty(), paths);
        let record = Record::sign(&key, &name, me, 1, Vec::new());
        table.update(Arc::new(record), &empty, Duration::ZERO);
        Self {
            key,
            name,
            me,
            topology,
            paths,
            random: Random::new(seed),
            table,
            view: Arc::new(empty),
            attempts: BTreeMap::new(),
            last_attempt: 0,
            connections: BTreeMap::new(),
            contacts: BTreeMap::new(),
            online: false,
            list_at: Duration::ZERO,
            publish_at: None,
            heal_at: None,
            shed_at: Duration::ZERO,
            actions: Vec::new(),
        }
    }

    /// What this peer knows of the mesh.
    pub fn view(&self) -> &Arc<PeerTable> {
        &self.view
    }

    /// The actions since the last call, in order.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// When to call [`tick`](Self::tick) next, if nothing else happens.
    pub fn next_tick(&self, now: Duration) -> Duration {
        let regular = now + TICK;
        self.publish_at.map_or(regular, |at| at.min(regular))
    }

    // What happens

    pub fn set_topology(&mut self, topology: Topology, now: Duration) {
        self.topology = topology;
        self.heal_at = None;
        self.shed_at = now;
        self.tick(now);
    }

    /// Peers can be dialed, or no longer.
    pub fn on_online(&mut self, up: bool, now: Duration) {
        self.online = up;
        self.list_at = now;
        self.tick(now);
    }

    pub fn on_peer_list(&mut self, peers: &[PeerAddress], now: Duration) {
        self.table.set_listed(peers, &self.view, now);
        self.refresh();
        self.tick(now);
    }

    /// Somebody calls, and says who it is. If that is accepted, the attempt has started.
    pub fn on_call(&mut self, from: PeerAddress, now: Duration) -> Result<AttemptId, Refusal> {
        if from == self.me {
            return Err(Refusal::Myself);
        }
        let others = self.engaged().filter(|peer| *peer != from);
        let others = others.collect::<BTreeSet<_>>().len();
        let extra = usize::from(self.topology.max > 0 && self.makes_room_for(from));
        if !self.is_leader() && others >= self.topology.max.saturating_add(extra) {
            return Err(Refusal::Full);
        }
        let contact = self.contacts.entry(from).or_default();
        // Only the first time, as the caller could be somebody else.
        contact.held_until.get_or_insert(now + HOLD);
        if !self.table.is_listed(from) {
            // Know it by the time it may have to be dialed instead.
            self.list_at = self.list_at.min(now + FIRST_RETRY);
        }
        Ok(self.start(from, false, now))
    }

    /// The other peer has proven to be who the attempt is for.
    ///
    /// If two peers dial each other, there can be two connections. The one with the smaller
    /// address keeps the first on which this happens, and confirms it by sending its
    /// record.
    pub fn on_proven(&mut self, attempt: AttemptId, now: Duration) {
        let Some(entry) = self.attempts.get_mut(&attempt) else {
            return;
        };
        entry.proven = true;
        let (peer, started) = (entry.peer, entry.started);
        if self.me > peer {
            return;
        }
        let current = self.connections.get(&peer);
        if current.is_some_and(|current| started <= current.since) {
            // The spare one. A later call means that the other peer lost the connection.
            self.close(attempt);
            return;
        }
        self.bring_up(attempt, peer, now);
        self.tick(now);
    }

    /// Whether [`on_record`](Self::on_record) has a use for such a record, before its
    /// signature is checked.
    pub fn wants(&self, from: AttemptId, author: PeerAddress, version: u64) -> bool {
        let confirms = self.attempts.get(&from).is_some_and(|attempt| {
            attempt.proven && attempt.peer == author && !self.is_up(from, author)
        });
        confirms || version > self.table.version(author)
    }

    /// A record arrived, and its signature is valid.
    pub fn on_record(&mut self, from: AttemptId, record: &Arc<Record>, now: Duration) {
        let Some(attempt) = self.attempts.get(&from).filter(|attempt| attempt.proven) else {
            return;
        };
        let (sender, author) = (attempt.peer, record.author);
        if !self.is_up(from, sender) {
            if author != sender {
                return;
            }
            self.bring_up(from, sender, now);
        }
        if author == self.me {
            // From before a restart of the mesh in the same session.
            if record.version > self.table.version(self.me) {
                self.publish(record.version + 1, now);
            }
        } else {
            let known = self.table.contains(author);
            if self.table.update(Arc::clone(record), &self.view, now) {
                if !known {
                    // It can only be dialed once it is listed, so ask soon.
                    self.list_at = self.list_at.min(now + FIRST_RETRY);
                }
                // The author sends it to those it is connected to by itself.
                for (peer, connection) in &mut self.connections {
                    if *peer != sender && *peer != author && !record.lists(*peer) {
                        connection.owed.insert(author);
                    }
                }
                self.refresh();
            }
        }
        self.tick(now);
    }

    /// The other peer has these records, and wants the rest.
    pub fn on_table_request(&mut self, from: AttemptId, known: &[(PeerAddress, u64)]) {
        let known: BTreeMap<_, _> = known.iter().copied().collect();
        let connection = self
            .connections
            .iter_mut()
            .find(|(_, connection)| connection.attempt == from);
        if let Some((_, connection)) = connection {
            let missing = self.table.records().filter(|record| {
                known
                    .get(&record.author)
                    .is_none_or(|v| *v < record.version)
            });
            connection.owed.extend(missing.map(|record| record.author));
        }
    }

    /// The attempt failed, or the connection closed.
    pub fn on_ended(&mut self, attempt: AttemptId, now: Duration) {
        let Some(Attempt { peer, outgoing, .. }) = self.attempts.remove(&attempt) else {
            return;
        };
        if let Some(connection) = self.connections.get(&peer) {
            if connection.attempt == attempt {
                let lasted = now.saturating_sub(connection.since) >= LASTING;
                self.take_down(peer, now);
                if lasted {
                    let soon = self.random.between(Duration::ZERO, FIRST_RETRY);
                    let contact = self.contacts.entry(peer).or_default();
                    contact.failures = 0;
                    contact.retry_at = now + soon;
                } else {
                    self.fail(peer, now);
                }
                // It may have left.
                self.list_at = self.list_at.min(now + FIRST_RETRY);
            }
        } else if outgoing {
            self.fail(peer, now);
        }
        self.tick(now);
    }

    /// Do what is due.
    pub fn tick(&mut self, now: Duration) {
        self.time_out(now);
        if self.publish_at.is_some_and(|at| at <= now) {
            self.publish(self.table.version(self.me) + 1, now);
        }
        if self.table.forget(&self.view, now) {
            self.refresh();
        }
        self.contacts.retain(|peer, _| self.table.contains(*peer));
        self.shed(now);
        if self.online {
            let missing = self.dial_missing(now);
            if self.list_at <= now {
                let (soon, later) = LIST_INTERVAL;
                self.list_at = now + if missing { soon } else { later };
                self.actions.push(Action::RequestPeers);
            }
        }
    }

    // What to send

    /// The next message for a connection. If it cannot be sent, give it
    /// [back](Self::put_back).
    pub fn next_message(&mut self, attempt: AttemptId) -> Option<Message> {
        let peer = self.attempts.get(&attempt)?.peer;
        let connection = self.connections.get_mut(&peer)?;
        if connection.attempt != attempt {
            return None;
        }
        // This peer's own record comes first, as it can confirm the connection.
        if !connection.owed.contains(&self.me) && connection.request {
            connection.request = false;
            let known = self.table.records();
            let known = known.map(|record| (record.author, record.version));
            return Some(Message::TableRequest(known.collect()));
        }
        if connection.owed.remove(&self.me) {
            return self.table.record(self.me).cloned().map(Message::Record);
        }
        while let Some(author) = connection.owed.pop_first() {
            // It can have been forgotten meanwhile.
            if let Some(record) = self.table.record(author) {
                return Some(Message::Record(Arc::clone(record)));
            }
        }
        None
    }

    /// Send this again later. By then it can be a newer record.
    pub fn put_back(&mut self, attempt: AttemptId, message: &Message) {
        let connection = self
            .connections
            .values_mut()
            .find(|connection| connection.attempt == attempt);
        if let Some(connection) = connection {
            match message {
                Message::Record(record) => drop(connection.owed.insert(record.author)),
                Message::TableRequest(_) => connection.request = true,
            }
        }
    }

    // Attempts and connections

    fn is_leader(&self) -> bool {
        self.topology.leader == Some(self.me.peer)
    }

    fn is_up(&self, attempt: AttemptId, peer: PeerAddress) -> bool {
        self.connections
            .get(&peer)
            .is_some_and(|connection| connection.attempt == attempt)
    }

    /// Every peer with a connection or an attempt. Can have one twice.
    fn engaged(&self) -> impl Iterator<Item = PeerAddress> {
        let attempts = self.attempts.values().map(|attempt| attempt.peer);
        attempts.chain(self.connections.keys().copied())
    }

    fn start(&mut self, peer: PeerAddress, outgoing: bool, now: Duration) -> AttemptId {
        self.last_attempt += 1;
        let id = AttemptId(self.last_attempt);
        self.attempts.insert(
            id,
            Attempt {
                peer,
                outgoing,
                started: now,
                proven: false,
            },
        );
        id
    }

    fn close(&mut self, attempt: AttemptId) {
        self.attempts.remove(&attempt);
        self.actions.push(Action::Close { attempt });
    }

    /// Make an attempt the connection to its peer, in place of any other.
    fn bring_up(&mut self, attempt: AttemptId, peer: PeerAddress, now: Duration) {
        if self.connections.remove(&peer).is_some() {
            self.actions.push(Action::Down { peer });
        }
        let others: Vec<AttemptId> = self
            .attempts
            .iter()
            .filter(|(id, other)| other.peer == peer && **id != attempt)
            .map(|(id, _)| *id)
            .collect();
        for other in others {
            self.close(other);
        }
        self.connections.insert(
            peer,
            Connection {
                attempt,
                since: now,
                owed: BTreeSet::from([self.me]),
                request: true,
            },
        );
        self.contacts.entry(peer).or_default().held_until = None;
        self.actions.push(Action::Up { attempt, peer });
        let soon = now + PUBLISH_DELAY;
        self.publish_at = Some(self.publish_at.map_or(soon, |at| at.min(soon)));
        self.refresh();
    }

    fn take_down(&mut self, peer: PeerAddress, now: Duration) {
        self.connections.remove(&peer);
        self.actions.push(Action::Down { peer });
        self.refresh();
        self.publish_at = Some(now);
    }

    fn fail(&mut self, peer: PeerAddress, now: Duration) {
        let contact = self.contacts.entry(peer).or_default();
        contact.failures = contact.failures.saturating_add(1);
        let doubled = 2u32.saturating_pow(contact.failures - 1);
        let wait = FIRST_RETRY.saturating_mul(doubled).min(LAST_RETRY);
        contact.retry_at = now + self.random.between(wait / 2, wait * 3 / 2);
    }

    fn time_out(&mut self, now: Duration) {
        let late: Vec<(AttemptId, PeerAddress, bool)> = self
            .attempts
            .iter()
            .filter(|(id, attempt)| {
                now.saturating_sub(attempt.started) >= ATTEMPT_TIMEOUT
                    && !self.is_up(**id, attempt.peer)
            })
            .map(|(id, attempt)| (*id, attempt.peer, attempt.outgoing))
            .collect();
        for (id, peer, outgoing) in late {
            self.close(id);
            if outgoing && !self.connections.contains_key(&peer) {
                self.fail(peer, now);
            }
        }
    }

    // The table

    fn publish(&mut self, version: u64, now: Duration) {
        self.publish_at = None;
        let peers = self.connections.keys().copied().take(MAX_PEERS).collect();
        let record = Record::sign(&self.key, &self.name, self.me, version, peers);
        self.table.update(Arc::new(record), &self.view, now);
        for connection in self.connections.values_mut() {
            connection.owed.insert(self.me);
        }
    }

    /// Work the view out again.
    fn refresh(&mut self) {
        let view = self
            .table
            .view(self.connections.keys().copied(), self.paths);
        if view != *self.view {
            self.view = Arc::new(view);
            self.actions.push(Action::TableChanged);
        }
    }

    // Decisions

    /// Whether a peer that calls is let in although this one is full. `shed` then closes
    /// another connection.
    fn makes_room_for(&self, caller: PeerAddress) -> bool {
        // Newcomers find a place even if everybody is full.
        if self.view.hops(caller).is_none() {
            return true;
        }
        // So do peers that have few connections, in place of one that has more. The two are
        // then closer to each other than before, so this cannot go on for ever.
        let count = |peer| self.view.connections(peer).count();
        self.spare()
            .is_some_and(|spare| count(spare) >= count(caller) + 2)
    }

    /// The connection that is needed least, if there is one that is not needed.
    fn spare(&self) -> Option<PeerAddress> {
        self.connections
            .keys()
            .copied()
            .filter(|peer| Some(peer.peer) != self.topology.leader)
            .filter(|peer| {
                // Whether it can be reached through another connection.
                let around = self.view.distances(&[*peer], Some(self.me));
                let mut others = self.connections.keys().filter(|other| *other != peer);
                self.topology.max == 0 || others.any(|other| around.contains_key(other))
            })
            .max_by_key(|peer| self.view.connections(*peer).count())
    }

    /// Close a connection if there are too many, but only one that can be spared.
    fn shed(&mut self, now: Duration) {
        if self.is_leader() || self.connections.len() <= self.topology.max || now < self.shed_at {
            return;
        }
        let Some(peer) = self.spare() else {
            return;
        };
        self.shed_at = now + SHED_INTERVAL;
        self.close(self.connections[&peer].attempt);
        self.take_down(peer, now);
        self.contacts.entry(peer).or_default().retry_at = now + SHED_PAUSE;
    }

    /// Dial as the topology asks. Returns whether something is missing.
    fn dial_missing(&mut self, now: Duration) -> bool {
        let leader = self.dial_leader(now);
        let healing = self.topology.heal && self.dial_unreachable(now);
        let fewer = self.dial_until_min(now);
        leader || healing || fewer
    }

    fn dial(&mut self, to: PeerAddress, now: Duration) {
        let attempt = self.start(to, true, now);
        self.actions.push(Action::Dial { attempt, to });
    }

    /// Whether another peer can be dialed.
    fn has_free_line(&self) -> bool {
        self.attempts
            .iter()
            .filter(|(id, attempt)| attempt.outgoing && !self.is_up(**id, attempt.peer))
            .count()
            < MAX_DIALS
    }

    /// Whether this peer can be dialed now.
    fn can_dial(&self, peer: PeerAddress, now: Duration) -> bool {
        let contact = self.contacts.get(&peer);
        let waits = contact.is_some_and(|contact| now < contact.retry_at);
        let held = contact
            .and_then(|contact| contact.held_until)
            .is_some_and(|until| now < until);
        let engaged = self.attempts.values().any(|attempt| {
            // While it holds, a call counts as much as a dial.
            attempt.peer == peer && (attempt.outgoing || held)
        });
        let connected = self.connections.contains_key(&peer);
        self.table.is_listed(peer) && !waits && !engaged && !connected
    }

    fn dialable(&self, now: Duration) -> Vec<PeerAddress> {
        self.table
            .listed()
            .filter(|peer| self.can_dial(*peer, now))
            .collect()
    }

    /// How many connections there will be if all goes well.
    fn expected(&self, now: Duration) -> usize {
        let coming = self
            .attempts
            .values()
            .filter(|attempt| attempt.outgoing || now.saturating_sub(attempt.started) < HOLD)
            .map(|attempt| attempt.peer);
        coming
            .chain(self.connections.keys().copied())
            .collect::<BTreeSet<_>>()
            .len()
    }

    /// Returns whether the leader cannot be reached.
    fn dial_leader(&mut self, now: Duration) -> bool {
        let Some(leader) = self.topology.leader.filter(|_| !self.is_leader()) else {
            return false;
        };
        let addresses: Vec<PeerAddress> = self
            .view
            .peers()
            .filter(|peer| peer.peer == leader)
            .collect();
        if addresses.iter().any(|peer| self.view.is_connected(*peer)) {
            return false;
        }
        // The latest session is most likely the one that still runs.
        let next = addresses
            .iter()
            .rev()
            .find(|peer| self.can_dial(**peer, now));
        if let Some(peer) = next
            && self.has_free_line()
        {
            self.dial(*peer, now);
        }
        if addresses.iter().any(|peer| self.view.hops(*peer).is_some()) {
            return false;
        }

        let failures = |peer: &PeerAddress| self.contacts.get(peer).map_or(0, |c| c.failures);
        let given_up = addresses
            .iter()
            .all(|peer| failures(peer) >= LEADER_FAILURES || !self.table.is_listed(*peer));
        let relay_coming = self
            .attempts
            .iter()
            .any(|(id, attempt)| attempt.peer.peer != leader && !self.is_up(*id, attempt.peer))
            // Its table may show a path in a moment.
            || self
                .connections
                .values()
                .any(|connection| now.saturating_sub(connection.since) < TABLE_WAIT);
        if given_up && !relay_coming && self.expected(now) < self.topology.max {
            // Without a table from anybody, it is not known who reaches the leader, and any
            // peer will do.
            let distances = self.view.distances(&addresses, None);
            let mut candidates = self.dialable(now);
            candidates.retain(|peer| peer.peer != leader);
            let best = candidates.into_iter().min_by_key(|peer| {
                let hops = distances.get(peer).copied().unwrap_or(usize::MAX);
                let load = self.view.connections(*peer).count();
                (hops, load, self.random.next())
            });
            if let Some(peer) = best
                && self.has_free_line()
            {
                self.dial(peer, now);
            }
        }
        true
    }

    /// Returns whether there is a listed peer that no path leads to.
    fn dial_unreachable(&mut self, now: Duration) -> bool {
        let is_unreachable = |peer: &PeerAddress| self.view.hops(*peer).is_none();
        if !self.table.listed().any(|peer| is_unreachable(&peer)) {
            self.heal_at = None;
            return false;
        }
        // Give the news of new connections some time, and do not all dial at once.
        let at = if self.connections.is_empty() {
            now
        } else {
            let wait = self.random.between(FIRST_RETRY, FIRST_RETRY * 5);
            *self.heal_at.get_or_insert(now + wait)
        };
        let is_coming = |peer: &PeerAddress| self.engaged().any(|other| other == *peer);
        let mut candidates = self.dialable(now);
        candidates.retain(is_unreachable);
        let coming = self
            .table
            .listed()
            .any(|peer| is_unreachable(&peer) && is_coming(&peer));
        if at <= now
            && !coming
            && self.has_free_line()
            && let Some(peer) = pick(&candidates, &mut self.random)
        {
            self.heal_at = None;
            self.dial(peer, now);
        }
        true
    }

    /// Returns whether there are fewer connections than there should and could be.
    fn dial_until_min(&mut self, now: Duration) -> bool {
        if self.expected(now) < self.topology.min {
            // Those furthest away shorten the paths the most.
            let mut candidates: Vec<_> = self
                .dialable(now)
                .into_iter()
                .map(|peer| {
                    let hops = self.view.hops(peer).unwrap_or(usize::MAX);
                    (hops, self.random.next(), peer)
                })
                .collect();
            candidates.sort_unstable();
            while let Some((_, _, peer)) = candidates.pop() {
                if self.expected(now) >= self.topology.min || !self.has_free_line() {
                    break;
                }
                self.dial(peer, now);
            }
        }
        let possible = self.view.peers().count().min(self.topology.min);
        self.connections.len() < possible
    }
}

/// One of these, at random.
fn pick(peers: &[PeerAddress], random: &mut Random) -> Option<PeerAddress> {
    let count = u64::try_from(peers.len()).ok().filter(|count| *count > 0)?;
    let index = usize::try_from(random.next() % count).ok()?;
    peers.get(index).copied()
}

#[cfg(test)]
mod simulation;
#[cfg(test)]
mod tests;
