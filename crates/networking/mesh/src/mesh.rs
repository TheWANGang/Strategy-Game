//! The mesh as its user sees it.

use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError};

use peer::PeerAddress;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::{oneshot, watch};

#[cfg(not(target_arch = "wasm32"))]
use crate::Error;
use crate::controller::Controller;
use crate::driver::{Driver, Event};
use crate::{Attempt, Config, MeshHandler, PeerTable, Refusal, Result, Topology, runtime};

/// Decides whom this peer connects to, and knows who is connected to whom.
///
/// It is used through the methods of [`MeshHandle`]. Dropping it closes it, as
/// [`close`](Self::close) does but without waiting.
pub struct Mesh {
    handle: MeshHandle,
    /// Closes when the driver has ended.
    ended: watch::Receiver<()>,
}

impl Mesh {
    /// Start a mesh. It dials nobody until it is [online](MeshHandle::set_online) and
    /// knows some [peers](MeshHandle::set_peers).
    ///
    /// Natively this must be called inside a Tokio runtime, which then drives the mesh.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidConfig`](crate::Error::InvalidConfig) if the topology makes no sense, or there is no runtime.
    pub fn start(config: Config, handler: impl MeshHandler) -> Result<Self> {
        config.topology.check()?;
        #[cfg(not(target_arch = "wasm32"))]
        tokio::runtime::Handle::try_current()
            .map_err(|error| Error::InvalidConfig(error.to_string()))?;

        let me = config.address();
        let mut seed = DefaultHasher::new();
        me.hash(&mut seed);
        let controller = Controller::new(
            config.key,
            Arc::clone(&config.name),
            me,
            config.topology,
            config.paths,
            seed.finish(),
        );
        let (events, queue) = unbounded_channel();
        let table = Arc::new(Mutex::new(Arc::clone(controller.view())));
        let driver = Driver::new(
            config.name,
            controller,
            Box::new(handler),
            Arc::clone(&table),
            events.clone(),
        );
        let (running, ended) = watch::channel(());
        runtime::spawn(async move {
            driver.run(queue).await;
            drop(running);
        });
        Ok(Self {
            handle: MeshHandle { table, events },
            ended,
        })
    }

    /// A handle that does not keep the mesh open.
    #[must_use]
    pub fn handle(&self) -> MeshHandle {
        self.handle.clone()
    }

    /// Ask for every attempt and connection to be closed, and wait until the handler has
    /// had its last call. The table stays as it was.
    ///
    /// Do not wait for this inside the handler, as it waits for the handler to return.
    pub async fn close(&self) {
        let _ = self.handle.events.send(Event::Shutdown);
        // Nothing is ever sent, so this returns when the driver has ended.
        let _ = self.ended.clone().changed().await;
    }
}

impl Deref for Mesh {
    type Target = MeshHandle;

    fn deref(&self) -> &MeshHandle {
        &self.handle
    }
}

impl Drop for Mesh {
    fn drop(&mut self) {
        let _ = self.handle.events.send(Event::Shutdown);
    }
}

impl fmt::Debug for Mesh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mesh")
            .field("me", &self.table().me())
            .finish_non_exhaustive()
    }
}

/// Uses a [`Mesh`] without keeping it open. Once it is closed, calls do nothing.
#[derive(Clone)]
pub struct MeshHandle {
    table: Arc<Mutex<Arc<PeerTable>>>,
    events: UnboundedSender<Event>,
}

impl MeshHandle {
    /// What this peer knows of the mesh now.
    #[must_use]
    pub fn table(&self) -> Arc<PeerTable> {
        Arc::clone(&self.table.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Aim for other connections from now on. Those that are too many are closed one after
    /// the other, and only if their peers can be reached some other way.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidConfig`](crate::Error::InvalidConfig) if `min` is above `max`.
    pub fn set_topology(&self, topology: Topology) -> Result<()> {
        topology.check()?;
        self.tell(Event::SetTopology(topology));
        Ok(())
    }

    /// Whether peers can be dialed at all. At first they cannot. Connections stay either
    /// way.
    pub fn set_online(&self, online: bool) {
        self.tell(Event::SetOnline(online));
    }

    /// Which peers can be dialed, in place of those from the last call. This peer may be
    /// among them.
    pub fn set_peers(&self, peers: Vec<PeerAddress>) {
        self.tell(Event::SetPeers(peers));
    }

    /// Somebody calls, and says that this is its address. If the mesh agrees, go on with
    /// the [`Attempt`].
    ///
    /// # Errors
    ///
    /// [`Refusal`] says why the call should not be taken.
    pub async fn accept(&self, from: PeerAddress) -> std::result::Result<Attempt, Refusal> {
        let (reply, answer) = oneshot::channel();
        self.tell(Event::Called { from, reply });
        answer.await.unwrap_or(Err(Refusal::Closed))
    }

    fn tell(&self, event: Event) {
        // If the driver has ended, there is nothing left to do.
        let _ = self.events.send(event);
    }
}

impl fmt::Debug for MeshHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MeshHandle").finish_non_exhaustive()
    }
}
