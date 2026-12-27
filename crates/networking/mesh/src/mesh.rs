//! The mesh as its user sees it.

use std::collections::HashMap;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use signaling::{ClientConfig, PeerAddress};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use transport_rtc::{Channel, ChannelConfig, DataChannel, MAX_CHANNEL_ID, PeerConfig};

use crate::connection::Context;
use crate::controller::Controller;
use crate::driver::{Driver, Event};
use crate::{
    CHANNEL, ChannelHandler, Config, Error, MeshHandler, PeerTable, Result, Topology, runtime,
};

/// What the driver shows to the outside.
pub(crate) struct Shared {
    table: Mutex<Arc<PeerTable>>,
    /// The channels to each connected peer, apart from the mesh's own.
    channels: Mutex<HashMap<PeerAddress, Vec<Channel>>>,
}

impl Shared {
    pub fn set_table(&self, table: &Arc<PeerTable>) {
        *lock(&self.table) = Arc::clone(table);
    }

    pub fn connect(&self, peer: PeerAddress, channels: Vec<Channel>) {
        lock(&self.channels).insert(peer, channels);
    }

    pub fn disconnect(&self, peer: PeerAddress) {
        lock(&self.channels).remove(&peer);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Collects the channels of a [`Mesh`] before it starts.
#[must_use = "nothing happens until it is started"]
pub struct Builder {
    config: Config,
    channels: Vec<(ChannelConfig, Box<dyn ChannelHandler>)>,
}

impl Builder {
    /// Open this channel on every connection. All peers of a mesh need the same ones.
    ///
    /// The ids up to that of [`CHANNEL`] are taken.
    pub fn channel(mut self, config: &ChannelConfig, handler: impl ChannelHandler) -> Self {
        self.channels.push((*config, Box::new(handler)));
        self
    }

    /// Start the mesh. It connects to the signaling server and to peers in the background,
    /// and tries again if that fails.
    ///
    /// Natively this must be called inside a Tokio runtime, which then drives the mesh.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidConfig`] if the channels or the topology make no sense, or there is
    /// no runtime.
    pub fn start(self, handler: impl MeshHandler) -> Result<Mesh> {
        let Self { config, channels } = self;
        check_channels(&channels)?;
        check_topology(&config.topology)?;
        #[cfg(not(target_arch = "wasm32"))]
        tokio::runtime::Handle::try_current()
            .map_err(|error| Error::InvalidConfig(error.to_string()))?;

        let me = config.address();
        let mut seed = DefaultHasher::new();
        me.hash(&mut seed);
        let controller = Controller::new(
            Arc::clone(&config.key),
            config.room.clone(),
            me,
            config.topology,
            config.paths,
            seed.finish(),
        );
        let (events, queue) = unbounded_channel();
        let shared = Arc::new(Shared {
            table: Mutex::new(Arc::clone(controller.view())),
            channels: Mutex::default(),
        });
        let configs = channels.iter().map(|(config, _)| *config).collect();
        let signaling = ClientConfig::new(&config.server, Arc::clone(&config.key), config.session);
        let context = Arc::new(Context {
            me,
            key: config.key,
            room: config.room,
            transport: PeerConfig {
                ice_servers: config.ice_servers,
            },
            handlers: Arc::new(channels),
            events: events.clone(),
        });
        let driver = Driver::new(
            context,
            Arc::clone(&shared),
            controller,
            Box::new(handler),
            signaling,
        );
        let (running, ended) = watch::channel(());
        runtime::spawn(async move {
            driver.run(queue).await;
            drop(running);
        });
        Ok(Mesh {
            sender: MeshSender {
                shared,
                configs,
                events,
            },
            ended,
        })
    }
}

impl fmt::Debug for Builder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Builder")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

fn check_channels(channels: &[(ChannelConfig, Box<dyn ChannelHandler>)]) -> Result<()> {
    for (index, (config, _)) in channels.iter().enumerate() {
        let id = config.id;
        let reason = if id <= CHANNEL.id {
            "belongs to the networking stack"
        } else if id > MAX_CHANNEL_ID {
            "is too high"
        } else if channels[..index].iter().any(|(other, _)| other.id == id) {
            "is used twice"
        } else {
            continue;
        };
        return Err(Error::InvalidConfig(format!("channel id {id} {reason}")));
    }
    Ok(())
}

fn check_topology(topology: &Topology) -> Result<()> {
    if topology.min > topology.max {
        return Err(Error::InvalidConfig(
            "the topology has a minimum above its maximum".into(),
        ));
    }
    Ok(())
}

/// The connections of this peer to the others in a room.
///
/// Dropping it closes them, as [`close`](Self::close) does but without waiting.
pub struct Mesh {
    sender: MeshSender,
    /// Closes when the driver has ended.
    ended: watch::Receiver<()>,
}

impl Mesh {
    /// Prepare a mesh with these settings.
    pub fn builder(config: Config) -> Builder {
        Builder {
            config,
            channels: Vec::new(),
        }
    }

    /// A handle that handlers can keep. It does not keep the mesh open.
    #[must_use]
    pub fn sender(&self) -> MeshSender {
        self.sender.clone()
    }

    /// What this peer knows of the mesh now.
    #[must_use]
    pub fn table(&self) -> Arc<PeerTable> {
        self.sender.table()
    }

    /// Send a message to a directly connected peer. See [`MeshSender::send`].
    ///
    /// # Errors
    ///
    /// Those of [`MeshSender::send`].
    pub fn send(&self, peer: PeerAddress, channel: u16, message: Bytes) -> Result<()> {
        self.sender.send(peer, channel, message)
    }

    /// Aim for other connections from now on. See [`MeshSender::set_topology`].
    ///
    /// # Errors
    ///
    /// Those of [`MeshSender::set_topology`].
    pub fn set_topology(&self, topology: Topology) -> Result<()> {
        self.sender.set_topology(topology)
    }

    /// Close all connections, and wait until all handlers have had their last call.
    /// Messages still being sent may be lost. The table stays as it was.
    ///
    /// Do not wait for this inside a handler, as it waits for the handler to return.
    pub async fn close(&self) {
        let _ = self.sender.events.send(Event::Shutdown);
        // Nothing is ever sent, so this returns when the driver has ended.
        let _ = self.ended.clone().changed().await;
    }
}

impl Drop for Mesh {
    fn drop(&mut self) {
        let _ = self.sender.events.send(Event::Shutdown);
    }
}

impl fmt::Debug for Mesh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mesh")
            .field("me", &self.table().me())
            .finish_non_exhaustive()
    }
}

/// Uses a [`Mesh`] without keeping it open.
#[derive(Clone)]
pub struct MeshSender {
    shared: Arc<Shared>,
    /// In the order of the channels in [`Shared`].
    configs: Arc<[ChannelConfig]>,
    events: UnboundedSender<Event>,
}

impl MeshSender {
    /// What this peer knows of the mesh now.
    #[must_use]
    pub fn table(&self) -> Arc<PeerTable> {
        Arc::clone(&lock(&self.shared.table))
    }

    /// Queue a message to a directly connected peer, on the channel with this id. This
    /// never waits.
    ///
    /// # Errors
    ///
    /// The message is not sent if there is no direct connection or no such channel, or if
    /// the channel refuses it. If that is because its buffer is full,
    /// [`ChannelHandler::on_writable`] follows when there is room.
    pub fn send(&self, peer: PeerAddress, channel: u16, message: Bytes) -> Result<()> {
        let index = self.configs.iter().position(|config| config.id == channel);
        let index = index.ok_or(Error::UnknownChannel(channel))?;
        let channels = lock(&self.shared.channels);
        let channel = channels.get(&peer).and_then(|all| all.get(index));
        let channel = channel.ok_or(Error::NotConnected)?;
        channel.send(message).map_err(Error::Send)
    }

    /// Aim for other connections from now on. Those that are too many are closed one after
    /// the other, and only if their peers can be reached some other way.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidConfig`] if `min` is above `max`.
    pub fn set_topology(&self, topology: Topology) -> Result<()> {
        check_topology(&topology)?;
        // If the driver has ended, there are no connections any more.
        let _ = self.events.send(Event::SetTopology(topology));
        Ok(())
    }
}

impl fmt::Debug for MeshSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MeshSender").finish_non_exhaustive()
    }
}
