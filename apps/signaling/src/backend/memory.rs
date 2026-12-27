//! Shared state for a single instance.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{Backend, ConnectionId, Event, MAILBOX_SIZE};
use crate::{PeerAddress, Room};

/// Keeps everything in this process. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct Memory(Arc<Mutex<State>>);

#[derive(Debug, Default)]
struct State {
    mailboxes: HashMap<ConnectionId, mpsc::Sender<Event>>,
    rooms: HashMap<Room, HashMap<PeerAddress, Entry>>,
}

#[derive(Debug)]
struct Entry {
    connection: ConnectionId,
    expires: Instant,
}

impl Entry {
    fn is_live(&self) -> bool {
        Instant::now() < self.expires
    }
}

impl Memory {
    /// Never held while waiting. A panic cannot leave the maps half changed.
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Backend for Memory {
    type Error = Infallible;

    async fn connect(&self, connection: ConnectionId) -> Result<mpsc::Receiver<Event>, Infallible> {
        let (sender, receiver) = mpsc::channel(MAILBOX_SIZE);
        self.state().mailboxes.insert(connection, sender);
        Ok(receiver)
    }

    async fn disconnect(&self, connection: ConnectionId) -> Result<(), Infallible> {
        self.state().mailboxes.remove(&connection);
        Ok(())
    }

    async fn advertise(
        &self,
        room: &Room,
        address: PeerAddress,
        connection: ConnectionId,
        ttl: Duration,
        capacity: usize,
    ) -> Result<bool, Infallible> {
        let mut state = self.state();
        let entries = state.rooms.entry(room.clone()).or_default();
        entries.retain(|_, entry| entry.is_live());
        let admitted = entries.contains_key(&address) || entries.len() < capacity;
        if admitted {
            let expires = Instant::now() + ttl;
            entries.insert(
                address,
                Entry {
                    connection,
                    expires,
                },
            );
        }
        Ok(admitted)
    }

    async fn withdraw(
        &self,
        room: &Room,
        address: PeerAddress,
        connection: ConnectionId,
    ) -> Result<(), Infallible> {
        let mut state = self.state();
        if let Some(entries) = state.rooms.get_mut(room) {
            entries.retain(|listed, entry| {
                entry.is_live() && (*listed != address || entry.connection != connection)
            });
            if entries.is_empty() {
                state.rooms.remove(room);
            }
        }
        Ok(())
    }

    async fn list(&self, room: &Room) -> Result<Vec<PeerAddress>, Infallible> {
        let state = self.state();
        let entries = state.rooms.get(room).into_iter().flatten();
        Ok(entries
            .filter(|(_, entry)| entry.is_live())
            .map(|(address, _)| *address)
            .collect())
    }

    async fn find(
        &self,
        room: &Room,
        address: PeerAddress,
    ) -> Result<Option<ConnectionId>, Infallible> {
        let state = self.state();
        let entry = state.rooms.get(room).and_then(|room| room.get(&address));
        Ok(entry
            .filter(|entry| entry.is_live())
            .map(|entry| entry.connection))
    }

    async fn deliver(&self, to: ConnectionId, event: Event) -> Result<bool, Infallible> {
        let state = self.state();
        let mailbox = state.mailboxes.get(&to);
        Ok(mailbox.is_some_and(|mailbox| mailbox.try_send(event).is_ok()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crypto::peer_key::PeerKey;
    use tokio::time::sleep;

    use super::*;
    use crate::LinkId;
    use crate::backend::Cause;

    const TTL: Duration = Duration::from_mins(1);
    const OLD: ConnectionId = ConnectionId(1);
    const NEW: ConnectionId = ConnectionId(2);

    fn room() -> Room {
        Room::new("room").unwrap()
    }

    fn address(session: u64) -> PeerAddress {
        PeerAddress {
            peer: PeerKey::from_bytes(&[1; 32]).id(),
            session,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_entry_lasts_until_its_time_is_up() {
        let memory = Memory::default();
        let (room, address) = (room(), address(1));
        let advertise = || memory.advertise(&room, address, OLD, TTL, 1);
        assert!(advertise().await.unwrap());
        sleep(TTL / 2).await;
        assert!(advertise().await.unwrap());
        sleep(TTL * 3 / 4).await;
        assert_eq!(memory.list(&room).await.unwrap(), [address]);
        assert_eq!(memory.find(&room, address).await.unwrap(), Some(OLD));
        sleep(TTL / 4).await;
        assert!(memory.list(&room).await.unwrap().is_empty());
        assert_eq!(memory.find(&room, address).await.unwrap(), None);

        // Its space is free again.
        let other = super::tests::address(2);
        assert!(memory.advertise(&room, other, NEW, TTL, 1).await.unwrap());
    }

    #[tokio::test]
    async fn the_last_connection_to_advertise_has_the_address() {
        let memory = Memory::default();
        let (room, address) = (room(), address(1));
        for connection in [OLD, NEW] {
            // The room is full, but not with somebody else.
            let admitted = memory.advertise(&room, address, connection, TTL, 1);
            assert!(admitted.await.unwrap());
        }
        let other = super::tests::address(2);
        assert!(!memory.advertise(&room, other, OLD, TTL, 1).await.unwrap());

        memory.withdraw(&room, address, OLD).await.unwrap();
        assert_eq!(memory.find(&room, address).await.unwrap(), Some(NEW));
        memory.withdraw(&room, address, NEW).await.unwrap();
        assert_eq!(memory.find(&room, address).await.unwrap(), None);
        assert!(memory.state().rooms.is_empty());
    }

    #[tokio::test]
    async fn delivering_never_waits() {
        let memory = Memory::default();
        let event = Event::Closed {
            link: LinkId(1),
            cause: Cause::Gone,
            reason: None,
        };
        assert!(!memory.deliver(NEW, event.clone()).await.unwrap());
        let mut mailbox = memory.connect(NEW).await.unwrap();
        for _ in 0..MAILBOX_SIZE {
            assert!(memory.deliver(NEW, event.clone()).await.unwrap());
        }
        assert!(!memory.deliver(NEW, event.clone()).await.unwrap());
        assert_eq!(mailbox.recv().await, Some(event.clone()));
        assert!(memory.deliver(NEW, event.clone()).await.unwrap());
        memory.disconnect(NEW).await.unwrap();
        assert!(!memory.deliver(NEW, event).await.unwrap());
    }
}
