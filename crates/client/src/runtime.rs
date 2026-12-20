//! Platform runtime and event loop for [`super::Client`].

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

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
    ReadyUpdate, SeatId, SignedCertificate, TurnContext, TurnCoordinator, TurnId, TurnLog,
    TurnPhase, TurnResolution,
};

use crate::{
    ActionBatch, Client, ClientAuth, ClientCodec, ClientError, ClientEvent, ClientEventResult,
    ClientMessage, ClientMessageFor, ClientView, Command, LeadershipStore, NetworkConfig,
    NetworkGraph, SignedActionBatch, TurnStatus,
};

const CLIENT_MESSAGE_MAGIC: [u8; 4] = *b"SGC\x01";
const COMMAND_BUFFER: usize = 32;
const EVENT_BUFFER: usize = 64;

/// Builder for joining a room with a platform transport and application codec.
#[derive(Debug)]
pub struct ClientBuilder<T, C, A, S, K> {
    transport: T,
    clock: C,
    auth: A,
    storage: S,
    codec: K,
    event_buffer: usize,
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
            self.clock,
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
            leadership: None,
            turn: None,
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
    mesh: Mesh<T, C>,
    commands: mpsc::Receiver<Command<K>>,
    events: mpsc::Sender<ClientEventResult<K>>,
    view: Arc<Mutex<ClientView>>,
    auth: A,
    storage: S,
    codec: K,
    game: Option<Game<K>>,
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
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientTask")
            .field("local_peer", &self.mesh.local_id())
            .field("game_active", &self.game.is_some())
            .finish_non_exhaustive()
    }
}

struct Game<K: ClientCodec> {
    id: LeadershipGameId,
    roster: Roster,
    seats: BTreeMap<PeerId, SeatId>,
    machine: LeadershipMachine,
    turn_id: u64,
    previous_turn: Option<TurnId>,
    coordinator: Option<TurnCoordinator<K::TurnResult, K::Action>>,
    local_ready_revision: u64,
    last_certificate: Option<SignedCertificate<K::TurnResult, K::Action>>,
}

impl<K: ClientCodec> Game<K> {
    fn context(&self, term: u64) -> TurnContext {
        TurnContext {
            game_id: turnstate::GameId::new(self.id.as_bytes().to_vec()),
            turn_id: TurnId(self.turn_id),
            leadership_term: LeadershipTerm(term),
        }
    }

    fn seat(&self, peer: PeerId) -> Option<SeatId> {
        self.seats.get(&peer).copied()
    }

    fn peer_for_seat(&self, seat: SeatId) -> Option<PeerId> {
        self.seats
            .iter()
            .find_map(|(peer, known_seat)| (*known_seat == seat).then_some(*peer))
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
            enum Tick<K: ClientCodec> {
                Command(Option<Command<K>>),
                Mesh(Result<MeshEvent, mesh::Error>),
            }

            let tick = {
                let command = self.commands.next().fuse();
                let event = self.mesh.next_event().fuse();
                pin_mut!(command, event);
                select! {
                    command = command => Tick::Command(command),
                    event = event => Tick::Mesh(event),
                }
            };

            match tick {
                Tick::Command(Some(command)) => {
                    if self.handle_command(command).await? {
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
            }
        }
    }

    async fn emit(
        &mut self,
        event: ClientEvent<K::Action, K::NonLoggedEvent, K::TurnResult>,
    ) -> Result<(), ClientError> {
        self.events
            .send(Ok(event))
            .await
            .map_err(|_| ClientError::message("client event stream was dropped"))
    }

    async fn emit_error(&mut self, error: ClientError) -> Result<(), ClientError> {
        self.events
            .send(Err(error))
            .await
            .map_err(|_| ClientError::message("client event stream was dropped"))
    }

    fn update_graph(&mut self) {
        let graph = graph_snapshot(&self.mesh);
        self.view
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .graph = Some(graph);
    }

    async fn handle_command(&mut self, command: Command<K>) -> Result<bool, ClientError> {
        match command {
            Command::StartGame { game_id, reply } => {
                let result = self.start_game(game_id).await;
                let _ = reply.send(result);
            }
            Command::ConfirmStateRestored { reply } => {
                let result = self.confirm_state_restored().await;
                let _ = reply.send(result);
            }
            Command::SignActionBatch { batch, reply } => {
                let result = self.sign_action_batch(batch);
                let _ = reply.send(result);
            }
            Command::BroadcastSignedActions { batch, reply } => {
                let result = self.broadcast_signed_actions(batch).await;
                let _ = reply.send(result);
            }
            Command::SetReady { ready, reply } => {
                let result = self.set_ready(ready).await;
                let _ = reply.send(result);
            }
            Command::ExpireTurnTimer { reply } => {
                let result = self.expire_turn_timer().await;
                let _ = reply.send(result);
            }
            Command::ExpireLogCollection { reply } => {
                let result = self.expire_log_collection().await;
                let _ = reply.send(result);
            }
            Command::SubmitAiLog { batch, reply } => {
                let result = self.submit_ai_log(batch).await;
                let _ = reply.send(result);
            }
            Command::ResolveTurn { resolution, reply } => {
                let result = self.resolve_turn(resolution).await;
                let _ = reply.send(result);
            }
            Command::BroadcastNonLogged { event, reply } => {
                let result = self.broadcast_non_logged(event).await;
                let _ = reply.send(result);
            }
            Command::SendNonLogged { peer, event, reply } => {
                let result = self.send_non_logged(peer, event).await;
                let _ = reply.send(result);
            }
            Command::NominateSelf { reply } => {
                let result = self.nominate_self().await;
                let _ = reply.send(result);
            }
            Command::VoteFor { candidate, reply } => {
                let result = self.vote_for(candidate).await;
                let _ = reply.send(result);
            }
            Command::RestartElection { reply } => {
                let result = self.restart_election().await;
                let _ = reply.send(result);
            }
            Command::LeaveNetwork { reply } => {
                let result = self.mesh.leave().await.map_err(ClientError::new);
                if result.is_ok() {
                    self.emit(ClientEvent::NetworkLeft).await?;
                }
                let stop = result.is_ok();
                let _ = reply.send(result);
                return Ok(stop);
            }
        }
        Ok(false)
    }

    async fn start_game(&mut self, game_id: LeadershipGameId) -> Result<Roster, ClientError> {
        if self.game.is_some() {
            return Err(ClientError::message(
                "a game is already active in this client",
            ));
        }
        let members =
            std::iter::once(self.mesh.local_id()).chain(self.mesh.peers().map(|(peer, _)| peer));
        let roster = Roster::new(1, members).map_err(ClientError::new)?;
        let game_id_bytes = game_id.as_bytes().to_vec();
        self.install_game(&game_id, &roster)?;
        self.emit(ClientEvent::RosterChanged(roster.clone()))
            .await?;
        self.broadcast_message(ClientMessage::GameStarted {
            game_id: game_id_bytes,
            roster_epoch: roster.epoch(),
            roster: roster.members().collect(),
        })
        .await?;
        self.handle_leadership_input(LeadershipInput::StartElection {
            candidate: self.mesh.local_id(),
        })
        .await?;
        Ok(roster)
    }

    fn install_game(
        &mut self,
        game_id: &LeadershipGameId,
        roster: &Roster,
    ) -> Result<(), ClientError> {
        if let Some(game) = &self.game {
            if &game.id == game_id && &game.roster == roster {
                return Ok(());
            }
            return Err(ClientError::message(
                "a different game or roster is already active",
            ));
        }
        let local_peer = self.mesh.local_id();
        if !roster.contains(local_peer) {
            return Err(ClientError::message(
                "local peer is not present in the game roster",
            ));
        }
        let id = LeadershipGameId::new(game_id.as_bytes().to_vec()).map_err(ClientError::new)?;
        let persisted = self
            .storage
            .load(&id, roster.epoch())
            .map_err(ClientError::new)?
            .unwrap_or_else(|| PersistedState::new(id.clone(), roster.epoch(), 0, None));
        let machine =
            LeadershipMachine::new(id.clone(), local_peer, roster.clone(), None, 0, persisted)
                .map_err(ClientError::new)?;
        let seats = roster
            .members()
            .enumerate()
            .map(|(index, peer)| {
                u32::try_from(index)
                    .map(|seat| (peer, SeatId(seat)))
                    .map_err(ClientError::new)
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        self.game = Some(Game {
            id,
            roster: roster.clone(),
            seats,
            machine,
            turn_id: 0,
            previous_turn: None,
            coordinator: None,
            local_ready_revision: 0,
            last_certificate: None,
        });
        {
            let mut view = self
                .view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            view.roster = Some(roster.clone());
            view.leadership = Some(LeadershipState::AwaitingInitialElection);
            view.turn = None;
        }
        Ok(())
    }

    async fn confirm_state_restored(&mut self) -> Result<(), ClientError> {
        let input = match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::ElectedAwaitingActivation { referee, term })
                if *referee == self.mesh.local_id() =>
            {
                LeadershipInput::StateRestored { term: *term }
            }
            Some(LeadershipState::Paused { referee, term }) if *referee == self.mesh.local_id() => {
                LeadershipInput::CurrentRefereeRestored { term: *term }
            }
            _ => {
                return Err(ClientError::message(
                    "the local peer is not awaiting referee restoration",
                ));
            }
        };
        self.handle_leadership_input(input).await
    }

    fn sign_action_batch(
        &self,
        batch: ActionBatch<K::Action>,
    ) -> Result<SignedActionBatch<K::Action>, ClientError> {
        self.validate_action_batch(&batch, false)?;
        let statement = self
            .codec
            .action_batch_signing_bytes(&batch)
            .map_err(ClientError::new)?;
        let signature = self.auth.sign(&statement).map_err(ClientError::new)?;
        Ok(SignedActionBatch { batch, signature })
    }

    fn validate_action_batch(
        &self,
        batch: &ActionBatch<K::Action>,
        allow_collecting: bool,
    ) -> Result<(), ClientError> {
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        let term = match game.machine.state() {
            LeadershipState::Active { term, .. } => *term,
            _ => return Err(ClientError::message("no active referee")),
        };
        if batch.context != game.context(term) {
            return Err(ClientError::message(
                "action batch belongs to a different turn",
            ));
        }
        if game.seat(self.mesh.local_id()) != Some(batch.seat) {
            return Err(ClientError::message(
                "action batch seat does not belong to the local peer",
            ));
        }
        let phase = game.coordinator.as_ref().map(TurnCoordinator::phase);
        if !(matches!(phase, Some(TurnPhase::Open))
            || allow_collecting && matches!(phase, Some(TurnPhase::CollectingLogs)))
        {
            return Err(ClientError::message(
                "action batches can only be signed during an open turn",
            ));
        }
        Ok(())
    }

    async fn broadcast_signed_actions(
        &mut self,
        signed: SignedActionBatch<K::Action>,
    ) -> Result<(), ClientError> {
        self.validate_action_batch(&signed.batch, true)?;
        let statement = self
            .codec
            .action_batch_signing_bytes(&signed.batch)
            .map_err(ClientError::new)?;
        let local = self.mesh.local_id();
        let valid = self
            .auth
            .verify(local, &statement, &signed.signature)
            .map_err(ClientError::new)?;
        if !valid {
            return Err(ClientError::message(
                "action batch signature does not match the local peer",
            ));
        }
        let referee = self.active_referee()?;
        if referee == local {
            self.accept_signed_batch(local, signed, true).await
        } else {
            self.send_message(referee, ClientMessage::ActionBatchBroadcast(signed))
                .await
        }
    }

    async fn accept_signed_batch(
        &mut self,
        from: PeerId,
        signed: SignedActionBatch<K::Action>,
        forward: bool,
    ) -> Result<(), ClientError> {
        let expected_entries = signed
            .batch
            .actions
            .iter()
            .cloned()
            .map(|action| LogEntry {
                action: Action::Custom(action),
            })
            .collect::<Vec<_>>();
        let (referee, expected_peer, context_matches, phase, previous_log) = {
            let game = self
                .game
                .as_ref()
                .ok_or_else(|| ClientError::message("no game is active"))?;
            let referee = match game.machine.state() {
                LeadershipState::Active { referee, .. } => *referee,
                _ => return Err(ClientError::message("no active referee")),
            };
            let expected_peer = game.peer_for_seat(signed.batch.seat);
            let checkpoint = game
                .coordinator
                .as_ref()
                .ok_or_else(|| ClientError::message("no turn is active"))?
                .checkpoint();
            let context_matches = checkpoint.context == signed.batch.context;
            let phase = checkpoint.phase;
            let previous_log = checkpoint
                .logs
                .into_iter()
                .find(|log| log.seat == signed.batch.seat);
            (referee, expected_peer, context_matches, phase, previous_log)
        };
        if !context_matches {
            return Err(ClientError::message(
                "action batch belongs to a different turn",
            ));
        }
        if phase != TurnPhase::CollectingLogs {
            return Err(ClientError::message(
                "signed action batches are only accepted while collecting final logs",
            ));
        }
        if self.mesh.local_id() == referee && expected_peer != Some(from) {
            return Err(ClientError::message(
                "action batch sender does not own the submitted seat",
            ));
        }
        if self.mesh.local_id() != referee && from != referee {
            return Err(ClientError::message(
                "action batch was not relayed by the active referee",
            ));
        }
        let statement = self
            .codec
            .action_batch_signing_bytes(&signed.batch)
            .map_err(ClientError::new)?;
        let signer_peer =
            expected_peer.ok_or_else(|| ClientError::message("unknown action seat"))?;
        if !self
            .auth
            .verify(signer_peer, &statement, &signed.signature)
            .map_err(ClientError::new)?
        {
            return Err(ClientError::message("invalid action batch signature"));
        }
        if let Some(previous) = previous_log {
            if previous.origin == ActionOrigin::Player && previous.entries == expected_entries {
                return Ok(());
            }
            return Err(ClientError::message(
                "seat already submitted a different final action batch",
            ));
        }

        if forward && self.mesh.local_id() == referee {
            self.broadcast_message(ClientMessage::ActionBatchBroadcast(signed.clone()))
                .await?;
        }
        self.emit(ClientEvent::SignedActionsReceived(signed.clone()))
            .await?;
        let turn_log = TurnLog::new(
            signed.batch.context,
            signed.batch.seat,
            signed.batch.actions.into_iter().map(Action::Custom),
        );
        self.handle_turn_input(TurnInput::FinalLog(turn_log)).await
    }

    async fn set_ready(&mut self, ready: bool) -> Result<(), ClientError> {
        let (context, seat, referee, revision) = {
            let game = self
                .game
                .as_mut()
                .ok_or_else(|| ClientError::message("no game is active"))?;
            let term = match game.machine.state() {
                LeadershipState::Active { referee, term } => (*referee, *term),
                _ => return Err(ClientError::message("no active referee")),
            };
            let seat = game
                .seat(self.mesh.local_id())
                .ok_or_else(|| ClientError::message("local peer has no game seat"))?;
            let coordinator = game
                .coordinator
                .as_ref()
                .ok_or_else(|| ClientError::message("no turn is active"))?;
            if coordinator.phase() != TurnPhase::Open {
                return Err(ClientError::message("the current turn is not open"));
            }

            game.local_ready_revision = game
                .local_ready_revision
                .checked_add(1)
                .ok_or_else(|| ClientError::message("readiness revision exhausted"))?;
            (
                game.context(term.1),
                seat,
                term.0,
                game.local_ready_revision,
            )
        };
        let update = ReadyUpdate {
            context,
            seat,
            revision,
            ready,
        };
        if referee == self.mesh.local_id() {
            self.handle_ready_update(self.mesh.local_id(), update, true)
                .await
        } else {
            self.send_message(referee, ClientMessage::Ready(update))
                .await
        }
    }

    async fn expire_turn_timer(&mut self) -> Result<(), ClientError> {
        if self.active_referee()? != self.mesh.local_id() {
            return Err(ClientError::message(
                "only the active referee can expire the turn timer",
            ));
        }
        let context = self
            .game
            .as_ref()
            .and_then(|game| game.coordinator.as_ref())
            .map(|coordinator| coordinator.context().clone())
            .ok_or_else(|| ClientError::message("no turn is active"))?;
        self.handle_turn_input(TurnInput::TurnTimerExpired(context))
            .await
    }

    async fn expire_log_collection(&mut self) -> Result<(), ClientError> {
        if self.active_referee()? != self.mesh.local_id() {
            return Err(ClientError::message(
                "only the active referee can expire final-log collection",
            ));
        }
        let context = self
            .game
            .as_ref()
            .and_then(|game| game.coordinator.as_ref())
            .map(|coordinator| coordinator.context().clone())
            .ok_or_else(|| ClientError::message("no turn is active"))?;
        self.handle_turn_input(TurnInput::LogCollectionDeadline(context))
            .await
    }

    async fn submit_ai_log(&mut self, batch: ActionBatch<K::Action>) -> Result<(), ClientError> {
        if self.active_referee()? != self.mesh.local_id() {
            return Err(ClientError::message(
                "only the active referee can submit referee-generated logs",
            ));
        }
        let expected_context = self
            .game
            .as_ref()
            .and_then(|game| game.coordinator.as_ref())
            .map(|coordinator| coordinator.context().clone())
            .ok_or_else(|| ClientError::message("no turn is active"))?;
        if batch.context != expected_context {
            return Err(ClientError::message(
                "referee-generated log belongs to a different turn",
            ));
        }
        self.handle_turn_input(TurnInput::AiLog(TurnLog::new(
            batch.context,
            batch.seat,
            batch.actions.into_iter().map(Action::Custom),
        )))
        .await
    }

    async fn handle_ready_update(
        &mut self,
        from: PeerId,
        update: ReadyUpdate,
        relay: bool,
    ) -> Result<(), ClientError> {
        let (referee, expected_peer, context_matches, phase, is_stale) = {
            let game = self
                .game
                .as_ref()
                .ok_or_else(|| ClientError::message("no game is active"))?;
            let referee = match game.machine.state() {
                LeadershipState::Active { referee, .. } => *referee,
                _ => return Err(ClientError::message("no active referee")),
            };
            let coordinator = game
                .coordinator
                .as_ref()
                .ok_or_else(|| ClientError::message("no turn is active"))?;
            let checkpoint = coordinator.checkpoint();
            let last_revision = checkpoint
                .readiness
                .iter()
                .find_map(|(seat, revision, _)| (*seat == update.seat).then_some(*revision));
            (
                referee,
                game.peer_for_seat(update.seat),
                checkpoint.context == update.context,
                checkpoint.phase,
                last_revision.is_some_and(|revision| update.revision <= revision),
            )
        };
        if !context_matches {
            return Err(ClientError::message(
                "ready update belongs to a different turn",
            ));
        }
        if phase != TurnPhase::Open || is_stale {
            return Ok(());
        }
        if self.mesh.local_id() == referee {
            if expected_peer != Some(from) {
                return Err(ClientError::message(
                    "ready update sender does not own its seat",
                ));
            }
            if relay {
                self.broadcast_message(ClientMessage::Ready(update.clone()))
                    .await?;
            }
            self.handle_turn_input(TurnInput::Ready(update)).await
        } else {
            if from != referee {
                return Err(ClientError::message(
                    "ready update was not sent by the active referee",
                ));
            }
            self.handle_turn_input(TurnInput::Ready(update)).await
        }
    }

    async fn resolve_turn(
        &mut self,
        resolution: TurnResolution<K::TurnResult, K::Action>,
    ) -> Result<(), ClientError> {
        if self.active_referee()? != self.mesh.local_id() {
            return Err(ClientError::message(
                "only the active referee can resolve the turn",
            ));
        }
        self.handle_turn_input(TurnInput::Resolved(resolution))
            .await
    }

    async fn broadcast_non_logged(&mut self, event: K::NonLoggedEvent) -> Result<(), ClientError> {
        let payload = self.encode_message(&ClientMessage::NonLogged(event))?;
        let peers: Vec<_> = self.mesh.peers().map(|(peer, _)| peer).collect();
        for peer in peers {
            self.mesh
                .send(peer, &payload)
                .await
                .map_err(ClientError::new)?;
        }
        Ok(())
    }

    async fn send_non_logged(
        &mut self,
        peer: PeerId,
        event: K::NonLoggedEvent,
    ) -> Result<(), ClientError> {
        self.send_message(peer, ClientMessage::NonLogged(event))
            .await
    }

    async fn nominate_self(&mut self) -> Result<(), ClientError> {
        let input = match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::AwaitingInitialElection | LeadershipState::Paused { .. }) => {
                LeadershipInput::StartElection {
                    candidate: self.mesh.local_id(),
                }
            }
            Some(LeadershipState::Voting { term, .. }) => LeadershipInput::CastVote {
                term: *term,
                candidate: self.mesh.local_id(),
            },
            _ => {
                return Err(ClientError::message(
                    "cannot nominate during this leadership state",
                ));
            }
        };
        self.handle_leadership_input(input).await
    }

    async fn vote_for(&mut self, candidate: PeerId) -> Result<(), ClientError> {
        let term = match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::Voting { term, .. }) => *term,
            _ => return Err(ClientError::message("there is no election in progress")),
        };
        self.handle_leadership_input(LeadershipInput::CastVote { term, candidate })
            .await
    }

    async fn restart_election(&mut self) -> Result<(), ClientError> {
        let term = match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::Voting { term, .. }) => *term,
            _ => return Err(ClientError::message("there is no election to restart")),
        };
        self.handle_leadership_input(LeadershipInput::RestartElection {
            term,
            candidate: self.mesh.local_id(),
        })
        .await
    }

    fn active_referee(&self) -> Result<PeerId, ClientError> {
        match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::Active { referee, .. }) => Ok(*referee),
            _ => Err(ClientError::message("there is no active referee")),
        }
    }

    fn encode_message(&self, message: &ClientMessageFor<K>) -> Result<Vec<u8>, ClientError> {
        let body = self.codec.encode(message).map_err(ClientError::new)?;
        let mut bytes = Vec::with_capacity(CLIENT_MESSAGE_MAGIC.len() + body.len());
        bytes.extend_from_slice(&CLIENT_MESSAGE_MAGIC);
        bytes.extend_from_slice(&body);
        Ok(bytes)
    }

    async fn send_message(
        &mut self,
        peer: PeerId,
        message: ClientMessageFor<K>,
    ) -> Result<(), ClientError> {
        let payload = self.encode_message(&message)?;
        self.mesh
            .send(peer, &payload)
            .await
            .map_err(ClientError::new)
    }

    async fn broadcast_message(&mut self, message: ClientMessageFor<K>) -> Result<(), ClientError> {
        let payload = self.encode_message(&message)?;
        let peers = self
            .game
            .as_ref()
            .ok_or_else(|| ClientError::message("no game is active"))?
            .roster
            .members()
            .filter(|peer| *peer != self.mesh.local_id())
            .collect::<Vec<_>>();
        for peer in peers {
            self.mesh
                .send(peer, &payload)
                .await
                .map_err(ClientError::new)?;
        }
        Ok(())
    }

    async fn handle_leadership_input(&mut self, input: LeadershipInput) -> Result<(), ClientError> {
        let signer = MeshAuthSigner(self.auth.clone());
        let verifier = MeshAuthVerifier(self.auth.clone());
        let effects = self
            .game
            .as_mut()
            .ok_or_else(|| ClientError::message("no game is active"))?
            .machine
            .handle(input, &signer, &verifier)
            .map_err(ClientError::new)?;
        self.handle_leadership_effects(effects).await
    }

    async fn handle_leadership_effects(
        &mut self,
        effects: Vec<LeadershipEffect>,
    ) -> Result<(), ClientError> {
        let mut effects = VecDeque::from(effects);
        while let Some(effect) = effects.pop_front() {
            match effect {
                LeadershipEffect::PersistState(state) => {
                    if let Err(error) = self.storage.save(&state) {
                        let signer = MeshAuthSigner(self.auth.clone());
                        let verifier = MeshAuthVerifier(self.auth.clone());
                        if let Some(game) = &mut self.game {
                            let _ = game.machine.handle(
                                LeadershipInput::StorageFailed,
                                &signer,
                                &verifier,
                            );
                        }
                        return Err(ClientError::new(error));
                    }
                    let signer = MeshAuthSigner(self.auth.clone());
                    let verifier = MeshAuthVerifier(self.auth.clone());
                    let more = self
                        .game
                        .as_mut()
                        .ok_or_else(|| ClientError::message("no game is active"))?
                        .machine
                        .handle(LeadershipInput::StoragePersisted(state), &signer, &verifier)
                        .map_err(ClientError::new)?;
                    effects.extend(more);
                }
                LeadershipEffect::SendTo { peer, payload } => {
                    self.mesh
                        .send(peer, &payload)
                        .await
                        .map_err(ClientError::new)?;
                }
                LeadershipEffect::StateChanged(state) => {
                    self.view
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .leadership = Some(state.clone());
                    self.emit(ClientEvent::LeadershipChanged(state.clone()))
                        .await?;
                    if matches!(state, LeadershipState::Active { .. }) {
                        self.start_turn_if_needed()?;
                        self.refresh_turn_view().await?;
                    } else {
                        self.refresh_turn_view().await?;
                    }
                }
                LeadershipEffect::CandidateNominated { term, candidate } => {
                    self.emit(ClientEvent::CandidateNominated { term, candidate })
                        .await?;
                }
                LeadershipEffect::ElectionCertified(certificate) => {
                    self.emit(ClientEvent::ElectionCertified(certificate))
                        .await?;
                }
                LeadershipEffect::ElectionSplit { term } => {
                    self.emit(ClientEvent::ElectionSplit { term }).await?;
                }
            }
        }
        Ok(())
    }

    fn start_turn_if_needed(&mut self) -> Result<(), ClientError> {
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        if !matches!(game.machine.state(), LeadershipState::Active { .. }) {
            return Ok(());
        }
        if game.coordinator.is_none() {
            let LeadershipState::Active { term, .. } = game.machine.state() else {
                return Ok(());
            };
            let context = game.context(*term);
            let participants = game.seats.values().copied().collect::<Vec<_>>();
            game.coordinator = Some(
                TurnCoordinator::new(context, game.previous_turn, participants)
                    .map_err(ClientError::new)?,
            );
        }
        Ok(())
    }

    async fn handle_turn_input(
        &mut self,
        input: TurnInput<K::TurnResult, K::Action>,
    ) -> Result<(), ClientError> {
        let effects = self
            .game
            .as_mut()
            .and_then(|game| game.coordinator.as_mut())
            .ok_or_else(|| ClientError::message("no turn is active"))?
            .handle(input)
            .map_err(ClientError::new)?;
        self.refresh_turn_view().await?;
        self.handle_turn_effects(effects).await
    }

    async fn handle_turn_effects(
        &mut self,
        effects: Vec<TurnEffect<K::TurnResult, K::Action>>,
    ) -> Result<(), ClientError> {
        let mut effects = VecDeque::from(effects);
        while let Some(effect) = effects.pop_front() {
            match effect {
                TurnEffect::TurnClosing { context, reason } => {
                    self.emit(ClientEvent::TurnClosing {
                        context: context.clone(),
                        reason,
                    })
                    .await?;
                    if self.active_referee()? == self.mesh.local_id() {
                        self.broadcast_message(ClientMessage::TurnClosing { context, reason })
                            .await?;
                    }
                }
                TurnEffect::RequestAiLogs { context, seats } => {
                    if self.active_referee()? == self.mesh.local_id() {
                        self.emit(ClientEvent::AiLogsRequested {
                            context,
                            seats: seats.into_iter().collect(),
                        })
                        .await?;
                    }
                }
                TurnEffect::ResolveTurn { context, logs } => {
                    if self.active_referee()? == self.mesh.local_id() {
                        self.emit(ClientEvent::TurnResolutionRequested { context, logs })
                            .await?;
                    }
                }
                TurnEffect::SignCertificate(body) => {
                    if self.active_referee()? != self.mesh.local_id() {
                        return Err(ClientError::message(
                            "only the active referee can sign a turn certificate",
                        ));
                    }
                    let statement = self
                        .codec
                        .turn_certificate_signing_bytes(&body)
                        .map_err(ClientError::new)?;
                    let signature = self.auth.sign(&statement).map_err(ClientError::new)?;
                    let more = self
                        .game
                        .as_mut()
                        .and_then(|game| game.coordinator.as_mut())
                        .ok_or_else(|| ClientError::message("no turn is active"))?
                        .handle(TurnInput::CertificateSigned(signature))
                        .map_err(ClientError::new)?;
                    effects.extend(more);
                }
                TurnEffect::GossipCertificate(certificate) => {
                    if self.active_referee()? != self.mesh.local_id() {
                        return Err(ClientError::message(
                            "only the active referee can broadcast a turn certificate",
                        ));
                    }
                    self.broadcast_message(ClientMessage::TurnCertificate(certificate.clone()))
                        .await?;
                    self.advance_turn(certificate).await?;
                }
            }
        }
        self.refresh_turn_view().await
    }

    async fn advance_turn(
        &mut self,
        certificate: SignedCertificate<K::TurnResult, K::Action>,
    ) -> Result<(), ClientError> {
        let context = certificate.body.context.clone();
        let result = certificate.body.result.clone();
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        if game
            .last_certificate
            .as_ref()
            .is_some_and(|last| last == &certificate)
        {
            return Ok(());
        }
        if game
            .coordinator
            .as_ref()
            .is_none_or(|coordinator| coordinator.context() != &context)
        {
            return Err(ClientError::message(
                "turn certificate belongs to a different turn",
            ));
        }
        let next_turn = context
            .turn_id
            .0
            .checked_add(1)
            .ok_or_else(|| ClientError::message("turn identifier exhausted"))?;
        game.previous_turn = Some(context.turn_id);
        game.turn_id = next_turn;
        game.last_certificate = Some(certificate);
        game.coordinator = None;
        self.start_turn_if_needed()?;
        self.emit(ClientEvent::TurnResolved { context, result })
            .await?;
        self.refresh_turn_view().await
    }

    async fn refresh_turn_view(&mut self) -> Result<(), ClientError> {
        let status = self.game.as_ref().and_then(|game| {
            let coordinator = game.coordinator.as_ref()?;
            let checkpoint = coordinator.checkpoint();
            Some(TurnStatus {
                context: checkpoint.context,
                phase: checkpoint.phase,
                ready_seats: checkpoint
                    .readiness
                    .iter()
                    .filter_map(|(seat, _, ready)| (*ready).then_some(*seat))
                    .collect(),
                submitted_seats: checkpoint.logs.iter().map(|log| log.seat).collect(),
            })
        });
        self.view
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .turn
            .clone_from(&status);
        self.emit(ClientEvent::TurnChanged(status)).await
    }

    async fn handle_mesh_event(&mut self, event: MeshEvent) -> Result<(), ClientError> {
        match event {
            MeshEvent::Joined { peers } => {
                self.update_graph();
                self.emit(ClientEvent::NetworkJoined {
                    local_peer: self.mesh.local_id(),
                    peers,
                })
                .await?;
            }
            MeshEvent::PeerDirect(peer) | MeshEvent::PeerRelayed(peer) => {
                self.update_graph();
                self.emit(ClientEvent::PeerStatusChanged {
                    peer,
                    status: self.mesh.status(peer),
                })
                .await?;
            }
            MeshEvent::PeerUnreachable(peer) => {
                self.update_graph();
                self.emit(ClientEvent::PeerStatusChanged {
                    peer,
                    status: Some(PeerStatus::Unreachable),
                })
                .await?;
                self.forward_mesh_to_leadership(MeshEvent::PeerUnreachable(peer))
                    .await?;
            }
            MeshEvent::TopologyUpdated(_) | MeshEvent::TopologyStale(_) => {
                self.update_graph();
                self.emit(ClientEvent::TopologyChanged(graph_snapshot(&self.mesh)))
                    .await?;
            }
            MeshEvent::Payload { from, bytes } => {
                if bytes.starts_with(&CLIENT_MESSAGE_MAGIC) {
                    let body = &bytes[CLIENT_MESSAGE_MAGIC.len()..];
                    let message = self.codec.decode(body).map_err(ClientError::new)?;
                    self.handle_message(from, message).await?;
                } else {
                    self.forward_mesh_to_leadership(MeshEvent::Payload { from, bytes })
                        .await?;
                }
            }
            MeshEvent::SignalingClosed => {}
            MeshEvent::JoinRejected(reason) => {
                return Err(ClientError::message_owned(format!(
                    "signaling server rejected the join: {reason:?}"
                )));
            }
        }
        Ok(())
    }

    async fn handle_message(
        &mut self,
        from: PeerId,
        message: ClientMessageFor<K>,
    ) -> Result<(), ClientError> {
        match message {
            ClientMessage::GameStarted {
                game_id,
                roster_epoch,
                roster,
            } => {
                self.handle_game_started(from, game_id, roster_epoch, roster)
                    .await?;
            }
            ClientMessage::ActionBatchBroadcast(batch) => {
                let local_is_referee = self.active_referee()? == self.mesh.local_id();
                self.accept_signed_batch(from, batch, local_is_referee)
                    .await?;
            }
            ClientMessage::Ready(update) => {
                self.handle_ready_update(
                    from,
                    update,
                    self.active_referee()? == self.mesh.local_id(),
                )
                .await?;
            }
            ClientMessage::TurnClosing { context, reason } => {
                let referee = self.active_referee()?;
                if from != referee || referee == self.mesh.local_id() {
                    return Err(ClientError::message(
                        "turn-closing message was not sent by the active referee",
                    ));
                }
                self.handle_turn_input(TurnInput::TurnClosed { context, reason })
                    .await?;
            }
            ClientMessage::TurnCertificate(certificate) => {
                self.handle_turn_certificate(from, certificate).await?;
            }
            ClientMessage::NonLogged(event) => {
                self.emit(ClientEvent::NonLoggedEventReceived { from, event })
                    .await?;
            }
        }
        Ok(())
    }

    async fn handle_game_started(
        &mut self,
        from: PeerId,
        game_id: Vec<u8>,
        roster_epoch: u64,
        members: Vec<PeerId>,
    ) -> Result<(), ClientError> {
        let id = LeadershipGameId::new(game_id).map_err(ClientError::new)?;
        let roster = Roster::new(roster_epoch, members).map_err(ClientError::new)?;
        if !roster.contains(from) {
            return Err(ClientError::message(
                "game-start message sender is outside the announced roster",
            ));
        }
        self.install_game(&id, &roster)?;
        self.emit(ClientEvent::RosterChanged(roster)).await
    }

    async fn handle_turn_certificate(
        &mut self,
        from: PeerId,
        certificate: SignedCertificate<K::TurnResult, K::Action>,
    ) -> Result<(), ClientError> {
        let referee = self.active_referee()?;
        if from != referee || referee == self.mesh.local_id() {
            return Err(ClientError::message(
                "turn certificate was not sent by the active referee",
            ));
        }
        if self
            .game
            .as_ref()
            .is_some_and(|game| game.last_certificate.as_ref() == Some(&certificate))
        {
            return Ok(());
        }
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        let coordinator = game
            .coordinator
            .as_ref()
            .ok_or_else(|| ClientError::message("no turn is active"))?;
        if certificate.body.context != *coordinator.context() {
            return Err(ClientError::message(
                "turn certificate belongs to a different turn",
            ));
        }
        if certificate.body.previous_turn != game.previous_turn {
            return Err(ClientError::message(
                "turn certificate has an unexpected previous-turn reference",
            ));
        }
        if !matches!(
            coordinator.phase(),
            TurnPhase::CollectingLogs
                | TurnPhase::WaitingForAiLogs
                | TurnPhase::AwaitingResolution
                | TurnPhase::AwaitingSignature
                | TurnPhase::Certified
        ) {
            return Err(ClientError::message(
                "turn certificate arrived before action entry was closed",
            ));
        }
        let statement = self
            .codec
            .turn_certificate_signing_bytes(&certificate.body)
            .map_err(ClientError::new)?;
        if !self
            .auth
            .verify(referee, &statement, &certificate.signature)
            .map_err(ClientError::new)?
        {
            return Err(ClientError::message("invalid turn certificate signature"));
        }
        self.advance_turn(certificate).await
    }

    async fn forward_mesh_to_leadership(&mut self, event: MeshEvent) -> Result<(), ClientError> {
        if self.game.is_some() {
            self.handle_leadership_input(LeadershipInput::MeshEvent(event))
                .await?;
        }
        Ok(())
    }
}

fn graph_snapshot<T, C>(mesh: &Mesh<T, C>) -> NetworkGraph
where
    T: Transport + 'static,
    C: Clock + Clone + 'static,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as mesh::transport::PeerSession>::Channel: 'static,
{
    NetworkGraph {
        peers: mesh.peers().collect(),
        edges: mesh.topology_edges(),
        topology: mesh.topology(),
    }
}

#[derive(Clone)]
struct MeshAuthSigner<A>(A);

impl<A: ClientAuth> MeshSigner for MeshAuthSigner<A> {
    fn peer_id(&self) -> PeerId {
        self.0.peer_id()
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, MeshSignatureError> {
        self.0
            .sign(message)
            .map_err(|error| MeshSignatureError::new(error.to_string()))
    }
}

#[derive(Clone)]
struct MeshAuthVerifier<A>(A);

impl<A: ClientAuth> MeshVerifier for MeshAuthVerifier<A> {
    fn verify(
        &self,
        signer: PeerId,
        message: &[u8],
        signature: &[u8],
    ) -> Result<bool, MeshSignatureError> {
        self.0
            .verify(signer, message, signature)
            .map_err(|error| MeshSignatureError::new(error.to_string()))
    }
}

impl<A: ClientAuth> leadership::Signer for MeshAuthSigner<A> {
    fn sign(&self, statement: &[u8]) -> Result<Vec<u8>, leadership::SignatureError> {
        self.0
            .sign(statement)
            .map_err(|error| leadership::SignatureError::new(error.to_string()))
    }
}

impl<A: ClientAuth> leadership::Verifier for MeshAuthVerifier<A> {
    fn verify(
        &self,
        signer: PeerId,
        statement: &[u8],
        signature: &[u8],
    ) -> Result<(), leadership::SignatureError> {
        match self.0.verify(signer, statement, signature) {
            Ok(true) => Ok(()),
            Ok(false) => Err(leadership::SignatureError::new("invalid signature")),
            Err(error) => Err(leadership::SignatureError::new(error.to_string())),
        }
    }
}
