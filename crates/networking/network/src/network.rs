//! The network as its user sees it.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use mesh::{Mesh, MeshHandle, PeerTable, Topology};
use peer::PeerAddress;
use signaling::ClientConfig;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use transport_rtc::{Channel, ChannelConfig, DataChannel, MAX_CHANNEL_ID, PeerConfig};

use crate::connection::Context;
use crate::driver::{Driver, Event, FromMesh};
use crate::{ChannelHandler, Config, Error, NetworkHandler, Result, runtime};

/// What the driver shows to the outside.
#[derive(Default)]
pub(crate) struct Shared {
    /// The channels of the other subsystems, to each connected peer.
    channels: Mutex<HashMap<PeerAddress, Vec<Channel>>>,
}

impl Shared {
    pub fn connect(&self, peer: PeerAddress, channels: Vec<Channel>) {
        self.channels().insert(peer, channels);
    }

    pub fn disconnect(&self, peer: PeerAddress) {
        self.channels().remove(&peer);
    }

    fn channels(&self) -> MutexGuard<'_, HashMap<PeerAddress, Vec<Channel>>> {
        self.channels.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Collects the channels of a [`Network`] before it starts.
#[must_use = "nothing happens until it is started"]
pub struct Builder {
    config: Config,
    channels: Vec<(ChannelConfig, Box<dyn ChannelHandler>)>,
}

impl Builder {
    /// Open this channel on every connection. All peers in a room need the same ones.
    ///
    /// The ids up to that of [`mesh::CHANNEL`] are taken.
    pub fn channel(mut self, config: &ChannelConfig, handler: impl ChannelHandler) -> Self {
        self.channels.push((*config, Box::new(handler)));
        self
    }

    /// Start. This connects to the signaling server and to peers in the background,
    /// and tries again if that fails.
    ///
    /// Natively this must be called inside a Tokio runtime, which then drives the network.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidConfig`] if the channels or the topology make no sense, or there is
    /// no runtime.
    pub fn start(self, handler: impl NetworkHandler) -> Result<Network> {
        let Self { config, channels } = self;
        check_channels(&channels)?;
        let me = config.address();
        let (events, queue) = unbounded_channel();
        // This also checks that there is a runtime.
        let mesh = Mesh::start(config.mesh(), FromMesh(events.clone()))?;
        let handle = mesh.handle();
        let shared = Arc::new(Shared::default());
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
            mesh: handle.clone(),
            events: events.clone(),
        });
        let driver = Driver::new(
            context,
            Arc::clone(&shared),
            mesh,
            Box::new(handler),
            signaling,
        );
        let (running, ended) = watch::channel(());
        runtime::spawn(async move {
            driver.run(queue).await;
            drop(running);
        });
        Ok(Network {
            sender: NetworkSender {
                shared,
                configs,
                mesh: handle,
            },
            events,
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
        let reason = if id <= mesh::CHANNEL.id {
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

/// The connections of this peer to the others in a room.
///
/// Dropping it closes them, as [`close`](Self::close) does but without waiting.
pub struct Network {
    sender: NetworkSender,
    events: UnboundedSender<Event>,
    /// Closes when the driver has ended.
    ended: watch::Receiver<()>,
}

impl Network {
    /// Prepare a network with these settings.
    pub fn builder(config: Config) -> Builder {
        Builder {
            config,
            channels: Vec::new(),
        }
    }

    /// A handle that handlers can keep. It does not keep the network open.
    #[must_use]
    pub fn sender(&self) -> NetworkSender {
        self.sender.clone()
    }

    /// What this peer knows of the mesh now.
    #[must_use]
    pub fn table(&self) -> Arc<PeerTable> {
        self.sender.table()
    }

    /// Send a message to a directly connected peer. See [`NetworkSender::send`].
    ///
    /// # Errors
    ///
    /// Those of [`NetworkSender::send`].
    pub fn send(&self, peer: PeerAddress, channel: u16, message: Bytes) -> Result<()> {
        self.sender.send(peer, channel, message)
    }

    /// Aim for other connections from now on. See [`NetworkSender::set_topology`].
    ///
    /// # Errors
    ///
    /// Those of [`NetworkSender::set_topology`].
    pub fn set_topology(&self, topology: Topology) -> Result<()> {
        self.sender.set_topology(topology)
    }

    /// Close all connections, and wait until all handlers have had their last call.
    /// Messages still being sent may be lost. The table stays as it was.
    ///
    /// Do not wait for this inside a handler, as it waits for the handler to return.
    pub async fn close(&self) {
        let _ = self.events.send(Event::Shutdown);
        // Nothing is ever sent, so this returns when the driver has ended.
        let _ = self.ended.clone().changed().await;
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Shutdown);
    }
}

impl fmt::Debug for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Network")
            .field("me", &self.table().me())
            .finish_non_exhaustive()
    }
}

/// Uses a [`Network`] without keeping it open.
#[derive(Clone)]
pub struct NetworkSender {
    shared: Arc<Shared>,
    /// In the order of the channels in [`Shared`].
    configs: Arc<[ChannelConfig]>,
    mesh: MeshHandle,
}

impl NetworkSender {
    /// What this peer knows of the mesh now.
    #[must_use]
    pub fn table(&self) -> Arc<PeerTable> {
        self.mesh.table()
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
        let channels = self.shared.channels();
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
        Ok(self.mesh.set_topology(topology)?)
    }
}

impl fmt::Debug for NetworkSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkSender").finish_non_exhaustive()
    }
}
