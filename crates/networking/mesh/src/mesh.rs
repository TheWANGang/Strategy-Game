//! Running mesh client.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use futures_util::StreamExt;
use prost::Message;
use protocol::v1::{
    Advertise, AppPayload, Envelope, Hello, IceRelay, ListPeers, MsgRelay, PeerAnnounce, PeerGone,
    PeerInfo, envelope, ice_relay,
};
use protocol::{
    GOSSIP_INTERVAL_MS, HELLO_TIMEOUT_MS, ICE_RETRY_MS, ICE_TIMEOUT_MS, MAX_PEERS, MSG_RELAY_TTL,
    PEER_ID_BYTES, PROTOCOL_VERSION, SIGNALING_ADVERTISE_MS, SIGNALING_LIST_MS, SIGNATURE_BYTES,
};
use transport::{
    HandshakeMessage, MessageChannel, PeerSession, SignalingMessage, SignalingSocket, Transport,
};

use crate::auth::{SignatureError, Signer, Verifier};
use crate::clock::Clock;
use crate::config::MeshConfig;
use crate::error::{Error, Result};
use crate::event::{Event, PeerStatus};
use crate::graph::Graph;
use crate::handshake::{ChannelPort, HandshakeHandle};
use crate::id::PeerId;
use crate::seen::SeenCache;
use crate::wire::{
    MsgRelayFrame, accept_to_handshake, candidate_to_handshake, decode_mesh, decode_signaling,
    dial_to_handshake, encode_app_envelope_into, encode_app_mesh_into, encode_mesh_into,
    encode_msg_relay_mesh_into, encode_signaling_into, envelope, finish_to_handshake,
    handshake_error_body, handshake_to_ice_relay, handshake_to_signaling_body, hash_ice_relay,
    hash_msg_relay, ice_relay_to_handshake, signature_message, topology_announce_signature_message,
    topology_gone_signature_message,
};

/// Reference-counted handle. `Arc` on native, `Rc` on wasm.
#[cfg(not(target_arch = "wasm32"))]
type Shared<T> = Arc<T>;
/// Reference-counted handle. `Arc` on native, `Rc` on wasm.
#[cfg(target_arch = "wasm32")]
type Shared<T> = Rc<T>;

/// One peer's most recently accepted topology claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerTopology {
    /// Peer that signed the snapshot.
    pub peer_id: PeerId,
    /// Random id for the peer's current mesh process.
    pub incarnation: Vec<u8>,
    /// Monotonic revision within `incarnation`.
    pub revision: u64,
    /// Peers the origin currently has Hello-complete direct links with.
    pub neighbors: Vec<PeerId>,
    /// Peers the origin currently believes it can reach.
    pub reachable_peers: Vec<PeerId>,
    /// Local time when this snapshot was accepted.
    pub last_updated_ms: u64,
    /// Whether this snapshot exceeded the topology lease.
    pub stale: bool,
}

/// Stored topology snapshot and its origin signature.
#[derive(Clone)]
struct TopologyRecord {
    snapshot: PeerTopology,
    signature: Vec<u8>,
}

/// Stored future that can be polled across [`Mesh::next_event`] calls.
type BoxFut<T> = Pin<Box<dyn Future<Output = T>>>;
/// Offer or answer future that yields the session and its `sg` channel.
type HandshakeFut<S> = BoxFut<(S, transport::Result<<S as PeerSession>::Channel>)>;

/// Remote topology claims expire after three missed gossip refreshes.
const TOPOLOGY_LEASE_MS: u64 = GOSSIP_INTERVAL_MS * 3;

/// How handshake messages for one peer currently travel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandshakePath {
    /// Signaling `Dial` / `AcceptDial` / `Candidate` / `Finish`.
    Dial,
    /// Mesh `IceRelay` along the gossip graph.
    IceRelay,
}

/// In-flight offer or answer toward one peer.
struct HandshakeState<S: PeerSession> {
    /// Mesh-side queues for local and remote handshake messages.
    handle: HandshakeHandle,
    /// Backend offer or answer future.
    future: HandshakeFut<S>,
    /// Path used to forward local handshake messages.
    path: HandshakePath,
    /// Whether this side started the offer.
    offerer: bool,
    /// Handshake result, stored until outbound messages drain.
    completed: Option<(S, transport::Result<S::Channel>)>,
}

/// Per-peer session, channel, handshake, and timers.
struct Link<T: Transport> {
    /// Reachability reported to the layer above.
    status: PeerStatus,
    /// Backend session after the handshake succeeds.
    session: Option<T::Session>,
    /// Open `sg` channel after the handshake succeeds.
    channel: Option<Shared<<T::Session as PeerSession>::Channel>>,
    /// In-flight channel receive.
    recv: Option<BoxFut<transport::Result<Option<Vec<u8>>>>>,
    /// Handshake still running, if any.
    handshake: Option<HandshakeState<T::Session>>,
    /// Role of the current attempt, retained through Hello for glare handling.
    local_offerer: Option<bool>,
    /// Deadline to finish ICE and open `sg`.
    ice_deadline: Option<u64>,
    /// Deadline to complete `Hello` after `sg` opens.
    hello_deadline: Option<u64>,
    /// Time to retry a failed direct handshake.
    retry_at: Option<u64>,
    /// Whether the local `Hello` has been sent.
    local_hello: bool,
    /// Whether a valid remote `Hello` has been accepted.
    remote_hello: bool,
    /// Handshake messages that arrived before the handshake started.
    pending_handshake: Vec<HandshakeMessage>,
}

impl<T: Transport> Link<T> {
    /// Idle link waiting for a handshake.
    fn new() -> Self {
        Self {
            status: PeerStatus::Signaling,
            session: None,
            channel: None,
            recv: None,
            handshake: None,
            local_offerer: None,
            ice_deadline: None,
            hello_deadline: None,
            retry_at: None,
            local_hello: false,
            remote_hello: false,
            pending_handshake: Vec::new(),
        }
    }
}

/// First I/O or timer that became ready.
enum Wake<T: Transport> {
    /// A signaling message, close, or error.
    Signaling(transport::Result<SignalingMessage>),
    /// A mesh frame from `peer`.
    Channel {
        /// Peer that delivered the frame.
        peer: PeerId,
        /// Frame bytes, close, or error.
        frame: transport::Result<Option<Vec<u8>>>,
    },
    /// Local handshake output, or the outbound queue closing.
    HandshakeOut {
        /// Peer whose handshake produced the message.
        peer: PeerId,
        /// Local handshake message, or `None` if the queue closed.
        message: Option<HandshakeMessage>,
    },
    /// Offer or answer finished and outbound messages have drained.
    HandshakeDone {
        /// Peer whose handshake finished.
        peer: PeerId,
        /// Session returned by the backend.
        session: T::Session,
        /// Open channel, or the handshake error.
        result: transport::Result<<T::Session as PeerSession>::Channel>,
    },
    /// The next timeout is due.
    Timer,
}

/// Transport-generic mesh client.
///
/// [`Self::join`] connects to signaling, advertises, and waits for the first
/// `PeerList`. After that, drive the client by calling [`Self::next_event`] in
/// a loop. [`Self::send`] may be called between events. The mesh itself is a
/// single-task state machine and does not spawn work, so it runs on native and
/// wasm. The clock must be [`Clone`] so timeout waits can be stored between
/// polls.
///
/// Handshake messages use dial signaling while the WebSocket is open and the
/// peer is on the latest peer list. Otherwise they use `IceRelay` along the
/// gossip graph. Application bytes use Direct `sg` when Hello has completed,
/// and `MsgRelay` when the peer is only graph-reachable.
#[allow(clippy::struct_excessive_bools)] // independent lifecycle flags
pub struct Mesh<T: Transport, C: Clock> {
    /// Backend used to open signaling and peer sessions.
    transport: T,
    /// Clock used for gossip, advertise, list, ICE, Hello, and retry timers.
    clock: C,
    /// Room, identity, signaling URL, and STUN configuration.
    config: MeshConfig,
    /// Caller-provided local message signer.
    signer: Box<dyn Signer>,
    /// Caller-provided peer signature verifier.
    verifier: Box<dyn Verifier>,
    /// Open signaling socket, if any.
    signaling: Option<Shared<T::Signaling>>,
    /// In-flight signaling receive.
    signaling_recv: Option<BoxFut<transport::Result<SignalingMessage>>>,
    /// Whether the signaling socket is still open.
    signaling_open: bool,
    /// Whether the first `PeerList` has arrived.
    joined: bool,
    /// Whether the mesh has been closed.
    closed: bool,
    /// Next envelope `msg_id` for this sender.
    next_msg_id: u64,
    /// Live peers from the latest `PeerList`, including the local peer.
    roster: BTreeSet<PeerId>,
    /// Known remote peers and their link state.
    links: BTreeMap<PeerId, Link<T>>,
    /// Peers with Hello-complete direct links.
    direct: BTreeSet<PeerId>,
    /// Undirected graph of Hello-complete links.
    graph: Graph,
    /// Newest accepted signed topology snapshot for each origin.
    topology: BTreeMap<PeerId, TopologyRecord>,
    /// Incarnations already superseded for each origin.
    retired_incarnations: BTreeMap<PeerId, BTreeSet<Vec<u8>>>,
    /// Random id for this mesh process.
    incarnation: Vec<u8>,
    /// Local topology revision within `incarnation`.
    topology_revision: u64,
    /// Public keys learned from `PeerList` and `PeerAnnounce`.
    keys: BTreeMap<PeerId, PeerId>,
    /// Duplicate cache for hop ids and relay hashes.
    seen: SeenCache,
    /// Events waiting for [`Self::next_event`].
    events: VecDeque<Event>,
    /// Next self-announce dump deadline.
    next_gossip: u64,
    /// Next presence re-advertise deadline.
    next_advertise: u64,
    /// Next peer-list poll deadline.
    next_list: u64,
    /// Whether the server has accepted the first advertisement.
    advertised: bool,
    /// Stored sleep until [`Self::timer_deadline`].
    timer: Option<BoxFut<()>>,
    /// Deadline currently stored in [`Self::timer`].
    timer_deadline: Option<u64>,
    /// Scratch buffer for outbound signaling and mesh frames.
    send_buf: Vec<u8>,
    /// Scratch buffer for inner `AppPayload` envelopes used by `MsgRelay`.
    inner_buf: Vec<u8>,
}

impl<T: Transport, C: Clock> std::fmt::Debug for Mesh<T, C> {
    /// Format the local peer id, join state, and direct-link count.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mesh")
            .field("peer_id", &self.config.peer_id)
            .field("joined", &self.joined)
            .field("direct", &self.direct.len())
            .finish_non_exhaustive()
    }
}

impl<T, C> Mesh<T, C>
where
    T: Transport,
    C: Clock + Clone + 'static,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as PeerSession>::Channel: 'static,
{
    /// Connect to signaling, advertise, list peers, and wait for `PeerList`.
    ///
    /// Returns after the server accepts the advertisement and the first peer
    /// list arrives. Direct links, gossip, and relays advance later, when the
    /// caller drives [`Self::next_event`]. The first event from
    /// [`Self::next_event`] is [`Event::Joined`]. `signer` and `verifier`
    /// provide Ed25519 operations without transferring key ownership to mesh.
    ///
    /// # Errors
    ///
    /// Returns [`Error::JoinRejected`] when the server rejects the
    /// advertisement, [`Error::InvalidConfig`] if the signer identity does not
    /// match `config.peer_id`, [`Error::Entropy`] if a process incarnation
    /// cannot be generated, or an authentication, transport, or protocol
    /// error if an operation fails.
    pub async fn join<S, V>(
        transport: T,
        clock: C,
        config: MeshConfig,
        signer: S,
        verifier: V,
    ) -> Result<Self>
    where
        S: Signer + 'static,
        V: Verifier + 'static,
    {
        config.validate()?;
        if signer.peer_id() != config.peer_id {
            return Err(Error::InvalidConfig(
                "signer peer id must equal the configured peer id",
            ));
        }
        let mut incarnation = vec![0; 16];
        getrandom::getrandom(&mut incarnation).map_err(|_| Error::Entropy)?;
        let signaling = Shared::new(transport.connect_signaling(&config.signaling_url).await?);
        let mut mesh = Self {
            transport,
            clock,
            config,
            signer: Box::new(signer),
            verifier: Box::new(verifier),
            signaling: Some(Shared::clone(&signaling)),
            signaling_recv: Some(signaling_recv_fut(Shared::clone(&signaling))),
            signaling_open: true,
            joined: false,
            closed: false,
            next_msg_id: 1,
            roster: BTreeSet::new(),
            links: BTreeMap::new(),
            direct: BTreeSet::new(),
            graph: Graph::default(),
            topology: BTreeMap::new(),
            retired_incarnations: BTreeMap::new(),
            incarnation,
            topology_revision: 0,
            keys: BTreeMap::new(),
            seen: SeenCache::default(),
            events: VecDeque::new(),
            next_gossip: 0,
            next_advertise: 0,
            next_list: 0,
            advertised: false,
            timer: None,
            timer_deadline: None,
            send_buf: Vec::with_capacity(1024),
            inner_buf: Vec::with_capacity(1024),
        };
        mesh.keys
            .insert(mesh.config.peer_id, mesh.config.public_key);
        mesh.publish_local_topology(true).await?;
        mesh.send_advertise().await?;
        loop {
            mesh.drive_once().await?;
            if mesh.joined {
                return Ok(mesh);
            }
            if mesh.closed {
                let rejected = mesh.events.iter().find_map(|event| match event {
                    Event::JoinRejected(reason) => Some(Error::JoinRejected(*reason)),
                    _ => None,
                });
                return Err(rejected.unwrap_or(Error::Closed));
            }
        }
    }

    /// Local peer id.
    #[must_use]
    pub fn local_id(&self) -> PeerId {
        self.config.peer_id
    }

    /// Current status of `peer`, if the mesh knows that id.
    #[must_use]
    pub fn status(&self, peer: PeerId) -> Option<PeerStatus> {
        self.links.get(&peer).map(|link| link.status)
    }

    /// Known remote peers and their status.
    pub fn peers(&self) -> impl Iterator<Item = (PeerId, PeerStatus)> + '_ {
        self.links.iter().map(|(id, link)| (*id, link.status))
    }

    /// Known undirected mesh edges from this peer's direct links and gossip.
    ///
    /// This is a local topology view and may lag other peers. Each edge is
    /// returned once in stable peer-id order.
    #[must_use]
    pub fn topology_edges(&self) -> Vec<(PeerId, PeerId)> {
        self.graph.edges()
    }

    /// Signed topology claims known locally, including stale claims for display.
    #[must_use]
    pub fn topology(&self) -> Vec<PeerTopology> {
        self.topology
            .values()
            .map(|record| record.snapshot.clone())
            .collect()
    }

    /// Shortest route from the local peer to `destination`, including both
    /// endpoints, using this peer's current gossip-derived topology.
    ///
    /// This route is local knowledge and may change as links and gossip change.
    #[must_use]
    pub fn route_to(&self, destination: PeerId) -> Option<Vec<PeerId>> {
        self.graph.path(self.config.peer_id, destination)
    }

    /// Wait for the next event for the layer above.
    ///
    /// This also drives signaling, handshakes, channel I/O, gossip, and
    /// timeouts. Call it in a loop for as long as the mesh should stay live.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Closed`] after [`Self::leave`] or a fatal signaling
    /// failure. Returns a protocol or transport error if I/O fails.
    pub async fn next_event(&mut self) -> Result<Event> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Ok(event);
            }
            if self.closed {
                return Err(Error::Closed);
            }
            self.drive_once().await?;
        }
    }

    /// Send opaque application bytes to `dest`.
    ///
    /// Direct peers receive `AppPayload` on `sg`. Relayed peers receive the
    /// same origin-signed payload wrapped in a hop-signed `MsgRelay`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unreachable`] or [`Error::NotReady`] when `dest` is not
    /// [`PeerStatus::Direct`] or [`PeerStatus::Relayed`]. Returns
    /// [`Error::PayloadTooLarge`] if the encoded frame exceeds
    /// [`protocol::MAX_FRAME_BYTES`], or [`Error::Authentication`] if local
    /// signing fails. If an established channel reports closed, the mesh
    /// updates that peer's reachability and schedules a connection retry.
    pub async fn send(&mut self, dest: PeerId, payload: &[u8]) -> Result<()> {
        if self.closed {
            return Err(Error::Closed);
        }
        let status = self
            .links
            .get(&dest)
            .map(|link| link.status)
            .ok_or(Error::Unreachable(dest))?;
        let (hop, result) = match status {
            PeerStatus::Direct => (dest, self.send_app(dest, dest, payload).await),
            PeerStatus::Relayed => {
                let hop = self
                    .graph
                    .next_hop(self.config.peer_id, dest)
                    .ok_or(Error::Unreachable(dest))?;
                (hop, self.send_relayed(dest, payload).await)
            }
            PeerStatus::Unreachable => return Err(Error::Unreachable(dest)),
            _ => return Err(Error::NotReady(dest)),
        };
        if matches!(&result, Err(Error::Transport(transport::Error::Closed))) {
            self.fail_peer(hop, true).await?;
        }
        result
    }

    /// Leave the room, close signaling, and close every session.
    ///
    /// # Errors
    ///
    /// Returns a transport error if a close call fails. Closing an already
    /// closed mesh succeeds.
    pub async fn leave(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        if self.signaling_open
            && let Some(signaling) = self.signaling.as_ref()
        {
            let _ = signaling.close().await;
        }
        self.signaling_open = false;
        self.signaling = None;
        self.signaling_recv = None;
        self.timer = None;
        self.timer_deadline = None;
        let peers = snapshot_link_ids(&self.links);
        for peer in peers.iter() {
            self.close_link(peer).await?;
        }
        self.closed = true;
        Ok(())
    }

    /// Allocate the next envelope message id.
    fn take_msg_id(&mut self) -> u64 {
        let id = self.next_msg_id;
        self.next_msg_id = self.next_msg_id.saturating_add(1);
        id
    }

    /// Sign a mesh envelope without its signature field.
    fn sign_envelope(&self, envelope: &Envelope) -> Result<Vec<u8>> {
        let signature = self
            .signer
            .sign(&signature_message(envelope))
            .map_err(Error::Authentication)?;
        if signature.len() != SIGNATURE_BYTES {
            return Err(Error::Authentication(SignatureError::new(
                "signer returned an invalid Ed25519 signature length",
            )));
        }
        Ok(signature)
    }

    /// Verify a mesh envelope signature against `signer`.
    fn verify_envelope(&self, envelope: &Envelope, signer: PeerId) -> Result<bool> {
        self.verify_bytes(signer, &signature_message(envelope), &envelope.signature)
    }

    /// Sign a domain-separated message and validate the Ed25519 signature size.
    fn sign_bytes(&self, message: &[u8]) -> Result<Vec<u8>> {
        let signature = self.signer.sign(message).map_err(Error::Authentication)?;
        if signature.len() != SIGNATURE_BYTES {
            return Err(Error::Authentication(SignatureError::new(
                "signer returned an invalid Ed25519 signature length",
            )));
        }
        Ok(signature)
    }

    /// Verify a domain-separated message against a peer identity.
    fn verify_bytes(&self, signer: PeerId, message: &[u8], signature: &[u8]) -> Result<bool> {
        if signature.len() != SIGNATURE_BYTES {
            return Ok(false);
        }
        self.verifier
            .verify(signer, message, signature)
            .map_err(Error::Authentication)
    }

    /// Send `Advertise` for the configured room and local identity.
    async fn send_advertise(&mut self) -> Result<()> {
        let advertise = envelope(
            self.config.peer_id,
            None,
            self.take_msg_id(),
            envelope::Body::Advertise(Advertise {
                room_id: self.config.room_id.clone(),
                peer_id: self.config.peer_id.to_vec(),
                public_key: self.config.public_key.to_vec(),
            }),
        );
        self.send_signaling(&advertise).await
    }

    /// Ask the server for the live peers in the configured room.
    async fn send_list_peers(&mut self) -> Result<()> {
        let list = envelope(
            self.config.peer_id,
            None,
            self.take_msg_id(),
            envelope::Body::ListPeers(ListPeers {
                room_id: self.config.room_id.clone(),
            }),
        );
        self.send_signaling(&list).await
    }

    /// Re-advertise so the server keeps this peer on the live map.
    async fn refresh_presence(&mut self) -> Result<()> {
        if !self.signaling_open {
            return Ok(());
        }
        self.send_advertise().await?;
        Ok(())
    }

    /// Encode and send one signaling envelope.
    async fn send_signaling(&mut self, envelope: &Envelope) -> Result<()> {
        encode_signaling_into(envelope, &mut self.send_buf)?;
        let signaling = self.signaling.as_ref().ok_or(Error::Closed)?;
        signaling.send(&self.send_buf).await?;
        Ok(())
    }

    /// Send a Direct `AppPayload` frame to `hop` addressed to `dest`.
    async fn send_app(&mut self, hop: PeerId, dest: PeerId, payload: &[u8]) -> Result<()> {
        let msg_id = self.take_msg_id();
        let unsigned = envelope(
            self.config.peer_id,
            Some(dest),
            msg_id,
            envelope::Body::AppPayload(AppPayload {
                payload: payload.to_vec(),
            }),
        );
        let signature = self.sign_envelope(&unsigned)?;
        encode_app_mesh_into(
            self.config.peer_id,
            dest,
            msg_id,
            payload,
            &signature,
            &mut self.send_buf,
        )?;
        self.send_mesh_buf(hop).await
    }

    /// Wrap application bytes in `MsgRelay` and send them toward `dest`.
    async fn send_relayed(&mut self, dest: PeerId, payload: &[u8]) -> Result<()> {
        let inner_msg_id = self.take_msg_id();
        let inner = envelope(
            self.config.peer_id,
            Some(dest),
            inner_msg_id,
            envelope::Body::AppPayload(AppPayload {
                payload: payload.to_vec(),
            }),
        );
        let inner_signature = self.sign_envelope(&inner)?;
        encode_app_envelope_into(
            self.config.peer_id,
            dest,
            inner_msg_id,
            payload,
            &inner_signature,
            &mut self.inner_buf,
        );
        let hop = self
            .graph
            .next_hop(self.config.peer_id, dest)
            .ok_or(Error::Unreachable(dest))?;
        let msg_id = self.take_msg_id();
        let unsigned = envelope(
            self.config.peer_id,
            Some(hop),
            msg_id,
            envelope::Body::MsgRelay(MsgRelay {
                origin: self.config.peer_id.to_vec(),
                dest: dest.to_vec(),
                ttl: MSG_RELAY_TTL,
                payload: self.inner_buf.clone(),
            }),
        );
        let signature = self.sign_envelope(&unsigned)?;
        encode_msg_relay_mesh_into(
            &MsgRelayFrame {
                from: self.config.peer_id,
                to: hop,
                msg_id,
                signature: &signature,
                origin: self.config.peer_id,
                dest,
                ttl: MSG_RELAY_TTL,
                inner: &self.inner_buf,
            },
            &mut self.send_buf,
        )?;
        self.send_mesh_buf(hop).await
    }

    /// Encode `envelope` as a mesh frame and send it to `hop`.
    async fn send_mesh(&mut self, hop: PeerId, envelope: &Envelope) -> Result<()> {
        encode_mesh_into(envelope, &mut self.send_buf)?;
        self.send_mesh_buf(hop).await
    }

    /// Send [`Self::send_buf`] on the open channel to `hop`.
    async fn send_mesh_buf(&self, hop: PeerId) -> Result<()> {
        let channel = self
            .links
            .get(&hop)
            .and_then(|link| link.channel.as_ref())
            .ok_or(Error::Unreachable(hop))?;
        channel.send(&self.send_buf).await?;
        Ok(())
    }

    /// Check timeouts, then wait for the next I/O or timer and apply it.
    async fn drive_once(&mut self) -> Result<()> {
        self.check_timeouts().await?;
        if !self.events.is_empty() {
            return Ok(());
        }
        match self.wait_for_io().await {
            Wake::Signaling(Ok(SignalingMessage::Binary(bytes))) => {
                self.restart_signaling_recv();
                self.handle_signaling_bytes(&bytes).await?;
            }
            Wake::Signaling(Ok(SignalingMessage::Closed) | Err(_)) => {
                self.signaling_open = false;
                self.signaling_recv = None;
                if self.joined {
                    self.events.push_back(Event::SignalingClosed);
                } else {
                    self.closed = true;
                }
            }
            Wake::Channel { peer, frame } => {
                self.restart_channel_recv(peer);
                self.handle_channel_frame(peer, frame).await?;
            }
            Wake::HandshakeOut { peer, message } => {
                if let Some(message) = message {
                    self.forward_local_handshake(peer, message).await?;
                }
            }
            Wake::HandshakeDone {
                peer,
                session,
                result,
            } => {
                self.finish_handshake(peer, session, result).await?;
            }
            Wake::Timer => {}
        }
        Ok(())
    }

    /// Start the next signaling receive after a message arrives.
    fn restart_signaling_recv(&mut self) {
        if let Some(signaling) = self.signaling.as_ref() {
            self.signaling_recv = Some(signaling_recv_fut(Shared::clone(signaling)));
        }
    }

    /// Start the next channel receive for `peer` if the channel is still open.
    fn restart_channel_recv(&mut self, peer: PeerId) {
        if let Some(link) = self.links.get_mut(&peer) {
            if let Some(channel) = link.channel.as_ref() {
                link.recv = Some(channel_recv_fut(Shared::clone(channel)));
            } else {
                link.recv = None;
            }
        }
    }

    /// Wait until signaling, a channel, a handshake, or a timer is ready.
    async fn wait_for_io(&mut self) -> Wake<T> {
        self.wait_poll().await
    }

    /// Poll stored futures and the next timer until one is ready.
    async fn wait_poll(&mut self) -> Wake<T> {
        std::future::poll_fn(|cx| {
            if let Some(fut) = self.signaling_recv.as_mut()
                && let std::task::Poll::Ready(message) = fut.as_mut().poll(cx)
            {
                return std::task::Poll::Ready(Wake::Signaling(message));
            }

            for (peer, link) in &mut self.links {
                let peer = *peer;
                if let Some(fut) = link.recv.as_mut()
                    && let std::task::Poll::Ready(frame) = fut.as_mut().poll(cx)
                {
                    return std::task::Poll::Ready(Wake::Channel { peer, frame });
                }
                if let Some(handshake) = link.handshake.as_mut()
                    && handshake.completed.is_none()
                    && let std::task::Poll::Ready(done) = handshake.future.as_mut().poll(cx)
                {
                    handshake.completed = Some(done);
                }
                let outbound_ready =
                    link.handshake.as_mut().and_then(|handshake| {
                        match handshake.handle.outbound.poll_next_unpin(cx) {
                            std::task::Poll::Ready(message) => Some(message),
                            std::task::Poll::Pending => None,
                        }
                    });
                if let Some(Some(message)) = outbound_ready {
                    return std::task::Poll::Ready(Wake::HandshakeOut {
                        peer,
                        message: Some(message),
                    });
                }
                let finished = link.handshake.as_ref().is_some_and(|handshake| {
                    handshake.completed.is_some() && outbound_ready == Some(None)
                });
                if finished
                    && let Some(handshake) = link.handshake.take()
                    && let Some((session, result)) = handshake.completed
                {
                    return std::task::Poll::Ready(Wake::HandshakeDone {
                        peer,
                        session,
                        result,
                    });
                }
            }

            let deadline = self.next_deadline();
            if self.clock.now_ms() >= deadline {
                self.timer = None;
                self.timer_deadline = None;
                return std::task::Poll::Ready(Wake::Timer);
            }

            if self.timer_deadline != Some(deadline) {
                let clock = self.clock.clone();
                self.timer = Some(Box::pin(async move {
                    clock.sleep_until(deadline).await;
                }));
                self.timer_deadline = Some(deadline);
            }
            if let Some(timer) = self.timer.as_mut()
                && timer.as_mut().poll(cx).is_ready()
            {
                self.timer = None;
                self.timer_deadline = None;
                return std::task::Poll::Ready(Wake::Timer);
            }
            std::task::Poll::Pending
        })
        .await
    }

    /// Earliest gossip, topology lease, advertise, list, ICE, Hello, or retry deadline.
    fn next_deadline(&self) -> u64 {
        let mut deadline = self.next_gossip;
        if deadline == 0 {
            deadline = self.clock.now_ms().saturating_add(GOSSIP_INTERVAL_MS);
        }
        let advertise = if self.next_advertise == 0 {
            self.clock.now_ms().saturating_add(SIGNALING_ADVERTISE_MS)
        } else {
            self.next_advertise
        };
        deadline = deadline.min(advertise);
        let list = if self.next_list == 0 {
            self.clock.now_ms().saturating_add(SIGNALING_LIST_MS)
        } else {
            self.next_list
        };
        deadline = deadline.min(list);
        for link in self.links.values() {
            for value in [link.ice_deadline, link.hello_deadline, link.retry_at]
                .into_iter()
                .flatten()
            {
                deadline = deadline.min(value);
            }
        }
        for record in self.topology.values() {
            if record.snapshot.peer_id != self.config.peer_id && !record.snapshot.stale {
                deadline = deadline.min(
                    record
                        .snapshot
                        .last_updated_ms
                        .saturating_add(TOPOLOGY_LEASE_MS),
                );
            }
        }
        deadline
    }

    /// Fire due gossip, presence, list, ICE, Hello, and retry timers.
    async fn check_timeouts(&mut self) -> Result<()> {
        let now = self.clock.now_ms();
        if self.expire_topology(now) {
            self.rebuild_graph();
            self.recompute_reachability();
            self.publish_local_topology(false).await?;
        }
        if self.next_gossip == 0 {
            self.next_gossip = now.saturating_add(GOSSIP_INTERVAL_MS);
        } else if now >= self.next_gossip {
            self.dump_self_announce().await?;
            self.next_gossip = now.saturating_add(GOSSIP_INTERVAL_MS);
        }
        if self.next_advertise == 0 {
            self.next_advertise = now.saturating_add(SIGNALING_ADVERTISE_MS);
        } else if now >= self.next_advertise {
            self.refresh_presence().await?;
            self.next_advertise = now.saturating_add(SIGNALING_ADVERTISE_MS);
        }
        if self.next_list == 0 {
            self.next_list = now.saturating_add(SIGNALING_LIST_MS);
        } else if now >= self.next_list {
            if self.signaling_open && self.advertised {
                self.send_list_peers().await?;
            }
            self.next_list = now.saturating_add(SIGNALING_LIST_MS);
        }

        let peers = snapshot_link_ids(&self.links);
        for peer in peers.iter() {
            let (ice_due, hello_due, retry_due, status) = {
                let Some(link) = self.links.get(&peer) else {
                    continue;
                };
                (
                    link.ice_deadline.is_some_and(|at| now >= at),
                    link.hello_deadline.is_some_and(|at| now >= at),
                    link.retry_at.is_some_and(|at| now >= at),
                    link.status,
                )
            };
            if ice_due || hello_due {
                self.fail_peer(peer, true).await?;
            } else if retry_due && matches!(status, PeerStatus::Relayed | PeerStatus::Unreachable) {
                if let Some(link) = self.links.get_mut(&peer) {
                    link.retry_at = None;
                    link.status = PeerStatus::Signaling;
                    link.ice_deadline = Some(now.saturating_add(ICE_TIMEOUT_MS));
                }
                self.maybe_start_handshake(peer).await?;
            }
        }
        Ok(())
    }

    /// Decode one signaling envelope and apply advertise, list, or dial-path bodies.
    ///
    /// Decode failure closes signaling. Server-originated bodies with a
    /// non-empty `from` are dropped. `RejectDial` and `HandshakeError` fail
    /// the local handshake toward the sender without echoing an error.
    async fn handle_signaling_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        let Ok(envelope) = decode_signaling(bytes) else {
            self.close_signaling().await;
            return Ok(());
        };
        let Some(body) = envelope.body.clone() else {
            self.close_signaling().await;
            return Ok(());
        };
        match body {
            envelope::Body::AdvertiseOk(_) => {
                if !envelope.from.is_empty() {
                    return Ok(());
                }
                if !self.advertised {
                    self.advertised = true;
                    self.send_list_peers().await?;
                }
            }
            envelope::Body::AdvertiseReject(reject) => {
                let reason = protocol::v1::AdvertiseRejectReason::try_from(reject.reason)
                    .unwrap_or(protocol::v1::AdvertiseRejectReason::AdvertiseRejectUnknown);
                self.events.push_back(Event::JoinRejected(reason));
                self.closed = true;
                self.close_signaling().await;
            }
            envelope::Body::PeerList(list) => {
                if !envelope.from.is_empty() {
                    return Ok(());
                }
                let mut peers = Vec::new();
                self.roster.clear();
                self.roster.insert(self.config.peer_id);
                for info in list.peers {
                    if let Some(peer) = parse_peer_info(&info) {
                        if peer == self.config.peer_id {
                            continue;
                        }
                        self.roster.insert(peer);
                        peers.push(peer);
                        self.remember_peer(peer).await?;
                    }
                }
                if !self.joined {
                    self.joined = true;
                    self.events.push_back(Event::Joined { peers });
                }
            }
            envelope::Body::Dial(dial) => {
                let Some(from) = self.signaling_from(&envelope) else {
                    return Ok(());
                };
                let message = dial_to_handshake(dial)?;
                self.deliver_handshake(from, message).await?;
            }
            envelope::Body::AcceptDial(accept) => {
                let Some(from) = self.signaling_from(&envelope) else {
                    return Ok(());
                };
                let message = accept_to_handshake(accept)?;
                self.deliver_handshake(from, message).await?;
            }
            envelope::Body::Candidate(candidate) => {
                let Some(from) = self.signaling_from(&envelope) else {
                    return Ok(());
                };
                self.deliver_handshake(from, candidate_to_handshake(candidate))
                    .await?;
            }
            envelope::Body::Finish(_) => {
                let Some(from) = self.signaling_from(&envelope) else {
                    return Ok(());
                };
                self.deliver_handshake(from, finish_to_handshake()).await?;
            }
            envelope::Body::RejectDial(_) | envelope::Body::HandshakeError(_) => {
                let Some(from) = self.signaling_from(&envelope) else {
                    return Ok(());
                };
                if self.links.contains_key(&from) {
                    self.fail_peer(from, false).await?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Decode one `sg` frame from `peer` and apply Hello, gossip, relay, or payload.
    async fn handle_channel_frame(
        &mut self,
        peer: PeerId,
        frame: transport::Result<Option<Vec<u8>>>,
    ) -> Result<()> {
        let Ok(Some(bytes)) = frame else {
            self.fail_peer(peer, true).await?;
            return Ok(());
        };
        let Ok(envelope) = decode_mesh(&bytes) else {
            self.fail_peer(peer, true).await?;
            return Ok(());
        };
        let Ok(from) = PeerId::from_slice(&envelope.from) else {
            self.fail_peer(peer, true).await?;
            return Ok(());
        };
        if from != peer {
            self.fail_peer(peer, true).await?;
            return Ok(());
        }
        if envelope.from.len() == PEER_ID_BYTES
            && self
                .seen
                .hop_seen(from, envelope.msg_id, self.clock.now_ms())
        {
            return Ok(());
        }
        if envelope.body.is_none() {
            self.fail_peer(peer, true).await?;
            return Ok(());
        }

        let status = self
            .links
            .get(&peer)
            .map_or(PeerStatus::Unreachable, |link| link.status);
        if status != PeerStatus::Direct {
            if let Some(envelope::Body::Hello(hello)) = envelope.body {
                self.handle_hello(peer, hello).await?;
            }
            return Ok(());
        }

        let requires_signature = matches!(
            envelope.body.as_ref(),
            Some(envelope::Body::AppPayload(_) | envelope::Body::MsgRelay(_))
        );
        if requires_signature
            && (envelope.to.as_slice() != self.config.peer_id.as_bytes()
                || !self.verify_envelope(&envelope, peer)?)
        {
            self.fail_peer(peer, true).await?;
            return Ok(());
        }

        match envelope.body {
            Some(envelope::Body::PeerAnnounce(announce)) => {
                self.handle_announce(peer, announce).await?;
            }
            Some(envelope::Body::PeerGone(gone)) => {
                self.handle_gone(peer, &gone).await?;
            }
            Some(envelope::Body::IceRelay(relay)) => {
                self.handle_ice_relay(peer, relay).await?;
            }
            Some(envelope::Body::MsgRelay(relay)) => {
                self.handle_msg_relay(peer, relay).await?;
            }
            Some(envelope::Body::AppPayload(payload)) => {
                self.events.push_back(Event::Payload {
                    from: peer,
                    bytes: payload.payload,
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// Validate a remote `Hello` against identity and the session DTLS fingerprint.
    async fn handle_hello(&mut self, peer: PeerId, hello: Hello) -> Result<()> {
        if hello.protocol_version != PROTOCOL_VERSION
            || hello.peer_id != hello.public_key
            || hello.peer_id.as_slice() != peer.as_bytes()
        {
            self.fail_peer(peer, true).await?;
            return Ok(());
        }
        let remote = {
            let Some(session) = self.links.get(&peer).and_then(|link| link.session.as_ref()) else {
                self.fail_peer(peer, true).await?;
                return Ok(());
            };
            session.remote_fingerprint().await
        };
        let Ok(remote) = remote else {
            self.fail_peer(peer, true).await?;
            return Ok(());
        };
        if hello.dtls_fingerprint != remote.as_str() {
            self.fail_peer(peer, true).await?;
            return Ok(());
        }
        if let Some(link) = self.links.get_mut(&peer) {
            link.remote_hello = true;
        }
        self.maybe_complete_hello(peer).await
    }

    /// Mark `peer` Direct once both Hellos and the channel are present.
    async fn maybe_complete_hello(&mut self, peer: PeerId) -> Result<()> {
        let ready = self
            .links
            .get(&peer)
            .is_some_and(|link| link.local_hello && link.remote_hello && link.channel.is_some());
        if !ready {
            return Ok(());
        }
        if self.direct.contains(&peer) {
            return Ok(());
        }
        if let Some(link) = self.links.get_mut(&peer) {
            link.status = PeerStatus::Direct;
            link.ice_deadline = None;
            link.hello_deadline = None;
            link.retry_at = None;
            link.local_offerer = None;
        }
        self.direct.insert(peer);
        self.rebuild_graph();
        self.recompute_reachability();
        self.events.push_back(Event::PeerDirect(peer));
        self.announce_after_hello(peer).await?;
        Ok(())
    }

    /// Send the local snapshot and cached signed snapshots to a new neighbor.
    async fn announce_after_hello(&mut self, peer: PeerId) -> Result<()> {
        self.publish_local_topology(true).await?;
        let cached: Vec<PeerAnnounce> = self
            .topology
            .values()
            .filter(|record| {
                record.snapshot.peer_id != self.config.peer_id
                    && !record.snapshot.stale
                    && !record.signature.is_empty()
            })
            .map(|record| announce_from_record(&record.snapshot, &record.signature))
            .collect();
        for announce in cached {
            self.send_announce_to(peer, announce).await?;
        }
        Ok(())
    }

    /// Periodically refresh the local snapshot so remote leases remain live.
    async fn dump_self_announce(&mut self) -> Result<()> {
        self.publish_local_topology(true).await
    }

    /// Publish a fresh local snapshot when forced or when its claims changed.
    async fn publish_local_topology(&mut self, force: bool) -> Result<()> {
        let subject = self.config.peer_id;
        let neighbors = self.direct_list();
        let reachable_peers = self.reachable_list();
        let changed = self.topology.get(&subject).is_none_or(|record| {
            record.snapshot.incarnation != self.incarnation
                || record.snapshot.neighbors != neighbors
                || record.snapshot.reachable_peers != reachable_peers
                || record.snapshot.stale
        });
        if !force && !changed {
            return Ok(());
        }
        let had_snapshot = self.topology.contains_key(&subject);
        self.topology_revision = self
            .topology_revision
            .checked_add(1)
            .ok_or(Error::Protocol("topology revision exhausted"))?;
        let mut announce = PeerAnnounce {
            subject_id: subject.to_vec(),
            subject_key: self.config.public_key.to_vec(),
            neighbors: neighbors.iter().map(|id| id.to_vec()).collect(),
            incarnation: self.incarnation.clone(),
            revision: self.topology_revision,
            reachable_peers: reachable_peers.iter().map(|id| id.to_vec()).collect(),
            signature: Vec::new(),
        };
        announce.signature = self.sign_bytes(&topology_announce_signature_message(&announce))?;
        let now = self.clock.now_ms();
        self.topology.insert(
            subject,
            TopologyRecord {
                snapshot: PeerTopology {
                    peer_id: subject,
                    incarnation: self.incarnation.clone(),
                    revision: self.topology_revision,
                    neighbors,
                    reachable_peers,
                    last_updated_ms: now,
                    stale: false,
                },
                signature: announce.signature.clone(),
            },
        );
        if changed && had_snapshot {
            self.events.push_back(Event::TopologyUpdated(subject));
        }
        let targets: Vec<PeerId> = self.direct.iter().copied().collect();
        for target in targets {
            self.send_announce_to(target, announce.clone()).await?;
        }
        Ok(())
    }

    /// Sign a versioned removal of one local direct edge.
    async fn publish_peer_gone(&mut self, subject: PeerId) -> Result<()> {
        self.topology_revision = self
            .topology_revision
            .checked_add(1)
            .ok_or(Error::Protocol("topology revision exhausted"))?;
        let mut gone = PeerGone {
            origin_id: self.config.peer_id.to_vec(),
            origin_key: self.config.public_key.to_vec(),
            subject_id: subject.to_vec(),
            incarnation: self.incarnation.clone(),
            revision: self.topology_revision,
            signature: Vec::new(),
        };
        gone.signature = self.sign_bytes(&topology_gone_signature_message(&gone))?;
        if let Some(record) = self.topology.get_mut(&self.config.peer_id) {
            record.snapshot.revision = self.topology_revision;
            record.snapshot.last_updated_ms = self.clock.now_ms();
            record.snapshot.stale = false;
            record.snapshot.neighbors.retain(|peer| *peer != subject);
            record.snapshot.reachable_peers.clear();
            record.signature.clear();
        }
        let targets: Vec<PeerId> = self.direct.iter().copied().collect();
        for target in targets {
            let body = envelope(
                self.config.peer_id,
                Some(target),
                self.take_msg_id(),
                envelope::Body::PeerGone(gone.clone()),
            );
            self.send_mesh(target, &body).await?;
        }
        Ok(())
    }

    /// Send one origin-signed announce body to a Direct peer.
    async fn send_announce_to(&mut self, dest: PeerId, announce: PeerAnnounce) -> Result<()> {
        let body = envelope(
            self.config.peer_id,
            Some(dest),
            self.take_msg_id(),
            envelope::Body::PeerAnnounce(announce),
        );
        self.send_mesh(dest, &body).await
    }

    /// Verify, store, apply, and forward a versioned topology snapshot.
    async fn handle_announce(&mut self, from: PeerId, announce: PeerAnnounce) -> Result<()> {
        let Ok(subject) = PeerId::from_slice(&announce.subject_id) else {
            return Ok(());
        };
        let Ok(key) = PeerId::from_slice(&announce.subject_key) else {
            return Ok(());
        };
        if subject == self.config.peer_id
            || subject != key
            || announce.incarnation.len() != 16
            || announce.revision == 0
            || announce.signature.len() != SIGNATURE_BYTES
        {
            return Ok(());
        }
        let mut neighbors = Vec::new();
        for raw in &announce.neighbors {
            let Ok(neighbor) = PeerId::from_slice(raw) else {
                return Ok(());
            };
            if neighbor == subject {
                return Ok(());
            }
            neighbors.push(neighbor);
        }
        neighbors.sort_unstable();
        neighbors.dedup();
        let mut reachable_peers = Vec::new();
        for raw in &announce.reachable_peers {
            let Ok(peer) = PeerId::from_slice(raw) else {
                return Ok(());
            };
            if peer == subject {
                return Ok(());
            }
            reachable_peers.push(peer);
        }
        reachable_peers.sort_unstable();
        reachable_peers.dedup();
        if !self.verify_bytes(
            subject,
            &topology_announce_signature_message(&announce),
            &announce.signature,
        )? {
            return Ok(());
        }
        if !self.accept_topology_version(subject, &announce.incarnation, announce.revision) {
            return Ok(());
        }
        let previous = self.topology.get(&subject).map(|record| &record.snapshot);
        let changed = previous.is_none_or(|snapshot| {
            snapshot.incarnation != announce.incarnation
                || snapshot.neighbors != neighbors
                || snapshot.reachable_peers != reachable_peers
                || snapshot.stale
        });
        self.keys.insert(subject, key);
        self.topology.insert(
            subject,
            TopologyRecord {
                snapshot: PeerTopology {
                    peer_id: subject,
                    incarnation: announce.incarnation.clone(),
                    revision: announce.revision,
                    neighbors: neighbors.clone(),
                    reachable_peers: reachable_peers.clone(),
                    last_updated_ms: self.clock.now_ms(),
                    stale: false,
                },
                signature: announce.signature.clone(),
            },
        );

        let mut learned = neighbors.clone();
        learned.push(subject);
        for id in learned {
            if id != self.config.peer_id && !self.direct.contains(&id) {
                self.remember_peer(id).await?;
            }
        }
        self.rebuild_graph();
        self.recompute_reachability();

        if changed {
            self.events.push_back(Event::TopologyUpdated(subject));
        }
        let targets: Vec<PeerId> = self
            .direct
            .iter()
            .copied()
            .filter(|id| *id != from)
            .collect();
        for target in targets {
            self.send_announce_to(target, announce.clone()).await?;
        }
        self.publish_local_topology(false).await?;
        Ok(())
    }

    /// Verify, store, apply, and forward a versioned edge removal.
    async fn handle_gone(&mut self, from: PeerId, gone: &PeerGone) -> Result<()> {
        let Ok(origin) = PeerId::from_slice(&gone.origin_id) else {
            return Ok(());
        };
        let Ok(key) = PeerId::from_slice(&gone.origin_key) else {
            return Ok(());
        };
        let Ok(subject) = PeerId::from_slice(&gone.subject_id) else {
            return Ok(());
        };
        if origin == self.config.peer_id
            || origin != key
            || origin == subject
            || gone.incarnation.len() != 16
            || gone.revision == 0
            || gone.signature.len() != SIGNATURE_BYTES
            || !self.verify_bytes(
                origin,
                &topology_gone_signature_message(gone),
                &gone.signature,
            )?
        {
            return Ok(());
        }
        if self
            .topology
            .get(&origin)
            .is_none_or(|record| record.snapshot.incarnation != gone.incarnation)
            || !self.accept_topology_version(origin, &gone.incarnation, gone.revision)
        {
            return Ok(());
        }
        let Some(record) = self.topology.get_mut(&origin) else {
            return Ok(());
        };
        record.snapshot.revision = gone.revision;
        record.snapshot.last_updated_ms = self.clock.now_ms();
        record.snapshot.stale = false;
        record.snapshot.neighbors.retain(|peer| *peer != subject);
        record.snapshot.reachable_peers.clear();
        record.signature.clear();
        self.keys.insert(origin, key);
        self.rebuild_graph();
        self.recompute_reachability();
        self.events.push_back(Event::TopologyUpdated(origin));
        let targets: Vec<PeerId> = self
            .direct
            .iter()
            .copied()
            .filter(|id| *id != from)
            .collect();
        for target in targets {
            let body = envelope(
                self.config.peer_id,
                Some(target),
                self.take_msg_id(),
                envelope::Body::PeerGone(gone.clone()),
            );
            self.send_mesh(target, &body).await?;
        }
        self.publish_local_topology(false).await?;
        Ok(())
    }

    /// Deliver a destined ICE handshake, or forward the relay toward `dest`.
    async fn handle_ice_relay(&mut self, from: PeerId, relay: IceRelay) -> Result<()> {
        let Ok(origin) = PeerId::from_slice(&relay.origin) else {
            return Ok(());
        };
        let Ok(dest) = PeerId::from_slice(&relay.dest) else {
            return Ok(());
        };
        let Some(ice) = relay.ice.as_ref() else {
            return Ok(());
        };
        if dest == self.config.peer_id {
            if let ice_relay::Ice::Offer(_) = ice
                && self.config.peer_id < origin
            {
                return Ok(());
            }
            let message = ice_relay_to_handshake(ice.clone());
            self.remember_peer(origin).await?;
            self.deliver_handshake(origin, message).await?;
            return Ok(());
        }
        if relay.ttl <= 1 {
            return Ok(());
        }
        if self
            .seen
            .relay_seen(hash_ice_relay(origin, dest, ice), self.clock.now_ms())
        {
            return Ok(());
        }
        let Some(hop) = self.graph.next_hop(self.config.peer_id, dest) else {
            return Ok(());
        };
        if hop == from {
            return Ok(());
        }
        let mut forwarded = relay;
        forwarded.ttl -= 1;
        let body = envelope(
            self.config.peer_id,
            Some(hop),
            self.take_msg_id(),
            envelope::Body::IceRelay(forwarded),
        );
        self.send_mesh(hop, &body).await
    }

    /// Deliver a destined payload, or forward the relay toward `dest`.
    async fn handle_msg_relay(&mut self, from: PeerId, relay: MsgRelay) -> Result<()> {
        let Ok(origin) = PeerId::from_slice(&relay.origin) else {
            return Ok(());
        };
        let Ok(dest) = PeerId::from_slice(&relay.dest) else {
            return Ok(());
        };
        if dest == self.config.peer_id {
            let Ok(inner) = Envelope::decode(relay.payload.as_slice()) else {
                return Ok(());
            };
            if inner.version != PROTOCOL_VERSION
                || inner.from.as_slice() != origin.as_bytes()
                || inner.to.as_slice() != dest.as_bytes()
            {
                return Ok(());
            }
            if !matches!(inner.body.as_ref(), Some(envelope::Body::AppPayload(_)))
                || !self.verify_envelope(&inner, origin)?
            {
                return Ok(());
            }
            let Some(envelope::Body::AppPayload(payload)) = inner.body else {
                return Ok(());
            };
            self.events.push_back(Event::Payload {
                from: origin,
                bytes: payload.payload,
            });
            return Ok(());
        }
        if relay.ttl <= 1 {
            return Ok(());
        }
        if self.graph.next_hop(self.config.peer_id, dest).is_none()
            && !self.links.contains_key(&dest)
        {
            return Ok(());
        }
        if self.seen.relay_seen(
            hash_msg_relay(origin, dest, &relay.payload),
            self.clock.now_ms(),
        ) {
            return Ok(());
        }
        let Some(hop) = self.graph.next_hop(self.config.peer_id, dest) else {
            return Ok(());
        };
        if hop == from {
            return Ok(());
        }
        let mut forwarded = relay;
        forwarded.ttl -= 1;
        let mut body = envelope(
            self.config.peer_id,
            Some(hop),
            self.take_msg_id(),
            envelope::Body::MsgRelay(forwarded),
        );
        body.signature = self.sign_envelope(&body)?;
        self.send_mesh(hop, &body).await
    }

    /// Record `peer` and start a handshake when a path exists.
    async fn remember_peer(&mut self, peer: PeerId) -> Result<()> {
        let now = self.clock.now_ms();
        let link = self.links.entry(peer).or_insert_with(Link::new);
        if self.graph.has_path(self.config.peer_id, peer) && link.status != PeerStatus::Direct {
            link.status = PeerStatus::Relayed;
        }
        let waiting_retry = link.retry_at.is_some();
        if !waiting_retry && link.ice_deadline.is_none() && link.status != PeerStatus::Direct {
            link.ice_deadline = Some(now.saturating_add(ICE_TIMEOUT_MS));
        }
        self.maybe_start_handshake(peer).await
    }

    /// Prefer dial signaling when the peer is listed; otherwise use `IceRelay`.
    fn choose_path(&self, peer: PeerId) -> Option<HandshakePath> {
        if self.signaling_open && self.roster.contains(&peer) {
            Some(HandshakePath::Dial)
        } else if self.graph.has_path(self.config.peer_id, peer) {
            Some(HandshakePath::IceRelay)
        } else {
            None
        }
    }

    /// Start ICE when the peer is not Direct and no handshake or retry is pending.
    ///
    /// During initial join, either side may offer so a restarted higher-id peer
    /// can immediately reconnect. For later retries, the smaller peer offers.
    async fn maybe_start_handshake(&mut self, peer: PeerId) -> Result<()> {
        let status = self
            .links
            .get(&peer)
            .map_or(PeerStatus::Signaling, |link| link.status);
        if !matches!(
            status,
            PeerStatus::Signaling | PeerStatus::Unreachable | PeerStatus::Relayed
        ) {
            return Ok(());
        }
        if self.links.get(&peer).is_some_and(|link| {
            link.handshake.is_some()
                || link.channel.is_some()
                || link.retry_at.is_some_and(|at| self.clock.now_ms() < at)
        }) {
            return Ok(());
        }
        let Some(path) = self.choose_path(peer) else {
            return Ok(());
        };
        if self.joined && self.config.peer_id > peer {
            // Answerer waits for the offer, but still opens the session so the
            // backend can accept it as soon as it arrives.
            if self
                .links
                .get(&peer)
                .is_some_and(|link| !link.pending_handshake.is_empty())
            {
                self.start_handshake(peer, false, path).await?;
            }
            return Ok(());
        }
        self.start_handshake(peer, true, path).await
    }

    /// Open a session and spawn the offerer or answerer handshake future.
    async fn start_handshake(
        &mut self,
        peer: PeerId,
        offerer: bool,
        path: HandshakePath,
    ) -> Result<()> {
        let session = self.transport.open_session(&self.config.rtc).await?;
        let (port, handle) = ChannelPort::pair();
        let pending = self
            .links
            .get_mut(&peer)
            .map(|link| std::mem::take(&mut link.pending_handshake))
            .unwrap_or_default();
        for message in pending {
            let _ = handle.inbound.unbounded_send(message);
        }
        let future: HandshakeFut<T::Session> = if offerer {
            Box::pin(async move {
                let mut port = port;
                let result = session.offer(&mut port).await;
                (session, result)
            })
        } else {
            Box::pin(async move {
                let mut port = port;
                let result = session.answer(&mut port).await;
                (session, result)
            })
        };
        let now = self.clock.now_ms();
        let link = self.links.entry(peer).or_insert_with(Link::new);
        link.status = if self.graph.has_path(self.config.peer_id, peer) {
            PeerStatus::Relayed
        } else {
            PeerStatus::Ice
        };
        link.retry_at = None;
        link.ice_deadline = Some(now.saturating_add(ICE_TIMEOUT_MS));
        link.local_offerer = Some(offerer);
        link.handshake = Some(HandshakeState {
            handle,
            future,
            path,
            offerer,
            completed: None,
        });
        Ok(())
    }

    /// Queue or start handling a remote handshake message from `from`.
    async fn deliver_handshake(&mut self, from: PeerId, message: HandshakeMessage) -> Result<()> {
        let is_offer = matches!(&message, HandshakeMessage::Offer(_));
        if is_offer {
            let current_offer = self
                .links
                .get(&from)
                .and_then(|link| link.handshake.as_ref())
                .map(|handshake| handshake.offerer)
                .or_else(|| self.links.get(&from).and_then(|link| link.local_offerer));
            let has_channel = self
                .links
                .get(&from)
                .is_some_and(|link| link.channel.is_some());
            if current_offer == Some(true) && self.config.peer_id < from {
                return Ok(());
            }
            let replace = self.direct.contains(&from) || has_channel || current_offer.is_some();
            if replace {
                self.prepare_for_incoming_offer(from).await?;
            }
            self.seen.forget_peer(from);
        }
        // Trailing candidates or a finish that arrive after the channel is up
        // belong to the handshake that already completed. Starting a new
        // handshake for them would reset a live link.
        if !is_offer
            && self
                .links
                .get(&from)
                .is_some_and(|link| link.handshake.is_none() && link.channel.is_some())
        {
            return Ok(());
        }
        self.links.entry(from).or_insert_with(Link::new);
        let started = self
            .links
            .get(&from)
            .is_some_and(|link| link.handshake.is_some());
        if !started {
            if let Some(link) = self.links.get_mut(&from) {
                link.pending_handshake.push(message);
            }
            if is_offer || self.config.peer_id > from {
                let path = self.choose_path(from).unwrap_or(HandshakePath::Dial);
                self.start_handshake(from, false, path).await?;
            }
            return Ok(());
        }
        if let Some(handshake) = self
            .links
            .get(&from)
            .and_then(|link| link.handshake.as_ref())
        {
            let _ = handshake.handle.inbound.unbounded_send(message);
        }
        Ok(())
    }

    /// Replace the current link state before accepting a new offer from `peer`.
    async fn prepare_for_incoming_offer(&mut self, peer: PeerId) -> Result<()> {
        let was_direct = self.direct.remove(&peer);
        self.close_link(peer).await?;
        if let Some(link) = self.links.get_mut(&peer) {
            link.retry_at = None;
            link.ice_deadline = None;
            link.hello_deadline = None;
            link.local_hello = false;
            link.remote_hello = false;
            link.pending_handshake.clear();
            link.status = if self.graph.has_path(self.config.peer_id, peer) {
                PeerStatus::Relayed
            } else {
                PeerStatus::Signaling
            };
        }
        self.rebuild_graph();
        self.recompute_reachability();
        if was_direct {
            self.publish_peer_gone(peer).await?;
            self.publish_local_topology(true).await?;
        }
        Ok(())
    }

    /// Send a local handshake message on the dial path or as `IceRelay`.
    async fn forward_local_handshake(
        &mut self,
        peer: PeerId,
        message: HandshakeMessage,
    ) -> Result<()> {
        let path = self
            .links
            .get(&peer)
            .and_then(|link| link.handshake.as_ref().map(|handshake| handshake.path))
            .or_else(|| self.choose_path(peer))
            .unwrap_or(HandshakePath::Dial);
        match path {
            HandshakePath::Dial if self.signaling_open => {
                let body = envelope(
                    self.config.peer_id,
                    Some(peer),
                    self.take_msg_id(),
                    handshake_to_signaling_body(&message),
                );
                self.send_signaling(&body).await
            }
            _ => {
                let Some(hop) = self.graph.next_hop(self.config.peer_id, peer) else {
                    return Ok(());
                };
                let body = envelope(
                    self.config.peer_id,
                    Some(hop),
                    self.take_msg_id(),
                    envelope::Body::IceRelay(handshake_to_ice_relay(
                        self.config.peer_id,
                        peer,
                        &message,
                    )),
                );
                self.send_mesh(hop, &body).await
            }
        }
    }

    /// Adopt a successful handshake, send local `Hello`, and wait for the remote Hello.
    async fn finish_handshake(
        &mut self,
        peer: PeerId,
        session: T::Session,
        result: transport::Result<<T::Session as PeerSession>::Channel>,
    ) -> Result<()> {
        let Ok(channel) = result else {
            let _ = session.close().await;
            self.fail_peer(peer, true).await?;
            return Ok(());
        };
        if !session.ice_connection_state().await.is_connected() {
            let _ = channel.close().await;
            let _ = session.close().await;
            self.fail_peer(peer, true).await?;
            return Ok(());
        }
        let fingerprint = session.local_fingerprint().await?;
        let shared = Shared::new(channel);
        if let Some(link) = self.links.get_mut(&peer) {
            link.session = Some(session);
            link.channel = Some(Shared::clone(&shared));
            link.recv = Some(channel_recv_fut(shared));
            link.status = if self.graph.has_path(self.config.peer_id, peer) {
                PeerStatus::Relayed
            } else {
                PeerStatus::HelloWait
            };
            link.hello_deadline = Some(self.clock.now_ms().saturating_add(HELLO_TIMEOUT_MS));
            link.local_hello = false;
            link.remote_hello = false;
        }
        let hello = envelope(
            self.config.peer_id,
            Some(peer),
            self.take_msg_id(),
            envelope::Body::Hello(Hello {
                peer_id: self.config.peer_id.to_vec(),
                public_key: self.config.public_key.to_vec(),
                protocol_version: PROTOCOL_VERSION,
                dtls_fingerprint: fingerprint.as_str().to_owned(),
            }),
        );
        self.send_mesh(peer, &hello).await?;
        if let Some(link) = self.links.get_mut(&peer) {
            link.local_hello = true;
        }
        self.maybe_complete_hello(peer).await
    }

    /// Sender of a dial-path envelope addressed to this peer, if the ids parse.
    fn signaling_from(&self, envelope: &Envelope) -> Option<PeerId> {
        let Ok(from) = PeerId::from_slice(&envelope.from) else {
            return None;
        };
        if let Ok(to) = PeerId::from_slice(&envelope.to)
            && to != self.config.peer_id
        {
            return None;
        }
        Some(from)
    }

    /// Mark `peer` failed and close its session.
    ///
    /// When `notify` is true and a signaling handshake is in flight, send
    /// `HandshakeError` first. Inbound reject or error paths pass `false` so
    /// the failure is not echoed.
    async fn fail_peer(&mut self, peer: PeerId, notify: bool) -> Result<()> {
        if notify {
            let status = self.links.get(&peer).map(|link| link.status);
            if self.signaling_open
                && self.roster.contains(&peer)
                && matches!(
                    status,
                    Some(PeerStatus::Ice | PeerStatus::HelloWait | PeerStatus::Signaling)
                )
            {
                let body = envelope(
                    self.config.peer_id,
                    Some(peer),
                    self.take_msg_id(),
                    handshake_error_body(),
                );
                let _ = self.send_signaling(&body).await;
            }
        }
        let was_direct = self.direct.remove(&peer);
        let retry_at = self.clock.now_ms().saturating_add(ICE_RETRY_MS);
        if let Some(link) = self.links.get_mut(&peer) {
            link.ice_deadline = None;
            link.hello_deadline = None;
            link.local_hello = false;
            link.remote_hello = false;
            link.retry_at = Some(retry_at);
        }
        self.close_link(peer).await?;
        self.rebuild_graph();
        self.recompute_reachability();
        if was_direct {
            self.publish_peer_gone(peer).await?;
            self.publish_local_topology(true).await?;
        }
        Ok(())
    }

    /// Drop handshake, channel, and session state for `peer`.
    async fn close_link(&mut self, peer: PeerId) -> Result<()> {
        if let Some(link) = self.links.get_mut(&peer) {
            link.handshake = None;
            link.recv = None;
            link.local_offerer = None;
            if let Some(channel) = link.channel.take() {
                let _ = channel.close().await;
            }
            if let Some(session) = link.session.take() {
                session.close().await?;
            }
        }
        Ok(())
    }

    /// Update each non-Direct peer's status from the currently usable graph.
    fn recompute_reachability(&mut self) {
        let peers = snapshot_link_ids(&self.links);
        for peer in peers.iter() {
            if self.direct.contains(&peer) {
                continue;
            }
            let status = self
                .links
                .get(&peer)
                .map_or(PeerStatus::Unreachable, |link| link.status);
            let link = self.links.get(&peer);
            let next = if self.graph.has_path(self.config.peer_id, peer) {
                PeerStatus::Relayed
            } else if status == PeerStatus::Signaling
                && link.is_some_and(|link| link.handshake.is_none() && link.channel.is_none())
            {
                PeerStatus::Signaling
            } else if link.is_some_and(|link| link.handshake.is_some()) {
                PeerStatus::Ice
            } else if link.is_some_and(|link| link.channel.is_some()) {
                PeerStatus::HelloWait
            } else {
                PeerStatus::Unreachable
            };
            let previous = status;
            if let Some(link) = self.links.get_mut(&peer) {
                link.status = next;
            }
            if previous != next {
                self.events.push_back(match next {
                    PeerStatus::Relayed => Event::PeerRelayed(peer),
                    _ => Event::PeerUnreachable(peer),
                });
            }
        }
    }

    /// Mark remote topology records stale once their lease has elapsed.
    fn expire_topology(&mut self, now: u64) -> bool {
        let mut expired = Vec::new();
        for (&peer, record) in &mut self.topology {
            if peer != self.config.peer_id
                && !record.snapshot.stale
                && now
                    >= record
                        .snapshot
                        .last_updated_ms
                        .saturating_add(TOPOLOGY_LEASE_MS)
            {
                record.snapshot.stale = true;
                expired.push(peer);
            }
        }
        for peer in &expired {
            self.events.push_back(Event::TopologyStale(*peer));
        }
        !expired.is_empty()
    }

    /// Accept a strictly newer revision or a previously unseen incarnation.
    fn accept_topology_version(
        &mut self,
        origin: PeerId,
        incarnation: &[u8],
        revision: u64,
    ) -> bool {
        let current = self.topology.get(&origin).map(|record| &record.snapshot);
        let retired = self.retired_incarnations.get(&origin);
        if !topology_version_is_acceptable(current, retired, incarnation, revision) {
            return false;
        }
        if let Some(snapshot) = current
            && snapshot.incarnation != incarnation
        {
            self.retired_incarnations
                .entry(origin)
                .or_default()
                .insert(snapshot.incarnation.clone());
        }
        true
    }

    /// Rebuild the graph from local links and mutually confirmed fresh claims.
    fn rebuild_graph(&mut self) {
        let mut graph = Graph::default();
        for &peer in &self.direct {
            graph.add_edge(self.config.peer_id, peer);
        }
        for (&origin, record) in &self.topology {
            if origin == self.config.peer_id || record.snapshot.stale {
                continue;
            }
            for &neighbor in &record.snapshot.neighbors {
                let Some(other) = self.topology.get(&neighbor) else {
                    continue;
                };
                if neighbor != self.config.peer_id
                    && !other.snapshot.stale
                    && other.snapshot.neighbors.contains(&origin)
                {
                    graph.add_edge(origin, neighbor);
                }
            }
        }
        self.graph = graph;
    }

    /// Peers reachable from the local node according to the current graph.
    fn reachable_list(&self) -> Vec<PeerId> {
        let local = self.config.peer_id;
        let mut reachable: Vec<PeerId> = self
            .graph
            .edges()
            .into_iter()
            .flat_map(|(a, b)| [a, b])
            .filter(|peer| *peer != local && self.graph.has_path(local, *peer))
            .collect();
        reachable.sort_unstable();
        reachable.dedup();
        reachable
    }

    /// Direct peer ids in sorted order.
    fn direct_list(&self) -> Vec<PeerId> {
        self.direct.iter().copied().collect()
    }

    /// Close the signaling socket and drop the receive future.
    async fn close_signaling(&mut self) {
        if let Some(signaling) = self.signaling.as_ref() {
            let _ = signaling.close().await;
        }
        self.signaling_open = false;
        self.signaling_recv = None;
    }
}

/// Rebuild the signed announce body for forwarding an accepted snapshot.
fn announce_from_record(snapshot: &PeerTopology, signature: &[u8]) -> PeerAnnounce {
    PeerAnnounce {
        subject_id: snapshot.peer_id.to_vec(),
        subject_key: snapshot.peer_id.to_vec(),
        neighbors: snapshot
            .neighbors
            .iter()
            .map(|peer| peer.to_vec())
            .collect(),
        incarnation: snapshot.incarnation.clone(),
        revision: snapshot.revision,
        reachable_peers: snapshot
            .reachable_peers
            .iter()
            .map(|peer| peer.to_vec())
            .collect(),
        signature: signature.to_vec(),
    }
}

/// Whether a snapshot revision is newer than the accepted or retired version.
fn topology_version_is_acceptable(
    current: Option<&PeerTopology>,
    retired: Option<&BTreeSet<Vec<u8>>>,
    incarnation: &[u8],
    revision: u64,
) -> bool {
    if retired.is_some_and(|versions| versions.contains(incarnation)) {
        return false;
    }
    current
        .is_none_or(|snapshot| snapshot.incarnation != incarnation || revision > snapshot.revision)
}

/// Parse a listed peer whose id equals its public key.
fn parse_peer_info(info: &PeerInfo) -> Option<PeerId> {
    let peer = PeerId::from_slice(&info.peer_id).ok()?;
    let key = PeerId::from_slice(&info.public_key).ok()?;
    (peer == key).then_some(peer)
}

/// Snapshot of current link ids so callers can iterate without borrowing `links`.
struct LinkIds {
    /// Inline ids for the common case of at most [`MAX_PEERS`] links.
    ids: [PeerId; MAX_PEERS],
    /// Number of inline ids in [`Self::ids`].
    len: usize,
    /// Extra ids when more than [`MAX_PEERS`] links exist.
    overflow: Vec<PeerId>,
}

impl LinkIds {
    /// Iterate snapshot ids, preferring the inline array.
    fn iter(&self) -> impl Iterator<Item = PeerId> + '_ {
        self.ids[..self.len]
            .iter()
            .copied()
            .chain(self.overflow.iter().copied())
    }
}

/// Copy current link ids into a snapshot that does not borrow `links`.
fn snapshot_link_ids<T: Transport>(links: &BTreeMap<PeerId, Link<T>>) -> LinkIds {
    let mut snapshot = LinkIds {
        ids: [PeerId::from([0; PEER_ID_BYTES]); MAX_PEERS],
        len: 0,
        overflow: Vec::new(),
    };
    for id in links.keys().copied() {
        if snapshot.overflow.is_empty() && snapshot.len < MAX_PEERS {
            snapshot.ids[snapshot.len] = id;
            snapshot.len += 1;
        } else {
            if snapshot.overflow.is_empty() {
                snapshot
                    .overflow
                    .extend_from_slice(&snapshot.ids[..snapshot.len]);
            }
            snapshot.overflow.push(id);
        }
    }
    snapshot
}

/// Box a signaling receive so it can be stored and polled later.
fn signaling_recv_fut<S: SignalingSocket + 'static>(
    signaling: Shared<S>,
) -> BoxFut<transport::Result<SignalingMessage>> {
    Box::pin(async move { signaling.recv().await })
}

/// Box a channel receive so it can be stored and polled later.
fn channel_recv_fut<C: MessageChannel + 'static>(
    channel: Shared<C>,
) -> BoxFut<transport::Result<Option<Vec<u8>>>> {
    Box::pin(async move { channel.recv().await })
}

#[cfg(test)]
mod topology_version_tests {
    use super::*;

    fn snapshot(incarnation: Vec<u8>, revision: u64) -> PeerTopology {
        PeerTopology {
            peer_id: PeerId::from([1; PEER_ID_BYTES]),
            incarnation,
            revision,
            neighbors: Vec::new(),
            reachable_peers: Vec::new(),
            last_updated_ms: 0,
            stale: false,
        }
    }

    #[test]
    fn rejects_out_of_order_revisions_and_retired_incarnations() {
        let current = snapshot(vec![1; 16], 4);
        let retired = BTreeSet::new();
        assert!(!topology_version_is_acceptable(
            Some(&current),
            Some(&retired),
            &[1; 16],
            4
        ));
        assert!(!topology_version_is_acceptable(
            Some(&current),
            Some(&retired),
            &[1; 16],
            3
        ));
        assert!(topology_version_is_acceptable(
            Some(&current),
            Some(&retired),
            &[1; 16],
            5
        ));

        let mut retired = BTreeSet::new();
        retired.insert(vec![1; 16]);
        assert!(!topology_version_is_acceptable(
            Some(&snapshot(vec![2; 16], 1)),
            Some(&retired),
            &[1; 16],
            100
        ));
        assert!(topology_version_is_acceptable(
            Some(&current),
            Some(&retired),
            &[2; 16],
            1
        ));
    }
}
