//! Holds messages back until the peer that sent them is known.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use signaling::PeerAddress;
use transport_rtc::{ChannelConfig, MAX_BUFFERED_BYTES};

use crate::ChannelHandler;

/// The channels of the other subsystems, with their handlers.
pub(crate) type Handlers = Arc<Vec<(ChannelConfig, Box<dyn ChannelHandler>)>>;

/// How much is held back. A peer can send this much before its own buffer is full.
const MAX_HELD_BYTES: usize = MAX_BUFFERED_BYTES;

/// What each held event counts for, on top of its message.
const EVENT_BYTES: usize = 64;

pub(crate) enum ChannelEvent {
    Message(Bytes),
    Writable,
}

enum State {
    Held {
        /// With the position of the channel.
        events: Vec<(usize, ChannelEvent)>,
        bytes: usize,
    },
    Open(PeerAddress),
    Closed,
}

/// Stands between the channels of one connection and their handlers.
pub(crate) struct Gate {
    handlers: Handlers,
    /// Locked during calls to the handlers, so that they come one at a time, and none
    /// comes after [`close`](Self::close).
    state: Mutex<State>,
}

impl Gate {
    pub fn new(handlers: Handlers) -> Self {
        Self {
            handlers,
            state: Mutex::new(State::Held {
                events: Vec::new(),
                bytes: 0,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Something happened on a channel. Returns `false` if there is no room for it.
    pub fn push(&self, channel: usize, event: ChannelEvent) -> bool {
        match &mut *self.state() {
            State::Held { events, bytes } => {
                *bytes += EVENT_BYTES;
                if let ChannelEvent::Message(message) = &event {
                    *bytes += message.len();
                }
                if *bytes > MAX_HELD_BYTES {
                    return false;
                }
                events.push((channel, event));
            }
            State::Open(peer) => self.deliver(*peer, channel, event),
            State::Closed => {}
        }
        true
    }

    /// Call `first`, then pass on what was held back, and from now on everything.
    pub fn open(&self, peer: PeerAddress, first: impl FnOnce()) {
        let mut state = self.state();
        let State::Held { events, .. } = &mut *state else {
            return;
        };
        let events = std::mem::take(events);
        *state = State::Open(peer);
        first();
        for (channel, event) in events {
            self.deliver(peer, channel, event);
        }
    }

    /// Pass nothing on any more.
    pub fn close(&self) {
        *self.state() = State::Closed;
    }

    fn deliver(&self, peer: PeerAddress, channel: usize, event: ChannelEvent) {
        let (_, handler) = &self.handlers[channel];
        match event {
            ChannelEvent::Message(message) => handler.on_message(peer, message),
            ChannelEvent::Writable => handler.on_writable(peer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{address, test};

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);

    impl Log {
        fn add(&self, line: impl Into<String>) {
            self.0.lock().unwrap().push(line.into());
        }
    }

    impl ChannelHandler for Log {
        fn on_message(&self, peer: PeerAddress, message: Bytes) {
            assert_eq!(peer, address(1));
            self.add(String::from_utf8(message.to_vec()).unwrap());
        }
    }

    fn gate() -> (Gate, Log) {
        let log = Log::default();
        let config = ChannelConfig::reliable(2, "test");
        let handler: Box<dyn ChannelHandler> = Box::new(log.clone());
        (Gate::new(Arc::new(vec![(config, handler)])), log)
    }

    fn message(text: &'static str) -> ChannelEvent {
        ChannelEvent::Message(Bytes::from_static(text.as_bytes()))
    }

    #[test]
    fn messages_wait_until_the_gate_opens_and_none_follow_when_it_closes() {
        let (gate, log) = gate();
        assert!(gate.push(0, message("early")));
        assert!(log.0.lock().unwrap().is_empty());
        gate.open(address(1), || log.add("connected"));
        assert!(gate.push(0, message("later")));
        gate.close();
        assert!(gate.push(0, message("too late")));
        assert_eq!(*log.0.lock().unwrap(), ["connected", "early", "later"]);
    }

    #[test]
    fn a_gate_that_closes_first_never_opens() {
        let (gate, log) = gate();
        assert!(gate.push(0, message("early")));
        gate.close();
        gate.open(address(1), || log.add("connected"));
        assert!(log.0.lock().unwrap().is_empty());
        assert!(gate.push(0, message("later")));
        assert!(log.0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_stranger_cannot_fill_the_memory() {
        let (gate, _) = gate();
        let count = (0..).take_while(|_| gate.push(0, ChannelEvent::Writable));
        assert!(count.count() <= MAX_HELD_BYTES / EVENT_BYTES);
    }
}
