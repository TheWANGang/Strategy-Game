use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::{FutureExt, StreamExt, pin_mut, select};
use leadership::Roster;
use mesh::transport::{IceServer, RtcConfig};
use mesh::{Clock, PeerId};
use netclient::{
    ActionBatch, Client, ClientBuilder, ClientEvent, CommittedRosterChange, ElectionTiming,
    LeadershipGameId, LeadershipState, NetworkConfig, RosterChangeProposal, TurnStatus,
};
use transport_web::WebTransport;
use turnstate::{Action, ResolvedAction, SeatId, TurnResolution};

use crate::Command;
use crate::client_adapter::{BrowserLeadershipStore, DemoAuth, DemoCodec};
use crate::clock::WebClock;
use crate::identity::{self, Identity};
use crate::ui::{GameActionTurn, GameControls, GameView, Ui};
use crate::wire::{
    ClientActionBundle, ClientActionTurn, ClientGameStateSnapshot, DemoAction, DemoMessage,
};

type DemoClient = Client<DemoCodec>;
type DemoEventResult = Result<ClientEvent<DemoAction, DemoMessage, String>, netclient::ClientError>;

const TURN_TIMER: Duration = Duration::from_mins(1);
const LOG_COLLECTION_TIMER: Duration = Duration::from_secs(10);

#[derive(Default)]
struct AppState {
    game_id: Option<Vec<u8>>,
    last_completed_turn: Option<u64>,
    action_history: BTreeMap<u64, BTreeMap<SeatId, Vec<DemoAction>>>,
    received_snapshot: bool,
    admission_restore_requested: bool,
    admission_boundary: Option<u64>,
}

impl AppState {
    fn snapshot(&self) -> Option<ClientGameStateSnapshot> {
        Some(ClientGameStateSnapshot {
            game_id: self.game_id.clone()?,
            last_completed_turn: self.last_completed_turn,
            history: self
                .action_history
                .iter()
                .map(|(turn, bundles)| ClientActionTurn {
                    turn: *turn,
                    bundles: bundles
                        .iter()
                        .map(|(seat, actions)| ClientActionBundle {
                            seat: seat.0,
                            actions: actions.clone(),
                        })
                        .collect(),
                })
                .collect(),
        })
    }

    fn restore(&mut self, snapshot: ClientGameStateSnapshot) -> Result<(), String> {
        if snapshot.game_id.is_empty() || snapshot.game_id.len() > 256 {
            return Err("The client game-state snapshot has an invalid game id.".to_owned());
        }
        let mut history = BTreeMap::new();
        for turn in snapshot.history {
            let mut bundles = BTreeMap::new();
            for bundle in turn.bundles {
                if bundles
                    .insert(SeatId(bundle.seat), bundle.actions)
                    .is_some()
                {
                    return Err("The snapshot repeats an action bundle for one seat.".to_owned());
                }
            }
            if history.insert(turn.turn, bundles).is_some() {
                return Err("The snapshot repeats a turn.".to_owned());
            }
        }
        self.game_id = Some(snapshot.game_id);
        self.last_completed_turn = snapshot.last_completed_turn;
        self.action_history = history;
        self.received_snapshot = true;
        Ok(())
    }

    fn add_signed_actions(&mut self, turn: u64, seat: SeatId, actions: Vec<DemoAction>) {
        self.action_history
            .entry(turn)
            .or_default()
            .entry(seat)
            .or_insert(actions);
    }

    fn record_admission_boundary(
        &mut self,
        certificate: &turnstate::SignedCertificate<String, DemoAction>,
    ) {
        let turn = certificate.body.context.turn_id.0;
        let mut accepted_bundles = BTreeMap::<SeatId, Vec<DemoAction>>::new();
        for resolved in &certificate.body.accepted_actions {
            if let Action::Custom(action) = &resolved.action {
                accepted_bundles
                    .entry(resolved.seat)
                    .or_default()
                    .push(action.clone());
            }
        }
        self.action_history.insert(turn, accepted_bundles);
        self.last_completed_turn = Some(turn);
        self.admission_boundary = Some(turn);
    }

    fn turns_for_ui(&self) -> Vec<GameActionTurn> {
        self.action_history
            .iter()
            .map(|(turn, bundles)| GameActionTurn {
                heading: format!("Turn {}", turn + 1),
                actions: bundles
                    .iter()
                    .flat_map(|(seat, actions)| {
                        actions
                            .iter()
                            .map(|action| format!("Seat {} · {}", seat.0 + 1, action.describe()))
                    })
                    .collect(),
            })
            .collect()
    }
}

pub(crate) async fn run(ui: Rc<Ui>, identity: Identity, mut commands: UnboundedReceiver<Command>) {
    let local_peer = identity.peer_id();
    let mut runtime = Runtime {
        ui,
        identity,
        aliases: BTreeMap::from([(local_peer, String::new())]),
        client: None,
        events: None,
        candidates: BTreeSet::new(),
        selected_candidate: None,
        current_term: None,
        local_voted_term: None,
        proposal: None,
        draft_actions: Vec::new(),
        submitted_turns: BTreeSet::new(),
        app_state: AppState::default(),
        turn_timer: None,
        log_collection_deadline: None,
        awaiting_referee_restore: false,
        status_text: "Not connected".to_owned(),
    };
    runtime
        .aliases
        .insert(local_peer, runtime.identity.alias().to_owned());
    runtime.render();

    loop {
        if runtime.client.is_none() {
            let Some(command) = commands.next().await else {
                break;
            };
            if let Err(error) = runtime.handle_command(command).await {
                runtime.report_error(error);
            }
            runtime.render();
            continue;
        }

        let tick = {
            let timer_deadline = runtime.next_timer_deadline();
            let event_future = async {
                match runtime.events.as_mut() {
                    Some(events) => events.next().await,
                    None => futures_util::future::pending::<Option<DemoEventResult>>().await,
                }
            }
            .fuse();
            let command_future = commands.next().fuse();
            let timer_clock = WebClock;
            let timer_future = async move {
                if let Some(deadline) = timer_deadline {
                    timer_clock.sleep_until(deadline).await;
                } else {
                    futures_util::future::pending::<()>().await;
                }
            }
            .fuse();
            pin_mut!(event_future, command_future, timer_future);
            select! {
                event = event_future => Tick::Event(Box::new(event)),
                command = command_future => Tick::Command(command),
                () = timer_future => Tick::Timer,
            }
        };
        match tick {
            Tick::Event(event) => match *event {
                Some(Ok(event)) => {
                    if let Err(error) = runtime.handle_event(event).await {
                        runtime.report_error(error);
                    }
                }
                Some(Err(error)) => runtime.report_error(error.to_string()),
                None => {
                    runtime.events = None;
                    runtime.client = None;
                    "Client stopped".clone_into(&mut runtime.status_text);
                    runtime.ui.set_connection(false, "Client stopped");
                }
            },
            Tick::Command(Some(command)) => {
                if let Err(error) = runtime.handle_command(command).await {
                    runtime.report_error(error);
                }
            }
            Tick::Timer => {
                if let Err(error) = runtime.handle_timer().await {
                    runtime.report_error(error);
                }
            }
            Tick::Command(None) => break,
        }
        runtime.render();
    }
}

enum Tick {
    Event(Box<Option<DemoEventResult>>),
    Command(Option<Command>),
    Timer,
}

struct Runtime {
    ui: Rc<Ui>,
    identity: Identity,
    aliases: BTreeMap<PeerId, String>,
    client: Option<DemoClient>,
    events: Option<netclient::ClientEvents<DemoCodec>>,
    candidates: BTreeSet<PeerId>,
    selected_candidate: Option<PeerId>,
    current_term: Option<u64>,
    local_voted_term: Option<u64>,
    proposal: Option<RosterChangeProposal>,
    draft_actions: Vec<DemoAction>,
    submitted_turns: BTreeSet<u64>,
    app_state: AppState,
    turn_timer: Option<(turnstate::TurnContext, u64)>,
    log_collection_deadline: Option<u64>,
    awaiting_referee_restore: bool,
    status_text: String,
}

impl Runtime {
    async fn connect(&mut self, signaling_url: String, room_id: String) -> Result<(), String> {
        let stun =
            IceServer::stun(["stun:stun.l.google.com:19302"]).map_err(|error| error.to_string())?;
        let rtc = RtcConfig::new([stun]).map_err(|error| error.to_string())?;
        let peer_id = self.identity.peer_id();
        let config = NetworkConfig {
            signaling_url,
            room_id,
            peer_id,
            public_key: peer_id,
            rtc,
        };
        self.ui.clear_error();
        self.ui.set_connection(false, "Connecting to signaling…");
        let builder = ClientBuilder::new(
            WebTransport,
            WebClock,
            DemoAuth(self.identity.clone()),
            BrowserLeadershipStore(self.identity.clone()),
            DemoCodec,
        )
        .election_timing(ElectionTiming::default());
        let (mut client, task) = builder
            .join_network(config)
            .await
            .map_err(|error| error.to_string())?;
        let events = client
            .take_events()
            .ok_or_else(|| "The client event stream was already taken.".to_owned())?;
        wasm_bindgen_futures::spawn_local(async move {
            let _ = task.run().await;
        });
        self.client = Some(client);
        self.events = Some(events);
        "Connected; checking for an active game".clone_into(&mut self.status_text);
        self.ui.set_connection(true, "Connected to signaling");
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_command(&mut self, command: Command) -> Result<(), String> {
        match command {
            Command::Connect {
                signaling_url,
                room_id,
            } => {
                if self.client.is_some() {
                    return Err("Already connected to a signaling room.".to_owned());
                }
                self.connect(signaling_url, room_id).await?;
            }
            Command::Disconnect => {
                if let Some(client) = self.client.take() {
                    client
                        .leave_network()
                        .await
                        .map_err(|error| error.to_string())?;
                }
                self.events = None;
                self.clear_game();
                "Disconnected".clone_into(&mut self.status_text);
                self.ui.set_connection(false, "Disconnected");
            }
            Command::StartGame => {
                let id = identity::random_bytes::<16>()
                    .map_err(|error| format!("Could not create game id: {error:?}"))?;
                let game_id =
                    LeadershipGameId::new(id.to_vec()).map_err(|error| error.to_string())?;
                self.app_state.game_id = Some(id.to_vec());
                let roster = self
                    .client
                    .as_ref()
                    .ok_or_else(|| "Connect before starting a game.".to_owned())?
                    .start_game(game_id)
                    .await
                    .map_err(|error| error.to_string())?;
                self.status_text = format!("Started a {}-peer game.", roster.len());
                if let Some(snapshot) = self.app_state.snapshot() {
                    self.client_ref()?
                        .broadcast_non_logged(DemoMessage::ClientStateSnapshot { snapshot })
                        .await
                        .map_err(|error| error.to_string())?;
                }
            }
            Command::NominateSelf => {
                self.client_ref()?
                    .nominate_self()
                    .await
                    .map_err(|error| error.to_string())?;
            }
            Command::Vote(candidate) => {
                let candidate = identity::parse_peer_id(&candidate)
                    .map_err(|error| format!("Invalid candidate: {error:?}"))?;
                self.client_ref()?
                    .vote_for(candidate)
                    .await
                    .map_err(|error| error.to_string())?;
                self.local_voted_term = self.current_term;
            }
            Command::SetAlias(alias) => {
                self.identity
                    .set_alias(&alias)
                    .map_err(|error| format!("Could not save player alias: {error:?}"))?;
                self.aliases
                    .insert(self.identity.peer_id(), self.identity.alias().to_owned());
                self.client_ref()?
                    .broadcast_non_logged(DemoMessage::PlayerAlias {
                        alias: self.identity.alias().to_owned(),
                    })
                    .await
                    .map_err(|error| error.to_string())?;
                self.ui.set_alias_input(self.identity.alias());
                self.ui
                    .log(format!("Player alias set to {}.", self.identity.alias()));
            }
            Command::SelectElectionCandidate(candidate) => {
                let peer = identity::parse_peer_id(&candidate)
                    .map_err(|error| format!("Invalid candidate: {error:?}"))?;
                if !self.candidates.contains(&peer) {
                    return Err("Only self-nominated peers can receive votes.".to_owned());
                }
                self.selected_candidate = Some(peer);
            }
            Command::ApproveAdmission => {
                let proposal = self
                    .proposal
                    .clone()
                    .ok_or_else(|| "There is no roster proposal to approve.".to_owned())?;
                self.client_ref()?
                    .approve_roster_change(proposal)
                    .await
                    .map_err(|error| error.to_string())?;
                self.ui.log("Approved the proposed roster addition.");
            }
            Command::AddAction(action) => {
                let status = self
                    .client_ref()?
                    .current_turn()
                    .ok_or_else(|| "There is no active turn.".to_owned())?;
                if status.phase != turnstate::TurnPhase::Open {
                    return Err("This turn is closed to new actions.".to_owned());
                }
                self.draft_actions.push(action);
            }
            Command::ToggleReady => {
                let client = self.client_ref()?;
                let status = client
                    .current_turn()
                    .ok_or_else(|| "There is no active turn.".to_owned())?;
                let seat = client
                    .local_seat()
                    .ok_or_else(|| "The local peer is not in the active roster.".to_owned())?;
                let ready = status.ready_seats.contains(&seat);
                client
                    .set_ready(!ready)
                    .await
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_event(
        &mut self,
        event: ClientEvent<DemoAction, DemoMessage, String>,
    ) -> Result<(), String> {
        match event {
            ClientEvent::NetworkJoined { peers, .. } => {
                self.ui.log(format!(
                    "Joined the room; {} peers are visible.",
                    peers.len()
                ));
                let client = self.client_ref()?;
                client
                    .broadcast_non_logged(DemoMessage::ClientStateRequest {
                        requester: client.local_peer().to_string(),
                    })
                    .await
                    .map_err(|error| error.to_string())?;
                client
                    .broadcast_non_logged(DemoMessage::PlayerAlias {
                        alias: self.identity.alias().to_owned(),
                    })
                    .await
                    .map_err(|error| error.to_string())?;
            }
            ClientEvent::NetworkLeft => {
                self.ui.log("Left the network room.");
            }
            ClientEvent::PeerStatusChanged { peer, status } => match status {
                Some(_) if peer != self.identity.peer_id() => {
                    self.client_ref()?
                        .send_non_logged(
                            peer,
                            DemoMessage::PlayerAlias {
                                alias: self.identity.alias().to_owned(),
                            },
                        )
                        .await
                        .map_err(|error| error.to_string())?;
                }
                None => {
                    self.aliases.remove(&peer);
                }
                Some(_) => {}
            },
            ClientEvent::TopologyChanged(_) => {}
            ClientEvent::LeadershipChanged(state) => {
                let term = leadership_term(&state);
                if term != self.current_term {
                    self.current_term = term;
                    self.local_voted_term = None;
                    self.candidates.clear();
                    self.selected_candidate = None;
                }
                self.status_text = leadership_description(&state, &self.aliases);
                if matches!(
                    state,
                    LeadershipState::ElectedAwaitingActivation { referee, .. }
                        if referee == self.identity.peer_id()
                ) {
                    self.awaiting_referee_restore = true;
                    if self.app_state.game_id.is_some() {
                        self.confirm_referee_restore().await?;
                    } else {
                        let client = self.client_ref()?;
                        client
                            .broadcast_non_logged(DemoMessage::ClientStateRequest {
                                requester: client.local_peer().to_string(),
                            })
                            .await
                            .map_err(|error| error.to_string())?;
                    }
                }
            }
            ClientEvent::CandidateNominated { term, candidate } => {
                if self.current_term != Some(term) {
                    self.current_term = Some(term);
                    self.candidates.clear();
                    self.local_voted_term = None;
                }
                if candidate == self.identity.peer_id() {
                    self.local_voted_term = Some(term);
                }
                self.candidates.insert(candidate);
                if self.selected_candidate.is_none() {
                    self.selected_candidate = Some(candidate);
                }
                self.ui.log(format!(
                    "{} nominated themselves in term {term}.",
                    display_peer(candidate, &self.aliases)
                ));
            }
            ClientEvent::ElectionCertified(certificate) => {
                self.ui.log(format!(
                    "{} won term {} with a quorum certificate.",
                    display_peer(certificate.candidate(), &self.aliases),
                    certificate.term()
                ));
            }
            ClientEvent::ElectionSplit { term } => {
                self.ui
                    .log(format!("Election term {term} split without a quorum."));
            }
            ClientEvent::ElectionTimingChanged(status) => {
                self.status_text = status.reconnect_grace_remaining.map_or_else(
                    || "Replacement election is available.".to_owned(),
                    |remaining| {
                        format!(
                            "Reconnect grace: {}s remaining",
                            remaining
                                .as_secs()
                                .saturating_add(u64::from(remaining.subsec_nanos() > 0))
                        )
                    },
                );
            }
            ClientEvent::GameJoinRequested { peer, game_id } => {
                let snapshot = self.app_state.snapshot().ok_or_else(|| {
                    "Cannot provide a game snapshot before the app state is initialized.".to_owned()
                })?;
                if snapshot.game_id == game_id {
                    let client = self.client_ref()?;
                    if client.leader() == Some(client.local_peer())
                        && matches!(client.leadership(), Some(LeadershipState::Active { .. }))
                        && self
                            .proposal
                            .as_ref()
                            .is_none_or(|proposal| proposal.added_peer != peer)
                    {
                        client
                            .propose_roster_addition(peer)
                            .await
                            .map_err(|error| error.to_string())?;
                    }
                    client
                        .send_non_logged(peer, DemoMessage::ClientStateSnapshot { snapshot })
                        .await
                        .map_err(|error| error.to_string())?;
                }
            }
            ClientEvent::RosterChangeProposed(proposal) => {
                self.proposal = Some(proposal.clone());
                self.status_text = format!(
                    "Approval requested to add {}.",
                    display_peer(proposal.added_peer, &self.aliases)
                );
            }
            ClientEvent::RosterChangeCommitted(committed) => {
                self.send_game_snapshot(committed.proposal.added_peer, &committed)
                    .await?;
            }
            ClientEvent::RosterChangeApprovalReceived { voter, .. } => {
                self.ui.log(format!(
                    "{} approved the roster change.",
                    display_peer(voter, &self.aliases)
                ));
            }
            ClientEvent::RosterChangeActivated { added_peer, .. } => {
                self.ui.log(format!(
                    "{} joined the game roster.",
                    display_peer(added_peer, &self.aliases)
                ));
                self.proposal = None;
            }
            ClientEvent::AdmissionStateRestoreRequested(_) => {
                self.app_state.admission_restore_requested = true;
                self.confirm_admission_if_ready().await?;
            }
            ClientEvent::AdmissionTurnBoundary(certificate) => {
                if self
                    .app_state
                    .game_id
                    .as_ref()
                    .is_some_and(|game_id| game_id != certificate.body.context.game_id.as_bytes())
                {
                    return Err("Admission boundary belongs to a different app game.".to_owned());
                }
                self.app_state.record_admission_boundary(&certificate);
                self.confirm_admission_if_ready().await?;
            }
            ClientEvent::AdmissionActivated { next_turn, .. } => {
                self.status_text = format!("Joined the game at turn {}.", next_turn + 1);
            }
            ClientEvent::RosterChanged(roster) => {
                self.ui
                    .log(format!("Game roster now has {} peers.", roster.len()));
            }
            ClientEvent::TurnChanged(turn) => {
                if let Some(turn) = turn {
                    self.app_state.game_id = Some(turn.context.game_id.as_bytes().to_vec());
                    let is_local_referee = self
                        .client
                        .as_ref()
                        .is_some_and(|client| client.leader() == Some(client.local_peer()));
                    if is_local_referee && turn.phase == turnstate::TurnPhase::Open {
                        if self
                            .turn_timer
                            .as_ref()
                            .is_none_or(|(context, _)| context != &turn.context)
                        {
                            self.turn_timer = Some((
                                turn.context,
                                WebClock.now_ms().saturating_add(
                                    u64::try_from(TURN_TIMER.as_millis()).unwrap_or(u64::MAX),
                                ),
                            ));
                        }
                    } else {
                        self.turn_timer = None;
                    }
                }
            }
            ClientEvent::TurnClosing { context, .. } => {
                self.turn_timer = None;
                if self
                    .client
                    .as_ref()
                    .is_some_and(|client| client.leader() == Some(client.local_peer()))
                {
                    self.log_collection_deadline = Some(WebClock.now_ms().saturating_add(
                        u64::try_from(LOG_COLLECTION_TIMER.as_millis()).unwrap_or(u64::MAX),
                    ));
                }
                if self.submitted_turns.insert(context.turn_id.0) {
                    self.submit_local_actions(context).await?;
                }
            }
            ClientEvent::TurnResolutionRequested { context, logs } => {
                let accepted_actions: Vec<ResolvedAction<DemoAction>> = logs
                    .into_iter()
                    .flat_map(|log| {
                        log.entries.into_iter().map(move |entry| ResolvedAction {
                            seat: log.seat,
                            origin: log.origin,
                            action: entry.action,
                        })
                    })
                    .collect();
                let result = format!("{} actions accepted", accepted_actions.len());
                self.client_ref()?
                    .resolve_turn(TurnResolution {
                        context,
                        accepted_actions,
                        result,
                    })
                    .await
                    .map_err(|error| error.to_string())?;
            }
            ClientEvent::AiLogsRequested { context, seats } => {
                for seat in seats {
                    self.client_ref()?
                        .submit_ai_log(ActionBatch {
                            context: context.clone(),
                            seat,
                            actions: Vec::new(),
                        })
                        .await
                        .map_err(|error| error.to_string())?;
                }
            }
            ClientEvent::SignedActionsReceived(signed) => {
                self.app_state.add_signed_actions(
                    signed.batch.context.turn_id.0,
                    signed.batch.seat,
                    signed.batch.actions,
                );
            }
            ClientEvent::NonLoggedEventReceived { from, event } => {
                self.handle_app_event(from, event).await?;
            }
            ClientEvent::TurnResolved { context, result } => {
                self.app_state.last_completed_turn = Some(context.turn_id.0);
                self.submitted_turns.remove(&context.turn_id.0);
                self.log_collection_deadline = None;
                self.draft_actions.clear();
                self.ui.log(format!(
                    "Turn {} resolved: {result}.",
                    context.turn_id.0 + 1
                ));
            }
        }
        Ok(())
    }

    async fn handle_app_event(&mut self, from: PeerId, event: DemoMessage) -> Result<(), String> {
        match event {
            DemoMessage::PlayerAlias { alias } => {
                self.aliases.insert(from, alias.clone());
                self.ui.log(format!(
                    "{} is known as {alias}.",
                    display_peer(from, &self.aliases)
                ));
            }
            DemoMessage::ClientStateRequest { requester } => {
                let requester = identity::parse_peer_id(&requester)
                    .map_err(|error| format!("Invalid state requester: {error:?}"))?;
                if let Some(snapshot) = self.app_state.snapshot() {
                    self.client_ref()?
                        .send_non_logged(requester, DemoMessage::ClientStateSnapshot { snapshot })
                        .await
                        .map_err(|error| error.to_string())?;
                }
            }
            DemoMessage::ClientStateSnapshot { snapshot } => {
                let already_received = self.app_state.received_snapshot;
                let game_id = snapshot.game_id.clone();
                if self
                    .app_state
                    .game_id
                    .as_ref()
                    .is_some_and(|current| current != &game_id)
                {
                    return Err("Received a state snapshot for a different game.".to_owned());
                }
                self.app_state.restore(snapshot)?;
                self.ui.log("Received application game-state snapshot.");
                let client = self.client_ref()?;
                let local_peer = client.local_peer();
                let in_game_roster = client
                    .roster()
                    .is_some_and(|roster| roster.contains(local_peer));
                if !already_received && !in_game_roster {
                    let game_id =
                        LeadershipGameId::new(game_id).map_err(|error| error.to_string())?;
                    self.client_ref()?
                        .request_game_admission(game_id)
                        .await
                        .map_err(|error| error.to_string())?;
                }
                if self.awaiting_referee_restore {
                    self.confirm_referee_restore().await?;
                }
                self.confirm_admission_if_ready().await?;
            }
            DemoMessage::NoActiveGame { .. } => {}
            other => {
                self.ui.log(format!(
                    "Ignored legacy application message from {}: {}.",
                    display_peer(from, &self.aliases),
                    message_kind(&other)
                ));
            }
        }
        Ok(())
    }

    async fn send_game_snapshot(
        &self,
        peer: PeerId,
        committed: &CommittedRosterChange,
    ) -> Result<(), String> {
        let Some(snapshot) = self.app_state.snapshot() else {
            return Err("Cannot send admission snapshot without app game state.".to_owned());
        };
        if snapshot.game_id != committed.proposal.game_id {
            return Err("Admission proposal does not match app snapshot game.".to_owned());
        }
        self.client_ref()?
            .send_non_logged(peer, DemoMessage::ClientStateSnapshot { snapshot })
            .await
            .map_err(|error| error.to_string())
    }

    async fn confirm_admission_if_ready(&mut self) -> Result<(), String> {
        if self.app_state.admission_restore_requested
            && self.app_state.admission_boundary.is_some()
            && self.app_state.received_snapshot
        {
            self.client_ref()?
                .confirm_admission_state_restored()
                .await
                .map_err(|error| error.to_string())?;
            self.app_state.admission_restore_requested = false;
        }
        Ok(())
    }

    async fn confirm_referee_restore(&mut self) -> Result<(), String> {
        let client = self.client_ref()?;
        let local_peer = client.local_peer();
        let should_restore = matches!(
            client.leadership(),
            Some(LeadershipState::ElectedAwaitingActivation { referee, .. })
                if referee == local_peer
        );
        if self.awaiting_referee_restore && should_restore && self.app_state.game_id.is_some() {
            let expected_turn = self
                .app_state
                .last_completed_turn
                .map_or(Some(0), |turn| turn.checked_add(1))
                .ok_or_else(|| "The restored turn counter is exhausted.".to_owned())?;
            if client.current_turn_id().map(|turn| turn.0) != Some(expected_turn) {
                return Err(
                    "The app snapshot does not match the client's current turn; refusing referee activation."
                        .to_owned(),
                );
            }
            client
                .confirm_state_restored()
                .await
                .map_err(|error| error.to_string())?;
            self.awaiting_referee_restore = false;
        }
        Ok(())
    }

    async fn handle_timer(&mut self) -> Result<(), String> {
        let now = WebClock.now_ms();
        if self
            .log_collection_deadline
            .is_some_and(|deadline| deadline <= now)
        {
            self.log_collection_deadline = None;
            self.client_ref()?
                .expire_log_collection()
                .await
                .map_err(|error| error.to_string())?;
        } else if self
            .turn_timer
            .as_ref()
            .is_some_and(|(_, deadline)| *deadline <= now)
        {
            self.turn_timer = None;
            self.client_ref()?
                .expire_turn_timer()
                .await
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn next_timer_deadline(&self) -> Option<u64> {
        [
            self.turn_timer.as_ref().map(|(_, deadline)| *deadline),
            self.log_collection_deadline,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    async fn submit_local_actions(
        &mut self,
        context: turnstate::TurnContext,
    ) -> Result<(), String> {
        let actions = self.draft_actions.clone();
        let client = self.client_ref()?;
        let seat = client
            .local_seat()
            .ok_or_else(|| "The local peer is not in the active roster.".to_owned())?;
        let signed = client
            .sign_action_batch(ActionBatch {
                context,
                seat,
                actions,
            })
            .await
            .map_err(|error| error.to_string())?;
        client
            .broadcast_signed_actions(signed)
            .await
            .map_err(|error| error.to_string())?;
        self.draft_actions.clear();
        Ok(())
    }

    fn client_ref(&self) -> Result<&DemoClient, String> {
        self.client
            .as_ref()
            .ok_or_else(|| "Connect to a network first.".to_owned())
    }

    fn clear_game(&mut self) {
        self.candidates.clear();
        self.selected_candidate = None;
        self.current_term = None;
        self.local_voted_term = None;
        self.proposal = None;
        self.draft_actions.clear();
        self.submitted_turns.clear();
        self.app_state = AppState::default();
        self.turn_timer = None;
        self.log_collection_deadline = None;
        self.awaiting_referee_restore = false;
    }

    #[allow(clippy::too_many_lines)]
    fn render(&self) {
        self.render_network();
        let roster = self.client.as_ref().and_then(Client::roster);
        let leadership = self.client.as_ref().and_then(Client::leadership);
        let turn_status = self.client.as_ref().and_then(Client::current_turn);
        let grace = self
            .client
            .as_ref()
            .map(Client::election_timing_status)
            .and_then(|status| status.reconnect_grace_remaining);
        let candidates: Vec<_> = self.candidates.iter().copied().collect();
        let leadership_text = leadership.as_ref().map_or_else(
            || self.status_text.clone(),
            |state| leadership_description(state, &self.aliases),
        );
        let candidate_text = self.selected_candidate.map_or_else(
            || "No candidate selected".to_owned(),
            |peer| format!("Selected {}", display_peer(peer, &self.aliases)),
        );
        let roster_text = roster.as_ref().map_or_else(
            || "No game roster".to_owned(),
            |roster| format!("{} peers · epoch {}", roster.len(), roster.epoch()),
        );
        let turn_text = turn_status.as_ref().map_or_else(
            || "No active turn".to_owned(),
            |turn| describe_turn(turn, roster.as_ref().map_or(0, Roster::len)),
        );
        let admission_text = self.proposal.as_ref().map_or_else(
            || self.status_text.clone(),
            |proposal| {
                format!(
                    "Proposed addition: {}",
                    display_peer(proposal.added_peer, &self.aliases)
                )
            },
        );
        let can_nominate_self = match leadership.as_ref() {
            Some(LeadershipState::AwaitingInitialElection | LeadershipState::Paused { .. }) => {
                grace.is_none() && self.local_voted_term != self.current_term
            }
            Some(LeadershipState::Voting { term, .. }) => {
                grace.is_none() && self.local_voted_term != Some(*term)
            }
            _ => false,
        };
        let can_select_candidate = matches!(leadership, Some(LeadershipState::Voting { .. }))
            && grace.is_none()
            && self.local_voted_term != self.current_term;
        let controls = if roster.is_none() {
            if self.client.is_some() {
                GameControls::StartGame
            } else {
                GameControls::Disabled
            }
        } else if matches!(leadership, Some(LeadershipState::Voting { .. })) {
            GameControls::Vote
        } else if matches!(leadership, Some(LeadershipState::Active { .. }))
            && turn_status
                .as_ref()
                .is_some_and(|turn| turn.phase == turnstate::TurnPhase::Open)
        {
            GameControls::ActiveTurn
        } else {
            GameControls::Disabled
        };
        let local_seat = self.client.as_ref().and_then(Client::local_seat);
        let local_ready = turn_status
            .as_ref()
            .is_some_and(|turn| local_seat.is_some_and(|seat| turn.ready_seats.contains(&seat)));
        let mut actions: Vec<_> = self
            .draft_actions
            .iter()
            .map(|action| format!("Local draft: {}", action.describe()))
            .collect();
        if let Some(turn) = turn_status
            && let Some(local_seat) = local_seat
            && let Some(signed_actions) = self
                .app_state
                .action_history
                .get(&turn.context.turn_id.0)
                .and_then(|bundles| bundles.get(&local_seat))
        {
            actions.extend(
                signed_actions
                    .iter()
                    .map(|action| format!("Submitted: {}", action.describe())),
            );
        }
        let grace_text = grace.map_or_else(
            || "No reconnect grace".to_owned(),
            |duration| format!("Reconnect grace · {}s", duration.as_secs()),
        );
        if let Err(error) = self.ui.render_game(&GameView {
            leadership: &leadership_text,
            candidate: &candidate_text,
            aliases: &self.aliases,
            candidates: &candidates,
            selected_candidate: self.selected_candidate,
            can_select_candidate,
            can_nominate_self,
            election_grace: &grace_text,
            roster: &roster_text,
            turn: &turn_text,
            admission: &admission_text,
            controls,
            can_approve_admission: self.proposal.is_some(),
            ready_label: if local_ready {
                "Unready for next turn"
            } else {
                "Ready for next turn"
            },
            actions: &actions,
        }) {
            self.report_error(format!("Could not render client session: {error:?}"));
        }
        if let Err(error) = self
            .ui
            .render_game_action_log(&self.app_state.turns_for_ui())
        {
            self.report_error(format!("Could not render action history: {error:?}"));
        }
    }

    fn render_network(&self) {
        let graph = self.client.as_ref().and_then(Client::network_graph);
        let (peers, edges, topology) = graph.map_or_else(
            || (BTreeMap::new(), Vec::new(), Vec::new()),
            |graph| (graph.peers, graph.edges, graph.topology),
        );
        if let Err(error) = self.ui.render_network(
            self.identity.peer_id(),
            &peers,
            &self.aliases,
            &edges,
            &BTreeMap::new(),
            &topology,
        ) {
            self.report_error(format!("Could not render network graph: {error:?}"));
        }
        if self.client.is_none() {
            self.ui.set_connection(false, &self.status_text);
        }
    }

    fn report_error(&self, message: impl AsRef<str>) {
        self.ui.set_error(message.as_ref());
        self.ui.log(message.as_ref());
    }
}

fn leadership_term(state: &LeadershipState) -> Option<u64> {
    match state {
        LeadershipState::AwaitingInitialElection => None,
        LeadershipState::Active { term, .. }
        | LeadershipState::Paused { term, .. }
        | LeadershipState::Voting { term, .. }
        | LeadershipState::ElectedAwaitingActivation { term, .. } => Some(*term),
    }
}

fn leadership_description(state: &LeadershipState, aliases: &BTreeMap<PeerId, String>) -> String {
    match state {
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
                "Elected {} · restoring state for term {term}",
                display_peer(*referee, aliases)
            )
        }
    }
}

fn describe_turn(status: &TurnStatus, participant_count: usize) -> String {
    format!(
        "Turn {} · {:?} · ready {}/{}",
        status.context.turn_id.0 + 1,
        status.phase,
        status.ready_seats.len(),
        participant_count
    )
}

fn display_peer(peer: PeerId, aliases: &BTreeMap<PeerId, String>) -> String {
    aliases
        .get(&peer)
        .filter(|alias| !alias.is_empty())
        .cloned()
        .unwrap_or_else(|| peer.to_string().chars().take(8).collect())
}

fn message_kind(message: &DemoMessage) -> &'static str {
    match message {
        DemoMessage::PlayerAlias { .. } => "alias",
        DemoMessage::GameStarted { .. } => "game start",
        DemoMessage::GameStateRequest { .. } => "legacy state request",
        DemoMessage::NoActiveGame { .. } => "legacy no-game reply",
        DemoMessage::GameStateSnapshot { .. } => "legacy game snapshot",
        DemoMessage::ClientStateRequest { .. } => "client state request",
        DemoMessage::ClientStateSnapshot { .. } => "client state snapshot",
        DemoMessage::GameCheckpoint { .. } => "checkpoint",
        DemoMessage::RosterChangeProposal { .. } => "legacy roster proposal",
        DemoMessage::RosterChangeApproval { .. } => "legacy roster approval",
        DemoMessage::RosterChangeCertificate { .. } => "legacy roster certificate",
        DemoMessage::RosterActivated { .. } => "legacy roster activation",
        DemoMessage::ActionBundleRequest { .. } => "legacy action request",
        DemoMessage::ActionBundleSigned { .. } => "legacy signed action",
        DemoMessage::ActionBundleBroadcast { .. } => "legacy action broadcast",
        DemoMessage::Ready { .. } => "legacy readiness",
        DemoMessage::TurnClosing { .. } => "legacy turn close",
        DemoMessage::TurnCertificate { .. } => "legacy turn certificate",
    }
}
