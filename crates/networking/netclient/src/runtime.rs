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
    ReadyUpdate, SeatId, SignedCertificate, TurnContext, TurnCoordinator, TurnId, TurnLog,
    TurnPhase, TurnResolution,
};

use crate::{
    ActionBatch, Client, ClientAuth, ClientCodec, ClientError, ClientEvent, ClientEventResult,
    ClientMessage, ClientMessageFor, ClientView, Command, LeadershipStore, NetworkConfig,
    NetworkGraph, RosterChangeCertificate, SignedActionBatch, TurnStatus,
};

const CLIENT_MESSAGE_MAGIC: [u8; 4] = *b"SGC\x02";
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
    mesh: Mesh<T, C>,
    commands: mpsc::Receiver<Command<K>>,
    events: mpsc::Sender<ClientEventResult<K>>,
    view: Arc<Mutex<ClientView>>,
    auth: A,
    storage: S,
    codec: K,
    game: Option<Game<K>>,
    pending_admission: Option<PendingAdmission>,
    clock: C,
    election_timing: crate::ElectionTiming,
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
    local_voted_term: Option<u64>,
    reconnect_grace_deadline: Option<u64>,
    replacement_election_deadline: Option<(u64, u64)>,
    pending_restart_term: Option<u64>,
    pending_roster_change: Option<PendingRosterChange>,
}

#[derive(Debug, Clone)]
struct PendingRosterChange {
    proposal: crate::RosterChangeProposal,
    approvals: BTreeMap<PeerId, Vec<u8>>,
    certificate: Option<crate::CommittedRosterChange>,
}

#[derive(Debug, Clone)]
struct PendingAdmission {
    committed: crate::CommittedRosterChange,
    progress: AdmissionProgress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct AdmissionProgress {
    boundary: Option<u64>,
    state_restored: bool,
}

impl AdmissionProgress {
    fn record_boundary(&mut self, turn_id: u64) -> Result<bool, ClientError> {
        match self.boundary {
            Some(previous) if previous == turn_id => Ok(false),
            Some(_) => Err(ClientError::message(
                "admission received conflicting turn boundaries",
            )),
            None => {
                self.boundary = Some(turn_id);
                Ok(true)
            }
        }
    }

    fn confirm_state_restored(&mut self) -> Result<bool, ClientError> {
        if self.boundary.is_none() {
            return Err(ClientError::message(
                "the signed admission turn boundary has not been received",
            ));
        }
        self.state_restored = true;
        Ok(true)
    }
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
                    command = command => Tick::Command(command),
                    event = event => Tick::Mesh(event),
                    () = timer => Tick::Timer,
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
                Tick::Timer => {
                    if let Err(error) = self.handle_timers().await {
                        self.emit_error(error).await?;
                    }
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

    fn next_timer_deadline(&mut self) -> Option<u64> {
        let mut deadline = self.game.as_ref().and_then(|game| {
            [
                game.reconnect_grace_deadline,
                game.replacement_election_deadline
                    .map(|(_, deadline)| deadline),
            ]
            .into_iter()
            .flatten()
            .min()
        });
        if deadline.is_some() && !self.election_timing.status_interval.is_zero() {
            let interval = duration_ms(self.election_timing.status_interval);
            let status_deadline = *self
                .status_refresh_deadline
                .get_or_insert_with(|| self.clock.now_ms().saturating_add(interval));
            deadline = Some(deadline.map_or(status_deadline, |timer| timer.min(status_deadline)));
        } else {
            self.status_refresh_deadline = None;
        }
        deadline
    }

    async fn handle_timers(&mut self) -> Result<(), ClientError> {
        let now = self.clock.now_ms();
        let (grace_expired, election_expired) = {
            let Some(game) = self.game.as_mut() else {
                return Ok(());
            };
            let grace_expired = game
                .reconnect_grace_deadline
                .is_some_and(|deadline| now >= deadline);
            if grace_expired {
                game.reconnect_grace_deadline = None;
            }
            let election_expired = game
                .replacement_election_deadline
                .is_some_and(|(_, deadline)| now >= deadline);
            if election_expired {
                game.replacement_election_deadline = None;
            }
            (grace_expired, election_expired)
        };

        if grace_expired {
            self.resume_replacement_election_after_grace().await?;
            if self
                .game
                .as_ref()
                .is_some_and(|game| game.pending_restart_term.is_some())
            {
                Box::pin(self.retry_replacement_election()).await?;
            }
        }
        if election_expired {
            self.retry_replacement_election().await?;
        }
        self.refresh_timing_status().await
    }

    async fn resume_replacement_election_after_grace(&mut self) -> Result<(), ClientError> {
        let local = self.mesh.local_id();
        if !self.election_timing.replacement_timeout.is_zero()
            && let Some(game) = &mut self.game
            && let LeadershipState::Voting {
                term,
                previous_referee: Some(_),
            } = game.machine.state()
            && game.replacement_election_deadline.is_none()
        {
            game.replacement_election_deadline = Some((
                *term,
                self.clock
                    .now_ms()
                    .saturating_add(duration_ms(self.election_timing.replacement_timeout)),
            ));
        }
        let action = self
            .game
            .as_ref()
            .and_then(|game| match game.machine.state() {
                LeadershipState::Paused { referee, .. } => game
                    .machine
                    .highest_term()
                    .checked_add(1)
                    .and_then(|term| retry_candidate(&game.roster, Some(*referee), term))
                    .filter(|candidate| *candidate == local)
                    .map(|_| LeadershipInput::StartElection { candidate: local }),
                LeadershipState::Voting {
                    term,
                    previous_referee: Some(referee),
                } if game.local_voted_term != Some(*term) => {
                    retry_candidate(&game.roster, Some(*referee), *term)
                        .filter(|candidate| *candidate == local)
                        .map(|_| LeadershipInput::CastVote {
                            term: *term,
                            candidate: local,
                        })
                }
                _ => None,
            });
        if let Some(input) = action {
            let voted_term = match &input {
                LeadershipInput::CastVote { term, .. } => Some(*term),
                _ => None,
            };
            self.handle_leadership_input(input).await?;
            if let Some(term) = voted_term
                && let Some(game) = &mut self.game
            {
                game.local_voted_term = Some(term);
            }
        }
        Ok(())
    }

    async fn retry_replacement_election(&mut self) -> Result<(), ClientError> {
        if self.reconnect_grace_active() {
            if let Some(game) = &mut self.game
                && let LeadershipState::Voting { term, .. } = game.machine.state()
            {
                game.pending_restart_term = term.checked_add(1);
            }
            return Ok(());
        }
        let local = self.mesh.local_id();
        let retry = self.game.as_ref().and_then(|game| {
            let LeadershipState::Voting {
                term,
                previous_referee: Some(referee),
            } = game.machine.state()
            else {
                return None;
            };
            let next_term = term.checked_add(1)?;
            let candidate = retry_candidate(&game.roster, Some(*referee), next_term)?;
            Some((*term, next_term, candidate))
        });
        if let Some((term, next_term, candidate)) = retry {
            if let Some(game) = &mut self.game {
                game.pending_restart_term = Some(next_term);
            }
            if candidate == local {
                self.handle_leadership_input(LeadershipInput::RestartElection {
                    term,
                    candidate: local,
                })
                .await?;
            }
        }
        Ok(())
    }

    async fn refresh_timing_status(&mut self) -> Result<(), ClientError> {
        let now = self.clock.now_ms();
        let status = self
            .game
            .as_ref()
            .map_or_else(crate::ElectionTimingStatus::default, |game| {
                crate::ElectionTimingStatus {
                    reconnect_grace_remaining: game
                        .reconnect_grace_deadline
                        .map(|deadline| Duration::from_millis(deadline.saturating_sub(now))),
                    replacement_timeout_remaining: game
                        .replacement_election_deadline
                        .map(|(_, deadline)| Duration::from_millis(deadline.saturating_sub(now))),
                    retry_pending_for_term: game.pending_restart_term,
                }
            });
        let changed = {
            let mut view = self
                .view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if view.election_timing == status {
                false
            } else {
                view.election_timing = status;
                true
            }
        };
        if changed {
            self.emit(ClientEvent::ElectionTimingChanged(status))
                .await?;
        }
        let interval = duration_ms(self.election_timing.status_interval);
        self.status_refresh_deadline = (interval > 0
            && (status.reconnect_grace_remaining.is_some()
                || status.replacement_timeout_remaining.is_some()))
        .then(|| now.saturating_add(interval));
        Ok(())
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
            Command::RequestGameAdmission { game_id, reply } => {
                let result = self.request_game_admission(game_id).await;
                let _ = reply.send(result);
            }
            Command::ProposeRosterAddition { added_peer, reply } => {
                let result = self.propose_roster_addition(added_peer).await;
                let _ = reply.send(result);
            }
            Command::ApproveRosterChange { proposal, reply } => {
                let result = self.approve_roster_change(proposal).await;
                let _ = reply.send(result);
            }
            Command::ConfirmAdmissionStateRestored { reply } => {
                let result = self.confirm_admission_state_restored().await;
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

    async fn request_game_admission(
        &mut self,
        game_id: LeadershipGameId,
    ) -> Result<(), ClientError> {
        if self.game.is_some() || self.pending_admission.is_some() {
            return Err(ClientError::message(
                "this peer already has an active or pending game",
            ));
        }
        self.broadcast_mesh_message(ClientMessage::JoinGameRequest {
            game_id: game_id.as_bytes().to_vec(),
        })
        .await
    }

    async fn propose_roster_addition(&mut self, added_peer: PeerId) -> Result<(), ClientError> {
        let (game_id, old_roster, term, referee, mut seat_assignments) = {
            let game = self
                .game
                .as_ref()
                .ok_or_else(|| ClientError::message("no game is active"))?;
            let (referee, term) = match game.machine.state() {
                LeadershipState::Active { referee, term } => (*referee, *term),
                _ => return Err(ClientError::message("there is no active referee")),
            };
            if referee != self.mesh.local_id() {
                return Err(ClientError::message(
                    "only the active referee can propose a roster change",
                ));
            }
            if game.pending_roster_change.is_some() {
                return Err(ClientError::message("a roster change is already pending"));
            }
            if game.roster.contains(added_peer) || self.mesh.status(added_peer).is_none() {
                return Err(ClientError::message(
                    "the proposed peer must be a mesh peer outside the current roster",
                ));
            }
            (
                game.id.clone(),
                game.roster.clone(),
                term,
                referee,
                game.seats
                    .iter()
                    .map(|(peer, seat)| (*peer, *seat))
                    .collect::<Vec<_>>(),
            )
        };
        let mut members = old_roster.members().collect::<Vec<_>>();
        members.push(added_peer);
        let next_epoch = old_roster
            .epoch()
            .checked_add(1)
            .ok_or_else(|| ClientError::message("roster epoch exhausted"))?;
        let new_roster = Roster::new(next_epoch, members).map_err(ClientError::new)?;
        let added_seat = u32::try_from(old_roster.len()).map_err(ClientError::new)?;
        seat_assignments.push((added_peer, SeatId(added_seat)));
        let mut proposal = crate::RosterChangeProposal {
            game_id: game_id.as_bytes().to_vec(),
            proposer: referee,
            added_peer,
            old_roster,
            new_roster,
            seat_assignments,
            leadership_term: term,
            proposer_signature: Vec::new(),
        };
        proposal.proposer_signature = self
            .auth
            .sign(&roster_proposal_signing_bytes(&proposal)?)
            .map_err(ClientError::new)?;
        self.game
            .as_mut()
            .ok_or_else(|| ClientError::message("no game is active"))?
            .pending_roster_change = Some(PendingRosterChange {
            proposal: proposal.clone(),
            approvals: BTreeMap::new(),
            certificate: None,
        });
        self.emit(ClientEvent::RosterChangeProposed(proposal.clone()))
            .await?;
        self.broadcast_message(ClientMessage::RosterChangeProposal(proposal.clone()))
            .await?;
        self.approve_roster_change(proposal).await
    }

    async fn approve_roster_change(
        &mut self,
        proposal: crate::RosterChangeProposal,
    ) -> Result<(), ClientError> {
        self.validate_roster_proposal(&proposal, true)?;
        let local = self.mesh.local_id();
        let (game_id, old_epoch) = (
            LeadershipGameId::new(proposal.game_id.clone()).map_err(ClientError::new)?,
            proposal.old_roster.epoch(),
        );
        let approval_signature = match self
            .storage
            .load_roster_approval(&game_id, old_epoch)
            .map_err(ClientError::new)?
        {
            Some((previous_peer, signature)) if previous_peer == proposal.added_peer => signature,
            Some(_) => {
                return Err(ClientError::message(
                    "this peer already approved a different roster addition",
                ));
            }
            None => {
                let statement = RosterChangeCertificate::signing_bytes(
                    &game_id,
                    proposal.proposer,
                    proposal.added_peer,
                    &proposal.old_roster,
                    &proposal.new_roster,
                    local,
                )
                .map_err(ClientError::new)?;
                let signature = self.auth.sign(&statement).map_err(ClientError::new)?;
                self.storage
                    .save_roster_approval(&game_id, old_epoch, proposal.added_peer, &signature)
                    .map_err(ClientError::new)?;
                signature
            }
        };
        let approval = crate::RosterChangeApproval::new(local, approval_signature.clone());
        self.record_roster_approval(&proposal, approval).await?;
        self.broadcast_message(ClientMessage::RosterChangeApproval {
            proposal,
            approval: crate::RosterChangeApproval::new(local, approval_signature),
        })
        .await
    }

    fn validate_roster_proposal(
        &self,
        proposal: &crate::RosterChangeProposal,
        require_local_member: bool,
    ) -> Result<(), ClientError> {
        let game_id = LeadershipGameId::new(proposal.game_id.clone()).map_err(ClientError::new)?;
        if proposal.proposer != self.mesh.local_id() && require_local_member {
            let game = self
                .game
                .as_ref()
                .ok_or_else(|| ClientError::message("no game is active"))?;
            if game.id != game_id || game.roster != proposal.old_roster {
                return Err(ClientError::message(
                    "roster proposal does not match the active game",
                ));
            }
        }
        if proposal.old_roster.epoch().checked_add(1) != Some(proposal.new_roster.epoch())
            || proposal.new_roster.len() != proposal.old_roster.len() + 1
            || proposal.old_roster.contains(proposal.added_peer)
            || !proposal.new_roster.contains(proposal.added_peer)
            || !proposal
                .old_roster
                .members()
                .all(|peer| proposal.new_roster.contains(peer))
            || !proposal.old_roster.contains(proposal.proposer)
        {
            return Err(ClientError::message("invalid roster proposal transition"));
        }
        let assignments = proposal
            .seat_assignments
            .iter()
            .copied()
            .collect::<BTreeMap<_, _>>();
        let assigned_seats = assignments
            .values()
            .map(|seat| seat.0)
            .collect::<std::collections::BTreeSet<_>>();
        if assignments.len() != proposal.seat_assignments.len()
            || assignments.len() != proposal.new_roster.len()
            || proposal
                .new_roster
                .members()
                .any(|peer| !assignments.contains_key(&peer))
            || assigned_seats.len() != assignments.len()
            || assigned_seats
                .iter()
                .copied()
                .enumerate()
                .any(|(expected, actual)| u32::try_from(expected).ok() != Some(actual))
        {
            return Err(ClientError::message(
                "roster proposal has invalid seat assignments",
            ));
        }
        let statement = roster_proposal_signing_bytes(proposal)?;
        if !self
            .auth
            .verify(proposal.proposer, &statement, &proposal.proposer_signature)
            .map_err(ClientError::new)?
        {
            return Err(ClientError::message(
                "invalid roster proposal leadership signature",
            ));
        }
        if let Some(game) = &self.game
            && require_local_member
        {
            match game.machine.state() {
                LeadershipState::Active { referee, term }
                    if *referee == proposal.proposer
                        && *term == proposal.leadership_term
                        && game.id == game_id
                        && game.roster == proposal.old_roster
                        && game
                            .seats
                            .iter()
                            .all(|(peer, seat)| assignments.get(peer) == Some(seat)) => {}
                _ => {
                    return Err(ClientError::message(
                        "roster proposal is not authorized by the active referee",
                    ));
                }
            }
        }
        Ok(())
    }

    async fn record_roster_approval(
        &mut self,
        proposal: &crate::RosterChangeProposal,
        approval: crate::RosterChangeApproval,
    ) -> Result<(), ClientError> {
        let game_id = LeadershipGameId::new(proposal.game_id.clone()).map_err(ClientError::new)?;
        let statement = RosterChangeCertificate::signing_bytes(
            &game_id,
            proposal.proposer,
            proposal.added_peer,
            &proposal.old_roster,
            &proposal.new_roster,
            approval.voter(),
        )
        .map_err(ClientError::new)?;
        if !proposal.old_roster.contains(approval.voter())
            || !self
                .auth
                .verify(approval.voter(), &statement, approval.signature())
                .map_err(ClientError::new)?
        {
            return Err(ClientError::message("invalid roster approval signature"));
        }
        let is_new_approval = if let Some(game) = &mut self.game {
            let pending = game
                .pending_roster_change
                .get_or_insert_with(|| PendingRosterChange {
                    proposal: proposal.clone(),
                    approvals: BTreeMap::new(),
                    certificate: None,
                });
            if pending.proposal != *proposal {
                return Err(ClientError::message(
                    "a conflicting roster proposal is already pending",
                ));
            }
            match pending.approvals.get(&approval.voter()) {
                Some(existing) if existing == approval.signature() => false,
                Some(_) => {
                    return Err(ClientError::message(
                        "voter sent conflicting signatures for one roster proposal",
                    ));
                }
                None => {
                    pending
                        .approvals
                        .insert(approval.voter(), approval.signature().to_vec());
                    true
                }
            }
        } else {
            return Ok(());
        };
        if is_new_approval {
            self.emit(ClientEvent::RosterChangeApprovalReceived {
                voter: approval.voter(),
                added_peer: proposal.added_peer,
            })
            .await?;
        }
        self.try_commit_roster_change(proposal).await
    }

    async fn try_commit_roster_change(
        &mut self,
        proposal: &crate::RosterChangeProposal,
    ) -> Result<(), ClientError> {
        let (approvals, already_committed) = {
            let game = self
                .game
                .as_ref()
                .ok_or_else(|| ClientError::message("no game is active"))?;
            let Some(pending) = game.pending_roster_change.as_ref() else {
                return Ok(());
            };
            if pending.proposal != *proposal {
                return Ok(());
            }
            (
                pending
                    .approvals
                    .iter()
                    .map(|(voter, signature)| {
                        crate::RosterChangeApproval::new(*voter, signature.clone())
                    })
                    .collect::<Vec<_>>(),
                pending.certificate.is_some(),
            )
        };
        if already_committed || approvals.len() < proposal.old_roster.quorum() {
            return Ok(());
        }
        let game_id = LeadershipGameId::new(proposal.game_id.clone()).map_err(ClientError::new)?;
        let certificate = RosterChangeCertificate::new(
            game_id,
            proposal.proposer,
            proposal.added_peer,
            proposal.old_roster.clone(),
            proposal.new_roster.clone(),
            approvals,
        )
        .map_err(ClientError::new)?;
        certificate
            .verify(&MeshAuthVerifier(self.auth.clone()))
            .map_err(ClientError::new)?;
        let committed = crate::CommittedRosterChange {
            proposal: proposal.clone(),
            certificate,
        };
        if let Some(pending) = self
            .game
            .as_mut()
            .and_then(|game| game.pending_roster_change.as_mut())
        {
            pending.certificate = Some(committed.clone());
        }
        if self.mesh.local_id() == proposal.proposer {
            self.broadcast_roster_change(committed.clone()).await?;
        }
        self.emit(ClientEvent::RosterChangeCommitted(committed))
            .await
    }

    async fn confirm_admission_state_restored(&mut self) -> Result<(), ClientError> {
        let Some(pending) = self.pending_admission.as_mut() else {
            return Err(ClientError::message(
                "no committed admission is awaiting state restoration",
            ));
        };
        pending.progress.confirm_state_restored()?;
        self.activate_pending_admission().await
    }

    async fn activate_pending_admission(&mut self) -> Result<(), ClientError> {
        let pending = self
            .pending_admission
            .clone()
            .ok_or_else(|| ClientError::message("no admission is pending"))?;
        let Some(turn_id) = pending.progress.boundary else {
            return Ok(());
        };
        if !pending.progress.state_restored {
            return Ok(());
        }
        let next_turn = turn_id
            .checked_add(1)
            .ok_or_else(|| ClientError::message("turn identifier exhausted"))?;
        self.install_admitted_game(&pending.committed, next_turn, TurnId(turn_id))?;
        self.pending_admission = None;
        let roster = pending.committed.proposal.new_roster.clone();
        self.emit(ClientEvent::RosterChanged(roster.clone()))
            .await?;
        self.emit(ClientEvent::AdmissionActivated { roster, next_turn })
            .await?;
        self.refresh_turn_view().await?;
        Ok(())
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
            local_voted_term: None,
            reconnect_grace_deadline: None,
            replacement_election_deadline: None,
            pending_restart_term: None,
            pending_roster_change: None,
        });
        {
            let mut view = self
                .view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            view.roster = Some(roster.clone());
            view.local_seat = self
                .game
                .as_ref()
                .and_then(|game| game.seat(self.mesh.local_id()));
            view.turn_id = Some(TurnId(0));
            view.leadership = Some(LeadershipState::AwaitingInitialElection);
            view.turn = None;
        }
        Ok(())
    }

    fn install_admitted_game(
        &mut self,
        committed: &crate::CommittedRosterChange,
        next_turn: u64,
        previous_turn: TurnId,
    ) -> Result<(), ClientError> {
        if self.game.is_some() {
            return Err(ClientError::message(
                "cannot activate admission while another game is active",
            ));
        }
        let proposal = &committed.proposal;
        if proposal.added_peer != self.mesh.local_id() {
            return Err(ClientError::message(
                "committed admission is for a different peer",
            ));
        }
        let id = LeadershipGameId::new(proposal.game_id.clone()).map_err(ClientError::new)?;
        let term = proposal.leadership_term;
        let baseline = PersistedState::new(id.clone(), proposal.new_roster.epoch(), term, None);
        if self
            .storage
            .load(&id, proposal.new_roster.epoch())
            .map_err(ClientError::new)?
            .is_some_and(|existing| {
                existing.highest_term() > term || existing.voted_for().is_some()
            })
        {
            return Err(ClientError::message(
                "stored election state conflicts with the admitted roster baseline",
            ));
        }
        self.storage.save(&baseline).map_err(ClientError::new)?;
        let machine = LeadershipMachine::new(
            id.clone(),
            self.mesh.local_id(),
            proposal.new_roster.clone(),
            Some(proposal.proposer),
            term,
            baseline,
        )
        .map_err(ClientError::new)?;
        let seats = proposal
            .seat_assignments
            .iter()
            .copied()
            .collect::<BTreeMap<_, _>>();
        if !seats.contains_key(&self.mesh.local_id()) {
            return Err(ClientError::message(
                "admission proposal omits the local peer's seat",
            ));
        }
        self.game = Some(Game {
            id,
            roster: proposal.new_roster.clone(),
            seats,
            machine,
            turn_id: next_turn,
            previous_turn: Some(previous_turn),
            coordinator: None,
            local_ready_revision: 0,
            last_certificate: None,
            local_voted_term: None,
            reconnect_grace_deadline: None,
            replacement_election_deadline: None,
            pending_restart_term: None,
            pending_roster_change: None,
        });
        {
            let mut view = self
                .view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            view.roster = Some(proposal.new_roster.clone());
            view.local_seat = self
                .game
                .as_ref()
                .and_then(|game| game.seat(self.mesh.local_id()));
            view.turn_id = Some(TurnId(next_turn));
            view.leadership = Some(LeadershipState::Active {
                referee: proposal.proposer,
                term,
            });
        }
        self.start_turn_if_needed()?;
        Ok(())
    }

    async fn confirm_state_restored(&mut self) -> Result<(), ClientError> {
        let (input, restored_statement) = match self.game.as_ref() {
            None => {
                return Err(ClientError::message(
                    "the local peer is not awaiting referee restoration",
                ));
            }
            Some(game) => match game.machine.state() {
                LeadershipState::ElectedAwaitingActivation { referee, term }
                    if *referee == self.mesh.local_id() =>
                {
                    (LeadershipInput::StateRestored { term: *term }, None)
                }
                LeadershipState::Paused { referee, term } if *referee == self.mesh.local_id() => {
                    let id = game.id.as_bytes();
                    let statement = referee_restored_signing_bytes(id, *term)?;
                    (
                        LeadershipInput::CurrentRefereeRestored { term: *term },
                        Some((id.to_vec(), *term, statement)),
                    )
                }
                _ => {
                    return Err(ClientError::message(
                        "the local peer is not awaiting referee restoration",
                    ));
                }
            },
        };
        self.handle_leadership_input(input).await?;
        if let Some((game_id, term, statement)) = restored_statement {
            let signature = self.auth.sign(&statement).map_err(ClientError::new)?;
            self.broadcast_message(ClientMessage::RefereeRestored {
                game_id,
                term,
                signature,
            })
            .await?;
        }
        Ok(())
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
        if self.reconnect_grace_active() {
            return Err(ClientError::message(
                "replacement nominations are paused during reconnect grace",
            ));
        }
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
        let voted_term = match &input {
            LeadershipInput::CastVote { term, .. } => Some(*term),
            _ => None,
        };
        self.handle_leadership_input(input).await?;
        if let Some(term) = voted_term
            && let Some(game) = &mut self.game
        {
            game.local_voted_term = Some(term);
        }
        Ok(())
    }

    async fn vote_for(&mut self, candidate: PeerId) -> Result<(), ClientError> {
        if self.reconnect_grace_active() {
            return Err(ClientError::message(
                "replacement votes are paused during reconnect grace",
            ));
        }
        let term = match self.game.as_ref().map(|game| game.machine.state()) {
            Some(LeadershipState::Voting { term, .. }) => *term,
            _ => return Err(ClientError::message("there is no election in progress")),
        };
        self.handle_leadership_input(LeadershipInput::CastVote { term, candidate })
            .await?;
        if let Some(game) = &mut self.game {
            game.local_voted_term = Some(term);
        }
        Ok(())
    }

    async fn restart_election(&mut self) -> Result<(), ClientError> {
        if self.reconnect_grace_active() {
            return Err(ClientError::message(
                "replacement elections are paused during reconnect grace",
            ));
        }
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

    fn reconnect_grace_active(&self) -> bool {
        self.game
            .as_ref()
            .and_then(|game| game.reconnect_grace_deadline)
            .is_some_and(|deadline| self.clock.now_ms() < deadline)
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

    async fn broadcast_mesh_message(
        &mut self,
        message: ClientMessageFor<K>,
    ) -> Result<(), ClientError> {
        let payload = self.encode_message(&message)?;
        let peers = self.mesh.peers().map(|(peer, _)| peer).collect::<Vec<_>>();
        for peer in peers {
            self.mesh
                .send(peer, &payload)
                .await
                .map_err(ClientError::new)?;
        }
        Ok(())
    }

    async fn broadcast_roster_change(
        &mut self,
        committed: crate::CommittedRosterChange,
    ) -> Result<(), ClientError> {
        let payload =
            self.encode_message(&ClientMessage::RosterChangeCertificate(committed.clone()))?;
        let mut recipients = committed
            .proposal
            .old_roster
            .members()
            .collect::<std::collections::BTreeSet<_>>();
        recipients.insert(committed.proposal.added_peer);
        for peer in recipients {
            if peer != self.mesh.local_id() {
                self.mesh
                    .send(peer, &payload)
                    .await
                    .map_err(ClientError::new)?;
            }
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
                    self.update_timers_for_leadership(&state);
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
                    self.refresh_timing_status().await?;
                }
                LeadershipEffect::CandidateNominated { term, candidate } => {
                    if candidate == self.mesh.local_id()
                        && let Some(game) = &mut self.game
                    {
                        game.local_voted_term = Some(term);
                    }
                    self.emit(ClientEvent::CandidateNominated { term, candidate })
                        .await?;
                }
                LeadershipEffect::ElectionCertified(certificate) => {
                    self.emit(ClientEvent::ElectionCertified(certificate))
                        .await?;
                }
                LeadershipEffect::ElectionSplit { term } => {
                    self.emit(ClientEvent::ElectionSplit { term }).await?;
                    Box::pin(self.retry_replacement_election()).await?;
                    self.refresh_timing_status().await?;
                }
            }
        }
        Ok(())
    }

    fn update_timers_for_leadership(&mut self, state: &LeadershipState) {
        let Some(game) = &mut self.game else {
            return;
        };
        match state {
            LeadershipState::Active { .. } => {
                game.reconnect_grace_deadline = None;
                game.replacement_election_deadline = None;
                game.pending_restart_term = None;
                game.local_voted_term = None;
            }
            LeadershipState::Voting {
                term,
                previous_referee: Some(_),
            } => {
                if game.pending_restart_term == Some(*term) {
                    game.pending_restart_term = None;
                }
                if game
                    .replacement_election_deadline
                    .is_some_and(|(timer_term, _)| timer_term != *term)
                {
                    game.replacement_election_deadline = None;
                }
                if !self.election_timing.replacement_timeout.is_zero()
                    && game.reconnect_grace_deadline.is_none()
                    && game.replacement_election_deadline.is_none()
                {
                    game.replacement_election_deadline = Some((
                        *term,
                        self.clock
                            .now_ms()
                            .saturating_add(duration_ms(self.election_timing.replacement_timeout)),
                    ));
                }
            }
            LeadershipState::ElectedAwaitingActivation { .. } => {
                game.replacement_election_deadline = None;
            }
            LeadershipState::Paused { .. }
            | LeadershipState::AwaitingInitialElection
            | LeadershipState::Voting {
                previous_referee: None,
                ..
            } => {}
        }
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
                    let roster_change = self
                        .game
                        .as_ref()
                        .and_then(|game| game.pending_roster_change.as_ref())
                        .and_then(|pending| pending.certificate.clone());
                    let roster_change_signature = match &roster_change {
                        Some(committed) => {
                            let turn_statement = self
                                .codec
                                .turn_certificate_signing_bytes(&certificate.body)
                                .map_err(ClientError::new)?;
                            let statement = roster_boundary_signing_bytes(
                                &turn_statement,
                                &certificate.signature,
                                committed,
                            )?;
                            Some(self.auth.sign(&statement).map_err(ClientError::new)?)
                        }
                        None => None,
                    };
                    let boundary_message = ClientMessage::TurnCertificate {
                        certificate: certificate.clone(),
                        roster_change: roster_change.clone(),
                        roster_change_signature,
                    };
                    if let Some(committed) = &roster_change {
                        self.persist_roster_baseline(committed)?;
                    }
                    self.broadcast_message(boundary_message.clone()).await?;
                    if let Some(committed) = &roster_change {
                        self.send_message(committed.proposal.added_peer, boundary_message)
                            .await?;
                    }
                    self.advance_turn(certificate, roster_change).await?;
                }
            }
        }
        self.refresh_turn_view().await
    }

    async fn advance_turn(
        &mut self,
        certificate: SignedCertificate<K::TurnResult, K::Action>,
        roster_change: Option<crate::CommittedRosterChange>,
    ) -> Result<(), ClientError> {
        let context = certificate.body.context.clone();
        let result = certificate.body.result.clone();
        let game = self
            .game
            .as_ref()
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
        if let Some(committed) = &roster_change {
            self.activate_roster_change(committed, &context).await?;
        }
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        if game.coordinator.is_none() {
            return Err(ClientError::message("no turn is active"));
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

    async fn activate_roster_change(
        &mut self,
        committed: &crate::CommittedRosterChange,
        boundary: &TurnContext,
    ) -> Result<(), ClientError> {
        let proposal = &committed.proposal;
        let (game_id, current_term, added_seat) =
            self.validate_roster_activation(committed, boundary)?;
        let baseline = PersistedState::new(
            game_id.clone(),
            proposal.new_roster.epoch(),
            current_term,
            None,
        );
        if self
            .storage
            .load(&game_id, proposal.new_roster.epoch())
            .map_err(ClientError::new)?
            .is_some_and(|existing| {
                existing.highest_term() > current_term || existing.voted_for().is_some()
            })
        {
            return Err(ClientError::message(
                "stored election state conflicts with the roster transition",
            ));
        }
        self.storage.save(&baseline).map_err(ClientError::new)?;
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        game.machine
            .install_roster(proposal.new_roster.clone(), baseline)
            .map_err(ClientError::new)?;
        game.seats.insert(proposal.added_peer, added_seat);
        game.roster = proposal.new_roster.clone();
        game.pending_roster_change = None;
        {
            let mut view = self
                .view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            view.roster = Some(proposal.new_roster.clone());
            view.local_seat = self
                .game
                .as_ref()
                .and_then(|game| game.seat(self.mesh.local_id()));
            view.leadership = Some(LeadershipState::Active {
                referee: proposal.proposer,
                term: current_term,
            });
        }
        self.emit(ClientEvent::RosterChanged(proposal.new_roster.clone()))
            .await?;
        self.emit(ClientEvent::RosterChangeActivated {
            roster: proposal.new_roster.clone(),
            added_peer: proposal.added_peer,
        })
        .await
    }

    fn validate_roster_activation(
        &self,
        committed: &crate::CommittedRosterChange,
        boundary: &TurnContext,
    ) -> Result<(LeadershipGameId, u64, SeatId), ClientError> {
        let proposal = &committed.proposal;
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        let current_term = match game.machine.state() {
            LeadershipState::Active { referee, term }
                if *referee == proposal.proposer
                    && *term == proposal.leadership_term
                    && game.roster == proposal.old_roster =>
            {
                *term
            }
            _ => return Err(ClientError::message("roster change is not authorized")),
        };
        let expected_pending = game
            .pending_roster_change
            .as_ref()
            .and_then(|pending| pending.certificate.as_ref());
        if game.id.as_bytes() != proposal.game_id
            || boundary.leadership_term.0 != proposal.leadership_term
            || expected_pending.is_some_and(|pending| pending != committed)
        {
            return Err(ClientError::message(
                "roster change does not match the signed turn boundary",
            ));
        }
        let certificate = &committed.certificate;
        if certificate.game_id().as_bytes() != proposal.game_id
            || certificate.proposer() != proposal.proposer
            || certificate.added_peer() != proposal.added_peer
            || certificate.old_roster() != &proposal.old_roster
            || certificate.new_roster() != &proposal.new_roster
        {
            return Err(ClientError::message(
                "roster certificate contents do not match its proposal",
            ));
        }
        self.validate_roster_proposal(proposal, true)?;
        certificate
            .verify(&MeshAuthVerifier(self.auth.clone()))
            .map_err(ClientError::new)?;
        let game_id = LeadershipGameId::new(proposal.game_id.clone()).map_err(ClientError::new)?;
        let added_seat = proposal
            .seat_assignments
            .iter()
            .find_map(|(peer, seat)| (*peer == proposal.added_peer).then_some(*seat))
            .ok_or_else(|| ClientError::message("roster proposal omits the new peer's seat"))?;
        Ok((game_id, current_term, added_seat))
    }

    fn persist_roster_baseline(
        &self,
        committed: &crate::CommittedRosterChange,
    ) -> Result<(), ClientError> {
        let proposal = &committed.proposal;
        self.validate_roster_proposal(proposal, true)?;
        committed
            .certificate
            .verify(&MeshAuthVerifier(self.auth.clone()))
            .map_err(ClientError::new)?;
        let game_id = LeadershipGameId::new(proposal.game_id.clone()).map_err(ClientError::new)?;
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        let current_term = match game.machine.state() {
            LeadershipState::Active { referee, term }
                if *referee == proposal.proposer
                    && *term == proposal.leadership_term
                    && game.roster == proposal.old_roster =>
            {
                *term
            }
            _ => {
                return Err(ClientError::message(
                    "roster change is not authorized by the active referee",
                ));
            }
        };
        let baseline = PersistedState::new(
            game_id.clone(),
            proposal.new_roster.epoch(),
            current_term,
            None,
        );
        if self
            .storage
            .load(&game_id, proposal.new_roster.epoch())
            .map_err(ClientError::new)?
            .is_some_and(|existing| {
                existing.highest_term() > current_term || existing.voted_for().is_some()
            })
        {
            return Err(ClientError::message(
                "stored election state conflicts with the roster transition",
            ));
        }
        self.storage.save(&baseline).map_err(ClientError::new)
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
        {
            let mut view = self
                .view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            view.turn_id = self.game.as_ref().map(|game| TurnId(game.turn_id));
            view.turn.clone_from(&status);
        }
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
                let now = self.clock.now_ms();
                if let Some(game) = &mut self.game {
                    let referee = match game.machine.state() {
                        LeadershipState::Active { referee, .. }
                        | LeadershipState::Paused { referee, .. } => Some(*referee),
                        LeadershipState::Voting {
                            previous_referee, ..
                        } => *previous_referee,
                        LeadershipState::AwaitingInitialElection
                        | LeadershipState::ElectedAwaitingActivation { .. } => None,
                    };
                    if referee == Some(peer) && game.reconnect_grace_deadline.is_none() {
                        game.reconnect_grace_deadline = Some(
                            now.saturating_add(duration_ms(self.election_timing.reconnect_grace)),
                        );
                    }
                }
                self.forward_mesh_to_leadership(MeshEvent::PeerUnreachable(peer))
                    .await?;
                self.refresh_timing_status().await?;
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
            ClientMessage::JoinGameRequest { game_id } => {
                if self.game.as_ref().is_some_and(|game| {
                    game.id.as_bytes() == game_id.as_slice() && !game.roster.contains(from)
                }) {
                    self.emit(ClientEvent::GameJoinRequested {
                        peer: from,
                        game_id,
                    })
                    .await?;
                }
            }
            ClientMessage::RosterChangeProposal(proposal) => {
                self.handle_roster_proposal(from, proposal).await?;
            }
            ClientMessage::RosterChangeApproval { proposal, approval } => {
                if approval.voter() != from {
                    return Err(ClientError::message(
                        "roster approval sender does not match its voter",
                    ));
                }
                self.validate_roster_proposal(&proposal, true)?;
                self.record_roster_approval(&proposal, approval).await?;
            }
            ClientMessage::RosterChangeCertificate(committed) => {
                self.handle_roster_change_certificate(from, committed)
                    .await?;
            }
            ClientMessage::RefereeRestored {
                game_id,
                term,
                signature,
            } => {
                self.handle_referee_restored(from, game_id, term, signature)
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
            ClientMessage::TurnCertificate {
                certificate,
                roster_change,
                roster_change_signature,
            } => {
                self.handle_turn_certificate(
                    from,
                    certificate,
                    roster_change,
                    roster_change_signature,
                )
                .await?;
            }
            ClientMessage::NonLogged(event) => {
                self.emit(ClientEvent::NonLoggedEventReceived { from, event })
                    .await?;
            }
        }
        Ok(())
    }

    async fn handle_roster_proposal(
        &mut self,
        from: PeerId,
        proposal: crate::RosterChangeProposal,
    ) -> Result<(), ClientError> {
        if from != proposal.proposer {
            return Err(ClientError::message(
                "roster proposal sender does not match its proposer",
            ));
        }
        self.validate_roster_proposal(&proposal, true)?;
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        if let Some(pending) = &game.pending_roster_change
            && pending.proposal != proposal
        {
            return Err(ClientError::message(
                "a conflicting roster proposal is already pending",
            ));
        }
        game.pending_roster_change
            .get_or_insert_with(|| PendingRosterChange {
                proposal: proposal.clone(),
                approvals: BTreeMap::new(),
                certificate: None,
            });
        self.emit(ClientEvent::RosterChangeProposed(proposal)).await
    }

    async fn handle_roster_change_certificate(
        &mut self,
        from: PeerId,
        committed: crate::CommittedRosterChange,
    ) -> Result<(), ClientError> {
        let proposal = &committed.proposal;
        if from != proposal.proposer
            || committed.certificate.game_id().as_bytes() != proposal.game_id
            || committed.certificate.proposer() != proposal.proposer
            || committed.certificate.added_peer() != proposal.added_peer
            || committed.certificate.old_roster() != &proposal.old_roster
            || committed.certificate.new_roster() != &proposal.new_roster
        {
            return Err(ClientError::message(
                "roster certificate does not match its proposal or sender",
            ));
        }
        self.validate_roster_proposal(proposal, self.game.is_some())?;
        committed
            .certificate
            .verify(&MeshAuthVerifier(self.auth.clone()))
            .map_err(ClientError::new)?;

        if let Some(game) = &mut self.game {
            if game.id.as_bytes() != proposal.game_id
                || game.roster != proposal.old_roster
                || !matches!(
                    game.machine.state(),
                    LeadershipState::Active { referee, term }
                        if *referee == proposal.proposer && *term == proposal.leadership_term
                )
            {
                return Err(ClientError::message(
                    "roster certificate does not match the active game state",
                ));
            }
            let pending = game
                .pending_roster_change
                .get_or_insert_with(|| PendingRosterChange {
                    proposal: proposal.clone(),
                    approvals: BTreeMap::new(),
                    certificate: None,
                });
            if pending.proposal != *proposal {
                return Err(ClientError::message(
                    "a conflicting roster proposal is already pending",
                ));
            }
            pending.certificate = Some(committed.clone());
            self.emit(ClientEvent::RosterChangeCommitted(committed))
                .await
        } else if proposal.added_peer == self.mesh.local_id() {
            if let Some(pending) = &self.pending_admission
                && pending.committed != committed
            {
                return Err(ClientError::message(
                    "a different admission is already pending",
                ));
            }
            self.pending_admission = Some(PendingAdmission {
                committed: committed.clone(),
                progress: AdmissionProgress::default(),
            });
            self.emit(ClientEvent::AdmissionStateRestoreRequested(committed))
                .await
        } else {
            Err(ClientError::message(
                "roster certificate is for a peer outside this game",
            ))
        }
    }

    async fn handle_referee_restored(
        &mut self,
        from: PeerId,
        game_id: Vec<u8>,
        term: u64,
        signature: Vec<u8>,
    ) -> Result<(), ClientError> {
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        if game.id.as_bytes() != game_id
            || !matches!(
                game.machine.state(),
                LeadershipState::Paused {
                    referee,
                    term: paused_term
                } if *referee == from && *paused_term == term
            )
        {
            return Err(ClientError::message(
                "referee restoration does not match the paused game state",
            ));
        }
        let statement = referee_restored_signing_bytes(&game_id, term)?;
        if !self
            .auth
            .verify(from, &statement, &signature)
            .map_err(ClientError::new)?
        {
            return Err(ClientError::message(
                "invalid referee restoration signature",
            ));
        }
        self.handle_leadership_input(LeadershipInput::CurrentRefereeRestored { term })
            .await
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
        roster_change: Option<crate::CommittedRosterChange>,
        roster_change_signature: Option<Vec<u8>>,
    ) -> Result<(), ClientError> {
        if self.game.is_none() {
            return self
                .handle_admission_boundary(
                    from,
                    certificate,
                    roster_change,
                    roster_change_signature,
                )
                .await;
        }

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
        self.verify_roster_boundary_signature(
            referee,
            &certificate,
            roster_change.as_ref(),
            roster_change_signature.as_deref(),
        )?;
        self.advance_turn(certificate, roster_change).await
    }

    async fn handle_admission_boundary(
        &mut self,
        from: PeerId,
        certificate: SignedCertificate<K::TurnResult, K::Action>,
        roster_change: Option<crate::CommittedRosterChange>,
        roster_change_signature: Option<Vec<u8>>,
    ) -> Result<(), ClientError> {
        let committed = roster_change.ok_or_else(|| {
            ClientError::message("turn certificate arrived before game admission")
        })?;
        let proposal = &committed.proposal;
        if from != proposal.proposer || proposal.added_peer != self.mesh.local_id() {
            return Err(ClientError::message(
                "admission turn certificate was not sent by the proposed referee",
            ));
        }
        if certificate.body.context.game_id.as_bytes() != proposal.game_id
            || certificate.body.context.leadership_term.0 != proposal.leadership_term
        {
            return Err(ClientError::message(
                "admission turn boundary does not match the committed game",
            ));
        }
        let statement = self
            .codec
            .turn_certificate_signing_bytes(&certificate.body)
            .map_err(ClientError::new)?;
        if !self
            .auth
            .verify(proposal.proposer, &statement, &certificate.signature)
            .map_err(ClientError::new)?
        {
            return Err(ClientError::message(
                "invalid admission turn certificate signature",
            ));
        }
        self.verify_roster_boundary_signature(
            from,
            &certificate,
            Some(&committed),
            roster_change_signature.as_deref(),
        )?;
        let pending = self.pending_admission.as_mut().ok_or_else(|| {
            ClientError::message("turn boundary has no matching committed admission")
        })?;
        if pending.committed != committed {
            return Err(ClientError::message(
                "turn boundary conflicts with the pending admission",
            ));
        }
        let is_new_boundary = pending
            .progress
            .record_boundary(certificate.body.context.turn_id.0)?;
        let state_restored = pending.progress.state_restored;
        if is_new_boundary {
            self.emit(ClientEvent::AdmissionTurnBoundary(certificate))
                .await?;
        }
        if state_restored {
            self.activate_pending_admission().await?;
        }
        Ok(())
    }

    fn verify_roster_boundary_signature(
        &self,
        referee: PeerId,
        certificate: &SignedCertificate<K::TurnResult, K::Action>,
        roster_change: Option<&crate::CommittedRosterChange>,
        signature: Option<&[u8]>,
    ) -> Result<(), ClientError> {
        match (roster_change, signature) {
            (None, None) => Ok(()),
            (Some(committed), Some(signature)) => {
                let proposal = &committed.proposal;
                if proposal.proposer != referee
                    || proposal.leadership_term != certificate.body.context.leadership_term.0
                    || proposal.game_id != certificate.body.context.game_id.as_bytes()
                {
                    return Err(ClientError::message(
                        "roster change does not match the signed turn boundary",
                    ));
                }
                let turn_statement = self
                    .codec
                    .turn_certificate_signing_bytes(&certificate.body)
                    .map_err(ClientError::new)?;
                let statement = roster_boundary_signing_bytes(
                    &turn_statement,
                    &certificate.signature,
                    committed,
                )?;
                if !self
                    .auth
                    .verify(referee, &statement, signature)
                    .map_err(ClientError::new)?
                {
                    return Err(ClientError::message("invalid roster-boundary signature"));
                }
                Ok(())
            }
            _ => Err(ClientError::message(
                "roster-boundary metadata and signature must appear together",
            )),
        }
    }

    async fn forward_mesh_to_leadership(&mut self, event: MeshEvent) -> Result<(), ClientError> {
        if self.game.is_some() && !self.reconnect_grace_active() {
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

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn referee_restored_signing_bytes(game_id: &[u8], term: u64) -> Result<Vec<u8>, ClientError> {
    let mut statement = b"sg.client.v1.referee_restored\0".to_vec();
    append_length_prefixed(&mut statement, game_id)?;
    statement.extend_from_slice(&term.to_be_bytes());
    Ok(statement)
}

fn roster_proposal_signing_bytes(
    proposal: &crate::RosterChangeProposal,
) -> Result<Vec<u8>, ClientError> {
    let mut statement = b"sg.client.v1.roster_proposal\0".to_vec();
    append_length_prefixed(&mut statement, &proposal.game_id)?;
    statement.extend_from_slice(proposal.proposer.as_bytes());
    statement.extend_from_slice(proposal.added_peer.as_bytes());
    statement.extend_from_slice(&proposal.old_roster.epoch().to_be_bytes());
    statement.extend_from_slice(&proposal.new_roster.epoch().to_be_bytes());
    statement.extend_from_slice(&proposal.leadership_term.to_be_bytes());
    for (roster, tag) in [(&proposal.old_roster, 0_u8), (&proposal.new_roster, 1_u8)] {
        statement.push(tag);
        statement.extend_from_slice(
            &u32::try_from(roster.len())
                .map_err(ClientError::new)?
                .to_be_bytes(),
        );
        for peer in roster.members() {
            statement.extend_from_slice(peer.as_bytes());
        }
    }
    let mut assignments = proposal.seat_assignments.clone();
    assignments.sort_unstable_by_key(|(peer, _)| *peer);
    statement.extend_from_slice(
        &u32::try_from(assignments.len())
            .map_err(ClientError::new)?
            .to_be_bytes(),
    );
    for (peer, seat) in assignments {
        statement.extend_from_slice(peer.as_bytes());
        statement.extend_from_slice(&seat.0.to_be_bytes());
    }
    Ok(statement)
}

fn roster_boundary_signing_bytes(
    turn_statement: &[u8],
    turn_signature: &[u8],
    committed: &crate::CommittedRosterChange,
) -> Result<Vec<u8>, ClientError> {
    let proposal = &committed.proposal;
    let mut statement = b"sg.client.v1.roster_turn_boundary\0".to_vec();
    append_length_prefixed(&mut statement, turn_statement)?;
    append_length_prefixed(&mut statement, turn_signature)?;
    append_length_prefixed(&mut statement, &proposal.game_id)?;
    statement.extend_from_slice(proposal.proposer.as_bytes());
    statement.extend_from_slice(proposal.added_peer.as_bytes());
    statement.extend_from_slice(&proposal.old_roster.epoch().to_be_bytes());
    statement.extend_from_slice(&proposal.new_roster.epoch().to_be_bytes());
    statement.extend_from_slice(&proposal.leadership_term.to_be_bytes());
    for roster in [&proposal.old_roster, &proposal.new_roster] {
        statement.extend_from_slice(
            &u32::try_from(roster.len())
                .map_err(ClientError::new)?
                .to_be_bytes(),
        );
        for peer in roster.members() {
            statement.extend_from_slice(peer.as_bytes());
        }
    }
    let mut assignments = proposal.seat_assignments.clone();
    assignments.sort_unstable_by_key(|(peer, _)| *peer);
    statement.extend_from_slice(
        &u32::try_from(assignments.len())
            .map_err(ClientError::new)?
            .to_be_bytes(),
    );
    for (peer, seat) in assignments {
        statement.extend_from_slice(peer.as_bytes());
        statement.extend_from_slice(&seat.0.to_be_bytes());
    }
    append_length_prefixed(&mut statement, &proposal.proposer_signature)?;
    let mut approvals = committed.certificate.approvals().to_vec();
    approvals.sort_unstable_by_key(crate::RosterChangeApproval::voter);
    statement.extend_from_slice(
        &u32::try_from(approvals.len())
            .map_err(ClientError::new)?
            .to_be_bytes(),
    );
    for approval in approvals {
        statement.extend_from_slice(approval.voter().as_bytes());
        append_length_prefixed(&mut statement, approval.signature())?;
    }
    Ok(statement)
}

fn append_length_prefixed(output: &mut Vec<u8>, bytes: &[u8]) -> Result<(), ClientError> {
    let length = u32::try_from(bytes.len()).map_err(ClientError::new)?;
    output.extend_from_slice(&length.to_be_bytes());
    output.extend_from_slice(bytes);
    Ok(())
}

fn retry_candidate(roster: &Roster, previous_referee: Option<PeerId>, term: u64) -> Option<PeerId> {
    let candidates: Vec<_> = roster
        .members()
        .filter(|candidate| Some(*candidate) != previous_referee)
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let count = u64::try_from(candidates.len()).ok()?;
    let index = usize::try_from(term % count).ok()?;
    candidates.get(index).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(value: u8) -> PeerId {
        PeerId::from([value; 32])
    }

    #[test]
    fn replacement_candidate_rotates_over_sorted_roster_without_previous_referee() {
        let previous = peer(3);
        let roster = Roster::new(1, [previous, peer(1), peer(2), peer(4)]).expect("valid roster");

        assert_eq!(retry_candidate(&roster, Some(previous), 0), Some(peer(1)));
        assert_eq!(retry_candidate(&roster, Some(previous), 1), Some(peer(2)));
        assert_eq!(retry_candidate(&roster, Some(previous), 2), Some(peer(4)));
        assert_eq!(retry_candidate(&roster, Some(previous), 3), Some(peer(1)));
        assert_eq!(
            retry_candidate(
                &Roster::new(1, [previous]).expect("single-member roster"),
                Some(previous),
                0
            ),
            None
        );
    }

    #[test]
    fn admission_waits_for_boundary_and_application_restore_acknowledgment() {
        let mut progress = AdmissionProgress::default();
        assert!(progress.confirm_state_restored().is_err());
        assert!(progress.record_boundary(7).expect("record boundary"));
        assert!(
            progress
                .confirm_state_restored()
                .expect("confirm restored state")
        );
        assert!(
            !progress
                .record_boundary(7)
                .expect("duplicate boundary is idempotent")
        );
        assert!(progress.record_boundary(8).is_err());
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
