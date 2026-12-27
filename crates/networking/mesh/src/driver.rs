//! The task behind a mesh. It tells the [`Controller`] what happens, sends what it has to
//! say, and passes what it decides to the [`MeshHandler`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use peer::PeerAddress;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;
use web_time::Instant;

use crate::attempt::{End, Outlet, Waiting};
use crate::controller::{Action, Controller};
use crate::record::Record;
use crate::wire::{self, Received};
use crate::{Attempt, AttemptId, CloseReason, MeshHandler, PeerTable, Refusal, Topology, runtime};

/// What the driver reacts to.
pub(crate) enum Event {
    SetTopology(Topology),
    SetOnline(bool),
    SetPeers(Vec<PeerAddress>),
    Shutdown,

    /// Somebody calls, and says who it is.
    Called {
        from: PeerAddress,
        reply: oneshot::Sender<Result<Attempt, Refusal>>,
    },
    /// The mesh's channel, which may not be open yet.
    Channel {
        id: AttemptId,
        channel: Box<dyn Outlet>,
    },
    Opened {
        id: AttemptId,
    },
    /// The other peer has proven who it is.
    Proven {
        id: AttemptId,
    },
    /// The last event of an attempt.
    Ended {
        id: AttemptId,
    },
    Message {
        id: AttemptId,
        message: Bytes,
        waiting: Waiting,
    },
    Writable {
        id: AttemptId,
    },
}

/// The driver's side of an attempt. Dropping it asks for the attempt to be closed.
struct Line {
    end: End,
    channel: Option<Box<dyn Outlet>>,
    open: bool,
    proven: bool,
    /// Messages from before the attempt was ready.
    early: Vec<(Bytes, Waiting)>,
    /// Whether the buffer of the channel is full.
    blocked: bool,
}

impl Line {
    /// Whether the other peer can be talked to, and believed.
    fn is_ready(&self) -> bool {
        self.open && self.proven && self.channel.is_some()
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.end.set(CloseReason::Decided);
    }
}

pub(crate) struct Driver {
    name: Arc<str>,
    controller: Controller,
    handler: Box<dyn MeshHandler>,
    /// What the outside sees of the table.
    table: Arc<Mutex<Arc<PeerTable>>>,
    /// For new attempts.
    events: UnboundedSender<Event>,
    started: Instant,
    lines: HashMap<AttemptId, Line>,
    /// Which attempt is the connection to a peer.
    up: HashMap<PeerAddress, AttemptId>,
}

impl Driver {
    pub fn new(
        name: Arc<str>,
        controller: Controller,
        handler: Box<dyn MeshHandler>,
        table: Arc<Mutex<Arc<PeerTable>>>,
        events: UnboundedSender<Event>,
    ) -> Self {
        Self {
            name,
            controller,
            handler,
            table,
            events,
            started: Instant::now(),
            lines: HashMap::new(),
            up: HashMap::new(),
        }
    }

    /// Run until the mesh is closed.
    pub async fn run(mut self, mut queue: UnboundedReceiver<Event>) {
        loop {
            let now = self.now();
            let wait = self.controller.next_tick(now).saturating_sub(now);
            tokio::select! {
                // The driver holds a sender, so the queue does not end.
                Some(event) = queue.recv() => {
                    if matches!(event, Event::Shutdown) {
                        break;
                    }
                    self.on_event(event);
                }
                () = runtime::sleep(wait) => self.controller.tick(self.now()),
            }
            self.act();
        }
        self.lines.clear();
        for peer in self.up.into_keys() {
            self.handler.on_disconnected(peer);
        }
    }

    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    fn on_event(&mut self, event: Event) {
        let now = self.now();
        match event {
            // Handled by the caller.
            Event::Shutdown => {}
            Event::SetTopology(topology) => self.controller.set_topology(topology, now),
            Event::SetOnline(online) => self.controller.on_online(online, now),
            Event::SetPeers(peers) => self.controller.on_peer_list(&peers, now),
            Event::Called { from, reply } => {
                let attempt = self.controller.on_call(from, now);
                // If the caller is gone, the attempt is dropped, which ends it.
                let _ = reply.send(attempt.map(|id| self.open_line(id, from)));
            }
            Event::Channel { id, channel } => {
                self.on_progress(id, |line| line.channel = Some(channel));
            }
            Event::Opened { id } => self.on_progress(id, |line| line.open = true),
            Event::Proven { id } => self.on_progress(id, |line| line.proven = true),
            Event::Ended { id } => {
                self.lines.remove(&id);
                self.controller.on_ended(id, now);
            }
            Event::Message {
                id,
                message,
                waiting,
            } => {
                let Some(line) = self.lines.get_mut(&id) else {
                    return;
                };
                if line.is_ready() {
                    self.on_message(id, message);
                } else {
                    line.early.push((message, waiting));
                }
            }
            Event::Writable { id } => {
                if let Some(line) = self.lines.get_mut(&id) {
                    line.blocked = false;
                }
            }
        }
    }

    fn open_line(&mut self, id: AttemptId, peer: PeerAddress) -> Attempt {
        let end = End::new();
        self.lines.insert(
            id,
            Line {
                end: end.clone(),
                channel: None,
                open: false,
                proven: false,
                early: Vec::new(),
                blocked: false,
            },
        );
        Attempt::new(id, peer, self.events.clone(), end)
    }

    /// Something that a line needs is there. These come in any order.
    fn on_progress(&mut self, id: AttemptId, change: impl FnOnce(&mut Line)) {
        let Some(line) = self.lines.get_mut(&id) else {
            return;
        };
        let before = line.is_ready();
        change(line);
        if before || !line.is_ready() {
            return;
        }
        let early = std::mem::take(&mut line.early);
        self.controller.on_proven(id, self.now());
        for (message, _) in early {
            self.on_message(id, message);
        }
    }

    /// A message from a peer that has proven who it is.
    fn on_message(&mut self, id: AttemptId, message: Bytes) {
        let now = self.now();
        let controller = &self.controller;
        let wants = |author, version| controller.wants(id, author, version);
        let result = match wire::decode(message, wants) {
            Ok(Some(Received::Record(record))) => match Record::verify(record, &self.name) {
                Some(record) => {
                    self.controller.on_record(id, &Arc::new(record), now);
                    Ok(())
                }
                // Whoever passes such a record on should have noticed.
                None => Err("a record is not signed by its author"),
            },
            Ok(Some(Received::TableRequest(known))) => {
                self.controller.on_table_request(id, &known);
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(reason) => Err(reason),
        };
        if let Err(reason) = result
            && let Some(line) = self.lines.remove(&id)
        {
            line.end.set(CloseReason::Protocol(reason));
            self.controller.on_ended(id, now);
        }
    }

    // What the controller asks for

    fn act(&mut self) {
        let actions = self.controller.take_actions();
        if !actions.is_empty() {
            let table = Arc::clone(self.controller.view());
            *self.table.lock().unwrap_or_else(PoisonError::into_inner) = table;
        }
        for action in actions {
            match action {
                Action::Dial { attempt, to } => {
                    let attempt = self.open_line(attempt, to);
                    self.handler.on_dial(attempt);
                }
                Action::Close { attempt } => drop(self.lines.remove(&attempt)),
                Action::Up { attempt, peer } => {
                    self.up.insert(peer, attempt);
                    self.handler.on_connected(peer, attempt);
                }
                Action::Down { peer } => {
                    self.up.remove(&peer);
                    self.handler.on_disconnected(peer);
                }
                Action::RequestPeers => self.handler.on_peers_wanted(),
                Action::TableChanged => self.handler.on_table_changed(self.controller.view()),
            }
        }
        self.send();
    }

    /// Send what the controller has for each connection, as far as there is room.
    fn send(&mut self) {
        for id in self.up.values() {
            let Some(line) = self.lines.get_mut(id) else {
                continue;
            };
            let Some(channel) = &line.channel else {
                continue;
            };
            while !line.blocked
                && let Some(message) = self.controller.next_message(*id)
            {
                match channel.send(wire::encode(&message)) {
                    Ok(()) => {}
                    Err(transport_rtc::Error::BufferFull) => {
                        self.controller.put_back(*id, &message);
                        line.blocked = true;
                    }
                    // The connection is about to end.
                    Err(_) => break,
                }
            }
        }
    }
}
