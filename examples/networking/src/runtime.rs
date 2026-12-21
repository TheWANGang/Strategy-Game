use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::{FutureExt, StreamExt, pin_mut, select};
use leadership::{
    Effect as LeadershipEffect, GameId as LeadershipGameId, Input as LeadershipInput,
    LeadershipMachine, LeadershipState, Roster, RosterChangeApproval, RosterChangeCertificate,
};
use mesh::transport::{IceServer, RtcConfig};
use mesh::{Clock, Event, Mesh, MeshConfig, PeerId, PeerStatus, PeerTopology};
use transport_web::WebTransport;
use turnstate::{
    Action, ActionOrigin, AttributedLog, CertificateBody, Effect as TurnEffect, Input as TurnInput,
    LeadershipTerm, ReadyUpdate, ResolvedAction, SeatId, SignedCertificate, TurnContext,
    TurnCoordinator, TurnCoordinatorCheckpoint, TurnId, TurnLog, TurnPhase, TurnResolution,
};
use wasm_bindgen::JsValue;

use crate::Command;
use crate::clock::WebClock;
use crate::election_grace::{
    ELECTION_GRACE_SECONDS, ELECTION_GRACE_UPDATE_MS, ElectionGrace, can_cast_vote,
    can_nominate_self, can_select_candidate, retry_candidate_for_term,
};
use crate::election_timeout::{REPLACEMENT_ELECTION_TIMEOUT_SECONDS, ReplacementElectionTimer};
use crate::identity::{self, Identity};
use crate::leadership_continuity;
use crate::player_alias::normalize_alias;
use crate::ui::{GameActionTurn, GameControls, GameView, Ui};
use crate::wire::{
    AcceptedAction, ActionBundle, CheckpointActionOrigin, CheckpointCoordinatorPhase,
    CheckpointLog, CheckpointReadiness, CheckpointTurnWindow, CoordinatorCheckpoint, DemoAction,
    DemoMessage, GameCheckpoint, GameHistoryEntry, GameStateSnapshot,
    PendingRosterChangeCheckpoint, RosterChangeProof, RosterChangeProposal, SignedActionBundle,
    SignedGameCheckpoint, SignedRosterChangeApproval, UnsignedCertificate, action_bundle_bytes,
    decode_message, encode_message, game_checkpoint_bytes, unsigned_certificate_bytes,
};

type DemoMesh = Mesh<WebTransport, WebClock>;

const ROSTER_EPOCH: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnWindow {
    Waiting,
    Open,
    Closed,
}

struct Game {
    id: String,
    roster_epoch: u64,
    roster: Vec<PeerId>,
    initial_roster_epoch: u64,
    initial_roster: Vec<PeerId>,
    seats: BTreeMap<PeerId, SeatId>,
    candidate: PeerId,
    selected_candidate: PeerId,
    machine: LeadershipMachine,
    leadership_proof: Option<Vec<u8>>,
    turn_id: u64,
    previous_turn: Option<TurnId>,
    turn_window: TurnWindow,
    leadership_activated: bool,
    local_voted_term: Option<u64>,
    local_ready: bool,
    local_ready_revision: u64,
    readiness: BTreeMap<SeatId, (u64, bool)>,
    actions: BTreeMap<SeatId, Vec<DemoAction>>,
    signed_bundles: BTreeMap<SeatId, SignedActionBundle>,
    issued_bundles: BTreeMap<SeatId, SignedActionBundle>,
    pending_bundle_broadcasts: BTreeMap<SeatId, SignedActionBundle>,
    collected_bundles: BTreeSet<SeatId>,
    coordinator: Option<TurnCoordinator<String>>,
    coordinator_checkpoint: Option<TurnCoordinatorCheckpoint<String>>,
    last_result: Option<String>,
    pending_roster_change: Option<PendingRosterChange>,
    history: Vec<GameHistoryEntry>,
    last_checkpoint: Option<SignedGameCheckpoint>,
    checkpoint_sequence: u64,
}

#[derive(Default)]
struct GameProgress {
    turn_id: u64,
    previous_turn: Option<TurnId>,
    last_result: Option<String>,
    current_referee: Option<PeerId>,
    current_term: u64,
}

struct PendingRosterChange {
    proposal: RosterChangeProposal,
    approvals: BTreeMap<PeerId, Vec<u8>>,
    certificate: Option<RosterChangeProof>,
}

struct PendingAdmission {
    snapshot: GameStateSnapshot,
    proposal: Option<RosterChangeProposal>,
    certificate: Option<RosterChangeProof>,
}

struct PreparedAdmission {
    snapshot: GameStateSnapshot,
    proposal: RosterChangeProposal,
    new_roster: Vec<PeerId>,
    certificate: Option<RosterChangeProof>,
}

struct RosterActivationContext {
    game_id: String,
    old_roster: Roster,
    initial_roster_epoch: u64,
    initial_roster: Vec<PeerId>,
    history: Vec<GameHistoryEntry>,
    leadership_proof: Vec<u8>,
    old_epoch: u64,
    expected_leader: PeerId,
    expected_term: u64,
    expected_turn: u64,
    previous_turn: Option<u64>,
    is_pending_admission: bool,
}

impl Game {
    fn new(
        id: String,
        roster_epoch: u64,
        roster: Vec<PeerId>,
        candidate: PeerId,
        local_peer: PeerId,
        identity: &Identity,
    ) -> Result<Self, String> {
        Self::new_at(
            id,
            roster_epoch,
            roster,
            candidate,
            local_peer,
            identity,
            GameProgress::default(),
        )
    }

    fn new_at(
        id: String,
        roster_epoch: u64,
        roster: Vec<PeerId>,
        candidate: PeerId,
        local_peer: PeerId,
        identity: &Identity,
        progress: GameProgress,
    ) -> Result<Self, String> {
        if !roster.contains(&local_peer) {
            return Err("The fixed game roster does not include this peer.".to_owned());
        }
        let initial_roster = roster.clone();
        let leadership_game_id =
            LeadershipGameId::new(id.as_bytes().to_vec()).map_err(|error| error.to_string())?;
        let persisted = identity
            .load_vote(&leadership_game_id, roster_epoch)
            .map_err(|error| format!("Could not load persisted election state: {error:?}"))?;
        if let Some(referee) = progress.current_referee {
            leadership_continuity::validate_persisted_authority(
                &persisted,
                referee,
                progress.current_term,
            )?;
        }
        let local_voted_term = persisted.voted_for().map(|_| persisted.highest_term());
        let election_roster =
            Roster::new(roster_epoch, roster.iter().copied()).map_err(|error| error.to_string())?;
        let machine = LeadershipMachine::new(
            leadership_game_id,
            local_peer,
            election_roster,
            progress.current_referee,
            progress.current_term,
            persisted,
        )
        .map_err(|error| error.to_string())?;
        let seats = roster
            .iter()
            .enumerate()
            .map(|(index, peer)| {
                u32::try_from(index)
                    .map(|seat| (*peer, SeatId(seat)))
                    .map_err(|_| "The roster is too large to assign player seats.".to_owned())
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        Ok(Self {
            id,
            roster_epoch,
            roster,
            initial_roster_epoch: roster_epoch,
            initial_roster,
            seats,
            candidate,
            selected_candidate: candidate,
            machine,
            leadership_proof: None,
            turn_id: progress.turn_id,
            previous_turn: progress.previous_turn,
            turn_window: TurnWindow::Waiting,
            leadership_activated: false,
            local_voted_term,
            local_ready: false,
            local_ready_revision: 0,
            readiness: BTreeMap::new(),
            actions: BTreeMap::new(),
            signed_bundles: BTreeMap::new(),
            issued_bundles: BTreeMap::new(),
            pending_bundle_broadcasts: BTreeMap::new(),
            collected_bundles: BTreeSet::new(),
            coordinator: None,
            coordinator_checkpoint: None,
            last_result: progress.last_result,
            pending_roster_change: None,
            history: Vec::new(),
            last_checkpoint: None,
            checkpoint_sequence: 0,
        })
    }

    fn checkpoint(&self, sequence: u64) -> Result<GameCheckpoint, String> {
        let (leader, term) = self
            .active_leader()
            .ok_or_else(|| "A game checkpoint requires active leadership.".to_owned())?;
        let leadership_proof = self
            .machine
            .active_proof()
            .map_err(|error| error.to_string())?
            .or_else(|| self.leadership_proof.clone())
            .ok_or_else(|| "The active leader proof is unavailable.".to_owned())?;
        let coordinator_checkpoint = self
            .coordinator
            .as_ref()
            .map(TurnCoordinator::checkpoint)
            .or_else(|| self.coordinator_checkpoint.clone());
        let signed_bundles: Vec<_> = self.signed_bundles.values().cloned().collect();
        let coordinator = coordinator_checkpoint.as_ref().map(|checkpoint| {
            coordinator_checkpoint_to_wire(&self.id, checkpoint, &signed_bundles)
        });
        let pending_roster_change =
            self.pending_roster_change
                .as_ref()
                .map(|pending| PendingRosterChangeCheckpoint {
                    proposal: pending.proposal.clone(),
                    approvals: pending
                        .approvals
                        .iter()
                        .map(|(voter, signature)| SignedRosterChangeApproval {
                            proposal: pending.proposal.clone(),
                            voter: voter.to_string(),
                            signature: signature.clone(),
                        })
                        .collect(),
                    certificate: pending.certificate.clone(),
                });
        Ok(GameCheckpoint {
            sequence,
            game_id: self.id.clone(),
            initial_roster: peer_strings(self.initial_roster.iter().copied()),
            initial_roster_epoch: self.initial_roster_epoch,
            roster: peer_strings(self.roster.iter().copied()),
            roster_epoch: self.roster_epoch,
            candidate: self.candidate.to_string(),
            leader: leader.to_string(),
            term,
            turn: self.turn_id,
            previous_turn: self.previous_turn.map(|turn| turn.0),
            last_result: self.last_result.clone(),
            turn_window: match self.turn_window {
                TurnWindow::Waiting => CheckpointTurnWindow::Waiting,
                TurnWindow::Open => CheckpointTurnWindow::Open,
                TurnWindow::Closed => CheckpointTurnWindow::Closed,
            },
            leadership_proof,
            history: self.history.clone(),
            signed_bundles: self.signed_bundles.values().cloned().collect(),
            collected_bundles: self.collected_bundles.iter().map(|seat| seat.0).collect(),
            readiness: self
                .readiness
                .iter()
                .map(|(seat, (revision, ready))| CheckpointReadiness {
                    seat: seat.0,
                    revision: *revision,
                    ready: *ready,
                })
                .collect(),
            coordinator,
            pending_roster_change,
        })
    }

    #[allow(clippy::too_many_lines)] // Validate and restore a checkpoint as one operation.
    fn restore(
        signed: SignedGameCheckpoint,
        local_peer: PeerId,
        identity: &Identity,
    ) -> Result<Self, String> {
        let checkpoint = signed.checkpoint;
        if checkpoint.sequence == 0
            || checkpoint.game_id.is_empty()
            || checkpoint.game_id.len() > 256
            || checkpoint.initial_roster_epoch == 0
            || checkpoint.roster_epoch == 0
            || checkpoint.term == 0
            || checkpoint.previous_turn != checkpoint.turn.checked_sub(1)
        {
            return Err("The game checkpoint has invalid identity or sequence fields.".to_owned());
        }
        let initial_roster =
            parse_sorted_roster(&checkpoint.initial_roster, checkpoint.initial_roster_epoch)?;
        let roster = parse_sorted_roster(&checkpoint.roster, checkpoint.roster_epoch)?;
        let current_roster = Roster::new(checkpoint.roster_epoch, roster.iter().copied())
            .map_err(|error| error.to_string())?;
        let leader = parse_peer(&checkpoint.leader)?;
        let candidate = parse_peer(&checkpoint.candidate)?;
        if !current_roster.contains(local_peer)
            || !current_roster.contains(leader)
            || !current_roster.contains(candidate)
        {
            return Err("The game checkpoint does not match the local roster member.".to_owned());
        }
        let leadership_game_id = LeadershipGameId::new(checkpoint.game_id.as_bytes().to_vec())
            .map_err(|error| error.to_string())?;
        let persisted = identity
            .load_vote(&leadership_game_id, checkpoint.roster_epoch)
            .map_err(|error| format!("Could not load persisted election state: {error:?}"))?;
        if persisted.highest_term() == checkpoint.term
            && persisted
                .voted_for()
                .is_some_and(|voted_for| voted_for != leader)
        {
            return Err(
                "The checkpoint conflicts with this peer's persisted election vote.".to_owned(),
            );
        }
        validate_checkpoint_history(&checkpoint, identity, &initial_roster)?;
        let (proof_leader, proof_term) = leadership_continuity::verify(
            &checkpoint.game_id,
            &current_roster,
            &checkpoint.leadership_proof,
            &checkpoint.history,
            identity,
        )?;
        if proof_leader != leader || proof_term != checkpoint.term {
            return Err(
                "The checkpoint leadership proof does not match its leader and term.".to_owned(),
            );
        }
        let signing_bytes =
            game_checkpoint_bytes(&checkpoint).map_err(|error| error.to_string())?;
        if !Identity::verify_bytes(leader, &signing_bytes, &signed.signature) {
            return Err("The game checkpoint has an invalid leader signature.".to_owned());
        }
        let mut game = Self::new_at(
            checkpoint.game_id.clone(),
            checkpoint.roster_epoch,
            roster,
            candidate,
            local_peer,
            identity,
            GameProgress {
                turn_id: checkpoint.turn,
                previous_turn: checkpoint.previous_turn.map(TurnId),
                last_result: checkpoint.last_result.clone(),
                current_referee: Some(leader),
                current_term: checkpoint.term,
            },
        )?;
        if !matches!(
            game.machine.state(),
            LeadershipState::Active { referee, term }
                if *referee == leader && *term == checkpoint.term
        ) {
            return Err(
                "The checkpoint is older than this peer's persisted election state.".to_owned(),
            );
        }
        game.initial_roster_epoch = checkpoint.initial_roster_epoch;
        game.initial_roster = initial_roster;
        game.leadership_proof = Some(checkpoint.leadership_proof.clone());
        game.turn_window = match checkpoint.turn_window {
            CheckpointTurnWindow::Waiting => TurnWindow::Waiting,
            CheckpointTurnWindow::Open => TurnWindow::Open,
            CheckpointTurnWindow::Closed => TurnWindow::Closed,
        };
        game.leadership_activated = true;
        game.history.clone_from(&checkpoint.history);
        for bundle in &checkpoint.signed_bundles {
            let seat = validate_signed_action_bundle(&game, bundle)?;
            if game.signed_bundles.insert(seat, bundle.clone()).is_some() {
                return Err("Checkpoint repeats a signed action bundle for a seat.".to_owned());
            }
        }
        for seat in &checkpoint.collected_bundles {
            let seat = SeatId(*seat);
            if !game.signed_bundles.contains_key(&seat) || !game.collected_bundles.insert(seat) {
                return Err(
                    "Checkpoint has an invalid or duplicate collected action bundle.".to_owned(),
                );
            }
        }
        for entry in &checkpoint.readiness {
            if usize::try_from(entry.seat).map_or(true, |seat| seat >= game.roster.len()) {
                return Err("Checkpoint readiness names a seat outside the roster.".to_owned());
            }
            if game
                .readiness
                .insert(SeatId(entry.seat), (entry.revision, entry.ready))
                .is_some()
            {
                return Err("Checkpoint repeats a seat's readiness state.".to_owned());
            }
        }
        let local_seat = game.local_seat(local_peer)?;
        if let Some((revision, ready)) = game.readiness.get(&local_seat) {
            game.local_ready_revision = *revision;
            game.local_ready = *ready;
        }
        game.pending_roster_change = restore_pending_roster_change(
            checkpoint.pending_roster_change.clone(),
            &game,
            identity,
        )?;
        if let Some(coordinator) = checkpoint.coordinator.clone() {
            let coordinator_checkpoint = coordinator_checkpoint_from_wire(
                coordinator,
                &game.id,
                &game.roster,
                game.turn_id,
                checkpoint.term,
                checkpoint.previous_turn,
                &checkpoint.readiness,
            )?;
            let restored = TurnCoordinator::restore(coordinator_checkpoint.clone())
                .map_err(|error| error.to_string())?;
            let expected_window = if restored.phase() == TurnPhase::Open {
                TurnWindow::Open
            } else {
                TurnWindow::Closed
            };
            if game.turn_window != expected_window {
                return Err(
                    "The checkpoint turn window conflicts with its reducer phase.".to_owned(),
                );
            }
            game.coordinator_checkpoint = Some(coordinator_checkpoint);
            if leader == local_peer {
                game.coordinator = Some(restored);
            }
        }
        game.checkpoint_sequence = checkpoint.sequence;
        game.last_checkpoint = Some(SignedGameCheckpoint {
            checkpoint,
            signature: signed.signature,
        });
        Ok(game)
    }

    fn active_leader(&self) -> Option<(PeerId, u64)> {
        match self.machine.state() {
            LeadershipState::Active { referee, term } => Some((*referee, *term)),
            _ => None,
        }
    }

    fn local_seat(&self, local_peer: PeerId) -> Result<SeatId, String> {
        self.seats
            .get(&local_peer)
            .copied()
            .ok_or_else(|| "This peer is not in the locked game roster.".to_owned())
    }

    fn turn_context(&self, term: u64) -> TurnContext {
        TurnContext {
            game_id: turnstate::GameId::new(self.id.as_bytes().to_vec()),
            turn_id: TurnId(self.turn_id),
            leadership_term: LeadershipTerm(term),
        }
    }

    fn start_turn_reducer(&mut self, local_peer: PeerId) -> Result<(), String> {
        if self.coordinator.is_none()
            && self
                .active_leader()
                .is_some_and(|(leader, _)| leader == local_peer)
        {
            let context = self.turn_context(self.machine.highest_term());
            if let Some(mut checkpoint) = self.coordinator_checkpoint.clone() {
                if checkpoint.context.game_id != context.game_id
                    || checkpoint.context.turn_id != context.turn_id
                {
                    return Err(
                        "The saved turn coordinator belongs to a different game or turn."
                            .to_owned(),
                    );
                }
                checkpoint.context.leadership_term = context.leadership_term;
                if let Some(certificate) = checkpoint.pending_certificate.as_mut() {
                    certificate.context = context;
                }
                self.coordinator = Some(
                    TurnCoordinator::restore(checkpoint.clone())
                        .map_err(|error| error.to_string())?,
                );
                self.coordinator_checkpoint = Some(checkpoint);
            } else {
                let participants = self.seats.values().copied();
                self.coordinator = Some(
                    TurnCoordinator::new(context, self.previous_turn, participants)
                        .map_err(|error| error.to_string())?,
                );
            }
            self.turn_window = match self.coordinator.as_ref().map(TurnCoordinator::phase) {
                Some(TurnPhase::Open) | None => TurnWindow::Open,
                Some(_) => TurnWindow::Closed,
            };
            self.coordinator_checkpoint =
                self.coordinator.as_ref().map(TurnCoordinator::checkpoint);
        }
        Ok(())
    }

    fn advance_turn(&mut self, result: String, local_peer: PeerId) -> Result<(), String> {
        let previous = self.turn_id;
        self.turn_id = self
            .turn_id
            .checked_add(1)
            .ok_or_else(|| "The game turn counter is exhausted.".to_owned())?;
        self.previous_turn = Some(TurnId(previous));
        self.last_result = Some(result);
        self.actions.clear();
        self.signed_bundles.clear();
        self.issued_bundles.clear();
        self.pending_bundle_broadcasts.clear();
        self.collected_bundles.clear();
        self.readiness.clear();
        self.local_ready = false;
        self.local_ready_revision = 0;
        self.coordinator = None;
        self.coordinator_checkpoint = None;
        self.turn_window = TurnWindow::Open;
        self.start_turn_reducer(local_peer)
    }

    fn leadership_description(&self, aliases: &BTreeMap<PeerId, String>) -> String {
        match self.machine.state() {
            LeadershipState::AwaitingInitialElection => "Waiting for votes".to_owned(),
            LeadershipState::Active { referee, term } => {
                format!("Leader {} · term {term}", display_peer(*referee, aliases))
            }
            LeadershipState::Paused { referee, term } => {
                format!(
                    "Paused · leader {} unreachable · term {term}",
                    display_peer(*referee, aliases)
                )
            }
            LeadershipState::Voting { term, .. } => format!("Election in progress · term {term}"),
            LeadershipState::ElectedAwaitingActivation { referee, term } => {
                format!(
                    "Elected {} · activating term {term}",
                    display_peer(*referee, aliases)
                )
            }
        }
    }

    fn turn_description(&self) -> String {
        if let Some((_, term)) = self.active_leader() {
            let ready_count = self.readiness.values().filter(|(_, ready)| *ready).count();
            let phase = self.coordinator.as_ref().map_or_else(
                || {
                    match self.turn_window {
                        TurnWindow::Waiting => "Waiting",
                        TurnWindow::Open => "Open",
                        TurnWindow::Closed => "Closed",
                    }
                    .to_owned()
                },
                |coordinator| format!("{:?}", coordinator.phase()),
            );
            let result = self
                .last_result
                .as_ref()
                .map_or_else(String::new, |result| format!(" · {result}"));
            format!(
                "Turn {} · {phase} · ready {ready_count}/{} · leadership term {term}{result}",
                self.turn_id + 1,
                self.roster.len()
            )
        } else {
            "Waiting for an active elected leader".to_owned()
        }
    }

    fn action_descriptions(
        &self,
        local_peer: PeerId,
        aliases: &BTreeMap<PeerId, String>,
    ) -> Vec<String> {
        let local_seat = self.seats.get(&local_peer).copied();
        self.roster
            .iter()
            .filter_map(|peer| {
                let seat = self.seats.get(peer)?;
                let player = display_peer(*peer, aliases);
                if let Some(bundle) = self.pending_bundle_broadcasts.get(seat) {
                    return Some(
                        bundle
                            .bundle
                            .actions
                            .iter()
                            .map(|action| {
                                format!(
                                    "{player} · referee-signed, awaiting broadcast: {}",
                                    action.describe()
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                }
                if let Some(bundle) = self.signed_bundles.get(seat) {
                    return Some(
                        bundle
                            .bundle
                            .actions
                            .iter()
                            .map(|action| {
                                format!("{player} · referee-signed: {}", action.describe())
                            })
                            .collect::<Vec<_>>(),
                    );
                }
                if Some(*seat) == local_seat {
                    let status = if self.turn_window == TurnWindow::Closed {
                        "awaiting referee signature"
                    } else {
                        "local draft"
                    };
                    return self.actions.get(seat).map(|actions| {
                        actions
                            .iter()
                            .map(|action| format!("{player} · {status}: {}", action.describe()))
                            .collect()
                    });
                }
                None
            })
            .flatten()
            .collect()
    }
}

#[allow(clippy::too_many_lines)] // The event loop handles the complete connection lifecycle.
pub(crate) async fn run(ui: Rc<Ui>, identity: Identity, mut commands: UnboundedReceiver<Command>) {
    enum Tick {
        Event(Result<Event, mesh::Error>),
        Command(Option<Command>),
        ElectionGrace,
    }

    let local_peer = identity.peer_id();
    let mut aliases = BTreeMap::new();
    aliases.insert(local_peer, identity.alias().to_owned());
    let mut runtime = Runtime {
        ui,
        identity,
        aliases,
        pending_aliases: BTreeSet::new(),
        replacement_election_timer: ReplacementElectionTimer::default(),
        pending_restart_term: None,
        game: None,
        pending_admission: None,
        requested_game_from: BTreeSet::new(),
        pending_game_discovery: BTreeSet::new(),
        game_discovery_ready: false,
        pending_join_requests: BTreeSet::new(),
        pending_game_checkpoints: BTreeMap::new(),
        election_grace: ElectionGrace::default(),
    };
    let mut mesh: Option<DemoMesh> = None;
    let mut election_grace_timer = Box::pin(
        WebClock
            .sleep_until(WebClock.now_ms().saturating_add(ELECTION_GRACE_UPDATE_MS))
            .fuse(),
    );

    loop {
        if mesh.is_none() {
            let Some(command) = commands.next().await else {
                break;
            };
            if let Command::SetAlias(ref alias) = command {
                if let Err(error) = runtime.set_local_alias(alias) {
                    runtime.report_error(error);
                }
                runtime.render(None);
                continue;
            }
            if let Command::Connect {
                signaling_url,
                room_id,
            } = command
            {
                runtime.ui.clear_error();
                runtime.ui.set_connection(false, "Connecting to signaling…");
                match runtime.connect(signaling_url, room_id).await {
                    Ok(joined) => {
                        runtime.begin_game_discovery(&joined);
                        mesh = Some(joined);
                        runtime.ui.set_connection(true, "Connected to signaling");
                        runtime.ui.log("Joined the signaling room.");
                        runtime.render(mesh.as_ref());
                    }
                    Err(error) => {
                        runtime.ui.set_connection(false, "Connection failed");
                        runtime.report_error(error);
                    }
                }
            }
            continue;
        }

        let tick = {
            let Some(active_mesh) = mesh.as_mut() else {
                continue;
            };
            let event_future = active_mesh.next_event().fuse();
            let command_future = commands.next().fuse();
            pin_mut!(event_future, command_future);
            select! {
                event = event_future => Tick::Event(event),
                command = command_future => Tick::Command(command),
                () = election_grace_timer.as_mut() => Tick::ElectionGrace,
            }
        };
        match tick {
            Tick::Event(event) => runtime.handle_mesh_tick(&mut mesh, event).await,
            Tick::Command(command) => {
                if runtime.handle_command_tick(&mut mesh, command).await {
                    break;
                }
            }
            Tick::ElectionGrace => {
                let grace_waiting = runtime.handle_election_grace_tick();
                let election_waiting = runtime.replacement_election_timer.is_waiting();
                let expired_term = runtime.replacement_election_timer.expire(WebClock.now_ms());
                if let Some(term) = expired_term
                    && let Some(active_mesh) = mesh.as_mut()
                {
                    runtime.ui.log(format!(
                        "Replacement election in term {term} exceeded \
                             {REPLACEMENT_ELECTION_TIMEOUT_SECONDS}s; retrying with a self-nomination."
                    ));
                    match runtime.restart_split_election(term) {
                        Ok(effects) => {
                            if let Err(error) =
                                runtime.apply_leadership_effects(active_mesh, effects).await
                            {
                                runtime.report_error(error);
                            }
                        }
                        Err(error) => runtime.report_error(error),
                    }
                }
                if grace_waiting || election_waiting || expired_term.is_some() {
                    runtime.render(mesh.as_ref());
                }
                if let Some(active_mesh) = mesh.as_mut()
                    && let Err(error) = runtime.flush_pending_aliases(active_mesh).await
                {
                    runtime.report_error(error);
                }
                election_grace_timer = Box::pin(
                    WebClock
                        .sleep_until(WebClock.now_ms().saturating_add(ELECTION_GRACE_UPDATE_MS))
                        .fuse(),
                );
            }
        }
    }
}

struct Runtime {
    ui: Rc<Ui>,
    identity: Identity,
    aliases: BTreeMap<PeerId, String>,
    pending_aliases: BTreeSet<PeerId>,
    replacement_election_timer: ReplacementElectionTimer,
    pending_restart_term: Option<u64>,
    game: Option<Game>,
    pending_admission: Option<PendingAdmission>,
    requested_game_from: BTreeSet<PeerId>,
    pending_join_requests: BTreeSet<PeerId>,
    pending_game_checkpoints: BTreeMap<PeerId, SignedGameCheckpoint>,
    pending_game_discovery: BTreeSet<PeerId>,
    game_discovery_ready: bool,
    election_grace: ElectionGrace,
}

impl Runtime {
    async fn handle_mesh_tick(
        &mut self,
        mesh: &mut Option<DemoMesh>,
        event: Result<Event, mesh::Error>,
    ) {
        match event {
            Ok(event) => {
                if let Some(active_mesh) = mesh.as_mut()
                    && let Err(error) = self.handle_mesh_event(active_mesh, event).await
                {
                    self.report_error(error);
                }
                self.render(mesh.as_ref());
            }
            Err(error) => {
                self.ui.set_connection(false, "Mesh stopped");
                self.report_error(format!("Mesh stopped: {error}"));
                *mesh = None;
                self.clear_game_session();
                self.render(None);
            }
        }
    }

    async fn handle_command_tick(
        &mut self,
        mesh: &mut Option<DemoMesh>,
        command: Option<Command>,
    ) -> bool {
        let Some(command) = command else {
            return true;
        };
        let alias_only = matches!(&command, Command::SetAlias(_));
        let disconnected = if let Some(active_mesh) = mesh.as_mut() {
            match self.handle_command(active_mesh, command).await {
                Ok(disconnected) => disconnected,
                Err(error) => {
                    self.report_error(error);
                    false
                }
            }
        } else {
            false
        };
        if disconnected {
            *mesh = None;
            self.clear_game_session();
            self.ui.set_connection(false, "Disconnected");
            self.render(None);
        } else {
            if !alias_only && let Some(active_mesh) = mesh.as_mut() {
                match self.resume_pending_bundle_broadcasts(active_mesh).await {
                    Ok(effects) => {
                        if let Err(error) = self.apply_turn_effects(active_mesh, effects).await {
                            self.report_error(error);
                        }
                    }
                    Err(error) => self.report_error(error),
                }
                if let Err(error) = self.resume_local_turn_work(active_mesh).await {
                    self.report_error(error);
                }
                if let Err(error) = self.publish_game_checkpoint(active_mesh).await {
                    self.report_error(error);
                }
            }
            self.render(mesh.as_ref());
        }
        false
    }

    fn clear_game_session(&mut self) {
        self.game = None;
        self.pending_admission = None;
        self.requested_game_from.clear();
        self.pending_join_requests.clear();
        self.pending_game_checkpoints.clear();
        self.pending_game_discovery.clear();
        self.game_discovery_ready = false;
        self.pending_aliases.clear();
        self.election_grace.cancel();
        self.replacement_election_timer.cancel();
        self.pending_restart_term = None;
    }

    async fn connect(
        &mut self,
        signaling_url: String,
        room_id: String,
    ) -> Result<DemoMesh, String> {
        let stun =
            IceServer::stun(["stun:stun.l.google.com:19302"]).map_err(|error| error.to_string())?;
        let rtc = RtcConfig::new([stun]).map_err(|error| error.to_string())?;
        let peer_id = self.identity.peer_id();
        let config = MeshConfig {
            signaling_url,
            room_id: room_id.clone(),
            peer_id,
            public_key: peer_id,
            rtc,
        };
        let joined = Mesh::join(
            WebTransport,
            WebClock,
            config,
            self.identity.clone(),
            self.identity.clone(),
        )
        .await
        .map_err(|error| error.to_string())?;
        Ok(joined)
    }

    fn begin_game_discovery(&mut self, mesh: &DemoMesh) {
        self.game_discovery_ready = false;
        self.pending_game_discovery = mesh.peers().map(|(peer, _)| peer).collect();
    }

    async fn handle_command(
        &mut self,
        mesh: &mut DemoMesh,
        command: Command,
    ) -> Result<bool, String> {
        match command {
            Command::Connect { .. } => Err("Already connected to a signaling room.".to_owned()),
            Command::Disconnect => {
                mesh.leave()
                    .await
                    .map_err(|error| format!("Could not leave the mesh cleanly: {error}"))?;
                self.ui.log("Left the mesh.");
                self.game = None;
                self.pending_admission = None;
                self.requested_game_from.clear();
                self.pending_game_discovery.clear();
                self.game_discovery_ready = false;
                self.pending_join_requests.clear();
                Ok(true)
            }
            Command::StartGame => {
                self.start_game(mesh).await?;
                Ok(false)
            }
            Command::NominateSelf => {
                self.nominate_self(mesh).await?;
                Ok(false)
            }
            Command::Vote(candidate) => {
                self.cast_vote(mesh, &candidate).await?;
                Ok(false)
            }
            Command::SetAlias(alias) => {
                self.set_local_alias(&alias)?;
                self.broadcast_alias(mesh).await?;
                Ok(false)
            }
            Command::SelectElectionCandidate(candidate) => {
                self.select_election_candidate(&candidate)?;
                Ok(false)
            }
            Command::ApproveAdmission => {
                self.approve_admission(mesh).await?;
                Ok(false)
            }
            Command::AddAction(action) => {
                self.add_action(action)?;
                Ok(false)
            }
            Command::ToggleReady => {
                self.toggle_ready(mesh).await?;
                Ok(false)
            }
        }
    }

    fn set_local_alias(&mut self, alias: &str) -> Result<(), String> {
        self.identity
            .set_alias(alias)
            .map_err(|error| format!("Could not save player alias: {error:?}"))?;
        let alias = self.identity.alias().to_owned();
        self.aliases.insert(self.identity.peer_id(), alias.clone());
        self.ui.set_alias_input(&alias);
        self.ui
            .set_local_peer(self.identity.slot(), self.identity.peer_id(), &alias);
        self.ui.log(format!("Player alias set to {alias}."));
        Ok(())
    }

    async fn broadcast_alias(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        for (peer, _) in mesh.peers() {
            if peer != self.identity.peer_id() {
                self.pending_aliases.insert(peer);
            }
        }
        self.flush_pending_aliases(mesh).await
    }

    async fn flush_pending_aliases(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        let known_peers: BTreeSet<_> = mesh.peers().map(|(peer, _)| peer).collect();
        self.pending_aliases
            .retain(|peer| known_peers.contains(peer));
        if self.pending_aliases.is_empty() {
            return Ok(());
        }
        let bytes = encode_message(&DemoMessage::PlayerAlias {
            alias: self.identity.alias().to_owned(),
        })
        .map_err(|error| error.to_string())?;
        let pending: Vec<_> = self.pending_aliases.iter().copied().collect();
        let mut failed = Vec::new();
        for peer in pending {
            if !mesh
                .peers()
                .any(|(known_peer, status)| known_peer == peer && status.can_send())
            {
                continue;
            }
            match mesh.send(peer, &bytes).await {
                Ok(()) => {
                    self.pending_aliases.remove(&peer);
                }
                Err(mesh::Error::NotReady(_) | mesh::Error::Unreachable(_)) => {}
                Err(error) => {
                    self.pending_aliases.remove(&peer);
                    failed.push(format!("{}: {error}", display_peer(peer, &self.aliases)));
                }
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Could not announce player alias to: {}",
                failed.join("; ")
            ))
        }
    }

    async fn start_game(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        if self.game.is_some() || self.pending_admission.is_some() {
            return Err("A game has already started in this browser.".to_owned());
        }
        if !self.game_discovery_ready
            || !self.pending_game_discovery.is_empty()
            || !self.requested_game_from.is_empty()
        {
            return Err(
                "Still checking connected peers for an existing game; wait for discovery to finish."
                    .to_owned(),
            );
        }
        let local_peer = self.identity.peer_id();
        let mut roster: Vec<PeerId> = mesh
            .peers()
            .filter_map(|(peer, status)| status.can_send().then_some(peer))
            .collect();
        roster.push(local_peer);
        roster.sort();
        roster.dedup();
        if roster.len() > mesh::protocol::MAX_PEERS {
            return Err(format!(
                "The mesh roster has {} peers; the maximum is {}.",
                roster.len(),
                mesh::protocol::MAX_PEERS
            ));
        }
        let game_id = identity::encode_hex(
            &identity::random_bytes::<16>().map_err(|error| js_error(&error))?,
        );
        let game = Game::new(
            game_id.clone(),
            ROSTER_EPOCH,
            roster.clone(),
            local_peer,
            local_peer,
            &self.identity,
        )?;
        let started = DemoMessage::GameStarted {
            game_id,
            roster: roster
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
            candidate: local_peer.to_string(),
            roster_epoch: ROSTER_EPOCH,
        };
        self.game = Some(game);
        self.broadcast(mesh, &roster, &started).await?;
        self.ui.log(format!(
            "Locked a {}-peer game roster; proposing {} as leader.",
            roster.len(),
            display_peer(local_peer, &self.aliases)
        ));
        let effects = self.leadership_input(LeadershipInput::StartElection {
            candidate: local_peer,
        })?;
        self.apply_leadership_effects(mesh, effects).await?;
        Ok(())
    }

    async fn nominate_self(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let now_ms = WebClock.now_ms();
        let pending_restart_term = self.pending_restart_term;
        let (input, state_before) = {
            let game = self
                .game
                .as_ref()
                .ok_or_else(|| "Start a game before nominating yourself.".to_owned())?;
            let input = match game.machine.state() {
                LeadershipState::AwaitingInitialElection => LeadershipInput::StartElection {
                    candidate: local_peer,
                },
                LeadershipState::Paused { .. } => {
                    if !can_nominate_self(
                        game.machine.state(),
                        game.local_voted_term,
                        self.election_grace,
                        now_ms,
                    ) {
                        let remaining = self.election_grace.remaining_seconds(now_ms).unwrap_or(0);
                        return Err(format!(
                            "Wait {remaining} more seconds for the leader to reconnect before nominating yourself."
                        ));
                    }
                    LeadershipInput::StartElection {
                        candidate: local_peer,
                    }
                }
                LeadershipState::Voting {
                    term,
                    previous_referee,
                } => {
                    if pending_restart_term == Some(*term) {
                        if previous_referee.is_some() && !self.election_grace.is_complete(now_ms) {
                            let remaining =
                                self.election_grace.remaining_seconds(now_ms).unwrap_or(0);
                            return Err(format!(
                                "Wait {remaining} more seconds for the leader to reconnect before retrying the election."
                            ));
                        }
                        LeadershipInput::RestartElection {
                            term: *term,
                            candidate: local_peer,
                        }
                    } else {
                        if !can_nominate_self(
                            game.machine.state(),
                            game.local_voted_term,
                            self.election_grace,
                            now_ms,
                        ) {
                            if game.local_voted_term == Some(*term) {
                                return Err(
                                    "You have already voted in this election term.".to_owned()
                                );
                            }
                            let remaining =
                                self.election_grace.remaining_seconds(now_ms).unwrap_or(0);
                            return Err(format!(
                                "Wait {remaining} more seconds before nominating yourself."
                            ));
                        }
                        LeadershipInput::CastVote {
                            term: *term,
                            candidate: local_peer,
                        }
                    }
                }
                _ => {
                    return Err(
                        "This leadership state is not accepting a self-nomination.".to_owned()
                    );
                }
            };
            (input, game.machine.state().clone())
        };
        let effects = self.leadership_input(input)?;
        if matches!(state_before, LeadershipState::AwaitingInitialElection) {
            self.ui
                .log("Nominated yourself for the initial leadership election.");
        } else {
            self.ui.log(format!(
                "Nominated yourself for {}.",
                display_peer(local_peer, &self.aliases)
            ));
        }
        self.apply_leadership_effects(mesh, effects).await?;
        Ok(())
    }

    async fn cast_vote(&mut self, mesh: &mut DemoMesh, candidate: &str) -> Result<(), String> {
        let candidate = identity::parse_peer_id(candidate).map_err(|error| js_error(&error))?;
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| "Start a game before voting.".to_owned())?;
        let (term, replacement) = match game.machine.state() {
            LeadershipState::Voting {
                term,
                previous_referee,
            } => (*term, previous_referee.is_some()),
            _ => return Err("Wait for a self-nomination before voting.".to_owned()),
        };
        let now_ms = WebClock.now_ms();
        if self.pending_restart_term == Some(term) {
            return Err("This election ended; nominate yourself to restart it.".to_owned());
        }
        if !can_cast_vote(
            game.machine.state(),
            game.local_voted_term,
            self.election_grace,
            now_ms,
        ) {
            if game.local_voted_term == Some(term) {
                return Err("You have already voted in this election term.".to_owned());
            }
            if replacement {
                let remaining = self.election_grace.remaining_seconds(now_ms).unwrap_or(0);
                return Err(format!(
                    "Wait {remaining} more seconds for the leader to reconnect before voting."
                ));
            }
            return Err("This election is not accepting a vote from this peer.".to_owned());
        }
        if !game.machine.is_nominated_candidate(candidate) {
            return Err("Choose a peer that has nominated themselves.".to_owned());
        }
        let effects = self.leadership_input(LeadershipInput::CastVote { term, candidate })?;
        self.ui.log(format!(
            "Voted for {} in term {term}.",
            display_peer(candidate, &self.aliases)
        ));
        self.apply_leadership_effects(mesh, effects).await?;
        Ok(())
    }

    fn select_election_candidate(&mut self, candidate: &str) -> Result<(), String> {
        let candidate = identity::parse_peer_id(candidate).map_err(|error| js_error(&error))?;
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| "Start a game before choosing an election candidate.".to_owned())?;
        if !can_select_candidate(
            game.machine.state(),
            game.local_voted_term,
            self.election_grace,
            WebClock.now_ms(),
        ) {
            return Err(
                "Candidate selection is available during an active election after the reconnect grace period."
                    .to_owned(),
            );
        }
        if !game.machine.is_nominated_candidate(candidate) {
            return Err("Only self-nominated peers can receive votes.".to_owned());
        }
        game.selected_candidate = candidate;
        Ok(())
    }

    fn restart_split_election(
        &mut self,
        failed_term: u64,
    ) -> Result<Vec<LeadershipEffect>, String> {
        let Some(game) = self.game.as_ref() else {
            return Err("Cannot restart an election without an active game.".to_owned());
        };
        let (active_term, previous_referee) = match game.machine.state() {
            LeadershipState::Voting {
                term,
                previous_referee,
            } if *term == failed_term => (*term, *previous_referee),
            _ => return Ok(Vec::new()),
        };
        let next_term = active_term
            .checked_add(1)
            .ok_or_else(|| "Leadership term exhausted; cannot restart the election.".to_owned())?;
        let candidate = retry_candidate_for_term(&game.roster, previous_referee, next_term)
            .ok_or_else(|| "No roster member is available to nominate.".to_owned())?;
        self.pending_restart_term = Some(failed_term);
        self.replacement_election_timer.cancel();
        if candidate != self.identity.peer_id() {
            self.ui.log(format!(
                "Next election term waits for {} to self-nominate; any roster member can nominate themselves to retry if needed.",
                display_peer(candidate, &self.aliases)
            ));
            return Ok(Vec::new());
        }
        if let Some(game) = self.game.as_mut() {
            game.selected_candidate = self.identity.peer_id();
        }
        self.ui.log(format!(
            "Restarting election in term {next_term}; self-nominating."
        ));
        self.leadership_input(LeadershipInput::RestartElection {
            term: failed_term,
            candidate: self.identity.peer_id(),
        })
    }

    fn add_action(&mut self, action: DemoAction) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| "Start a game before adding actions.".to_owned())?;
        game.active_leader()
            .ok_or_else(|| "Actions require an active elected leader.".to_owned())?;
        if game.turn_window != TurnWindow::Open {
            return Err("This turn is closed to new actions.".to_owned());
        }
        let seat = game.local_seat(local_peer)?;
        let description = action.describe();
        game.actions.entry(seat).or_default().push(action);
        self.ui.log(format!(
            "Buffered action locally for this turn: {description}."
        ));
        Ok(())
    }

    async fn toggle_ready(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let (leader, ready, message) = {
            let game = self
                .game
                .as_mut()
                .ok_or_else(|| "Start a game before marking ready.".to_owned())?;
            let (leader, term) = game
                .active_leader()
                .ok_or_else(|| "Readiness requires an active elected leader.".to_owned())?;
            if game.turn_window != TurnWindow::Open {
                return Err("This turn is already closed.".to_owned());
            }
            let seat = game.local_seat(local_peer)?;
            game.local_ready = !game.local_ready;
            game.local_ready_revision = game.local_ready_revision.saturating_add(1);
            (
                leader,
                game.local_ready,
                DemoMessage::Ready {
                    game_id: game.id.clone(),
                    turn: game.turn_id,
                    term,
                    seat: seat.0,
                    revision: game.local_ready_revision,
                    ready: game.local_ready,
                },
            )
        };
        if leader == local_peer {
            self.accept_ready(mesh, local_peer, message).await
        } else {
            self.send_message(mesh, leader, &message).await?;
            self.ui.log(if ready {
                "Marked ready for the next turn."
            } else {
                "Withdrew the ready vote."
            });
            Ok(())
        }
    }

    async fn request_game_state_from_peers(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        let all_peers: Vec<_> = mesh.peers().map(|(peer, _)| peer).collect();
        self.pending_game_discovery.extend(all_peers);
        let peers: Vec<_> = mesh
            .peers()
            .filter_map(|(peer, status)| status.can_send().then_some(peer))
            .collect();
        let mut failures = Vec::new();
        for peer in peers {
            if let Err(error) = self.peer_became_reachable(mesh, peer).await {
                failures.push(format!("{peer}: {error}"));
            }
        }
        if !failures.is_empty() {
            return Err(format!(
                "Could not query every reachable peer for game state: {}",
                failures.join("; ")
            ));
        }
        Ok(())
    }

    async fn peer_became_reachable(
        &mut self,
        mesh: &mut DemoMesh,
        peer: PeerId,
    ) -> Result<(), String> {
        if peer != self.identity.peer_id() {
            self.pending_aliases.insert(peer);
            if let Err(error) = self.flush_pending_aliases(mesh).await {
                self.ui.log(error);
            }
        }
        let Some(game) = self.game.as_ref() else {
            if self.pending_admission.is_none() {
                self.pending_game_discovery.insert(peer);
            }
            return self.request_game_state(mesh, peer).await;
        };
        if game.roster.contains(&peer) || !self.pending_join_requests.insert(peer) {
            return Ok(());
        }
        if let Some((leader, _)) = game.active_leader() {
            if leader == self.identity.peer_id() {
                self.service_pending_join_requests(mesh).await?;
            } else {
                self.send_message(
                    mesh,
                    leader,
                    &DemoMessage::GameStateRequest {
                        requester: peer.to_string(),
                    },
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn request_game_state(
        &mut self,
        mesh: &mut DemoMesh,
        peer: PeerId,
    ) -> Result<(), String> {
        if self.game.is_some()
            || self.pending_admission.is_some()
            || peer == self.identity.peer_id()
            || !self.requested_game_from.insert(peer)
        {
            return Ok(());
        }
        if let Err(error) = self
            .send_message(
                mesh,
                peer,
                &DemoMessage::GameStateRequest {
                    requester: self.identity.peer_id().to_string(),
                },
            )
            .await
        {
            self.requested_game_from.remove(&peer);
            return Err(error);
        }
        Ok(())
    }

    async fn receive_game_state_request(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        requester_text: String,
    ) -> Result<(), String> {
        let requester =
            identity::parse_peer_id(&requester_text).map_err(|error| js_error(&error))?;
        if requester != from {
            let is_roster_member = self
                .game
                .as_ref()
                .is_some_and(|game| game.roster.contains(&from));
            if !is_roster_member {
                return Err(
                    "A forwarded game-state request came from outside the roster.".to_owned(),
                );
            }
        }
        let Some(game) = self.game.as_ref() else {
            if let Some(pending) = self.pending_admission.as_ref() {
                let leader = parse_peer(&pending.snapshot.leader)?;
                self.send_message(
                    mesh,
                    leader,
                    &DemoMessage::GameStateRequest {
                        requester: requester.to_string(),
                    },
                )
                .await?;
            } else {
                self.send_message(
                    mesh,
                    requester,
                    &DemoMessage::NoActiveGame {
                        requester: requester.to_string(),
                    },
                )
                .await?;
            }
            return Ok(());
        };
        if game.roster.contains(&requester) {
            self.respond_to_game_resume(mesh, requester).await?;
            return Ok(());
        }
        if self.pending_admission.is_some() {
            return Ok(());
        }
        self.pending_join_requests.insert(requester);

        if let Some((leader, _)) = game.active_leader() {
            if leader == self.identity.peer_id() {
                self.propose_admission(mesh, requester).await?;
            } else {
                self.send_message(
                    mesh,
                    leader,
                    &DemoMessage::GameStateRequest {
                        requester: requester.to_string(),
                    },
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn publish_game_checkpoint(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let Some((signed, roster)) = ({
            let Some(game) = self.game.as_mut() else {
                return Ok(());
            };
            if game
                .active_leader()
                .is_none_or(|(leader, _)| leader != local_peer)
            {
                return Ok(());
            }
            let sequence = game
                .checkpoint_sequence
                .checked_add(1)
                .ok_or_else(|| "The game checkpoint sequence is exhausted.".to_owned())?;
            let checkpoint = game.checkpoint(sequence)?;
            let bytes = game_checkpoint_bytes(&checkpoint).map_err(|error| error.to_string())?;
            let signed = SignedGameCheckpoint {
                checkpoint,
                signature: self.identity.sign_bytes(&bytes),
            };
            game.checkpoint_sequence = sequence;
            game.last_checkpoint = Some(signed.clone());
            Some((signed, game.roster.clone()))
        }) else {
            return Ok(());
        };
        let message = DemoMessage::GameCheckpoint {
            checkpoint: Box::new(signed.clone()),
        };
        let bytes = encode_message(&message).map_err(|error| error.to_string())?;
        let mut failed = Vec::new();
        for peer in roster.into_iter().filter(|peer| *peer != local_peer) {
            if let Err(error) = self
                .send_game_checkpoint_to_peer(mesh, peer, signed.clone(), &bytes)
                .await
            {
                failed.push(format!("{peer}: {error}"));
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Could not publish game checkpoint: {}",
                failed.join("; ")
            ))
        }
    }

    async fn send_game_checkpoint_to_peer(
        &mut self,
        mesh: &mut DemoMesh,
        peer: PeerId,
        checkpoint: SignedGameCheckpoint,
        bytes: &[u8],
    ) -> Result<(), String> {
        if !mesh
            .peers()
            .any(|(known_peer, status)| known_peer == peer && status.can_send())
        {
            let already_pending = self.pending_game_checkpoints.contains_key(&peer);
            self.pending_game_checkpoints.insert(peer, checkpoint);
            if !already_pending {
                self.ui.log(format!(
                    "Queued a recovery checkpoint for {}; waiting for a reachable link.",
                    display_peer(peer, &self.aliases)
                ));
            }
            return Ok(());
        }

        match mesh.send(peer, bytes).await {
            Ok(()) => {
                self.pending_game_checkpoints.remove(&peer);
                Ok(())
            }
            Err(mesh::Error::NotReady(_) | mesh::Error::Unreachable(_)) => {
                let already_pending = self.pending_game_checkpoints.contains_key(&peer);
                self.pending_game_checkpoints.insert(peer, checkpoint);
                if !already_pending {
                    self.ui.log(format!(
                        "Queued a recovery checkpoint for {}; waiting for a reachable link.",
                        display_peer(peer, &self.aliases)
                    ));
                }
                Ok(())
            }
            Err(error) => Err(format!("Could not send game checkpoint to {peer}: {error}")),
        }
    }

    async fn flush_pending_game_checkpoint(
        &mut self,
        mesh: &mut DemoMesh,
        peer: PeerId,
    ) -> Result<(), String> {
        let Some(checkpoint) = self.pending_game_checkpoints.get(&peer).cloned() else {
            return Ok(());
        };
        let is_current = self
            .game
            .as_ref()
            .and_then(|game| game.last_checkpoint.as_ref())
            .is_some_and(|latest| latest == &checkpoint);
        if !is_current {
            self.pending_game_checkpoints.remove(&peer);
            return Ok(());
        }
        let bytes = encode_message(&DemoMessage::GameCheckpoint {
            checkpoint: Box::new(checkpoint.clone()),
        })
        .map_err(|error| error.to_string())?;
        self.send_game_checkpoint_to_peer(mesh, peer, checkpoint, &bytes)
            .await?;
        if !self.pending_game_checkpoints.contains_key(&peer) {
            self.ui.log(format!(
                "Sent the queued recovery checkpoint to {}.",
                display_peer(peer, &self.aliases)
            ));
        }
        Ok(())
    }

    async fn resume_local_turn_work(&mut self, mesh: &mut DemoMesh) -> Result<bool, String> {
        let local_peer = self.identity.peer_id();
        let is_local_leader = self.game.as_ref().is_some_and(|game| {
            game.active_leader()
                .is_some_and(|(leader, _)| leader == local_peer)
        });
        if !is_local_leader {
            return Ok(false);
        }
        let effects = self
            .game
            .as_mut()
            .and_then(|game| game.coordinator.as_ref())
            .map(TurnCoordinator::resume_effects)
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_default();
        let has_effects = !effects.is_empty();
        self.apply_turn_effects(mesh, effects).await?;
        Ok(has_effects)
    }

    #[allow(clippy::too_many_lines)] // Validate, restore, and resume the checkpoint together.
    async fn receive_game_checkpoint(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        signed: SignedGameCheckpoint,
    ) -> Result<(), String> {
        let checkpoint = &signed.checkpoint;
        if checkpoint.game_id.is_empty() || checkpoint.game_id.len() > 256 {
            return Err("The game checkpoint has an invalid game identifier.".to_owned());
        }
        let roster = parse_sorted_roster(&checkpoint.roster, checkpoint.roster_epoch)?;
        let local_peer = self.identity.peer_id();
        if !roster.contains(&local_peer) || !roster.contains(&from) {
            return Err("The game checkpoint was sent outside its roster.".to_owned());
        }
        let sequence = checkpoint.sequence;
        let checkpoint_leader = parse_peer(&checkpoint.leader)?;
        if let Some(current) = self.game.as_ref() {
            if checkpoint.game_id != current.id {
                return Err("The game checkpoint belongs to a different active game.".to_owned());
            }
            if checkpoint.roster_epoch < current.roster_epoch
                || checkpoint.turn < current.turn_id
                || checkpoint.term < current.machine.highest_term()
                || checkpoint.sequence < current.checkpoint_sequence
            {
                return Err("Ignoring a stale game checkpoint.".to_owned());
            }
            if checkpoint.sequence == current.checkpoint_sequence {
                if current.last_checkpoint.as_ref() == Some(&signed) {
                    return Ok(());
                }
                return Err("Conflicting game checkpoints use the same sequence.".to_owned());
            }
            if let Some((leader, term)) = current.active_leader()
                && checkpoint.term == term
                && checkpoint_leader != leader
            {
                return Err(
                    "A game checkpoint changes leaders without advancing its term.".to_owned(),
                );
            }
        }
        let preserved_local_state = self.game.as_ref().and_then(|current| {
            if current.id != checkpoint.game_id
                || current.roster_epoch != checkpoint.roster_epoch
                || current.turn_id != checkpoint.turn
            {
                return None;
            }
            let seat = current.local_seat(local_peer).ok()?;
            Some((
                seat,
                current.actions.get(&seat).cloned().unwrap_or_default(),
                current.pending_bundle_broadcasts.get(&seat).cloned(),
                current.issued_bundles.get(&seat).cloned(),
            ))
        });
        let mut restored = Game::restore(signed, local_peer, &self.identity)?;
        if let Some((seat, local_actions, pending_bundle, issued_bundle)) = preserved_local_state {
            if !restored.signed_bundles.contains_key(&seat)
                && pending_bundle.is_none()
                && !local_actions.is_empty()
            {
                restored.actions.insert(seat, local_actions);
            }
            if let Some(bundle) = pending_bundle
                && !restored.signed_bundles.contains_key(&seat)
            {
                restored.pending_bundle_broadcasts.insert(seat, bundle);
            }
            if let Some(bundle) = issued_bundle
                && !restored.signed_bundles.contains_key(&seat)
            {
                restored.issued_bundles.insert(seat, bundle);
            }
        }
        let leader_reachable = checkpoint_leader == local_peer
            || mesh
                .peers()
                .any(|(peer, status)| peer == checkpoint_leader && status.can_send());
        let restored_leadership = restored.machine.state().clone();
        self.game = Some(restored);
        self.sync_election_grace(&restored_leadership);
        self.pending_admission = None;
        self.requested_game_from.clear();
        self.pending_game_discovery.clear();
        self.pending_game_checkpoints.clear();
        let local_bundle_missing = leader_reachable
            .then(|| {
                self.game.as_ref().and_then(|game| {
                    let seat = game.seats.get(&local_peer)?;
                    (game.turn_window == TurnWindow::Closed
                        && !game.signed_bundles.contains_key(seat)
                        && !game.pending_bundle_broadcasts.contains_key(seat))
                    .then_some((game.turn_id, game.machine.highest_term()))
                })
            })
            .flatten();
        if let Some((turn, term)) = local_bundle_missing {
            let effects = self.submit_local_action_bundle(mesh, turn, term).await?;
            self.apply_turn_effects(mesh, effects).await?;
        }
        if !leader_reachable {
            let effects = self.leadership_input(LeadershipInput::MeshEvent(
                Event::PeerUnreachable(checkpoint_leader),
            ))?;
            self.apply_leadership_effects(mesh, effects).await?;
        }
        if checkpoint_leader == local_peer {
            self.resume_local_turn_work(mesh).await?;
        }
        self.ui.log(format!(
            "Restored verified game state from checkpoint sequence {sequence}."
        ));
        Ok(())
    }

    async fn respond_to_game_resume(
        &mut self,
        mesh: &mut DemoMesh,
        requester: PeerId,
    ) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let active_leader = self.game.as_ref().and_then(Game::active_leader);
        let is_active_leader = active_leader.is_some_and(|(leader, _)| leader == local_peer);
        if let Some((leader, _)) = active_leader
            && leader != local_peer
            && mesh
                .peers()
                .any(|(peer, status)| peer == leader && status.can_send())
        {
            return self
                .send_message(
                    mesh,
                    leader,
                    &DemoMessage::GameStateRequest {
                        requester: requester.to_string(),
                    },
                )
                .await;
        }
        if is_active_leader {
            self.publish_game_checkpoint(mesh).await?;
        }
        let checkpoint = self
            .game
            .as_ref()
            .and_then(|game| game.last_checkpoint.clone());
        if let Some(checkpoint) = checkpoint {
            let bytes = encode_message(&DemoMessage::GameCheckpoint {
                checkpoint: Box::new(checkpoint.clone()),
            })
            .map_err(|error| error.to_string())?;
            return self
                .send_game_checkpoint_to_peer(mesh, requester, checkpoint, &bytes)
                .await;
        }
        self.ui.log(format!(
            "No recovery checkpoint is available for {} yet.",
            display_peer(requester, &self.aliases)
        ));
        Ok(())
    }

    fn game_state_snapshot(game: &Game, local_peer: PeerId) -> Result<GameStateSnapshot, String> {
        let (leader, term) = game
            .active_leader()
            .ok_or_else(|| "A game snapshot requires an active leader.".to_owned())?;
        if leader != local_peer {
            return Err("Only the active leader can send a game snapshot.".to_owned());
        }
        let turn_phase = game.coordinator.as_ref().map_or_else(
            || format!("{:?}", game.turn_window),
            |coordinator| format!("{:?}", coordinator.phase()),
        );
        let leadership_proof = game
            .machine
            .active_proof()
            .map_err(|error| error.to_string())?
            .or_else(|| game.leadership_proof.clone())
            .ok_or_else(|| "The active leader proof is unavailable.".to_owned())?;
        Ok(GameStateSnapshot {
            game_id: game.id.clone(),
            initial_roster: peer_strings(game.initial_roster.iter().copied()),
            initial_roster_epoch: game.initial_roster_epoch,
            roster: peer_strings(game.roster.iter().copied()),
            roster_epoch: game.roster_epoch,
            candidate: leader.to_string(),
            leader: leader.to_string(),
            term,
            turn: game.turn_id,
            previous_turn: game.previous_turn.map(|turn| turn.0),
            turn_phase,
            last_result: game.last_result.clone(),
            leadership_proof,
            history: game.history.clone(),
        })
    }

    async fn propose_admission(
        &mut self,
        mesh: &mut DemoMesh,
        added_peer: PeerId,
    ) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        if self.game.as_ref().is_some_and(|game| {
            !game.roster.contains(&added_peer) && game.roster.len() >= mesh::protocol::MAX_PEERS
        }) {
            self.pending_join_requests.remove(&added_peer);
            self.ui.log(format!(
                "Cannot admit {}: the mesh roster limit has been reached.",
                display_peer(added_peer, &self.aliases)
            ));
            return Ok(());
        }
        let prepared = {
            let game = self
                .game
                .as_mut()
                .ok_or_else(|| "An admission proposal requires an active game.".to_owned())?;
            prepare_admission_proposal(game, local_peer, added_peer)?
        };
        let Some(prepared) = prepared else {
            return Ok(());
        };
        let PreparedAdmission {
            snapshot,
            proposal,
            new_roster,
            certificate,
        } = prepared;
        self.pending_join_requests.remove(&added_peer);
        self.send_message(
            mesh,
            added_peer,
            &DemoMessage::GameStateSnapshot { snapshot },
        )
        .await?;
        if let Some(certificate) = certificate {
            self.send_message(
                mesh,
                added_peer,
                &DemoMessage::RosterChangeCertificate { certificate },
            )
            .await?;
        }
        self.broadcast(
            mesh,
            &new_roster,
            &DemoMessage::RosterChangeProposal {
                proposal: proposal.clone(),
            },
        )
        .await?;
        self.ui.log(format!(
            "Proposed admitting {} at roster epoch {}; old roster approval required.",
            display_peer(added_peer, &self.aliases),
            proposal.new_epoch
        ));
        Ok(())
    }

    async fn service_pending_join_requests(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        let can_propose = self.game.as_ref().is_some_and(|game| {
            game.pending_roster_change.is_none()
                && game
                    .active_leader()
                    .is_some_and(|(leader, _)| leader == self.identity.peer_id())
        });
        if !can_propose {
            return Ok(());
        }
        let Some(requester) = self.pending_join_requests.iter().next().copied() else {
            return Ok(());
        };
        self.propose_admission(mesh, requester).await
    }

    async fn refresh_pending_admission_proposal(
        &mut self,
        mesh: &mut DemoMesh,
    ) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let Some((snapshot, proposal, roster, added_peer)) = ({
            let Some(game) = self.game.as_mut() else {
                return Ok(());
            };
            if game
                .active_leader()
                .is_none_or(|(leader, _)| leader != local_peer)
            {
                return Ok(());
            }
            let Some(pending) = game.pending_roster_change.as_mut() else {
                return Ok(());
            };
            if pending.proposal.proposer == local_peer.to_string() {
                return Ok(());
            }
            pending.proposal.proposer = local_peer.to_string();
            pending.certificate = None;
            let proposal = pending.proposal.clone();
            let roster = parse_sorted_roster(&proposal.new_roster, proposal.new_epoch)?;
            let snapshot = Self::game_state_snapshot(game, local_peer)?;
            Some((
                snapshot,
                proposal.clone(),
                roster,
                parse_peer(&proposal.added_peer)?,
            ))
        }) else {
            return Ok(());
        };
        self.send_message(
            mesh,
            added_peer,
            &DemoMessage::GameStateSnapshot { snapshot },
        )
        .await?;
        self.broadcast(
            mesh,
            &roster,
            &DemoMessage::RosterChangeProposal { proposal },
        )
        .await?;
        self.ui.log(format!(
            "The new leader resumed the pending admission proposal for {}.",
            display_peer(added_peer, &self.aliases)
        ));
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // One dispatch covers all mesh event variants.
    async fn handle_mesh_event(&mut self, mesh: &mut DemoMesh, event: Event) -> Result<(), String> {
        let previous_leadership_state = self.game.as_ref().map(|game| game.machine.state().clone());
        if let Event::PeerUnreachable(peer) = &event
            && self.game.as_ref().is_some_and(|game| {
                self.election_grace.start_for_unreachable_referee(
                    game.machine.state(),
                    *peer,
                    WebClock.now_ms(),
                )
            })
        {
            self.ui.log(format!(
                "Mesh marked the current leader unreachable; reconnect grace started: \
                 {ELECTION_GRACE_SECONDS} seconds."
            ));
        }
        let reachable_peer = match &event {
            Event::PeerDirect(peer) | Event::PeerRelayed(peer) => Some(*peer),
            _ => None,
        };
        match &event {
            Event::Joined { peers } => {
                self.ui.log(format!(
                    "Mesh joined; {} remote peers are in the room.",
                    peers.len()
                ));
                self.game_discovery_ready = true;
                self.pending_game_discovery.extend(peers.iter().copied());
                self.request_game_state_from_peers(mesh).await?;
            }
            Event::PeerDirect(peer) => {
                self.ui.log(format!(
                    "Direct WebRTC link established: {}.",
                    display_peer(*peer, &self.aliases)
                ));
                self.peer_became_reachable(mesh, *peer).await?;
            }
            Event::PeerRelayed(peer) => {
                self.ui.log(format!(
                    "Peer is reachable through the mesh: {}.",
                    display_peer(*peer, &self.aliases)
                ));
                self.peer_became_reachable(mesh, *peer).await?;
            }
            Event::PeerUnreachable(peer) => {
                self.pending_aliases.remove(peer);
                self.ui.log(format!(
                    "Peer is unreachable: {}.",
                    display_peer(*peer, &self.aliases)
                ));
            }
            Event::TopologyUpdated(peer) => self.ui.log(format!(
                "Signed topology updated for {}.",
                display_peer(*peer, &self.aliases)
            )),
            Event::TopologyStale(peer) => self.ui.log(format!(
                "Topology report expired for {}.",
                display_peer(*peer, &self.aliases)
            )),
            Event::JoinRejected(reason) => {
                self.ui
                    .log(format!("Signaling rejected the join: {reason:?}."));
                return Err(format!("Signaling rejected the join: {reason:?}"));
            }
            Event::SignalingClosed => self
                .ui
                .log("Signaling socket closed; peer links may remain live."),
            Event::Payload { from, bytes } => {
                if bytes.first() == Some(&b'{') {
                    let message = decode_message(bytes)
                        .map_err(|error| format!("Invalid demo application message: {error}"))?;
                    return self.handle_demo_message(mesh, *from, message).await;
                }
            }
        }

        if self.game.is_some() {
            let effects = self.leadership_input(LeadershipInput::MeshEvent(event))?;
            self.apply_leadership_effects(mesh, effects).await?;
        }
        if let Some(peer) = reachable_peer
            && let Some((turn, term)) = self.game.as_ref().and_then(|game| {
                let seat = game.seats.get(&self.identity.peer_id())?;
                (game
                    .active_leader()
                    .is_some_and(|(leader, _)| leader == peer)
                    && game.turn_window == TurnWindow::Closed
                    && !game.signed_bundles.contains_key(seat)
                    && !game.pending_bundle_broadcasts.contains_key(seat))
                .then(|| (game.turn_id, game.machine.highest_term()))
            })
        {
            let effects = self.submit_local_action_bundle(mesh, turn, term).await?;
            self.apply_turn_effects(mesh, effects).await?;
        }
        let bundle_effects = self.resume_pending_bundle_broadcasts(mesh).await?;
        self.apply_turn_effects(mesh, bundle_effects).await?;
        let resumed_work = self.resume_local_turn_work(mesh).await?;
        let leadership_changed = self.game.as_ref().map(|game| game.machine.state().clone())
            != previous_leadership_state;
        if leadership_changed {
            self.pending_game_checkpoints.clear();
        }
        if leadership_changed || resumed_work {
            self.publish_game_checkpoint(mesh).await?;
        }
        if let Some(peer) = reachable_peer {
            self.flush_pending_game_checkpoint(mesh, peer).await?;
        }
        Ok(())
    }

    async fn handle_demo_message(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        message: DemoMessage,
    ) -> Result<(), String> {
        let result = match message {
            DemoMessage::PlayerAlias { alias } => {
                self.receive_player_alias(from, &alias)?;
                return Ok(());
            }
            DemoMessage::GameStarted {
                game_id,
                roster,
                candidate,
                roster_epoch,
            } => self.receive_game_start(from, &game_id, &roster, &candidate, roster_epoch),
            DemoMessage::GameStateRequest { requester } => {
                self.receive_game_state_request(mesh, from, requester).await
            }
            DemoMessage::GameStateSnapshot { snapshot } => {
                self.receive_game_state_snapshot(from, snapshot)
            }
            DemoMessage::ClientStateRequest { .. } | DemoMessage::ClientStateSnapshot { .. } => {
                Ok(())
            }
            DemoMessage::NoActiveGame { requester } => {
                self.receive_no_active_game(from, &requester)
            }
            DemoMessage::GameCheckpoint { checkpoint } => {
                self.receive_game_checkpoint(mesh, from, *checkpoint).await
            }
            DemoMessage::RosterChangeProposal { proposal } => {
                self.receive_roster_change_proposal(from, proposal)
            }
            DemoMessage::RosterChangeApproval { approval } => {
                self.receive_roster_change_approval(mesh, from, approval)
                    .await
            }
            DemoMessage::RosterChangeCertificate { certificate } => {
                self.receive_roster_change_certificate(from, certificate)
            }
            DemoMessage::RosterActivated {
                certificate,
                turn,
                turn_signature,
            } => self.receive_roster_activation(from, &certificate, &turn, &turn_signature),
            DemoMessage::ActionBundleRequest { bundle } => {
                self.receive_action_bundle_request(mesh, from, bundle).await
            }
            DemoMessage::ActionBundleSigned { bundle } => {
                let effects = self
                    .receive_signed_action_bundle(mesh, from, bundle)
                    .await?;
                self.apply_turn_effects(mesh, effects).await
            }
            DemoMessage::ActionBundleBroadcast { bundle } => {
                let effects = self.receive_action_bundle_broadcast(from, &bundle)?;
                self.apply_turn_effects(mesh, effects).await
            }
            DemoMessage::Ready {
                game_id,
                turn,
                term,
                seat,
                revision,
                ready,
            } => {
                let message = DemoMessage::Ready {
                    game_id,
                    turn,
                    term,
                    seat,
                    revision,
                    ready,
                };
                self.accept_ready(mesh, from, message).await
            }
            DemoMessage::TurnClosing {
                game_id,
                turn,
                term,
                reason,
            } => {
                self.receive_turn_closing(mesh, from, game_id, turn, term, reason)
                    .await
            }
            DemoMessage::TurnCertificate { body, signature } => {
                self.receive_certificate(from, body, &signature)
            }
        };
        result?;
        let effects = self.resume_pending_bundle_broadcasts(mesh).await?;
        self.apply_turn_effects(mesh, effects).await?;
        self.publish_game_checkpoint(mesh).await
    }

    fn receive_player_alias(&mut self, peer: PeerId, value: &str) -> Result<(), String> {
        if peer == self.identity.peer_id() {
            return Ok(());
        }
        let alias = normalize_alias(value)?;
        if self.aliases.get(&peer) != Some(&alias) {
            self.aliases.insert(peer, alias.clone());
            self.ui.log(format!(
                "Player {} is now known as {alias}.",
                short_peer(peer)
            ));
        }
        Ok(())
    }

    fn receive_game_start(
        &mut self,
        from: PeerId,
        game_id: &str,
        roster_text: &[String],
        candidate_text: &str,
        roster_epoch: u64,
    ) -> Result<(), String> {
        if self.game.is_some() {
            if self.game.as_ref().is_some_and(|game| game.id == game_id) {
                return Ok(());
            }
            return Err("This browser already has a different active game.".to_owned());
        }
        if game_id.is_empty() || game_id.len() > 256 {
            return Err("The game-start message has an invalid game id.".to_owned());
        }
        let roster = roster_text
            .iter()
            .map(|peer| identity::parse_peer_id(peer).map_err(|error| js_error(&error)))
            .collect::<Result<Vec<_>, _>>()?;
        let candidate =
            identity::parse_peer_id(candidate_text).map_err(|error| js_error(&error))?;
        let local_peer = self.identity.peer_id();
        if roster.len() > mesh::protocol::MAX_PEERS
            || !roster.contains(&local_peer)
            || !roster.contains(&from)
            || candidate != from
        {
            return Err("The game-start roster is invalid for this peer.".to_owned());
        }
        let mut sorted = roster.clone();
        sorted.sort();
        sorted.dedup();
        if sorted.len() != roster.len() || roster_epoch == 0 {
            return Err(
                "The game-start roster contains duplicates or an invalid epoch.".to_owned(),
            );
        }
        let game = Game::new(
            game_id.to_owned(),
            roster_epoch,
            sorted,
            candidate,
            local_peer,
            &self.identity,
        )?;
        self.game = Some(game);
        self.pending_game_discovery.clear();
        self.requested_game_from.clear();
        self.ui.log(format!(
            "Game started with a locked {}-peer roster; candidate {}.",
            roster_text.len(),
            display_peer(candidate, &self.aliases)
        ));
        Ok(())
    }

    fn receive_game_state_snapshot(
        &mut self,
        from: PeerId,
        snapshot: GameStateSnapshot,
    ) -> Result<(), String> {
        if self.game.is_some() {
            return Ok(());
        }
        if snapshot.game_id.is_empty()
            || snapshot.game_id.len() > 256
            || snapshot.roster_epoch == 0
            || snapshot.term == 0
        {
            return Err(
                "The game-state snapshot has an invalid game or leadership term.".to_owned(),
            );
        }
        let initial_roster =
            parse_sorted_roster(&snapshot.initial_roster, snapshot.initial_roster_epoch)?;
        let roster_peers = parse_sorted_roster(&snapshot.roster, snapshot.roster_epoch)?;
        let roster = Roster::new(snapshot.roster_epoch, roster_peers.iter().copied())
            .map_err(|error| error.to_string())?;
        if snapshot.initial_roster_epoch > snapshot.roster_epoch {
            return Err("The game-state snapshot has an invalid initial roster epoch.".to_owned());
        }
        let candidate =
            identity::parse_peer_id(&snapshot.candidate).map_err(|error| js_error(&error))?;
        let leader = identity::parse_peer_id(&snapshot.leader).map_err(|error| js_error(&error))?;
        if leader != from
            || !roster.contains(from)
            || !roster.contains(candidate)
            || roster.contains(self.identity.peer_id())
            || snapshot.previous_turn != snapshot.turn.checked_sub(1)
        {
            return Err(
                "The game-state snapshot is inconsistent with its sender or roster.".to_owned(),
            );
        }
        validate_game_history(
            &snapshot.game_id,
            snapshot.initial_roster_epoch,
            &initial_roster,
            &snapshot.history,
            snapshot.roster_epoch,
            &roster_peers,
            snapshot.turn,
            snapshot.previous_turn,
            snapshot.term,
            Some(leader),
            snapshot.last_result.as_deref(),
            &self.identity,
        )?;
        let (proof_leader, proof_term) = leadership_continuity::verify(
            &snapshot.game_id,
            &roster,
            &snapshot.leadership_proof,
            &snapshot.history,
            &self.identity,
        )?;
        if proof_leader != leader || proof_term != snapshot.term {
            return Err("The game-state snapshot has an invalid leadership proof.".to_owned());
        }

        if let Some(pending) = self.pending_admission.as_mut() {
            if pending.snapshot.game_id != snapshot.game_id
                || pending.snapshot.roster_epoch != snapshot.roster_epoch
                || pending.snapshot.roster != snapshot.roster
            {
                return Err(
                    "This browser already has a pending admission to another game.".to_owned(),
                );
            }
            if snapshot.term > pending.snapshot.term {
                pending.snapshot = snapshot;
            } else if snapshot.term == pending.snapshot.term {
                if snapshot.leader != pending.snapshot.leader {
                    return Err(
                        "A game snapshot changed leaders without advancing its term.".to_owned(),
                    );
                }
                if snapshot.turn >= pending.snapshot.turn {
                    pending.snapshot = snapshot;
                }
            }
        } else {
            self.pending_admission = Some(PendingAdmission {
                snapshot,
                proposal: None,
                certificate: None,
            });
        }
        self.requested_game_from.remove(&from);
        self.pending_game_discovery.clear();
        self.ui.log(format!(
            "Received active game state from leader {}; waiting for roster admission.",
            display_peer(from, &self.aliases)
        ));
        Ok(())
    }

    fn receive_no_active_game(&mut self, from: PeerId, requester: &str) -> Result<(), String> {
        let requester = identity::parse_peer_id(requester).map_err(|error| js_error(&error))?;
        if requester != self.identity.peer_id() {
            return Err("The no-active-game response is addressed to another peer.".to_owned());
        }
        if self.game.is_some() || self.pending_admission.is_some() {
            return Ok(());
        }
        if !self.requested_game_from.remove(&from) {
            return Err("Received an unsolicited no-active-game response.".to_owned());
        }
        self.pending_game_discovery.remove(&from);
        self.ui.log(format!(
            "{} confirmed that no game is active.",
            display_peer(from, &self.aliases)
        ));
        Ok(())
    }

    fn receive_roster_change_proposal(
        &mut self,
        from: PeerId,
        proposal: RosterChangeProposal,
    ) -> Result<(), String> {
        if let Some(game) = self.game.as_mut() {
            let (leader, _) = game
                .active_leader()
                .ok_or_else(|| "A roster proposal requires an active leader.".to_owned())?;
            if from != leader {
                return Err("Roster proposal was not sent by the active leader.".to_owned());
            }
            proposal_shape(
                &game.id,
                game.roster_epoch,
                proposal.new_epoch,
                from,
                parse_peer(&proposal.added_peer)?,
                &parse_sorted_roster(&proposal.new_roster, proposal.new_epoch)?,
                &game.roster,
            )?;
            if proposal.game_id != game.id
                || proposal.old_epoch != game.roster_epoch
                || proposal.proposer != from.to_string()
            {
                return Err("Roster proposal does not match the active game.".to_owned());
            }
            if let Some(pending) = game.pending_roster_change.as_mut() {
                if !same_roster_change_subject(&pending.proposal, &proposal) {
                    return Err("A different roster change is already pending.".to_owned());
                }
                if pending.proposal == proposal {
                    return Ok(());
                }
                pending.proposal = proposal.clone();
                pending.certificate = None;
            } else {
                game.pending_roster_change = Some(PendingRosterChange {
                    proposal: proposal.clone(),
                    approvals: BTreeMap::new(),
                    certificate: None,
                });
            }
            self.ui.log(format!(
                "Roster proposal received: admit {} at epoch {}.",
                display_peer(parse_peer(&proposal.added_peer)?, &self.aliases),
                proposal.new_epoch
            ));
            return Ok(());
        }

        let pending = self
            .pending_admission
            .as_mut()
            .ok_or_else(|| "Roster proposal received without a game-state snapshot.".to_owned())?;
        let old_roster =
            parse_sorted_roster(&pending.snapshot.roster, pending.snapshot.roster_epoch)?;
        let proposer = parse_peer(&proposal.proposer)?;
        let added_peer = parse_peer(&proposal.added_peer)?;
        let new_roster = parse_sorted_roster(&proposal.new_roster, proposal.new_epoch)?;
        proposal_shape(
            &pending.snapshot.game_id,
            pending.snapshot.roster_epoch,
            proposal.new_epoch,
            proposer,
            added_peer,
            &new_roster,
            &old_roster,
        )?;
        if from != proposer
            || proposal.game_id != pending.snapshot.game_id
            || proposal.old_epoch != pending.snapshot.roster_epoch
            || proposer.to_string() != pending.snapshot.leader
            || added_peer != self.identity.peer_id()
        {
            return Err("Roster proposal does not match the pending admission.".to_owned());
        }
        match pending.proposal.as_ref() {
            Some(previous) if previous == &proposal => return Ok(()),
            Some(previous) if same_roster_change_subject(previous, &proposal) => {
                pending.proposal = Some(proposal);
                pending.certificate = None;
            }
            Some(_) => return Err("A different roster proposal is already pending.".to_owned()),
            None => pending.proposal = Some(proposal),
        }
        self.ui
            .log("The current game roster is reviewing this admission request.");
        Ok(())
    }

    async fn approve_admission(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let (proposal, old_roster, new_roster, game_id) = {
            let game = self
                .game
                .as_ref()
                .ok_or_else(|| "Only current game members can approve admission.".to_owned())?;
            let pending = game
                .pending_roster_change
                .as_ref()
                .ok_or_else(|| "There is no roster change to approve.".to_owned())?;
            if pending.certificate.is_some() {
                return Err("This roster change already has quorum approval.".to_owned());
            }
            (
                pending.proposal.clone(),
                Roster::new(game.roster_epoch, game.roster.iter().copied())
                    .map_err(|error| error.to_string())?,
                Roster::new(
                    pending.proposal.new_epoch,
                    parse_sorted_roster(&pending.proposal.new_roster, pending.proposal.new_epoch)?,
                )
                .map_err(|error| error.to_string())?,
                LeadershipGameId::new(game.id.as_bytes().to_vec())
                    .map_err(|error| error.to_string())?,
            )
        };
        let proposer = parse_peer(&proposal.proposer)?;
        let added_peer = parse_peer(&proposal.added_peer)?;
        let statement = RosterChangeCertificate::signing_bytes(
            &game_id,
            proposer,
            added_peer,
            &old_roster,
            &new_roster,
            local_peer,
        )
        .map_err(|error| error.to_string())?;
        let signature = self
            .identity
            .sign_roster_change(&game_id, proposal.old_epoch, &statement)
            .map_err(|error| js_error(&error))?;
        let approval = SignedRosterChangeApproval {
            proposal,
            voter: local_peer.to_string(),
            signature,
        };
        self.receive_roster_change_approval(mesh, local_peer, approval.clone())
            .await?;
        self.broadcast(
            mesh,
            &peer_vec(&old_roster),
            &DemoMessage::RosterChangeApproval { approval },
        )
        .await?;
        self.ui
            .log("Persisted and signed a roster admission approval.");
        Ok(())
    }

    async fn receive_roster_change_approval(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        approval: SignedRosterChangeApproval,
    ) -> Result<(), String> {
        let (proposal, old_roster, new_roster, game_id) = {
            let game = self.game.as_ref().ok_or_else(|| {
                "Roster approval received outside the current game roster.".to_owned()
            })?;
            let pending = game
                .pending_roster_change
                .as_ref()
                .ok_or_else(|| "Roster approval received without a pending proposal.".to_owned())?;
            (
                pending.proposal.clone(),
                Roster::new(game.roster_epoch, game.roster.iter().copied())
                    .map_err(|error| error.to_string())?,
                Roster::new(
                    pending.proposal.new_epoch,
                    parse_sorted_roster(&pending.proposal.new_roster, pending.proposal.new_epoch)?,
                )
                .map_err(|error| error.to_string())?,
                LeadershipGameId::new(game.id.as_bytes().to_vec())
                    .map_err(|error| error.to_string())?,
            )
        };
        let voter = parse_peer(&approval.voter)?;
        if !same_roster_change_subject(&approval.proposal, &proposal)
            || !old_roster.contains(parse_peer(&approval.proposal.proposer)?)
            || voter != from
            || !old_roster.contains(voter)
        {
            return Err("Roster approval has an invalid proposal or voter.".to_owned());
        }
        let statement = RosterChangeCertificate::signing_bytes(
            &game_id,
            parse_peer(&proposal.proposer)?,
            parse_peer(&proposal.added_peer)?,
            &old_roster,
            &new_roster,
            voter,
        )
        .map_err(|error| error.to_string())?;
        if !Identity::verify_bytes(voter, &statement, &approval.signature) {
            return Err("Roster approval has an invalid signature.".to_owned());
        }

        let (approval_count, quorum) = {
            let game = self.game.as_mut().expect("active game checked");
            let pending = game
                .pending_roster_change
                .as_mut()
                .expect("pending proposal checked");
            if let Some(previous) = pending.approvals.get(&voter) {
                if previous != &approval.signature {
                    return Err("Roster voter sent conflicting signatures.".to_owned());
                }
            } else {
                pending.approvals.insert(voter, approval.signature);
            }
            let approval_count = pending.approvals.len();
            let quorum = old_roster.quorum();
            (approval_count, quorum)
        };
        self.ui.log(format!(
            "Roster admission approval received ({approval_count}/{quorum})."
        ));
        self.certify_pending_roster_change(mesh).await
    }

    async fn certify_pending_roster_change(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        let (proof, snapshot, added_peer) = {
            let game = self.game.as_ref().expect("active game checked");
            let Some(pending) = game.pending_roster_change.as_ref() else {
                return Ok(());
            };
            let old_roster = Roster::new(game.roster_epoch, game.roster.iter().copied())
                .map_err(|error| error.to_string())?;
            if pending.certificate.is_none() && pending.approvals.len() < old_roster.quorum() {
                return Ok(());
            }
            if game
                .active_leader()
                .is_none_or(|(leader, _)| leader != self.identity.peer_id())
            {
                return Ok(());
            }
            let proof = if let Some(proof) = pending.certificate.as_ref() {
                proof.clone()
            } else {
                let certificate =
                    roster_change_certificate(&pending.proposal, &old_roster, &pending.approvals)?;
                certificate
                    .verify(&self.identity)
                    .map_err(|error| error.to_string())?;
                roster_change_proof(&certificate)
            };
            (
                proof.clone(),
                Self::game_state_snapshot(game, self.identity.peer_id())?,
                parse_peer(&proof.proposal.added_peer)?,
            )
        };
        if let Some(game) = self.game.as_mut()
            && let Some(pending) = game.pending_roster_change.as_mut()
        {
            pending.certificate = Some(proof.clone());
        }
        let new_members =
            parse_sorted_roster(&proof.proposal.new_roster, proof.proposal.new_epoch)?;
        self.send_message(
            mesh,
            added_peer,
            &DemoMessage::GameStateSnapshot { snapshot },
        )
        .await?;
        self.broadcast(
            mesh,
            &new_members,
            &DemoMessage::RosterChangeCertificate { certificate: proof },
        )
        .await?;
        self.ui
            .log("Old-roster quorum certified admission; it will apply at the turn boundary.");
        Ok(())
    }

    fn receive_roster_change_certificate(
        &mut self,
        from: PeerId,
        proof: RosterChangeProof,
    ) -> Result<(), String> {
        if let Some(game) = self.game.as_mut() {
            let (leader, _) = game.active_leader().ok_or_else(|| {
                "Roster certificate received without an active leader.".to_owned()
            })?;
            if from != leader {
                return Err("Roster certificate was not sent by the active leader.".to_owned());
            }
            let old_roster = Roster::new(game.roster_epoch, game.roster.iter().copied())
                .map_err(|error| error.to_string())?;
            let certificate = parse_roster_change_proof(&proof, &game.id, &old_roster)?;
            certificate
                .verify(&self.identity)
                .map_err(|error| error.to_string())?;
            if let Some(pending) = game.pending_roster_change.as_ref()
                && pending.proposal != proof.proposal
            {
                return Err("Roster certificate conflicts with the pending proposal.".to_owned());
            }
            let pending = game
                .pending_roster_change
                .get_or_insert_with(|| PendingRosterChange {
                    proposal: proof.proposal.clone(),
                    approvals: BTreeMap::new(),
                    certificate: None,
                });
            pending.approvals = proof
                .approvals
                .iter()
                .map(|approval| Ok((parse_peer(&approval.voter)?, approval.signature.clone())))
                .collect::<Result<BTreeMap<_, _>, String>>()?;
            pending.certificate = Some(proof);
            self.ui
                .log("Verified quorum-approved roster change; it will activate after this turn.");
            return Ok(());
        }

        let pending = self
            .pending_admission
            .as_mut()
            .ok_or_else(|| "Roster certificate received without a pending game.".to_owned())?;
        let old_roster = Roster::new(
            pending.snapshot.roster_epoch,
            parse_sorted_roster(&pending.snapshot.roster, pending.snapshot.roster_epoch)?,
        )
        .map_err(|error| error.to_string())?;
        let certificate =
            parse_roster_change_proof(&proof, &pending.snapshot.game_id, &old_roster)?;
        if !old_roster.contains(from) || certificate.added_peer() != self.identity.peer_id() {
            return Err("Roster certificate does not authorize this pending admission.".to_owned());
        }
        certificate
            .verify(&self.identity)
            .map_err(|error| error.to_string())?;
        if let Some(previous) = pending.certificate.as_ref()
            && previous != &proof
        {
            return Err("Conflicting roster certificates were received.".to_owned());
        }
        pending.certificate = Some(proof);
        self.ui
            .log("Verified old-roster quorum approval; waiting for the signed turn boundary.");
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // Verify the transition before installing the new roster.
    fn receive_roster_activation(
        &mut self,
        from: PeerId,
        proof: &RosterChangeProof,
        turn: &UnsignedCertificate,
        turn_signature: &[u8],
    ) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let Some(context) = self.roster_activation_context(proof, turn)? else {
            return Ok(());
        };
        let certificate =
            self.validate_roster_activation(from, proof, turn, turn_signature, &context)?;
        let next_turn = turn
            .turn
            .checked_add(1)
            .ok_or_else(|| "The game turn counter is exhausted.".to_owned())?;
        let (proof_leader, proof_term) = leadership_continuity::verify(
            &context.game_id,
            &context.old_roster,
            &context.leadership_proof,
            &context.history,
            &self.identity,
        )?;
        if proof_leader != context.expected_leader || proof_term != context.expected_term {
            return Err("Roster activation has an invalid leadership proof.".to_owned());
        }
        let game_id = context.game_id.clone();
        let old_roster = context.old_roster.clone();
        let old_proof = context.leadership_proof.clone();
        let initial_roster_epoch = context.initial_roster_epoch;
        let initial_roster = context.initial_roster.clone();
        let mut history = context.history;
        history.push(GameHistoryEntry::Turn {
            roster: peer_strings(old_roster.members()),
            roster_epoch: context.old_epoch,
            leadership_proof: old_proof.clone(),
            body: turn.clone(),
            signature: turn_signature.to_vec(),
        });
        history.push(GameHistoryEntry::RosterActivated {
            certificate: proof.clone(),
            turn: turn.clone(),
            turn_signature: turn_signature.to_vec(),
        });
        let new_roster: Vec<_> = certificate.new_roster().members().collect();
        let new_electorate =
            Roster::new(certificate.new_roster().epoch(), new_roster.iter().copied())
                .map_err(|error| error.to_string())?;
        let continuity_proof = leadership_continuity::encode(
            old_proof,
            proof.clone(),
            turn.clone(),
            turn_signature.to_vec(),
        )?;
        let (continuity_leader, continuity_term) = leadership_continuity::verify(
            &game_id,
            &new_electorate,
            &continuity_proof,
            &history,
            &self.identity,
        )?;
        if continuity_leader != proof_leader || continuity_term != proof_term {
            return Err("Roster activation does not preserve the current leader.".to_owned());
        }
        validate_game_history(
            &game_id,
            initial_roster_epoch,
            &initial_roster,
            &history,
            certificate.new_roster().epoch(),
            &new_roster,
            next_turn,
            Some(turn.turn),
            proof_term,
            Some(proof_leader),
            Some(turn.result.as_str()),
            &self.identity,
        )?;
        let mut new_game = Game::new_at(
            game_id,
            certificate.new_roster().epoch(),
            new_roster,
            proof_leader,
            local_peer,
            &self.identity,
            GameProgress {
                turn_id: next_turn,
                previous_turn: Some(TurnId(turn.turn)),
                last_result: Some(turn.result.clone()),
                current_referee: Some(proof_leader),
                current_term: proof_term,
            },
        )?;
        if !matches!(
            new_game.machine.state(),
            LeadershipState::Active { referee, term }
                if *referee == proof_leader && *term == proof_term
        ) {
            return Err(
                "A newer persisted election vote prevents preserving the established leader."
                    .to_owned(),
            );
        }
        new_game.initial_roster_epoch = initial_roster_epoch;
        new_game.initial_roster = initial_roster;
        new_game.history = history;
        new_game.leadership_proof = Some(continuity_proof);
        new_game.candidate = proof_leader;
        new_game.selected_candidate = proof_leader;
        new_game.leadership_activated = true;
        new_game.turn_window = TurnWindow::Open;
        if proof_leader == local_peer {
            new_game.start_turn_reducer(local_peer)?;
        }
        self.game = Some(new_game);
        self.pending_admission = None;
        self.requested_game_from.clear();
        self.pending_game_discovery.clear();
        self.ui.log(format!(
            "Roster epoch {} activated after turn {}; retaining leader {} at term {}.",
            proof.proposal.new_epoch,
            turn.turn + 1,
            display_peer(proof_leader, &self.aliases),
            proof_term
        ));
        Ok(())
    }

    fn roster_activation_context(
        &self,
        proof: &RosterChangeProof,
        turn: &UnsignedCertificate,
    ) -> Result<Option<RosterActivationContext>, String> {
        if let Some(game) = self.game.as_ref() {
            if game.roster_epoch == proof.proposal.new_epoch
                && game.id == turn.game_id
                && game.turn_id == turn.turn.saturating_add(1)
                && game.previous_turn == Some(TurnId(turn.turn))
            {
                return Ok(None);
            }
            let (expected_leader, expected_term) = game
                .active_leader()
                .ok_or_else(|| "Roster activation received without an active leader.".to_owned())?;
            let leadership_proof = game
                .machine
                .active_proof()
                .map_err(|error| error.to_string())?
                .or_else(|| game.leadership_proof.clone())
                .ok_or_else(|| "The active leader proof is unavailable.".to_owned())?;
            return Ok(Some(RosterActivationContext {
                game_id: game.id.clone(),
                old_roster: Roster::new(game.roster_epoch, game.roster.iter().copied())
                    .map_err(|error| error.to_string())?,
                initial_roster_epoch: game.initial_roster_epoch,
                initial_roster: game.initial_roster.clone(),
                history: game.history.clone(),
                leadership_proof,
                old_epoch: game.roster_epoch,
                expected_leader,
                expected_term,
                expected_turn: game.turn_id,
                previous_turn: game.previous_turn.map(|turn| turn.0),
                is_pending_admission: false,
            }));
        }

        let pending = self
            .pending_admission
            .as_ref()
            .ok_or_else(|| "Roster activation received without a pending game.".to_owned())?;
        let roster = parse_sorted_roster(&pending.snapshot.roster, pending.snapshot.roster_epoch)?;
        let initial_roster = parse_sorted_roster(
            &pending.snapshot.initial_roster,
            pending.snapshot.initial_roster_epoch,
        )?;
        Ok(Some(RosterActivationContext {
            game_id: pending.snapshot.game_id.clone(),
            old_roster: Roster::new(pending.snapshot.roster_epoch, roster)
                .map_err(|error| error.to_string())?,
            initial_roster_epoch: pending.snapshot.initial_roster_epoch,
            initial_roster,
            history: pending.snapshot.history.clone(),
            leadership_proof: pending.snapshot.leadership_proof.clone(),
            old_epoch: pending.snapshot.roster_epoch,
            expected_leader: parse_peer(&pending.snapshot.leader)?,
            expected_term: pending.snapshot.term,
            expected_turn: pending.snapshot.turn,
            previous_turn: pending.snapshot.previous_turn,
            is_pending_admission: true,
        }))
    }

    fn validate_roster_activation(
        &self,
        from: PeerId,
        proof: &RosterChangeProof,
        turn: &UnsignedCertificate,
        turn_signature: &[u8],
        context: &RosterActivationContext,
    ) -> Result<RosterChangeCertificate, String> {
        let certificate = parse_roster_change_proof(proof, &context.game_id, &context.old_roster)?;
        certificate
            .verify(&self.identity)
            .map_err(|error| error.to_string())?;
        if certificate.old_roster().epoch() != context.old_epoch
            || certificate.new_roster().epoch() != proof.proposal.new_epoch
            || turn.game_id != context.game_id
            || !context.old_roster.contains(from)
        {
            return Err("Roster activation has an invalid game or epoch.".to_owned());
        }
        if context.is_pending_admission {
            if from != context.expected_leader
                || turn.term < context.expected_term
                || turn.turn < context.expected_turn
                || turn.previous_turn != turn.turn.checked_sub(1)
            {
                return Err(
                    "Roster activation is stale or inconsistent with the game snapshot.".to_owned(),
                );
            }
        } else if from != context.expected_leader
            || turn.turn != context.expected_turn
            || turn.term != context.expected_term
            || turn.previous_turn != context.previous_turn
        {
            return Err("Roster activation does not finish the current turn.".to_owned());
        }
        leadership_continuity::validate_turn_body(turn, &context.old_roster)?;
        verify_turn_bundle_signatures(turn, from)?;
        let signed_bytes = unsigned_certificate_bytes(turn).map_err(|error| error.to_string())?;
        if !Identity::verify_bytes(from, &signed_bytes, turn_signature) {
            return Err("Roster activation has an invalid completed-turn signature.".to_owned());
        }
        Ok(certificate)
    }

    async fn receive_action_bundle_request(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        bundle: ActionBundle,
    ) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let leader = self
            .game
            .as_ref()
            .and_then(Game::active_leader)
            .map(|(leader, _)| leader)
            .ok_or_else(|| "Action bundle signing requires an active leader.".to_owned())?;
        if local_peer != leader {
            return Err("Only the elected referee may sign action bundles.".to_owned());
        }

        let seat = {
            let game = self.game.as_ref().expect("active game checked");
            if game.turn_window != TurnWindow::Closed {
                return Err("The referee cannot sign a bundle before turn closure.".to_owned());
            }
            let seat = validate_action_bundle_context(game, &bundle)?;
            let sender_seat = game
                .seats
                .get(&from)
                .copied()
                .ok_or_else(|| "Action bundle sender is not in the game roster.".to_owned())?;
            if sender_seat != seat {
                return Err("Action bundle sender does not match its claimed seat.".to_owned());
            }
            seat
        };
        let signed_bundle = self.sign_action_bundle(bundle)?;
        self.ui.log(format!(
            "Referee signed the full action bundle for player {}.",
            seat.0 + 1
        ));
        self.send_message(
            mesh,
            from,
            &DemoMessage::ActionBundleSigned {
                bundle: signed_bundle,
            },
        )
        .await
    }

    fn sign_action_bundle(&mut self, bundle: ActionBundle) -> Result<SignedActionBundle, String> {
        let local_peer = self.identity.peer_id();
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| "Action bundle signing requires an active game.".to_owned())?;
        let (leader, _) = game
            .active_leader()
            .ok_or_else(|| "Action bundle signing requires active leadership.".to_owned())?;
        if leader != local_peer || game.turn_window != TurnWindow::Closed {
            return Err("Only the referee may sign a bundle after turn closure.".to_owned());
        }
        let seat = validate_action_bundle_context(game, &bundle)?;
        if let Some(previous) = game
            .issued_bundles
            .get(&seat)
            .or_else(|| game.signed_bundles.get(&seat))
        {
            if previous.bundle != bundle {
                return Err(
                    "The referee already signed a different bundle for this seat.".to_owned(),
                );
            }
            return Ok(previous.clone());
        }
        let signature = self
            .identity
            .sign_bytes(&action_bundle_bytes(&bundle).map_err(|error| error.to_string())?);
        let signed_bundle = SignedActionBundle { bundle, signature };
        self.game
            .as_mut()
            .expect("active game checked")
            .issued_bundles
            .insert(seat, signed_bundle.clone());
        Ok(signed_bundle)
    }

    async fn receive_signed_action_bundle(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        signed_bundle: SignedActionBundle,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let local_peer = self.identity.peer_id();
        {
            let game = self.game.as_ref().expect("active game checked");
            let (leader, _) = game
                .active_leader()
                .ok_or_else(|| "A signed action bundle requires an active leader.".to_owned())?;
            if from != leader || game.turn_window != TurnWindow::Closed {
                return Err(
                    "Signed action bundle came from a non-referee or outside turn closure."
                        .to_owned(),
                );
            }
            let seat = validate_signed_action_bundle(game, &signed_bundle)?;
            if game.seats.get(&local_peer) != Some(&seat) {
                return Err("The referee signed a bundle for a different player.".to_owned());
            }
            let previous = game
                .pending_bundle_broadcasts
                .get(&seat)
                .or_else(|| game.signed_bundles.get(&seat));
            if let Some(previous) = previous {
                if previous != &signed_bundle {
                    return Err("The referee returned a conflicting action bundle.".to_owned());
                }
            } else if game.actions.get(&seat).cloned().unwrap_or_default()
                != signed_bundle.bundle.actions
            {
                return Err(
                    "The signed bundle does not match this player's buffered actions.".to_owned(),
                );
            }
        }
        self.queue_signed_bundle_for_broadcast(signed_bundle)?;
        self.ui
            .log("Referee signed your ordered action bundle; broadcasting it to the roster.");
        self.resume_pending_bundle_broadcasts(mesh).await
    }

    fn receive_action_bundle_broadcast(
        &mut self,
        from: PeerId,
        signed_bundle: &SignedActionBundle,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let local_peer = self.identity.peer_id();
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| "Action bundle received without an active game.".to_owned())?;
        if let Some(expected_peer) = committed_bundle_peer(game, signed_bundle)? {
            if from != expected_peer {
                return Err(
                    "Committed action bundle was retransmitted by the wrong player.".to_owned(),
                );
            }
            return Ok(Vec::new());
        }
        let (seat, is_new, is_leader) = {
            let (leader, _) = game
                .active_leader()
                .ok_or_else(|| "Action bundle received without an active leader.".to_owned())?;
            let seat = validate_signed_action_bundle(game, signed_bundle)?;
            if game.seats.get(&from) != Some(&seat) {
                return Err("Action bundle broadcast did not come from its player.".to_owned());
            }
            if local_peer == leader
                && game
                    .issued_bundles
                    .get(&seat)
                    .is_some_and(|issued| issued != signed_bundle)
            {
                return Err(
                    "Broadcast action bundle conflicts with the referee's signature record."
                        .to_owned(),
                );
            }
            let is_new = match game.signed_bundles.get(&seat) {
                Some(previous) if previous != signed_bundle => {
                    return Err("Player broadcast a conflicting action bundle.".to_owned());
                }
                Some(_) => false,
                None => true,
            };
            (seat, is_new, local_peer == leader)
        };

        if is_new {
            self.game
                .as_mut()
                .expect("active game checked")
                .signed_bundles
                .insert(seat, signed_bundle.clone());
            self.ui.log(format!(
                "Verified referee-signed action bundle from player {} ({} actions).",
                seat.0 + 1,
                signed_bundle.bundle.actions.len()
            ));
        }
        if is_leader {
            self.collect_signed_action_bundle(seat, signed_bundle)
        } else {
            Ok(Vec::new())
        }
    }

    fn queue_signed_bundle_for_broadcast(
        &mut self,
        signed_bundle: SignedActionBundle,
    ) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| "Action bundle queued without an active game.".to_owned())?;
        let (leader, _) = game
            .active_leader()
            .ok_or_else(|| "Action bundle queued without an active leader.".to_owned())?;
        let seat = validate_signed_action_bundle(game, &signed_bundle)?;
        if game.seats.get(&local_peer) != Some(&seat) {
            return Err("Only the bundle's player may broadcast it.".to_owned());
        }
        let previous = game
            .pending_bundle_broadcasts
            .get(&seat)
            .or_else(|| game.signed_bundles.get(&seat));
        if let Some(previous) = previous {
            if previous != &signed_bundle {
                return Err(
                    "A different action bundle is already recorded for this seat.".to_owned(),
                );
            }
        } else if game.actions.get(&seat).cloned().unwrap_or_default()
            != signed_bundle.bundle.actions
        {
            return Err(
                "The signed bundle does not match this player's buffered actions.".to_owned(),
            );
        }
        if game.signed_bundles.contains_key(&seat)
            && (leader != local_peer || game.collected_bundles.contains(&seat))
        {
            return Ok(());
        }
        game.actions.remove(&seat);
        game.pending_bundle_broadcasts.insert(seat, signed_bundle);
        Ok(())
    }

    async fn resume_pending_bundle_broadcasts(
        &mut self,
        mesh: &mut DemoMesh,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let mut effects = Vec::new();
        loop {
            let Some((seat, signed_bundle, roster)) = self.game.as_ref().and_then(|game| {
                game.pending_bundle_broadcasts
                    .iter()
                    .next()
                    .map(|(seat, bundle)| (*seat, bundle.clone(), game.roster.clone()))
            }) else {
                return Ok(effects);
            };
            self.broadcast(
                mesh,
                &roster,
                &DemoMessage::ActionBundleBroadcast {
                    bundle: signed_bundle.clone(),
                },
            )
            .await?;
            effects.extend(
                self.receive_action_bundle_broadcast(self.identity.peer_id(), &signed_bundle)?,
            );
            if let Some(game) = self.game.as_mut()
                && game
                    .pending_bundle_broadcasts
                    .get(&seat)
                    .is_some_and(|pending| pending == &signed_bundle)
            {
                game.pending_bundle_broadcasts.remove(&seat);
            }
        }
    }

    fn collect_signed_action_bundle(
        &mut self,
        seat: SeatId,
        signed_bundle: &SignedActionBundle,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| "Action bundle collection requires an active game.".to_owned())?;
        let (leader, term) = game
            .active_leader()
            .ok_or_else(|| "Action bundle collection requires active leadership.".to_owned())?;
        if leader != self.identity.peer_id() || game.turn_window != TurnWindow::Closed {
            return Err("Only the referee collects bundles for a closed turn.".to_owned());
        }
        if game.collected_bundles.contains(&seat) {
            return Ok(Vec::new());
        }
        if game.signed_bundles.get(&seat) != Some(signed_bundle) {
            return Err("The collected action bundle is not in the verified buffer.".to_owned());
        }
        let final_log = TurnLog::new(
            game.turn_context(term),
            seat,
            signed_bundle
                .bundle
                .actions
                .iter()
                .map(DemoAction::to_turn_action),
        );
        let coordinator = game
            .coordinator
            .as_mut()
            .ok_or_else(|| "The referee has no turn coordinator.".to_owned())?;
        let effects = coordinator
            .handle(TurnInput::FinalLog(final_log))
            .map_err(|error| error.to_string())?;
        game.collected_bundles.insert(seat);
        self.ui.log(format!(
            "Collected referee-signed action bundle from player {}.",
            seat.0 + 1
        ));
        Ok(effects)
    }

    fn queue_local_bundle_for_signing(
        &mut self,
        turn: u64,
        term: u64,
    ) -> Result<(PeerId, ActionBundle), String> {
        let local_peer = self.identity.peer_id();
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| "Turn closed without an active game.".to_owned())?;
        let (leader, active_term) = game
            .active_leader()
            .ok_or_else(|| "Turn closed after leadership became inactive.".to_owned())?;
        if game.turn_window != TurnWindow::Closed || game.turn_id != turn || active_term != term {
            return Err("Cannot submit an action bundle for a stale or open turn.".to_owned());
        }
        let seat = game.local_seat(local_peer)?;
        let bundle = ActionBundle {
            game_id: game.id.clone(),
            roster_epoch: game.roster_epoch,
            turn,
            term,
            seat: seat.0,
            actions: game.actions.get(&seat).cloned().unwrap_or_default(),
        };
        Ok((leader, bundle))
    }

    async fn submit_local_action_bundle(
        &mut self,
        mesh: &mut DemoMesh,
        turn: u64,
        term: u64,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let local_peer = self.identity.peer_id();
        let (leader, bundle) = self.queue_local_bundle_for_signing(turn, term)?;
        let seat = SeatId(bundle.seat);
        let signed = self.game.as_ref().and_then(|game| {
            game.pending_bundle_broadcasts
                .get(&seat)
                .or_else(|| game.signed_bundles.get(&seat))
                .cloned()
        });
        if let Some(signed) = signed {
            if leader == local_peer
                && !self
                    .game
                    .as_ref()
                    .is_some_and(|game| game.collected_bundles.contains(&seat))
            {
                self.queue_signed_bundle_for_broadcast(signed)?;
                return self.resume_pending_bundle_broadcasts(mesh).await;
            }
            return Ok(Vec::new());
        }
        if leader != local_peer {
            self.send_message(mesh, leader, &DemoMessage::ActionBundleRequest { bundle })
                .await?;
            self.ui
                .log("Submitted the complete turn bundle to the referee for signature.");
            return Ok(Vec::new());
        }
        let signed_bundle = self.sign_action_bundle(bundle)?;
        self.queue_signed_bundle_for_broadcast(signed_bundle)?;
        self.resume_pending_bundle_broadcasts(mesh).await
    }

    async fn accept_ready(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        message: DemoMessage,
    ) -> Result<(), String> {
        let DemoMessage::Ready {
            game_id,
            turn,
            term,
            seat,
            revision,
            ready,
        } = message
        else {
            return Err("Expected a readiness message.".to_owned());
        };
        let local_peer = self.identity.peer_id();
        let (leader, active_term) = self
            .game
            .as_ref()
            .and_then(Game::active_leader)
            .ok_or_else(|| "Readiness requires an active leader.".to_owned())?;
        let mut follow_up = None;
        let mut forward_roster = None;
        let game = self.game.as_mut().expect("active game checked");
        if game_id != game.id || turn != game.turn_id || term != active_term {
            return Err("Ignoring readiness for a stale game, turn, or term.".to_owned());
        }
        let seat_id = SeatId(seat);
        if !game.seats.values().any(|known| *known == seat_id) {
            return Err("Readiness message names a seat outside the roster.".to_owned());
        }
        if local_peer == leader {
            let sender_seat = game
                .seats
                .get(&from)
                .copied()
                .ok_or_else(|| "Readiness sender is not in the game roster.".to_owned())?;
            if sender_seat != seat_id {
                return Err("Readiness sender does not match the claimed seat.".to_owned());
            }
            if game.turn_window != TurnWindow::Open {
                return Err("The leader rejected readiness after turn closure.".to_owned());
            }
            if game
                .readiness
                .get(&seat_id)
                .is_some_and(|(previous, _)| revision <= *previous)
            {
                return Ok(());
            }
            game.readiness.insert(seat_id, (revision, ready));
            let context = game.turn_context(active_term);
            let coordinator = game
                .coordinator
                .as_mut()
                .ok_or_else(|| "The elected leader has no turn coordinator.".to_owned())?;
            let effects = coordinator
                .handle(TurnInput::Ready(ReadyUpdate {
                    context,
                    seat: seat_id,
                    revision,
                    ready,
                }))
                .map_err(|error| error.to_string())?;
            forward_roster = Some(game.roster.clone());
            follow_up = Some(effects);
        } else if from == leader {
            if game
                .readiness
                .get(&seat_id)
                .is_some_and(|(previous, _)| revision <= *previous)
            {
                return Ok(());
            }
            game.readiness.insert(seat_id, (revision, ready));
            self.ui.log(format!(
                "Player {} is {}.",
                seat + 1,
                if ready { "ready" } else { "not ready" }
            ));
        } else {
            return Err("Ignoring readiness not forwarded by the elected leader.".to_owned());
        }
        if let Some(roster) = forward_roster {
            self.broadcast(
                mesh,
                &roster,
                &DemoMessage::Ready {
                    game_id,
                    turn,
                    term,
                    seat,
                    revision,
                    ready,
                },
            )
            .await?;
        }
        if let Some(effects) = follow_up {
            self.apply_turn_effects(mesh, effects).await?;
        }
        Ok(())
    }

    async fn receive_turn_closing(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        game_id: String,
        turn: u64,
        term: u64,
        reason: String,
    ) -> Result<(), String> {
        let (leader, active_term) = self
            .game
            .as_ref()
            .and_then(Game::active_leader)
            .ok_or_else(|| "Turn closure requires an active leader.".to_owned())?;
        if from != leader || term != active_term {
            return Err("Ignoring turn closure from a non-leader or stale term.".to_owned());
        }
        let game = self.game.as_mut().expect("active game checked");
        if game.id != game_id || game.turn_id != turn {
            return Err("Ignoring turn closure for a stale game or turn.".to_owned());
        }
        game.turn_window = TurnWindow::Closed;
        self.ui.log(format!(
            "Turn closing: {reason}. Preparing your ordered bundle."
        ));
        let effects = self.submit_local_action_bundle(mesh, turn, term).await?;
        self.apply_turn_effects(mesh, effects).await
    }

    fn receive_certificate(
        &mut self,
        from: PeerId,
        body: UnsignedCertificate,
        signature: &[u8],
    ) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let (leader, term) = self
            .game
            .as_ref()
            .and_then(Game::active_leader)
            .ok_or_else(|| "Turn certificate received without an active leader.".to_owned())?;
        let game = self.game.as_mut().expect("active game checked");
        if from != leader
            || body.game_id != game.id
            || body.turn != game.turn_id
            || body.term != term
            || body.previous_turn != game.previous_turn.map(|previous| previous.0)
        {
            return Err("Turn certificate has an invalid sender or context.".to_owned());
        }
        if body
            .accepted
            .iter()
            .any(|action| !game.seats.values().any(|seat| seat.0 == action.seat))
        {
            return Err("Turn certificate contains an action for an unknown seat.".to_owned());
        }
        let roster = Roster::new(game.roster_epoch, game.roster.iter().copied())
            .map_err(|error| error.to_string())?;
        leadership_continuity::validate_turn_body(&body, &roster)?;
        for bundle in &body.bundles {
            validate_signed_action_bundle_for(
                bundle,
                leader,
                &game.id,
                game.roster_epoch,
                game.turn_id,
                term,
                game.roster.len(),
            )?;
        }
        let signed_bytes = unsigned_certificate_bytes(&body).map_err(|error| error.to_string())?;
        if !Identity::verify_bytes(leader, &signed_bytes, signature) {
            return Err("Turn certificate has an invalid referee signature.".to_owned());
        }
        game.turn_id
            .checked_add(1)
            .ok_or_else(|| "The game turn counter is exhausted.".to_owned())?;
        let leadership_proof = game
            .machine
            .active_proof()
            .map_err(|error| error.to_string())?
            .or_else(|| game.leadership_proof.clone())
            .ok_or_else(|| "Turn certificate has no active leadership proof.".to_owned())?;
        game.history.push(GameHistoryEntry::Turn {
            roster: peer_strings(game.roster.iter().copied()),
            roster_epoch: game.roster_epoch,
            leadership_proof,
            body: body.clone(),
            signature: signature.to_vec(),
        });
        self.ui.log(format!(
            "Verified signed turn certificate with {} accepted actions.",
            body.accepted.len()
        ));
        game.advance_turn(body.result, local_peer)?;
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // One dispatch covers all leadership effect variants.
    async fn apply_leadership_effects(
        &mut self,
        mesh: &mut DemoMesh,
        effects: Vec<LeadershipEffect>,
    ) -> Result<(), String> {
        let mut pending = VecDeque::from(effects);
        let mut send_failures = Vec::new();
        while let Some(effect) = pending.pop_front() {
            match effect {
                LeadershipEffect::PersistState(state) => {
                    if let Err(storage_error) = self.identity.save_vote(&state) {
                        let failure = self.leadership_input(LeadershipInput::StorageFailed);
                        return Err(match failure {
                            Ok(_) => format!("Could not persist election state: {storage_error:?}"),
                            Err(error) => format!(
                                "Could not persist election state: {storage_error:?}; reducer: {error}"
                            ),
                        });
                    }
                    let local_vote_term = state.voted_for().map(|_| state.highest_term());
                    let more = self.leadership_input(LeadershipInput::StoragePersisted(state))?;
                    if let Some(term) = local_vote_term
                        && let Some(game) = self.game.as_mut()
                    {
                        game.local_voted_term = Some(term);
                    }
                    pending.extend(more);
                }
                LeadershipEffect::SendTo { peer, payload } => {
                    if let Err(error) = mesh.send(peer, &payload).await {
                        send_failures.push(format!("{peer}: {error}"));
                    }
                }
                LeadershipEffect::StateChanged(state) => {
                    self.ui.log(format!("Leadership state: {state:?}."));
                    if let LeadershipState::Active { referee, .. } = state {
                        let game = self
                            .game
                            .as_mut()
                            .ok_or_else(|| "Leadership activated without a game.".to_owned())?;
                        game.candidate = referee;
                        game.selected_candidate = referee;
                        if let Some(proof) = game
                            .machine
                            .active_proof()
                            .map_err(|error| error.to_string())?
                        {
                            game.leadership_proof = Some(proof);
                        }
                        if !game.leadership_activated {
                            game.leadership_activated = true;
                            game.turn_window = TurnWindow::Open;
                        }
                        if referee == self.identity.peer_id() && game.coordinator.is_none() {
                            game.start_turn_reducer(self.identity.peer_id())?;
                        }
                        if referee == self.identity.peer_id() {
                            self.refresh_pending_admission_proposal(mesh).await?;
                            self.certify_pending_roster_change(mesh).await?;
                            self.service_pending_join_requests(mesh).await?;
                        }
                    }
                }
                LeadershipEffect::CandidateNominated { term, candidate } => {
                    if let Some(game) = self.game.as_mut()
                        && !game.machine.is_nominated_candidate(game.selected_candidate)
                    {
                        game.selected_candidate = candidate;
                    }
                    self.ui.log(format!(
                        "{} nominated themselves in term {term}.",
                        display_peer(candidate, &self.aliases)
                    ));
                }
                LeadershipEffect::ElectionCertified(certificate) => {
                    if certificate.candidate() == self.identity.peer_id() {
                        let active_term =
                            match self.game.as_ref().map(|game| game.machine.state()) {
                                Some(LeadershipState::ElectedAwaitingActivation {
                                    term,
                                    referee,
                                }) if *referee == self.identity.peer_id() => Some(*term),
                                _ => None,
                            };
                        if let Some(term) = active_term {
                            let more =
                                self.leadership_input(LeadershipInput::StateRestored { term })?;
                            pending.extend(more);
                            self.ui.log(format!(
                                "Quorum certified the local peer as leader for term {term}."
                            ));
                        }
                    }
                }
                LeadershipEffect::ElectionSplit { term } => {
                    self.ui.log(format!(
                        "Election in term {term} split; beginning its retry."
                    ));
                    let more = self.restart_split_election(term)?;
                    pending.extend(more);
                }
            }
        }
        if send_failures.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Could not send election messages to every roster peer: {}",
                send_failures.join("; ")
            ))
        }
    }

    async fn apply_turn_effects(
        &mut self,
        mesh: &mut DemoMesh,
        effects: Vec<TurnEffect<String>>,
    ) -> Result<(), String> {
        let mut pending = VecDeque::from(effects);
        while let Some(effect) = pending.pop_front() {
            pending.extend(self.apply_turn_effect(mesh, effect).await?);
        }
        Ok(())
    }

    async fn apply_turn_effect(
        &mut self,
        mesh: &mut DemoMesh,
        effect: TurnEffect<String>,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        match effect {
            TurnEffect::TurnClosing { context, reason } => {
                self.submit_final_log(mesh, context, reason).await
            }
            TurnEffect::RequestAiLogs { .. } => {
                Err("The networking demo does not generate referee AI logs.".to_owned())
            }
            TurnEffect::ResolveTurn { context, logs } => self.resolve_turn(context, &logs),
            TurnEffect::SignCertificate(body) => self.sign_turn_certificate(&body),
            TurnEffect::GossipCertificate(certificate) => {
                self.gossip_certificate(mesh, certificate).await
            }
        }
    }

    fn resolve_turn(
        &mut self,
        context: TurnContext,
        logs: &[AttributedLog],
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let accepted_actions: Vec<_> = logs
            .iter()
            .flat_map(|log| {
                log.entries.iter().map(move |entry| ResolvedAction {
                    seat: log.seat,
                    origin: log.origin,
                    action: entry.action.clone(),
                })
            })
            .collect();
        let accepted_count = accepted_actions.len();
        let resolution = TurnResolution {
            context,
            accepted_actions,
            result: format!("{accepted_count} actions accepted"),
        };
        let coordinator = self
            .game
            .as_mut()
            .and_then(|game| game.coordinator.as_mut())
            .ok_or_else(|| "The leader has no turn coordinator.".to_owned())?;
        coordinator
            .handle(TurnInput::Resolved(resolution))
            .map_err(|error| error.to_string())
    }

    fn sign_turn_certificate(
        &mut self,
        body: &CertificateBody<String>,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| "Certificate signing requires an active game.".to_owned())?;
        let unsigned = unsigned_from_body(game, body);
        let (leader, term) = game
            .active_leader()
            .ok_or_else(|| "Certificate signing requires an active leader.".to_owned())?;
        if leader != self.identity.peer_id() {
            return Err("Only the elected referee may sign a turn certificate.".to_owned());
        }
        if unsigned.game_id != game.id
            || unsigned.turn != game.turn_id
            || unsigned.term != term
            || unsigned.previous_turn != game.previous_turn.map(|previous| previous.0)
        {
            return Err("Turn certificate signing received an invalid game context.".to_owned());
        }
        let roster = Roster::new(game.roster_epoch, game.roster.iter().copied())
            .map_err(|error| error.to_string())?;
        leadership_continuity::validate_turn_body(&unsigned, &roster)?;
        for bundle in &unsigned.bundles {
            validate_signed_action_bundle_for(
                bundle,
                leader,
                &game.id,
                game.roster_epoch,
                unsigned.turn,
                term,
                game.roster.len(),
            )?;
        }
        let signed_bytes =
            unsigned_certificate_bytes(&unsigned).map_err(|error| error.to_string())?;
        let signature = self.identity.sign_bytes(&signed_bytes);
        let coordinator = self
            .game
            .as_mut()
            .and_then(|game| game.coordinator.as_mut())
            .ok_or_else(|| "The leader has no turn coordinator.".to_owned())?;
        coordinator
            .handle(TurnInput::CertificateSigned(signature))
            .map_err(|error| error.to_string())
    }

    async fn gossip_certificate(
        &mut self,
        mesh: &mut DemoMesh,
        certificate: SignedCertificate<String>,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| "Certificate gossip requires an active game.".to_owned())?;
        let unsigned = unsigned_from_body(game, &certificate.body);
        let roster = game.roster.clone();
        let membership_proof = game
            .pending_roster_change
            .as_ref()
            .and_then(|pending| pending.certificate.clone());
        let signature = certificate.signature;
        if let Some(proof) = membership_proof {
            let new_roster =
                parse_sorted_roster(&proof.proposal.new_roster, proof.proposal.new_epoch)?;
            self.broadcast(
                mesh,
                &new_roster,
                &DemoMessage::RosterActivated {
                    certificate: proof.clone(),
                    turn: unsigned.clone(),
                    turn_signature: signature.clone(),
                },
            )
            .await?;
            self.ui.log(format!(
                "Gossiped the signed certificate for turn {} and roster activation.",
                unsigned.turn + 1
            ));
            self.receive_roster_activation(self.identity.peer_id(), &proof, &unsigned, &signature)?;
        } else {
            self.broadcast(
                mesh,
                &roster,
                &DemoMessage::TurnCertificate {
                    body: unsigned.clone(),
                    signature: signature.clone(),
                },
            )
            .await?;
            self.ui.log(format!(
                "Gossiped a signed certificate for turn {}.",
                unsigned.turn + 1
            ));
            self.receive_certificate(self.identity.peer_id(), unsigned, &signature)?;
        }
        Ok(Vec::new())
    }

    async fn submit_final_log(
        &mut self,
        mesh: &mut DemoMesh,
        context: TurnContext,
        reason: turnstate::TurnClosingReason,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let (roster, turn, term, game_id) = {
            let game = self
                .game
                .as_mut()
                .ok_or_else(|| "Turn closed without an active game.".to_owned())?;
            game.turn_window = TurnWindow::Closed;
            let (leader, term) = game
                .active_leader()
                .ok_or_else(|| "Turn closed after leadership became inactive.".to_owned())?;
            if leader != self.identity.peer_id() {
                return Err("Only the leader may close a turn.".to_owned());
            }
            (
                game.roster.clone(),
                context.turn_id.0,
                term,
                game.id.clone(),
            )
        };
        self.ui.log(format!("Turn closing: {reason:?}."));
        self.broadcast(
            mesh,
            &roster,
            &DemoMessage::TurnClosing {
                game_id,
                turn,
                term,
                reason: format!("{reason:?}"),
            },
        )
        .await?;
        self.submit_local_action_bundle(mesh, turn, term).await
    }

    async fn broadcast(
        &mut self,
        mesh: &mut DemoMesh,
        roster: &[PeerId],
        message: &DemoMessage,
    ) -> Result<(), String> {
        let bytes = encode_message(message).map_err(|error| error.to_string())?;
        let local_peer = self.identity.peer_id();
        let mut failed = Vec::new();
        for peer in roster.iter().copied().filter(|peer| *peer != local_peer) {
            if let Err(error) = mesh.send(peer, &bytes).await {
                failed.push(format!("{peer}: {error}"));
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Could not broadcast to every roster peer: {}",
                failed.join("; ")
            ))
        }
    }

    async fn send_message(
        &mut self,
        mesh: &mut DemoMesh,
        peer: PeerId,
        message: &DemoMessage,
    ) -> Result<(), String> {
        let bytes = encode_message(message).map_err(|error| error.to_string())?;
        mesh.send(peer, &bytes)
            .await
            .map_err(|error| format!("Could not send message to {peer}: {error}"))
    }

    fn leadership_input(
        &mut self,
        input: LeadershipInput,
    ) -> Result<Vec<LeadershipEffect>, String> {
        let (effects, state) = {
            let game = self
                .game
                .as_mut()
                .ok_or_else(|| "Start a game before using leadership.".to_owned())?;
            let effects = game
                .machine
                .handle(input, &self.identity, &self.identity)
                .map_err(|error| error.to_string())?;
            (effects, game.machine.state().clone())
        };
        self.sync_election_grace(&state);
        Ok(effects)
    }

    fn sync_election_grace(&mut self, state: &LeadershipState) {
        let voting_term = match state {
            LeadershipState::Voting { term, .. } => Some(*term),
            _ => None,
        };
        if self
            .pending_restart_term
            .is_some_and(|pending_term| Some(pending_term) != voting_term)
        {
            self.pending_restart_term = None;
        }
        if self.pending_restart_term == voting_term {
            self.replacement_election_timer.cancel();
        } else {
            self.replacement_election_timer
                .sync(state, WebClock.now_ms());
        }
        match state {
            LeadershipState::Active { .. } => {
                if !matches!(self.election_grace, ElectionGrace::NotStarted) {
                    self.election_grace.cancel();
                    self.ui.log("Leadership active; reconnect grace cleared.");
                }
            }
            LeadershipState::AwaitingInitialElection
            | LeadershipState::Voting {
                previous_referee: None,
                ..
            }
            | LeadershipState::ElectedAwaitingActivation { .. } => {
                self.election_grace.cancel();
            }
            LeadershipState::Paused { .. }
            | LeadershipState::Voting {
                previous_referee: Some(_),
                ..
            } => {}
        }
    }

    fn handle_election_grace_tick(&mut self) -> bool {
        let waiting = matches!(self.election_grace, ElectionGrace::Waiting { .. });
        if self.election_grace.tick(WebClock.now_ms()) {
            self.ui.log(
                "Leader reconnect grace expired; a manual replacement election may be started.",
            );
        }
        waiting
    }

    fn render(&self, mesh: Option<&DemoMesh>) {
        self.render_network(mesh);
        match self.game_action_turns() {
            Ok(turns) => {
                if let Err(error) = self.ui.render_game_action_log(&turns) {
                    self.report_error(format!("Could not render game action log: {error:?}"));
                }
            }
            Err(error) => self.report_error(format!("Could not build game action log: {error}")),
        }
        if let Some(game) = self.game.as_ref() {
            self.render_active_game(game);
        } else if let Some(pending) = self.pending_admission.as_ref() {
            self.render_pending_admission(pending);
        } else {
            self.render_no_game(
                mesh.is_some()
                    && self.game_discovery_ready
                    && self.pending_game_discovery.is_empty()
                    && self.requested_game_from.is_empty(),
            );
        }
    }

    fn game_action_turns(&self) -> Result<Vec<GameActionTurn>, String> {
        let mut turns = if let Some(game) = self.game.as_ref() {
            game_action_turns_from_history(&game.history, &self.aliases)?
        } else if let Some(pending) = self.pending_admission.as_ref() {
            game_action_turns_from_history(&pending.snapshot.history, &self.aliases)?
        } else {
            Vec::new()
        };

        if let Some(game) = self.game.as_ref() {
            turns.push(GameActionTurn {
                heading: format!("Turn {} · current", game.turn_id.saturating_add(1)),
                actions: game.action_descriptions(self.identity.peer_id(), &self.aliases),
            });
        } else if let Some(pending) = self.pending_admission.as_ref() {
            turns.push(GameActionTurn {
                heading: format!(
                    "Turn {} · admission pending",
                    pending.snapshot.turn.saturating_add(1)
                ),
                actions: Vec::new(),
            });
        }

        Ok(turns)
    }

    fn render_network(&self, mesh: Option<&DemoMesh>) {
        let mut peers = BTreeMap::new();
        let mut edges = Vec::new();
        let mut routes = BTreeMap::new();
        let mut topology: Vec<PeerTopology> = Vec::new();
        if let Some(mesh) = mesh {
            peers.extend(mesh.peers());
            edges = mesh.topology_edges();
            topology = mesh.topology();
            routes.extend(
                peers
                    .iter()
                    .filter(|(_, status)| **status == PeerStatus::Relayed)
                    .filter_map(|(peer, _)| mesh.route_to(*peer).map(|path| (*peer, path))),
            );
        }
        if let Err(error) = self.ui.render_network(
            self.identity.peer_id(),
            &peers,
            &self.aliases,
            &edges,
            &routes,
            &topology,
        ) {
            self.report_error(format!("Could not render mesh topology: {error:?}"));
        }
    }

    fn render_pending_admission(&self, pending: &PendingAdmission) {
        let snapshot = &pending.snapshot;
        let admission = pending.certificate.as_ref().map_or_else(
            || {
                if let Some(proposal) = pending.proposal.as_ref() {
                    format!(
                        "Admission proposal received for epoch {}; waiting for old-roster quorum.",
                        proposal.new_epoch
                    )
                } else {
                    "Connected to the game; waiting for its roster proposal.".to_owned()
                }
            },
            |_| {
                "Old-roster quorum approved admission; waiting for the current turn boundary."
                    .to_owned()
            },
        );
        let leadership = format!(
            "Pending admission · leader {} · term {}",
            display_peer_text(&snapshot.leader, &self.aliases),
            snapshot.term
        );
        let candidate = format!(
            "Candidate: {}",
            display_peer_text(&snapshot.candidate, &self.aliases)
        );
        let roster = format!(
            "{} players · roster epoch {}",
            snapshot.roster.len(),
            snapshot.roster_epoch
        );
        let turn = format!(
            "Turn {} · {} · awaiting full participant admission",
            snapshot.turn.saturating_add(1),
            snapshot.turn_phase
        );
        if let Err(error) = self.ui.render_game(&GameView {
            leadership: &leadership,
            candidate: &candidate,
            aliases: &self.aliases,
            candidates: &[],
            selected_candidate: None,
            can_select_candidate: false,
            can_nominate_self: false,
            election_grace: "",
            roster: &roster,
            turn: &turn,
            admission: &admission,
            controls: GameControls::Disabled,
            can_approve_admission: false,
            ready_label: "Ready for next turn",
            actions: &[],
        }) {
            self.report_error(format!("Could not render pending admission: {error:?}"));
        }
    }

    fn render_no_game(&self, can_start: bool) {
        let controls = if can_start {
            GameControls::StartGame
        } else {
            GameControls::Disabled
        };
        if let Err(error) = self.ui.render_game(&GameView {
            leadership: "No game started",
            candidate: "Candidate: —",
            aliases: &self.aliases,
            candidates: &[],
            selected_candidate: None,
            can_select_candidate: false,
            can_nominate_self: false,
            election_grace: "",
            roster: if self.game_discovery_ready
                && self.pending_game_discovery.is_empty()
                && self.requested_game_from.is_empty()
            {
                "The game roster is fixed when a game starts."
            } else {
                "Checking connected peers for an existing game before allowing a new one."
            },
            turn: "Waiting for an elected leader",
            admission: "No pending roster changes.",
            controls,
            can_approve_admission: false,
            ready_label: "Ready for next turn",
            actions: &[],
        }) {
            self.report_error(format!("Could not render game state: {error:?}"));
        }
    }

    fn election_grace_description(&self, game: &Game, now_ms: u64) -> String {
        let is_paused = matches!(game.machine.state(), LeadershipState::Paused { .. });
        if matches!(
            game.machine.state(),
            LeadershipState::Voting { term, .. }
                if self.pending_restart_term == Some(*term)
        ) {
            return "This election ended without quorum. A roster member can nominate themselves to start its retry."
                .to_owned();
        }
        let replacement_term = match game.machine.state() {
            LeadershipState::Voting {
                term,
                previous_referee: Some(_),
            } => Some(*term),
            _ => None,
        };
        if let Some(term) = replacement_term {
            let grace = if game.local_voted_term == Some(term) {
                "Your ballot is locked in.".to_owned()
            } else {
                match self.election_grace.remaining_seconds(now_ms) {
                    Some(remaining) if remaining > 0 => {
                        format!("You can nominate or vote after reconnect grace ({remaining}s).")
                    }
                    Some(_) => {
                        "Reconnect grace ended; you can nominate yourself or vote.".to_owned()
                    }
                    None => "Waiting for the mesh to mark the leader unreachable.".to_owned(),
                }
            };
            let timeout = self
                .replacement_election_timer
                .remaining_seconds(term, now_ms)
                .map_or_else(
                    || "This election restarts automatically if unresolved.".to_owned(),
                    |remaining| format!("A split or {remaining}s timeout starts a new election."),
                );
            return format!("{grace} {timeout}");
        }
        if !is_paused {
            return String::new();
        }
        match self.election_grace.remaining_seconds(now_ms) {
            Some(remaining) if remaining > 0 && is_paused => format!(
                "The leader has {remaining}s to reconnect before a replacement election is available."
            ),
            Some(_) => "Reconnect grace ended. Nominate yourself to start a replacement election."
                .to_owned(),
            None => "Waiting for the mesh to mark the leader unreachable.".to_owned(),
        }
    }

    #[allow(clippy::too_many_lines)] // Build the complete active-game view in one place.
    fn render_active_game(&self, game: &Game) {
        let local_peer = self.identity.peer_id();
        let now_ms = WebClock.now_ms();
        let voting_term = match game.machine.state() {
            LeadershipState::Voting { term, .. } => Some(*term),
            _ => None,
        };
        let retry_pending = voting_term.is_some_and(|term| self.pending_restart_term == Some(term));
        let nominations = if retry_pending {
            Vec::new()
        } else {
            game.machine.nominated_candidates()
        };
        let replacement_retry_pending = retry_pending
            && matches!(
                game.machine.state(),
                LeadershipState::Voting {
                    previous_referee: Some(_),
                    ..
                }
            );
        let can_nominate_self = can_nominate_self(
            game.machine.state(),
            game.local_voted_term,
            self.election_grace,
            now_ms,
        ) || (retry_pending
            && (!replacement_retry_pending || self.election_grace.is_complete(now_ms)));
        let can_select_candidate = !retry_pending
            && can_select_candidate(
                game.machine.state(),
                game.local_voted_term,
                self.election_grace,
                now_ms,
            )
            && !nominations.is_empty();
        let can_vote = !retry_pending
            && !nominations.is_empty()
            && can_cast_vote(
                game.machine.state(),
                game.local_voted_term,
                self.election_grace,
                now_ms,
            );
        let is_active = game.active_leader().is_some();
        let selected_candidate = if nominations.contains(&game.selected_candidate) {
            Some(game.selected_candidate)
        } else {
            nominations.first().copied()
        };
        let candidate = match game.machine.state() {
            LeadershipState::Active { referee, .. } => {
                format!("Current leader: {}", display_peer(*referee, &self.aliases))
            }
            LeadershipState::Paused { referee, .. } => {
                format!(
                    "Unreachable leader: {}",
                    display_peer(*referee, &self.aliases)
                )
            }
            LeadershipState::ElectedAwaitingActivation { referee, .. } => {
                format!(
                    "Elected leader: {} · restoring state",
                    display_peer(*referee, &self.aliases)
                )
            }
            LeadershipState::Voting { .. } => selected_candidate.map_or_else(
                || "No one has nominated themselves yet.".to_owned(),
                |candidate| {
                    format!(
                        "Selected nominee: {}",
                        display_peer(candidate, &self.aliases)
                    )
                },
            ),
            LeadershipState::AwaitingInitialElection => {
                "No one has nominated themselves yet.".to_owned()
            }
        };
        let election_grace = self.election_grace_description(game, now_ms);
        let roster = format!(
            "{} players · roster epoch {}",
            game.roster.len(),
            game.roster_epoch
        );
        let (admission, can_approve_admission) = game.pending_roster_change.as_ref().map_or_else(
            || ("No pending roster changes.".to_owned(), false),
            |pending| {
                let quorum = game.roster.len() / 2 + 1;
                let state = if pending.certificate.is_some() {
                    format!(
                        "Quorum approved admission of {}; applies after this turn.",
                        short_peer_text(&pending.proposal.added_peer)
                    )
                } else {
                    format!(
                        "Admit {} at epoch {} · approvals {}/{}{}.",
                        short_peer_text(&pending.proposal.added_peer),
                        pending.proposal.new_epoch,
                        pending.approvals.len(),
                        quorum,
                        if pending.approvals.contains_key(&local_peer) {
                            " · your approval is signed"
                        } else {
                            ""
                        }
                    )
                };
                (state, pending.certificate.is_none())
            },
        );
        let turn = game.turn_description();
        let ready_label = if game.local_ready {
            "Undo ready"
        } else {
            "Ready for next turn"
        };
        let controls = if can_vote {
            GameControls::Vote
        } else if is_active && game.turn_window == TurnWindow::Open {
            GameControls::ActiveTurn
        } else {
            GameControls::Disabled
        };
        let leadership = game.leadership_description(&self.aliases);
        let actions = game.action_descriptions(local_peer, &self.aliases);
        if let Err(error) = self.ui.render_game(&GameView {
            leadership: &leadership,
            candidate: &candidate,
            aliases: &self.aliases,
            candidates: &nominations,
            selected_candidate,
            can_select_candidate,
            can_nominate_self,
            election_grace: &election_grace,
            roster: &roster,
            turn: &turn,
            admission: &admission,
            controls,
            can_approve_admission,
            ready_label,
            actions: &actions,
        }) {
            self.report_error(format!("Could not render game state: {error:?}"));
        }
        if game
            .active_leader()
            .is_some_and(|(leader, _)| leader == local_peer)
            && game.coordinator.is_none()
        {
            self.ui
                .log("Leader turn coordinator is not initialized yet.");
        }
    }

    fn report_error(&self, error: impl Into<String>) {
        let error = error.into();
        self.ui.set_error(&error);
        self.ui.log(format!("ERROR: {error}"));
    }
}

fn prepare_admission_proposal(
    game: &mut Game,
    local_peer: PeerId,
    added_peer: PeerId,
) -> Result<Option<PreparedAdmission>, String> {
    let (leader, _) = game
        .active_leader()
        .ok_or_else(|| "An admission proposal requires an active leader.".to_owned())?;
    if leader != local_peer {
        return Err("Only the active leader may propose roster admission.".to_owned());
    }
    if game.roster.contains(&added_peer) {
        return Ok(None);
    }
    let (proposal, new_roster, certificate) =
        if let Some(pending) = game.pending_roster_change.as_ref() {
            if parse_peer(&pending.proposal.added_peer)? != added_peer
                || pending.proposal.proposer != local_peer.to_string()
            {
                return Ok(None);
            }
            (
                pending.proposal.clone(),
                parse_sorted_roster(&pending.proposal.new_roster, pending.proposal.new_epoch)?,
                pending.certificate.clone(),
            )
        } else {
            let mut new_roster = game.roster.clone();
            new_roster.push(added_peer);
            new_roster.sort();
            let new_epoch = game
                .roster_epoch
                .checked_add(1)
                .ok_or_else(|| "The game roster epoch is exhausted.".to_owned())?;
            proposal_shape(
                &game.id,
                game.roster_epoch,
                new_epoch,
                local_peer,
                added_peer,
                &new_roster,
                &game.roster,
            )?;
            let proposal = RosterChangeProposal {
                game_id: game.id.clone(),
                old_epoch: game.roster_epoch,
                new_epoch,
                proposer: local_peer.to_string(),
                added_peer: added_peer.to_string(),
                new_roster: peer_strings(new_roster.iter().copied()),
            };
            game.pending_roster_change = Some(PendingRosterChange {
                proposal: proposal.clone(),
                approvals: BTreeMap::new(),
                certificate: None,
            });
            (proposal, new_roster, None)
        };
    let snapshot = Runtime::game_state_snapshot(game, local_peer)?;
    Ok(Some(PreparedAdmission {
        snapshot,
        proposal,
        new_roster,
        certificate,
    }))
}

fn validate_checkpoint_history(
    checkpoint: &GameCheckpoint,
    identity: &Identity,
    initial_roster: &[PeerId],
) -> Result<(), String> {
    let roster = parse_sorted_roster(&checkpoint.roster, checkpoint.roster_epoch)?;
    validate_game_history(
        &checkpoint.game_id,
        checkpoint.initial_roster_epoch,
        initial_roster,
        &checkpoint.history,
        checkpoint.roster_epoch,
        &roster,
        checkpoint.turn,
        checkpoint.previous_turn,
        checkpoint.term,
        Some(parse_peer(&checkpoint.leader)?),
        checkpoint.last_result.as_deref(),
        identity,
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)] // Validate the full history boundary.
fn validate_game_history(
    game_id: &str,
    initial_roster_epoch: u64,
    initial_roster: &[PeerId],
    history: &[GameHistoryEntry],
    current_roster_epoch: u64,
    current_roster: &[PeerId],
    current_turn: u64,
    previous_turn: Option<u64>,
    current_term: u64,
    current_leader: Option<PeerId>,
    current_last_result: Option<&str>,
    identity: &Identity,
) -> Result<(), String> {
    let mut roster = initial_roster.to_vec();
    let mut roster_epoch = initial_roster_epoch;
    let mut completed_turn: Option<u64> = None;
    let mut completed_result: Option<String> = None;
    let mut last_turn: Option<(UnsignedCertificate, Vec<u8>)> = None;
    let mut last_leadership: Option<(u64, PeerId)> = None;
    let mut transition_applied_after_last_turn = false;

    for (entry_index, entry) in history.iter().enumerate() {
        match entry {
            GameHistoryEntry::Turn {
                roster: entry_roster,
                roster_epoch: entry_epoch,
                leadership_proof,
                body,
                signature,
            } => {
                let entry_members = parse_sorted_roster(entry_roster, *entry_epoch)?;
                if *entry_epoch != roster_epoch || entry_members != roster {
                    return Err(
                        "Turn history changes roster without a certified transition.".to_owned(),
                    );
                }
                let expected_turn = match completed_turn {
                    Some(previous) => previous
                        .checked_add(1)
                        .ok_or_else(|| "Turn history exceeds the turn counter.".to_owned())?,
                    None => 0,
                };
                if body.game_id != game_id
                    || body.previous_turn != completed_turn
                    || body.turn != expected_turn
                {
                    return Err("Turn history is not contiguous.".to_owned());
                }
                let leadership_roster = Roster::new(roster_epoch, roster.iter().copied())
                    .map_err(|error| error.to_string())?;
                let (leader, term) = leadership_continuity::verify(
                    game_id,
                    &leadership_roster,
                    leadership_proof,
                    &history[..entry_index],
                    identity,
                )?;
                if term != body.term {
                    return Err("Turn history term differs from its leadership proof.".to_owned());
                }
                if last_leadership.is_some_and(|(previous_term, previous_leader)| {
                    term < previous_term || (term == previous_term && leader != previous_leader)
                }) {
                    return Err("Turn history leadership is stale or conflicting.".to_owned());
                }
                leadership_continuity::validate_turn_body(body, &leadership_roster)?;
                verify_turn_bundle_signatures(body, leader)?;
                let signed_bytes =
                    unsigned_certificate_bytes(body).map_err(|error| error.to_string())?;
                if !Identity::verify_bytes(leader, &signed_bytes, signature) {
                    return Err("Turn history has an invalid referee signature.".to_owned());
                }
                completed_turn = Some(body.turn);
                completed_result = Some(body.result.clone());
                last_turn = Some((body.clone(), signature.clone()));
                last_leadership = Some((term, leader));
                transition_applied_after_last_turn = false;
            }
            GameHistoryEntry::RosterActivated {
                certificate,
                turn,
                turn_signature,
            } => {
                let Some((completed, signature)) = last_turn.as_ref() else {
                    return Err("Roster history has no completed turn boundary.".to_owned());
                };
                if transition_applied_after_last_turn
                    || completed != turn
                    || signature != turn_signature
                {
                    return Err(
                        "Roster history does not match its signed turn boundary.".to_owned()
                    );
                }
                let old_roster = Roster::new(roster_epoch, roster.iter().copied())
                    .map_err(|error| error.to_string())?;
                let roster_certificate =
                    parse_roster_change_proof(certificate, game_id, &old_roster)?;
                roster_certificate
                    .verify(identity)
                    .map_err(|error| error.to_string())?;
                roster = roster_certificate.new_roster().members().collect();
                roster_epoch = roster_certificate.new_roster().epoch();
                transition_applied_after_last_turn = true;
                last_turn = None;
            }
        }
    }

    let expected_turn = match completed_turn {
        Some(previous) => previous
            .checked_add(1)
            .ok_or_else(|| "Game state exceeds the turn counter.".to_owned())?,
        None => 0,
    };
    if roster_epoch != current_roster_epoch
        || roster != current_roster
        || previous_turn != completed_turn
        || current_turn != expected_turn
        || current_last_result != completed_result.as_deref()
    {
        return Err("Game state does not continue its signed history.".to_owned());
    }
    if last_leadership.is_some_and(|(last_term, last_leader)| {
        current_term < last_term
            || (current_term == last_term
                && current_leader.is_some_and(|leader| leader != last_leader))
    }) {
        return Err("Game checkpoint leadership conflicts with its signed history.".to_owned());
    }
    Ok(())
}

fn restore_pending_roster_change(
    snapshot: Option<PendingRosterChangeCheckpoint>,
    game: &Game,
    identity: &Identity,
) -> Result<Option<PendingRosterChange>, String> {
    let Some(snapshot) = snapshot else {
        return Ok(None);
    };
    let active_leader = game
        .active_leader()
        .map(|(leader, _)| leader)
        .ok_or_else(|| "Pending roster change has no active leader.".to_owned())?;
    if snapshot.proposal.game_id != game.id
        || snapshot.proposal.old_epoch != game.roster_epoch
        || snapshot.proposal.proposer != active_leader.to_string()
    {
        return Err("Pending roster change does not match the checkpoint game.".to_owned());
    }
    let old_roster = Roster::new(game.roster_epoch, game.roster.iter().copied())
        .map_err(|error| error.to_string())?;
    let new_members =
        parse_sorted_roster(&snapshot.proposal.new_roster, snapshot.proposal.new_epoch)?;
    let added_peer = parse_peer(&snapshot.proposal.added_peer)?;
    let proposer = parse_peer(&snapshot.proposal.proposer)?;
    proposal_shape(
        &game.id,
        game.roster_epoch,
        snapshot.proposal.new_epoch,
        proposer,
        added_peer,
        &new_members,
        &game.roster,
    )?;
    let new_roster =
        Roster::new(snapshot.proposal.new_epoch, new_members).map_err(|error| error.to_string())?;
    let game_id =
        LeadershipGameId::new(game.id.as_bytes().to_vec()).map_err(|error| error.to_string())?;
    let mut approvals = BTreeMap::new();
    for approval in snapshot.approvals {
        if approval.proposal != snapshot.proposal {
            return Err("Pending roster approval belongs to another proposal.".to_owned());
        }
        let voter = parse_peer(&approval.voter)?;
        let statement = RosterChangeCertificate::signing_bytes(
            &game_id,
            proposer,
            added_peer,
            &old_roster,
            &new_roster,
            voter,
        )
        .map_err(|error| error.to_string())?;
        if !Identity::verify_bytes(voter, &statement, &approval.signature) {
            return Err("Pending roster change has an invalid approval signature.".to_owned());
        }
        if approvals.insert(voter, approval.signature).is_some() {
            return Err("Pending roster change contains duplicate approvals.".to_owned());
        }
    }
    if let Some(certificate) = snapshot.certificate.as_ref() {
        let parsed = parse_roster_change_proof(certificate, &game.id, &old_roster)?;
        parsed.verify(identity).map_err(|error| error.to_string())?;
        if certificate.proposal != snapshot.proposal {
            return Err("Pending roster certificate conflicts with its proposal.".to_owned());
        }
    }
    Ok(Some(PendingRosterChange {
        proposal: snapshot.proposal,
        approvals,
        certificate: snapshot.certificate,
    }))
}

fn parse_peer(text: &str) -> Result<PeerId, String> {
    identity::parse_peer_id(text).map_err(|error| js_error(&error))
}

fn parse_sorted_roster(text: &[String], epoch: u64) -> Result<Vec<PeerId>, String> {
    Ok(leadership_continuity::parse_roster(text, epoch)?
        .members()
        .collect())
}

fn validate_action_bundle_context(game: &Game, bundle: &ActionBundle) -> Result<SeatId, String> {
    let (_, term) = game
        .active_leader()
        .ok_or_else(|| "Action bundle requires active leadership.".to_owned())?;
    validate_action_bundle_context_for(
        bundle,
        &game.id,
        game.roster_epoch,
        game.turn_id,
        term,
        game.roster.len(),
    )
}

fn validate_action_bundle_context_for(
    bundle: &ActionBundle,
    game_id: &str,
    roster_epoch: u64,
    turn: u64,
    term: u64,
    roster_len: usize,
) -> Result<SeatId, String> {
    if bundle.game_id != game_id
        || bundle.roster_epoch != roster_epoch
        || bundle.turn != turn
        || bundle.term != term
    {
        return Err("Action bundle belongs to a stale game, roster, turn, or term.".to_owned());
    }
    if usize::try_from(bundle.seat).map_or(true, |seat| seat >= roster_len) {
        return Err("Action bundle names a seat outside the roster.".to_owned());
    }
    Ok(SeatId(bundle.seat))
}

fn validate_signed_action_bundle_for(
    signed_bundle: &SignedActionBundle,
    leader: PeerId,
    game_id: &str,
    roster_epoch: u64,
    turn: u64,
    term: u64,
    roster_len: usize,
) -> Result<SeatId, String> {
    let seat = validate_action_bundle_context_for(
        &signed_bundle.bundle,
        game_id,
        roster_epoch,
        turn,
        term,
        roster_len,
    )?;
    let statement =
        action_bundle_bytes(&signed_bundle.bundle).map_err(|error| error.to_string())?;
    if !Identity::verify_bytes(leader, &statement, &signed_bundle.signature) {
        return Err("Action bundle has an invalid referee signature.".to_owned());
    }
    Ok(seat)
}

fn validate_signed_action_bundle(
    game: &Game,
    signed_bundle: &SignedActionBundle,
) -> Result<SeatId, String> {
    let (leader, term) = game
        .active_leader()
        .ok_or_else(|| "Signed action bundle requires active leadership.".to_owned())?;
    validate_signed_action_bundle_for(
        signed_bundle,
        leader,
        &game.id,
        game.roster_epoch,
        game.turn_id,
        term,
        game.roster.len(),
    )
}

fn committed_bundle_peer(
    game: &Game,
    signed_bundle: &SignedActionBundle,
) -> Result<Option<PeerId>, String> {
    for entry in game.history.iter().rev() {
        let GameHistoryEntry::Turn {
            roster,
            roster_epoch,
            body,
            ..
        } = entry
        else {
            continue;
        };
        if !body.bundles.contains(signed_bundle) {
            continue;
        }
        let members = parse_sorted_roster(roster, *roster_epoch)?;
        let seat = usize::try_from(signed_bundle.bundle.seat)
            .map_err(|_| "Committed action bundle has an invalid seat.".to_owned())?;
        let peer = members
            .get(seat)
            .copied()
            .ok_or_else(|| "Committed action bundle names a seat outside its roster.".to_owned())?;
        return Ok(Some(peer));
    }
    Ok(None)
}

fn game_action_turns_from_history(
    history: &[GameHistoryEntry],
    aliases: &BTreeMap<PeerId, String>,
) -> Result<Vec<GameActionTurn>, String> {
    let mut turns = Vec::new();
    for entry in history {
        let GameHistoryEntry::Turn {
            roster,
            roster_epoch,
            body,
            ..
        } = entry
        else {
            continue;
        };
        let roster = parse_sorted_roster(roster, *roster_epoch)?;
        let actions = body
            .accepted
            .iter()
            .map(|accepted| {
                let seat = usize::try_from(accepted.seat)
                    .map_err(|error| format!("Invalid action seat: {error}"))?;
                let peer = roster.get(seat).ok_or_else(|| {
                    format!("Turn {} action refers to an unknown seat.", body.turn)
                })?;
                Ok(format!(
                    "{}: {}",
                    display_peer(*peer, aliases),
                    accepted.action.describe()
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        turns.push(GameActionTurn {
            heading: format!("Turn {} · completed", body.turn.saturating_add(1)),
            actions,
        });
    }
    Ok(turns)
}

fn peer_strings(peers: impl IntoIterator<Item = PeerId>) -> Vec<String> {
    peers.into_iter().map(|peer| peer.to_string()).collect()
}

fn peer_vec(roster: &Roster) -> Vec<PeerId> {
    roster.members().collect()
}

fn same_roster_change_subject(left: &RosterChangeProposal, right: &RosterChangeProposal) -> bool {
    left.game_id == right.game_id
        && left.old_epoch == right.old_epoch
        && left.new_epoch == right.new_epoch
        && left.added_peer == right.added_peer
        && left.new_roster == right.new_roster
}

fn proposal_shape(
    game_id: &str,
    old_epoch: u64,
    new_epoch: u64,
    proposer: PeerId,
    added_peer: PeerId,
    new_members: &[PeerId],
    old_members: &[PeerId],
) -> Result<(Roster, Roster), String> {
    if old_epoch.checked_add(1) != Some(new_epoch) {
        return Err("Roster proposal must advance exactly one epoch.".to_owned());
    }
    let old_roster =
        Roster::new(old_epoch, old_members.iter().copied()).map_err(|error| error.to_string())?;
    let new_roster =
        Roster::new(new_epoch, new_members.iter().copied()).map_err(|error| error.to_string())?;
    let game_id =
        LeadershipGameId::new(game_id.as_bytes().to_vec()).map_err(|error| error.to_string())?;
    RosterChangeCertificate::signing_bytes(
        &game_id,
        proposer,
        added_peer,
        &old_roster,
        &new_roster,
        proposer,
    )
    .map_err(|error| error.to_string())?;
    Ok((old_roster, new_roster))
}

fn roster_change_certificate(
    proposal: &RosterChangeProposal,
    old_roster: &Roster,
    approvals: &BTreeMap<PeerId, Vec<u8>>,
) -> Result<RosterChangeCertificate, String> {
    let new_members = parse_sorted_roster(&proposal.new_roster, proposal.new_epoch)?;
    let (_, new_roster) = proposal_shape(
        &proposal.game_id,
        proposal.old_epoch,
        proposal.new_epoch,
        parse_peer(&proposal.proposer)?,
        parse_peer(&proposal.added_peer)?,
        &new_members,
        &peer_vec(old_roster),
    )?;
    let approvals = approvals
        .iter()
        .map(|(voter, signature)| RosterChangeApproval::new(*voter, signature.clone()))
        .collect();
    RosterChangeCertificate::new(
        LeadershipGameId::new(proposal.game_id.as_bytes().to_vec())
            .map_err(|error| error.to_string())?,
        parse_peer(&proposal.proposer)?,
        parse_peer(&proposal.added_peer)?,
        old_roster.clone(),
        new_roster,
        approvals,
    )
    .map_err(|error| error.to_string())
}

fn parse_roster_change_proof(
    proof: &RosterChangeProof,
    expected_game_id: &str,
    old_roster: &Roster,
) -> Result<RosterChangeCertificate, String> {
    leadership_continuity::parse_roster_change_proof(proof, expected_game_id, old_roster)
}

fn roster_change_proof(certificate: &RosterChangeCertificate) -> RosterChangeProof {
    let proposal = RosterChangeProposal {
        game_id: String::from_utf8_lossy(certificate.game_id().as_bytes()).into_owned(),
        old_epoch: certificate.old_roster().epoch(),
        new_epoch: certificate.new_roster().epoch(),
        proposer: certificate.proposer().to_string(),
        added_peer: certificate.added_peer().to_string(),
        new_roster: peer_strings(certificate.new_roster().members()),
    };
    RosterChangeProof {
        proposal: proposal.clone(),
        approvals: certificate
            .approvals()
            .iter()
            .map(|approval| SignedRosterChangeApproval {
                proposal: proposal.clone(),
                voter: approval.voter().to_string(),
                signature: approval.signature().to_vec(),
            })
            .collect(),
    }
}

fn verify_turn_bundle_signatures(turn: &UnsignedCertificate, leader: PeerId) -> Result<(), String> {
    for signed_bundle in &turn.bundles {
        let statement =
            action_bundle_bytes(&signed_bundle.bundle).map_err(|error| error.to_string())?;
        if !Identity::verify_bytes(leader, &statement, &signed_bundle.signature) {
            return Err("Turn certificate contains an invalid action-bundle signature.".to_owned());
        }
    }
    Ok(())
}

fn unsigned_from_body(game: &Game, body: &CertificateBody<String>) -> UnsignedCertificate {
    unsigned_from_certificate_body(
        &game.id,
        body,
        game.signed_bundles.values().cloned().collect(),
    )
}

fn unsigned_from_certificate_body(
    game_id: &str,
    body: &CertificateBody<String>,
    bundles: Vec<SignedActionBundle>,
) -> UnsignedCertificate {
    UnsignedCertificate {
        game_id: game_id.to_owned(),
        turn: body.context.turn_id.0,
        term: body.context.leadership_term.0,
        previous_turn: body.previous_turn.map(|turn| turn.0),
        bundles,
        accepted: body
            .accepted_actions
            .iter()
            .map(|action| AcceptedAction {
                seat: action.seat.0,
                action: demo_action(&action.action),
                origin: match action.origin {
                    ActionOrigin::Player => "player".to_owned(),
                    ActionOrigin::RefereeAi => "referee_ai".to_owned(),
                },
            })
            .collect(),
        result: body.result.clone(),
    }
}

fn coordinator_checkpoint_to_wire(
    game_id: &str,
    checkpoint: &TurnCoordinatorCheckpoint<String>,
    bundles: &[SignedActionBundle],
) -> CoordinatorCheckpoint {
    CoordinatorCheckpoint {
        phase: match checkpoint.phase {
            TurnPhase::Open => CheckpointCoordinatorPhase::Open,
            TurnPhase::CollectingLogs => CheckpointCoordinatorPhase::CollectingLogs,
            TurnPhase::WaitingForAiLogs => CheckpointCoordinatorPhase::WaitingForAiLogs,
            TurnPhase::AwaitingResolution => CheckpointCoordinatorPhase::AwaitingResolution,
            TurnPhase::AwaitingSignature => CheckpointCoordinatorPhase::AwaitingSignature,
            TurnPhase::Certified => CheckpointCoordinatorPhase::Certified,
        },
        logs: checkpoint
            .logs
            .iter()
            .map(|log| CheckpointLog {
                seat: log.seat.0,
                origin: match log.origin {
                    ActionOrigin::Player => CheckpointActionOrigin::Player,
                    ActionOrigin::RefereeAi => CheckpointActionOrigin::RefereeAi,
                },
                actions: log
                    .entries
                    .iter()
                    .map(|entry| demo_action(&entry.action))
                    .collect(),
            })
            .collect(),
        missing_ai_logs: checkpoint
            .missing_ai_logs
            .iter()
            .map(|seat| seat.0)
            .collect(),
        pending_certificate: checkpoint
            .pending_certificate
            .as_ref()
            .map(|body| unsigned_from_certificate_body(game_id, body, bundles.to_vec())),
    }
}

fn coordinator_checkpoint_from_wire(
    checkpoint: CoordinatorCheckpoint,
    game_id: &str,
    roster: &[PeerId],
    turn: u64,
    term: u64,
    previous_turn: Option<u64>,
    readiness: &[CheckpointReadiness],
) -> Result<TurnCoordinatorCheckpoint<String>, String> {
    let game_id = turnstate::GameId::new(game_id.as_bytes().to_vec());
    let context = TurnContext {
        game_id,
        turn_id: TurnId(turn),
        leadership_term: LeadershipTerm(term),
    };
    let participants = (0..roster.len())
        .map(|seat| {
            u32::try_from(seat)
                .map(SeatId)
                .map_err(|_| "The roster is too large to restore turn seats.".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let readiness = readiness
        .iter()
        .map(|update| (SeatId(update.seat), update.revision, update.ready))
        .collect();
    let logs = checkpoint
        .logs
        .into_iter()
        .map(|log| AttributedLog {
            seat: SeatId(log.seat),
            origin: match log.origin {
                CheckpointActionOrigin::Player => ActionOrigin::Player,
                CheckpointActionOrigin::RefereeAi => ActionOrigin::RefereeAi,
            },
            entries: log
                .actions
                .iter()
                .map(|action| turnstate::LogEntry {
                    action: action.to_turn_action(),
                })
                .collect(),
        })
        .collect();
    let missing_ai_logs = checkpoint.missing_ai_logs.into_iter().map(SeatId).collect();
    let pending_certificate = checkpoint
        .pending_certificate
        .as_ref()
        .map(certificate_body_from_unsigned)
        .transpose()?;
    Ok(TurnCoordinatorCheckpoint {
        context,
        previous_turn: previous_turn.map(TurnId),
        participants,
        readiness,
        logs,
        missing_ai_logs,
        phase: match checkpoint.phase {
            CheckpointCoordinatorPhase::Open => TurnPhase::Open,
            CheckpointCoordinatorPhase::CollectingLogs => TurnPhase::CollectingLogs,
            CheckpointCoordinatorPhase::WaitingForAiLogs => TurnPhase::WaitingForAiLogs,
            CheckpointCoordinatorPhase::AwaitingResolution => TurnPhase::AwaitingResolution,
            CheckpointCoordinatorPhase::AwaitingSignature => TurnPhase::AwaitingSignature,
            CheckpointCoordinatorPhase::Certified => TurnPhase::Certified,
        },
        pending_certificate,
    })
}

fn certificate_body_from_unsigned(
    certificate: &UnsignedCertificate,
) -> Result<CertificateBody<String>, String> {
    let accepted_actions = certificate
        .accepted
        .iter()
        .map(|action| {
            let origin = match action.origin.as_str() {
                "player" => ActionOrigin::Player,
                "referee_ai" => ActionOrigin::RefereeAi,
                _ => return Err("Turn checkpoint has an unknown action origin.".to_owned()),
            };
            Ok(ResolvedAction {
                seat: SeatId(action.seat),
                origin,
                action: action.action.to_turn_action(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(CertificateBody {
        context: TurnContext {
            game_id: turnstate::GameId::new(certificate.game_id.as_bytes().to_vec()),
            turn_id: TurnId(certificate.turn),
            leadership_term: LeadershipTerm(certificate.term),
        },
        previous_turn: certificate.previous_turn.map(TurnId),
        accepted_actions,
        result: certificate.result.clone(),
    })
}

fn demo_action(action: &Action) -> DemoAction {
    match action {
        Action::CreateUnit { unit_type, at } => DemoAction::CreateUnit {
            unit_type: unit_type.0,
            at: at.0,
        },
        Action::MoveUnit { unit, to } => DemoAction::MoveUnit {
            unit: unit.0,
            to: to.0,
        },
        Action::Construct { structure, at } => DemoAction::Construct {
            structure: structure.0,
            at: at.0,
        },
        Action::Custom(never) => match *never {},
    }
}

fn short_peer(peer: PeerId) -> String {
    peer.to_string().chars().take(8).collect()
}

fn display_peer(peer: PeerId, aliases: &BTreeMap<PeerId, String>) -> String {
    aliases
        .get(&peer)
        .cloned()
        .unwrap_or_else(|| short_peer(peer))
}

fn display_peer_text(peer: &str, aliases: &BTreeMap<PeerId, String>) -> String {
    identity::parse_peer_id(peer).map_or_else(
        |_| short_peer_text(peer),
        |peer| display_peer(peer, aliases),
    )
}

fn short_peer_text(peer: &str) -> String {
    peer.chars().take(8).collect()
}

fn js_error(error: &JsValue) -> String {
    error
        .as_string()
        .unwrap_or_else(|| "browser API returned an unknown error".to_owned())
}
