//! Many controllers in one simulated network, where time jumps from one thing to the next.
//!
//! It plays what the driver and the code that uses the mesh do, with a server that lists peers. The same seed
//! gives the same run.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use peer::PeerAddress;

use super::{Action, AttemptId, Controller, Message};
use crate::random::Random;
use crate::testing::{address, key, name};
use crate::{PeerTable, Topology};

const fn millis(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// How long others take to notice that a peer has crashed.
const CRASH_NOTICED: Duration = Duration::from_secs(5);

/// How long the server lists a peer that has crashed.
const STAYS_LISTED: Duration = Duration::from_secs(30);

/// The other end of an attempt.
type Far = (u8, AttemptId);

enum Event {
    Tick(u8),
    Join(u8),
    ListPeers(u8),
    PeerList(u8, Vec<PeerAddress>),
    Call { from: Far, to: u8 },
    Proven(Far),
    Ended(Far),
    Message(Far, Message),
    Unlist(u8),
}

struct Node {
    controller: Controller,
    links: BTreeMap<AttemptId, Far>,
    /// Messages for attempts that are not proven here yet.
    early: BTreeMap<AttemptId, Vec<Message>>,
    proven: BTreeSet<AttemptId>,
}

pub(crate) struct Simulation {
    pub now: Duration,
    random: Random,
    nodes: BTreeMap<u8, Node>,
    events: BTreeMap<(Duration, u64), Event>,
    count: u64,
    listed: BTreeSet<u8>,
    server: bool,
    /// Calls from the first to the second never get anywhere.
    blocked: BTreeSet<(u8, u8)>,
    /// When each peer dialed which.
    pub dials: Vec<(Duration, u8, u8)>,
    /// How often a connection came up, over all peers.
    pub ups: usize,
    pub messages: usize,
}

impl Simulation {
    pub fn new(seed: u64) -> Self {
        Self {
            now: Duration::ZERO,
            random: Random::new(seed),
            nodes: BTreeMap::new(),
            events: BTreeMap::new(),
            count: 0,
            listed: BTreeSet::new(),
            server: true,
            blocked: BTreeSet::new(),
            dials: Vec::new(),
            ups: 0,
            messages: 0,
        }
    }

    /// Start a peer.
    pub fn add(&mut self, id: u8, topology: Topology) {
        let seed = self.random.next();
        let controller = Controller::new(Arc::new(key(id)), name(), address(id), topology, 3, seed);
        let node = Node {
            controller,
            links: BTreeMap::new(),
            early: BTreeMap::new(),
            proven: BTreeSet::new(),
        };
        self.nodes.insert(id, node);
        self.after(millis(0), Event::Tick(id));
        self.after(millis(50), Event::Join(id));
    }

    /// Calls from `from` to `to` run out of time, but not the other way round.
    pub fn block_calls(&mut self, from: u8, to: u8) {
        self.blocked.insert((from, to));
    }

    /// These two can never connect.
    pub fn block(&mut self, a: u8, b: u8) {
        self.block_calls(a, b);
        self.block_calls(b, a);
    }

    pub fn unblock(&mut self) {
        self.blocked.clear();
    }

    /// The peer stops without a word.
    pub fn crash(&mut self, id: u8) {
        self.remove(id, CRASH_NOTICED);
        self.after(STAYS_LISTED, Event::Unlist(id));
    }

    /// The peer closes everything.
    pub fn leave(&mut self, id: u8) {
        self.remove(id, millis(30));
        self.listed.remove(&id);
    }

    fn remove(&mut self, id: u8, noticed: Duration) {
        let node = self.nodes.remove(&id).unwrap();
        for far in node.links.into_values() {
            self.after(noticed, Event::Ended(far));
        }
    }

    /// Cut the connection between two peers. Both notice.
    pub fn cut(&mut self, a: u8, b: u8) {
        let connection = &self.nodes[&a].controller.connections[&address(b)];
        let near = (a, connection.attempt);
        let far = self.nodes[&a].links[&near.1];
        self.after(millis(0), Event::Ended(near));
        self.after(millis(10), Event::Ended(far));
    }

    /// Cut it so that only `a` notices.
    pub fn cut_silently(&mut self, a: u8, b: u8) {
        let attempt = self.nodes[&a].controller.connections[&address(b)].attempt;
        self.nodes.get_mut(&a).unwrap().links.remove(&attempt);
        self.after(millis(0), Event::Ended((a, attempt)));
    }

    pub fn set_server(&mut self, up: bool) {
        self.server = up;
        let ids: Vec<u8> = self.nodes.keys().copied().collect();
        self.listed.clear();
        for id in ids {
            if up {
                self.after(millis(50), Event::Join(id));
            } else {
                self.call(id, |controller, now| controller.on_online(false, now));
            }
        }
    }

    pub fn set_topology(&mut self, id: u8, topology: Topology) {
        self.call(id, |controller, now| controller.set_topology(topology, now));
    }

    pub fn ids(&self) -> Vec<u8> {
        self.nodes.keys().copied().collect()
    }

    pub fn view(&self, id: u8) -> &PeerTable {
        self.nodes[&id].controller.view()
    }

    /// Whom a peer is connected to. Checks that the others agree.
    pub fn connections(&self, id: u8) -> Vec<u8> {
        let ids = self.nodes.keys().copied();
        let connected = |a: u8, b: u8| self.view(a).is_connected(address(b));
        let others: Vec<u8> = ids.filter(|other| connected(id, *other)).collect();
        for other in &others {
            assert!(connected(*other, id), "only {id} is connected to {other}");
        }
        others
    }

    /// Everybody knows of the same connections.
    pub fn assert_tables_agree(&self) {
        let links = |view: &PeerTable, ids: &[u8]| -> Vec<Vec<PeerAddress>> {
            let of = |id: &u8| view.connections(address(*id)).collect();
            ids.iter().map(of).collect()
        };
        let ids = self.ids();
        let first = links(self.view(ids[0]), &ids);
        for id in &ids {
            assert_eq!(links(self.view(*id), &ids), first, "table of {id}");
        }
    }

    /// Everybody can reach everybody.
    pub fn is_in_one_piece(&self) -> bool {
        let ids = self.ids();
        let reaches = |a: u8, b: u8| self.view(a).hops(address(b)).is_some();
        ids.iter().all(|a| ids.iter().all(|b| reaches(*a, *b)))
    }

    pub fn run(&mut self, time: Duration) {
        let end = self.now + time;
        while let Some(entry) = self.events.first_entry()
            && entry.key().0 <= end
        {
            let ((at, _), event) = entry.remove_entry();
            self.now = at;
            self.handle(event);
        }
        self.now = end;
    }

    fn after(&mut self, wait: Duration, event: Event) {
        self.count += 1;
        self.events.insert((self.now + wait, self.count), event);
    }

    /// The same for each pair, so that messages stay in order.
    fn delay(from: u8, to: u8) -> Duration {
        millis(10 + u64::from(from ^ to) * 7 % 50)
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Tick(id) => {
                self.call(id, Controller::tick);
                if let Some(node) = self.nodes.get(&id) {
                    let next = node.controller.next_tick(self.now);
                    self.after(next.saturating_sub(self.now), Event::Tick(id));
                }
            }
            Event::Join(id) => {
                if self.server && self.nodes.contains_key(&id) {
                    self.listed.insert(id);
                    self.call(id, |controller, now| controller.on_online(true, now));
                }
            }
            Event::ListPeers(id) => {
                let listed = self.listed.iter().map(|id| address(*id)).collect();
                self.after(millis(20), Event::PeerList(id, listed));
            }
            Event::PeerList(id, peers) => {
                self.call(id, |controller, now| controller.on_peer_list(&peers, now));
            }
            Event::Unlist(id) => drop(self.listed.remove(&id)),
            Event::Call { from, to } => self.on_call(from, to),
            Event::Proven((id, attempt)) => {
                let Some(node) = self.nodes.get_mut(&id) else {
                    return;
                };
                if !node.links.contains_key(&attempt) {
                    return;
                }
                node.proven.insert(attempt);
                let early = node.early.remove(&attempt).unwrap_or_default();
                self.call(id, |controller, now| controller.on_proven(attempt, now));
                for message in early {
                    self.handle(Event::Message((id, attempt), message));
                }
            }
            Event::Ended((id, attempt)) => {
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.links.remove(&attempt);
                    self.call(id, |controller, now| controller.on_ended(attempt, now));
                }
            }
            Event::Message((id, attempt), message) => {
                let Some(node) = self.nodes.get_mut(&id) else {
                    return;
                };
                if !node.links.contains_key(&attempt) {
                    return;
                }
                if !node.proven.contains(&attempt) {
                    node.early.entry(attempt).or_default().push(message);
                    return;
                }
                self.call(id, |controller, now| match message {
                    Message::Record(record) => {
                        if controller.wants(attempt, record.author, record.version) {
                            controller.on_record(attempt, &record, now);
                        }
                    }
                    Message::TableRequest(known) => controller.on_table_request(attempt, &known),
                });
            }
        }
    }

    fn on_call(&mut self, from: Far, to: u8) {
        let delay = Self::delay(from.0, to);
        // The caller can have closed it, or be gone.
        let waits = self
            .nodes
            .get(&from.0)
            .is_some_and(|node| node.controller.attempts.contains_key(&from.1));
        if !waits {
            return;
        }
        if !self.nodes.contains_key(&to) {
            self.after(delay, Event::Ended(from));
            return;
        }
        let mut accepted = None;
        self.call(to, |controller, now| {
            accepted = controller.on_call(address(from.0), now).ok();
        });
        let Some(attempt) = accepted else {
            self.after(delay, Event::Ended(from));
            return;
        };
        let near = (to, attempt);
        self.nodes.get_mut(&to).unwrap().links.insert(attempt, from);
        let caller = self.nodes.get_mut(&from.0).unwrap();
        caller.links.insert(from.1, near);
        if !self.blocked.contains(&(from.0, to)) {
            for end in [from, near] {
                let wait = self.random.between(millis(100), millis(600));
                self.after(wait, Event::Proven(end));
            }
        }
    }

    /// Tell a controller something, and do what it asks for.
    fn call(&mut self, id: u8, tell: impl FnOnce(&mut Controller, Duration)) {
        let Some(node) = self.nodes.get_mut(&id) else {
            return;
        };
        tell(&mut node.controller, self.now);
        for action in node.controller.take_actions() {
            match action {
                Action::Dial { attempt, to } => {
                    let to = (0..=255).find(|id| address_of(*id) == to).unwrap();
                    self.dials.push((self.now, id, to));
                    let from = (id, attempt);
                    self.after(Self::delay(id, to), Event::Call { from, to });
                }
                Action::Close { attempt } => {
                    let node = self.nodes.get_mut(&id).unwrap();
                    if let Some(far) = node.links.remove(&attempt) {
                        self.after(Self::delay(id, far.0), Event::Ended(far));
                    }
                }
                Action::Up { .. } => self.ups += 1,
                Action::RequestPeers => self.after(millis(20), Event::ListPeers(id)),
                Action::Down { .. } | Action::TableChanged => {}
            }
        }
        let node = self.nodes.get_mut(&id).unwrap();
        let mut messages = Vec::new();
        for (attempt, far) in &node.links {
            while let Some(message) = node.controller.next_message(*attempt) {
                messages.push((*far, message));
            }
        }
        self.messages += messages.len();
        for (far, message) in messages {
            self.after(Self::delay(id, far.0), Event::Message(far, message));
        }
    }
}

/// [`address`], but quick enough to search.
fn address_of(id: u8) -> PeerAddress {
    thread_local! {
        static ADDRESSES: Vec<PeerAddress> = (0..=255).map(address).collect();
    }
    ADDRESSES.with(|addresses| addresses[usize::from(id)])
}
