use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::{FutureExt, StreamExt, pin_mut, select};
use leadership::{
    Effect as LeadershipEffect, GameId as LeadershipGameId, Input as LeadershipInput,
    LeadershipMachine, LeadershipState, Roster,
};
use mesh::transport::{IceServer, RtcConfig};
use mesh::{Event, Mesh, MeshConfig, PeerId, PeerStatus, PeerTopology};
use transport_web::WebTransport;
use turnstate::{
    Action, ActionOrigin, CertificateBody, Effect as TurnEffect, Input as TurnInput,
    LeadershipTerm, ReadyUpdate, ResolvedAction, SeatId, TurnContext, TurnCoordinator, TurnId,
    TurnLog, TurnResolution,
};
use wasm_bindgen::JsValue;

use crate::Command;
use crate::clock::WebClock;
use crate::identity::{self, Identity};
use crate::ui::{GameControls, GameView, Ui};
use crate::wire::{
    AcceptedAction, DemoAction, DemoMessage, UnsignedCertificate, decode_message, encode_message,
    unsigned_certificate_bytes,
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
    seats: BTreeMap<PeerId, SeatId>,
    candidate: PeerId,
    machine: LeadershipMachine,
    turn_id: u64,
    previous_turn: Option<TurnId>,
    turn_window: TurnWindow,
    leadership_activated: bool,
    local_voted: bool,
    local_ready: bool,
    local_ready_revision: u64,
    readiness: BTreeMap<SeatId, (u64, bool)>,
    actions: BTreeMap<SeatId, Vec<DemoAction>>,
    coordinator: Option<TurnCoordinator<String>>,
    last_result: Option<String>,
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
        if !roster.contains(&local_peer) {
            return Err("The fixed game roster does not include this peer.".to_owned());
        }
        let leadership_game_id =
            LeadershipGameId::new(id.as_bytes().to_vec()).map_err(|error| error.to_string())?;
        let persisted = identity
            .load_vote(&leadership_game_id, roster_epoch)
            .map_err(|error| format!("Could not load persisted election state: {error:?}"))?;
        let election_roster =
            Roster::new(roster_epoch, roster.iter().copied()).map_err(|error| error.to_string())?;
        let machine = LeadershipMachine::new(
            leadership_game_id,
            local_peer,
            election_roster,
            None,
            0,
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
            seats,
            candidate,
            machine,
            turn_id: 0,
            previous_turn: None,
            turn_window: TurnWindow::Waiting,
            leadership_activated: false,
            local_voted: false,
            local_ready: false,
            local_ready_revision: 0,
            readiness: BTreeMap::new(),
            actions: BTreeMap::new(),
            coordinator: None,
            last_result: None,
        })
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
            let participants = self.seats.values().copied();
            self.coordinator = Some(
                TurnCoordinator::new(
                    self.turn_context(self.machine.highest_term()),
                    self.previous_turn,
                    participants,
                )
                .map_err(|error| error.to_string())?,
            );
            self.turn_window = TurnWindow::Open;
        }
        Ok(())
    }

    fn advance_turn(&mut self, result: String, local_peer: PeerId) -> Result<(), String> {
        let previous = self.turn_id;
        self.turn_id = self.turn_id.saturating_add(1);
        self.previous_turn = Some(TurnId(previous));
        self.last_result = Some(result);
        self.actions.clear();
        self.readiness.clear();
        self.local_ready = false;
        self.local_ready_revision = 0;
        self.coordinator = None;
        self.turn_window = TurnWindow::Open;
        self.start_turn_reducer(local_peer)
    }

    fn leadership_description(&self) -> String {
        match self.machine.state() {
            LeadershipState::AwaitingInitialElection => "Waiting for votes".to_owned(),
            LeadershipState::Active { referee, term } => {
                format!("Leader {} · term {term}", short_peer(*referee))
            }
            LeadershipState::Paused { referee, term } => {
                format!(
                    "Paused · leader {} unreachable · term {term}",
                    short_peer(*referee)
                )
            }
            LeadershipState::Voting { term, .. } => format!("Election in progress · term {term}"),
            LeadershipState::ElectedAwaitingActivation { referee, term } => {
                format!("Elected {} · activating term {term}", short_peer(*referee))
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

    fn action_descriptions(&self) -> Vec<String> {
        self.actions
            .iter()
            .flat_map(|(seat, actions)| {
                actions
                    .iter()
                    .map(move |action| format!("Player {}: {}", seat.0 + 1, action.describe()))
            })
            .collect()
    }
}

pub(crate) async fn run(ui: Rc<Ui>, identity: Identity, mut commands: UnboundedReceiver<Command>) {
    enum Tick {
        Event(Result<Event, mesh::Error>),
        Command(Option<Command>),
    }

    let mut runtime = Runtime {
        ui,
        identity,
        game: None,
    };
    let mut mesh: Option<DemoMesh> = None;

    loop {
        if mesh.is_none() {
            let Some(command) = commands.next().await else {
                break;
            };
            if let Command::Connect {
                signaling_url,
                room_id,
            } = command
            {
                runtime.ui.clear_error();
                runtime.ui.set_connection(false, "Connecting to signaling…");
                match runtime.connect(signaling_url, room_id).await {
                    Ok(joined) => {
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
            }
        };
        match tick {
            Tick::Event(event) => match event {
                Ok(event) => {
                    let result = if let Some(active_mesh) = mesh.as_mut() {
                        runtime.handle_mesh_event(active_mesh, event).await
                    } else {
                        Ok(())
                    };
                    if let Err(error) = result {
                        runtime.report_error(error);
                    }
                    runtime.render(mesh.as_ref());
                }
                Err(error) => {
                    runtime.ui.set_connection(false, "Mesh stopped");
                    runtime.report_error(format!("Mesh stopped: {error}"));
                    mesh = None;
                    runtime.game = None;
                    runtime.render(None);
                }
            },
            Tick::Command(command) => {
                let Some(command) = command else {
                    break;
                };
                let disconnected = if let Some(active_mesh) = mesh.as_mut() {
                    match runtime.handle_command(active_mesh, command).await {
                        Ok(disconnected) => disconnected,
                        Err(error) => {
                            runtime.report_error(error);
                            false
                        }
                    }
                } else {
                    false
                };
                if disconnected {
                    mesh = None;
                    runtime.game = None;
                    runtime.ui.set_connection(false, "Disconnected");
                    runtime.render(None);
                } else {
                    runtime.render(mesh.as_ref());
                }
            }
        }
    }
}

struct Runtime {
    ui: Rc<Ui>,
    identity: Identity,
    game: Option<Game>,
}

impl Runtime {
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
                Ok(true)
            }
            Command::StartGame => {
                self.start_game(mesh).await?;
                Ok(false)
            }
            Command::Vote => {
                self.cast_vote(mesh).await?;
                Ok(false)
            }
            Command::AddAction(action) => {
                self.add_action(mesh, action).await?;
                Ok(false)
            }
            Command::ToggleReady => {
                self.toggle_ready(mesh).await?;
                Ok(false)
            }
        }
    }

    async fn start_game(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        if self.game.is_some() {
            return Err("A game has already started in this browser.".to_owned());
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
            short_peer(local_peer)
        ));
        let effects = self.leadership_input(LeadershipInput::StartElection {
            candidate: local_peer,
        })?;
        self.apply_leadership_effects(mesh, effects).await?;
        if let Some(game) = self.game.as_mut() {
            game.local_voted = true;
        }
        Ok(())
    }

    async fn cast_vote(&mut self, mesh: &mut DemoMesh) -> Result<(), String> {
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| "Start a game before voting.".to_owned())?;
        let term = match game.machine.state() {
            LeadershipState::Voting { term, .. } => *term,
            _ => return Err("Wait for the candidate's ballot before voting.".to_owned()),
        };
        let candidate = game.candidate;
        let effects = self.leadership_input(LeadershipInput::CastVote { term, candidate })?;
        self.ui.log(format!(
            "Cast a vote for {} in term {term}.",
            short_peer(candidate)
        ));
        self.apply_leadership_effects(mesh, effects).await?;
        if let Some(game) = self.game.as_mut() {
            game.local_voted = true;
        }
        Ok(())
    }

    async fn add_action(&mut self, mesh: &mut DemoMesh, action: DemoAction) -> Result<(), String> {
        let local_peer = self.identity.peer_id();
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| "Start a game before adding actions.".to_owned())?;
        let (leader, term) = game
            .active_leader()
            .ok_or_else(|| "Actions require an active elected leader.".to_owned())?;
        if game.turn_window != TurnWindow::Open {
            return Err("This turn is closed to new actions.".to_owned());
        }
        let seat = game.local_seat(local_peer)?;
        let message = DemoMessage::ActionAdded {
            game_id: game.id.clone(),
            turn: game.turn_id,
            term,
            seat: seat.0,
            action,
        };
        if leader == local_peer {
            self.accept_action(mesh, local_peer, message).await
        } else {
            self.send_message(mesh, leader, &message).await?;
            self.ui.log("Submitted an action to the elected leader.");
            Ok(())
        }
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

    async fn handle_mesh_event(&mut self, mesh: &mut DemoMesh, event: Event) -> Result<(), String> {
        match &event {
            Event::Joined { peers } => self.ui.log(format!(
                "Mesh joined; {} remote peers are in the room.",
                peers.len()
            )),
            Event::PeerDirect(peer) => self.ui.log(format!(
                "Direct WebRTC link established: {}.",
                short_peer(*peer)
            )),
            Event::PeerRelayed(peer) => self.ui.log(format!(
                "Peer is reachable through the mesh: {}.",
                short_peer(*peer)
            )),
            Event::PeerUnreachable(peer) => self
                .ui
                .log(format!("Peer is unreachable: {}.", short_peer(*peer))),
            Event::TopologyUpdated(peer) => self.ui.log(format!(
                "Signed topology updated for {}.",
                short_peer(*peer)
            )),
            Event::TopologyStale(peer) => self.ui.log(format!(
                "Topology report expired for {}.",
                short_peer(*peer)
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
        Ok(())
    }

    async fn handle_demo_message(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        message: DemoMessage,
    ) -> Result<(), String> {
        match message {
            DemoMessage::GameStarted {
                game_id,
                roster,
                candidate,
                roster_epoch,
            } => self.receive_game_start(from, &game_id, &roster, &candidate, roster_epoch),
            DemoMessage::ActionAdded {
                game_id,
                turn,
                term,
                seat,
                action,
            } => {
                let message = DemoMessage::ActionAdded {
                    game_id,
                    turn,
                    term,
                    seat,
                    action,
                };
                self.accept_action(mesh, from, message).await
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
            DemoMessage::FinalLog {
                game_id,
                turn,
                term,
                seat,
                actions,
            } => {
                let message = DemoMessage::FinalLog {
                    game_id,
                    turn,
                    term,
                    seat,
                    actions,
                };
                self.receive_final_log(mesh, from, message).await
            }
            DemoMessage::TurnCertificate { body, signature } => {
                self.receive_certificate(from, body, &signature)
            }
        }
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
        self.ui.log(format!(
            "Game started with a locked {}-peer roster; candidate {}.",
            roster_text.len(),
            short_peer(candidate)
        ));
        Ok(())
    }

    async fn accept_action(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        message: DemoMessage,
    ) -> Result<(), String> {
        let DemoMessage::ActionAdded {
            game_id,
            turn,
            term,
            seat,
            action,
        } = message
        else {
            return Err("Expected an action message.".to_owned());
        };
        let local_peer = self.identity.peer_id();
        let (leader, active_term) = self
            .game
            .as_ref()
            .and_then(Game::active_leader)
            .ok_or_else(|| "Ignoring action because no leader is active.".to_owned())?;
        let mut forward = None;
        let game = self.game.as_mut().expect("active game checked");
        if game_id != game.id || turn != game.turn_id || term != active_term {
            return Err("Ignoring an action for a stale game, turn, or term.".to_owned());
        }
        if local_peer == leader {
            if game.turn_window != TurnWindow::Open {
                return Err("The leader rejected an action after turn closure.".to_owned());
            }
            let seat_id = SeatId(seat);
            let sender_seat = game
                .seats
                .get(&from)
                .copied()
                .ok_or_else(|| "Action sender is not in the game roster.".to_owned())?;
            if sender_seat != seat_id {
                return Err("Action sender does not match the claimed player seat.".to_owned());
            }
            game.actions
                .entry(seat_id)
                .or_default()
                .push(action.clone());
            self.ui.log(format!(
                "Accepted action from player {}: {}.",
                seat + 1,
                action.describe()
            ));
            let forwarded = DemoMessage::ActionAdded {
                game_id,
                turn,
                term,
                seat,
                action,
            };
            forward = Some((game.roster.clone(), forwarded));
        } else if from == leader {
            let seat_id = SeatId(seat);
            if !game.seats.values().any(|known| *known == seat_id) {
                return Err("Leader announced an action for an unknown seat.".to_owned());
            }
            game.actions
                .entry(seat_id)
                .or_default()
                .push(action.clone());
            self.ui.log(format!(
                "Player {} action: {}.",
                seat + 1,
                action.describe()
            ));
        } else {
            return Err("Ignoring an action not forwarded by the elected leader.".to_owned());
        }
        if let Some((roster, message)) = forward {
            self.broadcast(mesh, &roster, &message).await?;
        }
        Ok(())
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
        let local_peer = self.identity.peer_id();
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
            "Turn closing: {reason}. Submitting final action log."
        ));
        let seat = game.local_seat(local_peer)?;
        let actions = game.actions.get(&seat).cloned().unwrap_or_default();
        let final_log = DemoMessage::FinalLog {
            game_id: game.id.clone(),
            turn,
            term,
            seat: seat.0,
            actions,
        };
        if local_peer == leader {
            self.receive_final_log(mesh, local_peer, final_log).await
        } else {
            self.send_message(mesh, leader, &final_log).await?;
            Ok(())
        }
    }

    async fn receive_final_log(
        &mut self,
        mesh: &mut DemoMesh,
        from: PeerId,
        message: DemoMessage,
    ) -> Result<(), String> {
        let DemoMessage::FinalLog {
            game_id,
            turn,
            term,
            seat,
            actions,
        } = message
        else {
            return Err("Expected a final-log message.".to_owned());
        };
        let local_peer = self.identity.peer_id();
        let (leader, active_term) = self
            .game
            .as_ref()
            .and_then(Game::active_leader)
            .ok_or_else(|| "Final logs require an active leader.".to_owned())?;
        if local_peer != leader {
            return Err("Only the elected leader collects final logs.".to_owned());
        }
        let game = self.game.as_mut().expect("active game checked");
        if game_id != game.id || turn != game.turn_id || term != active_term {
            return Err("Ignoring a final log for a stale game, turn, or term.".to_owned());
        }
        let expected_seat = game
            .seats
            .get(&from)
            .copied()
            .ok_or_else(|| "Final-log sender is not in the game roster.".to_owned())?;
        if expected_seat != SeatId(seat) {
            return Err("Final-log sender does not match the claimed seat.".to_owned());
        }
        let actions = actions.iter().map(DemoAction::to_turn_action);
        let context = game.turn_context(active_term);
        let coordinator = game
            .coordinator
            .as_mut()
            .ok_or_else(|| "The leader has no turn coordinator.".to_owned())?;
        let effects = coordinator
            .handle(TurnInput::FinalLog(TurnLog::new(
                context,
                expected_seat,
                actions,
            )))
            .map_err(|error| error.to_string())?;
        self.ui
            .log(format!("Collected final log from player {}.", seat + 1));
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
        let signed_bytes = unsigned_certificate_bytes(&body).map_err(|error| error.to_string())?;
        if !Identity::verify_bytes(leader, &signed_bytes, signature) {
            return Err("Turn certificate has an invalid referee signature.".to_owned());
        }
        self.ui.log(format!(
            "Verified signed turn certificate with {} accepted actions.",
            body.accepted.len()
        ));
        game.advance_turn(body.result, local_peer)?;
        Ok(())
    }

    async fn apply_leadership_effects(
        &mut self,
        mesh: &mut DemoMesh,
        effects: Vec<LeadershipEffect>,
    ) -> Result<(), String> {
        let mut pending = VecDeque::from(effects);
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
                    let more = self.leadership_input(LeadershipInput::StoragePersisted(state))?;
                    pending.extend(more);
                }
                LeadershipEffect::SendTo { peer, payload } => {
                    mesh.send(peer, &payload).await.map_err(|error| {
                        format!("Could not send election message to {peer}: {error}")
                    })?;
                }
                LeadershipEffect::StateChanged(state) => {
                    self.ui.log(format!("Leadership state: {state:?}."));
                    if let LeadershipState::Active { referee, .. } = state {
                        let game = self
                            .game
                            .as_mut()
                            .ok_or_else(|| "Leadership activated without a game.".to_owned())?;
                        if !game.leadership_activated {
                            game.leadership_activated = true;
                            game.turn_window = TurnWindow::Open;
                        }
                        if referee == self.identity.peer_id() && game.coordinator.is_none() {
                            game.start_turn_reducer(self.identity.peer_id())?;
                        }
                    }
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
            }
        }
        Ok(())
    }

    async fn apply_turn_effects(
        &mut self,
        mesh: &mut DemoMesh,
        effects: Vec<TurnEffect<String>>,
    ) -> Result<(), String> {
        let mut pending = VecDeque::from(effects);
        while let Some(effect) = pending.pop_front() {
            match effect {
                TurnEffect::TurnClosing { context, reason } => {
                    let more = self.submit_final_log(mesh, context, reason).await?;
                    pending.extend(more);
                }
                TurnEffect::RequestAiLogs { .. } => {
                    return Err("The networking demo does not generate referee AI logs.".to_owned());
                }
                TurnEffect::ResolveTurn { context, logs } => {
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
                    let game = self.game.as_mut().expect("active game checked");
                    let coordinator = game
                        .coordinator
                        .as_mut()
                        .ok_or_else(|| "The leader has no turn coordinator.".to_owned())?;
                    let more = coordinator
                        .handle(TurnInput::Resolved(resolution))
                        .map_err(|error| error.to_string())?;
                    pending.extend(more);
                }
                TurnEffect::SignCertificate(body) => {
                    let unsigned = unsigned_from_body(
                        self.game.as_ref().ok_or_else(|| {
                            "Certificate signing requires an active game.".to_owned()
                        })?,
                        &body,
                    );
                    let signed_bytes =
                        unsigned_certificate_bytes(&unsigned).map_err(|error| error.to_string())?;
                    let signature = self.identity.sign_bytes(&signed_bytes);
                    let game = self.game.as_mut().expect("active game checked");
                    let coordinator = game
                        .coordinator
                        .as_mut()
                        .ok_or_else(|| "The leader has no turn coordinator.".to_owned())?;
                    let more = coordinator
                        .handle(TurnInput::CertificateSigned(signature))
                        .map_err(|error| error.to_string())?;
                    pending.extend(more);
                }
                TurnEffect::GossipCertificate(certificate) => {
                    let game = self
                        .game
                        .as_mut()
                        .ok_or_else(|| "Certificate gossip requires an active game.".to_owned())?;
                    let unsigned = unsigned_from_body(game, &certificate.body);
                    let roster = game.roster.clone();
                    self.broadcast(
                        mesh,
                        &roster,
                        &DemoMessage::TurnCertificate {
                            body: unsigned.clone(),
                            signature: certificate.signature,
                        },
                    )
                    .await?;
                    self.ui.log(format!(
                        "Gossiped a signed certificate for turn {}.",
                        unsigned.turn + 1
                    ));
                    let game = self.game.as_mut().expect("active game checked");
                    game.advance_turn(unsigned.result, self.identity.peer_id())?;
                }
            }
        }
        Ok(())
    }

    async fn submit_final_log(
        &mut self,
        mesh: &mut DemoMesh,
        context: TurnContext,
        reason: turnstate::TurnClosingReason,
    ) -> Result<Vec<TurnEffect<String>>, String> {
        let (roster, turn, term, game_id, seat, actions) = {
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
            let seat = game.local_seat(self.identity.peer_id())?;
            (
                game.roster.clone(),
                context.turn_id.0,
                term,
                game.id.clone(),
                seat,
                game.actions.get(&seat).cloned().unwrap_or_default(),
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
        let final_log = TurnLog::new(
            context,
            seat,
            actions.iter().map(DemoAction::to_turn_action),
        );
        let game = self.game.as_mut().expect("active game checked");
        let coordinator = game
            .coordinator
            .as_mut()
            .ok_or_else(|| "The leader has no turn coordinator.".to_owned())?;
        coordinator
            .handle(TurnInput::FinalLog(final_log))
            .map_err(|error| error.to_string())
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
        let game = self
            .game
            .as_mut()
            .ok_or_else(|| "Start a game before using leadership.".to_owned())?;
        game.machine
            .handle(input, &self.identity, &self.identity)
            .map_err(|error| error.to_string())
    }

    fn render(&self, mesh: Option<&DemoMesh>) {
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
            if let Err(error) =
                self.ui
                    .render_network(self.identity.peer_id(), &peers, &edges, &routes, &topology)
            {
                self.report_error(format!("Could not render mesh topology: {error:?}"));
            }
        } else if let Err(error) =
            self.ui
                .render_network(self.identity.peer_id(), &peers, &edges, &routes, &topology)
        {
            self.report_error(format!("Could not render mesh topology: {error:?}"));
        }
        let Some(game) = self.game.as_ref() else {
            let controls = if mesh.is_some() {
                GameControls::StartGame
            } else {
                GameControls::Disabled
            };
            if let Err(error) = self.ui.render_game(&GameView {
                leadership: "No game started",
                candidate: "Candidate: —",
                roster: "The game roster is fixed when a game starts.",
                turn: "Waiting for an elected leader",
                controls,
                ready_label: "Ready for next turn",
                actions: &[],
            }) {
                self.report_error(format!("Could not render game state: {error:?}"));
            }
            return;
        };
        let local_peer = self.identity.peer_id();
        let can_vote =
            !game.local_voted && matches!(game.machine.state(), LeadershipState::Voting { .. });
        let is_active = game.active_leader().is_some();
        let candidate = format!("Candidate: {}", short_peer(game.candidate));
        let roster = format!(
            "{} players · fixed roster epoch {}",
            game.roster.len(),
            game.roster_epoch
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
        let leadership = game.leadership_description();
        let actions = game.action_descriptions();
        if let Err(error) = self.ui.render_game(&GameView {
            leadership: &leadership,
            candidate: &candidate,
            roster: &roster,
            turn: &turn,
            controls,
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

fn unsigned_from_body(game: &Game, body: &CertificateBody<String>) -> UnsignedCertificate {
    UnsignedCertificate {
        game_id: game.id.clone(),
        turn: body.context.turn_id.0,
        term: body.context.leadership_term.0,
        previous_turn: body.previous_turn.map(|turn| turn.0),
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
    }
}

fn short_peer(peer: PeerId) -> String {
    peer.to_string().chars().take(8).collect()
}

fn js_error(error: &JsValue) -> String {
    error
        .as_string()
        .unwrap_or_else(|| "browser API returned an unknown error".to_owned())
}
