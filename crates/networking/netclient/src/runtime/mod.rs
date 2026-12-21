//! Platform runtime and event loop for [`super::Client`].

use std::collections::{BTreeMap, VecDeque};
use std::future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_channel::mpsc;
use futures_util::{FutureExt, SinkExt, StreamExt, pin_mut, select};
use leadership::{
    Effect as LeadershipEffect, GameId as LeadershipGameId, Input as LeadershipInput,
    LeadershipMachine, LeadershipState, PersistedState, Roster,
};
use mesh::transport::Transport;
use mesh::{
    Clock, Event as MeshEvent, Mesh, PeerId, PeerStatus, SignatureError as MeshSignatureError,
    Signer as MeshSigner, Verifier as MeshVerifier,
};
use turnstate::{
    Action, ActionOrigin, Effect as TurnEffect, Input as TurnInput, LeadershipTerm, LogEntry,
    ReadyUpdate, SeatId, SignedCertificate, TurnContext, TurnCoordinator,
    TurnCoordinatorCheckpoint, TurnId, TurnLog, TurnPhase, TurnResolution,
};

use crate::{
    ActionBatch, Client, ClientAuth, ClientCodec, ClientError, ClientEvent, ClientEventResult,
    ClientMessage, ClientMessageFor, ClientView, Command, LeadershipStore, NetworkConfig,
    NetworkGraph, RosterChangeCertificate, SignedActionBatch, TurnStatus,
};

const COMMAND_BUFFER: usize = 32;
const EVENT_BUFFER: usize = 64;

mod admission;
mod auth;
mod commands;
mod election;
mod game;
mod leadership_runtime;
mod mesh_events;
mod messages;
mod state;
#[cfg(test)]
mod tests;
mod turns;

use auth::{
    MeshAuthSigner, MeshAuthVerifier, referee_restored_signing_bytes,
    roster_boundary_signing_bytes, roster_proposal_signing_bytes,
};
use election::duration_ms;
use mesh_events::graph_snapshot;
use messages::CLIENT_MESSAGE_MAGIC;
use state::{AdmissionProgress, Game, PendingAdmission, PendingRosterChange};

/// Builder for joining a room with a platform transport and application codec.
#[derive(Debug)]
pub struct ClientBuilder<T, C, A, S, K> {
    /// Platform transport used to create signaling and peer connections.
    transport: T,
    /// Clock used by mesh and election timers.
    clock: C,
    /// Peer identity and signing/verification implementation.
    auth: A,
    /// Durable leadership ballots and roster approvals.
    storage: S,
    /// Application message and signing codec.
    codec: K,
    /// Capacity of the bounded client event queue.
    event_buffer: usize,
    /// Reconnect grace and replacement-election retry policy.
    election_timing: crate::ElectionTiming,
}

impl<T, C, A, S, K> ClientBuilder<T, C, A, S, K> {
    /// Create a builder with platform networking, authentication, persistence,
    /// and application-message encoding implementations.
    #[must_use]
    pub fn new(transport: T, clock: C, auth: A, storage: S, codec: K) -> Self {
        Self {
            transport,
            clock,
            auth,
            storage,
            codec,
            event_buffer: EVENT_BUFFER,
            election_timing: crate::ElectionTiming::default(),
        }
    }

    /// Set the bounded event queue capacity.
    ///
    /// The capacity must be non-zero. When the queue is full, the runtime
    /// applies backpressure instead of dropping state or application events.
    #[must_use]
    pub fn event_buffer(mut self, capacity: usize) -> Self {
        self.event_buffer = capacity;
        self
    }

    /// Configure reconnect grace and replacement-election retry durations.
    ///
    /// Initial elections remain untimed. A zero reconnect grace permits
    /// immediate replacement voting; a zero replacement timeout disables
    /// automatic timeout retries; a zero status interval disables periodic
    /// countdown updates.
    #[must_use]
    pub fn election_timing(mut self, timing: crate::ElectionTiming) -> Self {
        self.election_timing = timing;
        self
    }
}

impl<T, C, A, S, K> ClientBuilder<T, C, A, S, K>
where
    T: Transport + 'static,
    C: Clock + Clone + 'static,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as mesh::transport::PeerSession>::Channel: 'static,
    A: ClientAuth + Clone,
    S: LeadershipStore,
    K: ClientCodec,
{
    /// Join a signaling room and create the client handle and runtime task.
    ///
    /// The caller must poll [`ClientTask::run`] on its platform executor.
    /// Native applications may spawn it on their async runtime; browser
    /// applications should spawn it on the local wasm executor.
    ///
    /// # Errors
    ///
    /// Returns an error if configuration, identity, transport setup, or the
    /// initial signaling handshake fails, or if `event_buffer` is zero.
    pub async fn join_network(
        self,
        config: NetworkConfig,
    ) -> Result<(Client<K>, ClientTask<T, C, A, S, K>), ClientError> {
        if self.event_buffer == 0 {
            return Err(ClientError::message(
                "event buffer capacity must be non-zero",
            ));
        }
        if self.auth.peer_id() != config.peer_id {
            return Err(ClientError::message(
                "authentication identity does not match the configured peer id",
            ));
        }

        let local_peer = self.auth.peer_id();
        let mesh = Mesh::join(
            self.transport,
            self.clock.clone(),
            config,
            MeshAuthSigner(self.auth.clone()),
            MeshAuthVerifier(self.auth.clone()),
        )
        .await
        .map_err(ClientError::new)?;
        let graph = graph_snapshot(&mesh);
        let view = Arc::new(Mutex::new(ClientView {
            local_peer,
            graph: Some(graph),
            roster: None,
            seat_assignments: Vec::new(),
            local_seat: None,
            leadership: None,
            turn_id: None,
            turn: None,
            election_timing: crate::ElectionTimingStatus::default(),
        }));
        let (command_tx, command_rx) = mpsc::channel(COMMAND_BUFFER);
        let (event_tx, event_rx) = mpsc::channel(self.event_buffer);
        let client = Client {
            commands: command_tx,
            events: Some(event_rx),
            view: Arc::clone(&view),
            _codec: std::marker::PhantomData,
        };
        let task = ClientTask {
            mesh,
            commands: command_rx,
            events: event_tx,
            view,
            auth: self.auth,
            storage: self.storage,
            codec: self.codec,
            game: None,
            pending_admission: None,
            clock: self.clock,
            election_timing: self.election_timing,
            status_refresh_deadline: None,
        };
        Ok((client, task))
    }
}

/// Future that owns and drives a connected client's mesh and reducers.
///
/// Run exactly once. Dropping this task closes the mesh and makes the client
/// handle's commands fail.
pub struct ClientTask<T, C, A, S, K>
where
    T: Transport + 'static,
    C: Clock + Clone + 'static,
    A: ClientAuth,
    S: LeadershipStore,
    K: ClientCodec,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as mesh::transport::PeerSession>::Channel: 'static,
{
    /// Mesh that carries signaling, peer connectivity, and opaque payloads.
    mesh: Mesh<T, C>,
    /// Commands submitted through the public client handle.
    commands: mpsc::Receiver<Command<K>>,
    /// Ordered state and application events delivered to the caller.
    events: mpsc::Sender<ClientEventResult<K>>,
    /// Shared read-only state exposed by the client handle.
    view: Arc<Mutex<ClientView>>,
    /// Identity and cryptographic operations for this local peer.
    auth: A,
    /// Persistent election and roster-approval storage.
    storage: S,
    /// Codec for typed application messages and signing statements.
    codec: K,
    /// Current game reducers and protocol state, if a game has started.
    game: Option<Game<K>>,
    /// Admission state when this peer is joining an existing game.
    pending_admission: Option<PendingAdmission>,
    /// Clock used for timers and deadline calculations.
    clock: C,
    /// Configured reconnect and replacement-election timing policy.
    election_timing: crate::ElectionTiming,
    /// Next deadline for publishing remaining election timer durations.
    status_refresh_deadline: Option<u64>,
}

impl<T, C, A, S, K> std::fmt::Debug for ClientTask<T, C, A, S, K>
where
    T: Transport + 'static,
    C: Clock + Clone + 'static,
    A: ClientAuth,
    S: LeadershipStore,
    K: ClientCodec,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as mesh::transport::PeerSession>::Channel: 'static,
{
    /// Format non-sensitive runtime status without exposing credentials or payloads.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientTask")
            .field("local_peer", &self.mesh.local_id())
            .field("game_active", &self.game.is_some())
            .finish_non_exhaustive()
    }
}

impl<T, C, A, S, K> ClientTask<T, C, A, S, K>
where
    T: Transport + 'static,
    C: Clock + Clone + 'static,
    A: ClientAuth + Clone,
    S: LeadershipStore,
    K: ClientCodec,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as mesh::transport::PeerSession>::Channel: 'static,
{
    /// Drive mesh events and client commands until the room is left or the
    /// runtime encounters a fatal transport error.
    ///
    /// # Errors
    ///
    /// Returns an error after reporting a fatal runtime or mesh failure on the
    /// event stream.
    pub async fn run(mut self) -> Result<(), ClientError> {
        loop {
            /// An item of work selected by the session event loop.
            enum Tick<K: ClientCodec> {
                /// A client command, or `None` when the command channel closed.
                Command(Option<Box<Command<K>>>),
                /// A mesh event or a transport failure.
                Mesh(Result<MeshEvent, mesh::Error>),
                /// A configured election or status deadline elapsed.
                Timer,
            }

            let tick = {
                let timer_deadline = self.next_timer_deadline();
                let command = self.commands.next().fuse();
                let event = self.mesh.next_event().fuse();
                let clock = self.clock.clone();
                let timer = async move {
                    if let Some(deadline) = timer_deadline {
                        clock.sleep_until(deadline).await;
                    } else {
                        future::pending::<()>().await;
                    }
                }
                .fuse();
                pin_mut!(command, event, timer);
                select! {
                    command = command => Tick::Command(command.map(Box::new)),
                    event = event => Tick::Mesh(event),
                    () = timer => Tick::Timer,
                }
            };

            match tick {
                Tick::Command(Some(command)) => {
                    if self.handle_command(*command).await? {
                        return Ok(());
                    }
                }
                Tick::Command(None) => {
                    self.mesh.leave().await.map_err(ClientError::new)?;
                    return Ok(());
                }
                Tick::Mesh(Ok(event)) => {
                    if let Err(error) = self.handle_mesh_event(event).await {
                        self.emit_error(error).await?;
                    }
                }
                Tick::Mesh(Err(error)) => {
                    let error = ClientError::new(error);
                    self.emit_error(error).await?;
                    return Err(ClientError::message("mesh event loop stopped"));
                }
                Tick::Timer => {
                    if let Err(error) = self.handle_timers().await {
                        self.emit_error(error).await?;
                    }
                }
            }
        }
    }

    /// Publish one ordered client event to the application event stream.
    pub(super) async fn emit(
        &mut self,
        event: ClientEvent<K::Action, K::NonLoggedEvent, K::TurnResult>,
    ) -> Result<(), ClientError> {
        self.events
            .send(Ok(event))
            .await
            .map_err(|_| ClientError::message("client event stream was dropped"))
    }

    /// Publish a runtime failure to the application event stream.
    pub(super) async fn emit_error(&mut self, error: ClientError) -> Result<(), ClientError> {
        self.events
            .send(Err(error))
            .await
            .map_err(|_| ClientError::message("client event stream was dropped"))
    }
}
