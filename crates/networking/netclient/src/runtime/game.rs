//! Initial game setup and restoration of leadership state.

use super::{
    Action, BTreeMap, ClientAuth, ClientCodec, ClientError, ClientEvent, ClientMessage, ClientTask,
    Clock, Game, LeadershipGameId, LeadershipInput, LeadershipMachine, LeadershipState,
    LeadershipStore, MeshAuthSigner, MeshAuthVerifier, MeshEvent, PersistedState, Roster, SeatId,
    SignedActionBatch, SignedCertificate, Transport, TurnContext, TurnCoordinator, TurnId,
    referee_restored_signing_bytes,
};
use crate::RestoredGameState;
use turnstate::ResolvedAction;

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
    /// Create the initial roster and begin the initial leadership election.
    pub(super) async fn start_game(
        &mut self,
        game_id: LeadershipGameId,
    ) -> Result<Roster, ClientError> {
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

    /// Restore a complete, application-verified game checkpoint.
    #[allow(clippy::too_many_lines)] // Validate the full checkpoint before installing any state.
    pub(super) async fn restore_game_state(
        &mut self,
        state: RestoredGameState<K::Action, K::TurnResult>,
    ) -> Result<(), ClientError>
    where
        K::Action: Clone + Ord,
        K::TurnResult: Clone,
    {
        if self.game.is_some() {
            return Err(ClientError::message(
                "cannot restore a game while another game is active",
            ));
        }
        let (referee, term) = validate_restored_state(&self.auth, &self.codec, &state)?;
        let local_peer = self.mesh.local_id();
        let (seats, local_seat) = restored_seats(&state, local_peer)?;
        let id = LeadershipGameId::new(state.game_id.clone()).map_err(ClientError::new)?;
        let persisted = self
            .storage
            .load(&id, state.roster.epoch())
            .map_err(ClientError::new)?
            .unwrap_or_else(|| PersistedState::new(id.clone(), state.roster.epoch(), 0, None));
        if persisted.highest_term() > state.term
            || (persisted.highest_term() == state.term
                && persisted
                    .voted_for()
                    .is_some_and(|candidate| candidate != state.referee))
        {
            return Err(ClientError::message(
                "restored leadership conflicts with the persisted election vote",
            ));
        }
        let mut machine = LeadershipMachine::new(
            id.clone(),
            local_peer,
            state.roster.clone(),
            state
                .current_leadership_proof
                .is_none()
                .then_some(state.referee),
            if state.current_leadership_proof.is_none() {
                state.term
            } else {
                0
            },
            persisted,
        )
        .map_err(ClientError::new)?;
        let verifier = MeshAuthVerifier(self.auth.clone());
        if let Some(proof) = &state.current_leadership_proof {
            let (referee, term) = machine
                .restore_active_proof(proof, &verifier)
                .map_err(ClientError::new)?;
            if referee != state.referee || term != state.term {
                return Err(ClientError::message(
                    "restored leadership proof does not match the checkpoint",
                ));
            }
        }
        let unreachable_referee = referee != local_peer
            && !self
                .mesh
                .status(referee)
                .is_some_and(mesh::PeerStatus::can_send);
        let leadership_effects = if unreachable_referee {
            let signer = MeshAuthSigner(self.auth.clone());
            machine
                .handle(
                    LeadershipInput::MeshEvent(MeshEvent::PeerUnreachable(referee)),
                    &signer,
                    &verifier,
                )
                .map_err(ClientError::new)?
        } else {
            Vec::new()
        };
        let leadership = machine.state().clone();

        let (checkpoint, local_ready_revision) = restore_coordinator(&state, &seats, local_seat)?;
        let pending_signed_batches = state
            .pending_signed_batches
            .iter()
            .map(|batch| (batch.batch.seat, batch.clone()))
            .collect::<BTreeMap<_, _>>();
        self.game = Some(Game {
            id,
            roster: state.roster.clone(),
            seats,
            machine,
            turn_id: state.turn_id.0,
            previous_turn: state.previous_turn,
            coordinator: checkpoint,
            local_ready_revision,
            last_certificate: None,
            signed_batches: pending_signed_batches,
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
            view.roster = Some(state.roster);
            view.seat_assignments = self.game.as_ref().map_or_else(Vec::new, |game| {
                game.seats
                    .iter()
                    .map(|(peer, seat)| (*peer, *seat))
                    .collect()
            });
            view.local_seat = local_seat;
            view.turn_id = Some(state.turn_id);
            view.leadership = Some(leadership.clone());
        }
        if leadership_effects.is_empty() {
            self.emit(ClientEvent::LeadershipChanged(leadership))
                .await?;
        } else {
            self.handle_leadership_effects(leadership_effects).await?;
        }
        self.start_turn_if_needed()?;
        self.refresh_turn_view().await?;
        self.resume_restored_turn().await?;
        if referee == local_peer {
            let statement = referee_restored_signing_bytes(&state.game_id, term)?;
            let signature = self.auth.sign(&statement).map_err(ClientError::new)?;
            self.broadcast_message(ClientMessage::RefereeRestored {
                game_id: state.game_id,
                term,
                signature,
            })
            .await?;
        }
        Ok(())
    }

    /// Initialize local reducer, storage, seat, and view state for a roster.
    pub(super) fn install_game(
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
            signed_batches: BTreeMap::new(),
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
            view.seat_assignments = self.game.as_ref().map_or_else(Vec::new, |game| {
                game.seats
                    .iter()
                    .map(|(peer, seat)| (*peer, *seat))
                    .collect()
            });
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

    /// Initialize a newly admitted peer from its certified roster and turn boundary.
    pub(super) fn install_admitted_game(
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
            signed_batches: BTreeMap::new(),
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
            view.seat_assignments = self.game.as_ref().map_or_else(Vec::new, |game| {
                game.seats
                    .iter()
                    .map(|(peer, seat)| (*peer, *seat))
                    .collect()
            });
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

    /// Resume local referee authority after the application restores game state.
    pub(super) async fn confirm_state_restored(&mut self) -> Result<(), ClientError> {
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

    /// Create the active turn coordinator when local leadership permits it.
    pub(super) fn start_turn_if_needed(&mut self) -> Result<(), ClientError> {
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
}

fn restored_seats<A, R>(
    state: &RestoredGameState<A, R>,
    local_peer: mesh::PeerId,
) -> Result<(BTreeMap<mesh::PeerId, SeatId>, Option<SeatId>), ClientError> {
    let seats = restored_seat_assignments(state)?;
    if !state.roster.contains(local_peer) {
        return Err(ClientError::message("restored roster omits the local peer"));
    }
    let local_seat = seats.get(&local_peer).copied();
    Ok((seats, local_seat))
}

fn restored_seat_assignments<A, R>(
    state: &RestoredGameState<A, R>,
) -> Result<BTreeMap<mesh::PeerId, SeatId>, ClientError> {
    if !state.roster.contains(state.referee) {
        return Err(ClientError::message(
            "restored roster omits the active referee",
        ));
    }
    if state.seat_assignments.len() != state.roster.len() {
        return Err(ClientError::message(
            "restored seat assignments do not cover the roster",
        ));
    }
    let mut seats = BTreeMap::new();
    let mut assigned_seats = std::collections::BTreeSet::new();
    for &(peer, seat) in &state.seat_assignments {
        if !state.roster.contains(peer)
            || seats.insert(peer, seat).is_some()
            || !assigned_seats.insert(seat)
        {
            return Err(ClientError::message(
                "restored seat assignments contain an invalid or duplicate entry",
            ));
        }
    }
    if assigned_seats
        .iter()
        .enumerate()
        .any(|(index, seat)| u32::try_from(index) != Ok(seat.0))
    {
        return Err(ClientError::message(
            "restored seats must be contiguous and start at zero",
        ));
    }
    Ok(seats)
}

pub(super) fn validate_restored_state<A, C>(
    auth: &A,
    codec: &C,
    state: &RestoredGameState<C::Action, C::TurnResult>,
) -> Result<(mesh::PeerId, u64), ClientError>
where
    A: ClientAuth + Clone,
    C: ClientCodec,
    C::Action: Clone + Ord,
    C::TurnResult: Clone,
{
    if state.game_id.is_empty() || state.game_id.len() > 256 || state.term == 0 {
        return Err(ClientError::message(
            "restored game has invalid identity or leadership fields",
        ));
    }
    if state.turn_id.0.checked_sub(1) != state.previous_turn.map(|turn| turn.0) {
        return Err(ClientError::message(
            "restored game has inconsistent previous-turn state",
        ));
    }
    restored_seat_assignments(state)?;
    let leadership = validate_restored_history(auth, codec, state)?;
    validate_pending_signed_batches(auth, codec, state)?;
    Ok(leadership)
}

#[allow(clippy::too_many_lines)] // Validate one signed chain before installing restored state.
fn validate_restored_history<A, C>(
    auth: &A,
    codec: &C,
    state: &RestoredGameState<C::Action, C::TurnResult>,
) -> Result<(mesh::PeerId, u64), ClientError>
where
    A: ClientAuth + Clone,
    C: ClientCodec,
    C::Action: Clone + Ord,
    C::TurnResult: Clone,
{
    let game_id = LeadershipGameId::new(state.game_id.clone()).map_err(ClientError::new)?;
    let verifier = MeshAuthVerifier(auth.clone());
    let (mut referee, mut term) = LeadershipMachine::verify_active_proof(
        &game_id,
        &state.initial_roster,
        &state.initial_leadership_proof,
        &verifier,
    )
    .map_err(ClientError::new)?;
    let mut roster = state.initial_roster.clone();
    let mut seats = roster
        .members()
        .enumerate()
        .map(|(index, peer)| {
            u32::try_from(index)
                .map(|seat| (peer, SeatId(seat)))
                .map_err(ClientError::new)
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let mut expected_turn = 0_u64;
    let mut previous_turn = None;

    for record in &state.history {
        let body = &record.certificate.body;
        if body.context.game_id.as_bytes() != state.game_id
            || body.context.turn_id.0 != expected_turn
            || body.previous_turn != previous_turn
        {
            return Err(ClientError::message(
                "restored signed history has a game or turn continuity gap",
            ));
        }
        if let Some(proof) = &record.leadership_proof {
            let (proven_referee, proven_term) =
                LeadershipMachine::verify_active_proof(&game_id, &roster, proof, &verifier)
                    .map_err(ClientError::new)?;
            if proven_term < term || (proven_term == term && proven_referee != referee) {
                return Err(ClientError::message(
                    "restored turn history contains stale or conflicting leadership",
                ));
            }
            referee = proven_referee;
            term = proven_term;
        }
        if body.context.leadership_term.0 != term {
            return Err(ClientError::message(
                "restored turn certificate does not match its leadership term",
            ));
        }
        let certificate_bytes = codec
            .turn_certificate_signing_bytes(body)
            .map_err(ClientError::new)?;
        if !auth
            .verify(referee, &certificate_bytes, &record.certificate.signature)
            .map_err(ClientError::new)?
        {
            return Err(ClientError::message(
                "restored turn certificate has an invalid referee signature",
            ));
        }

        validate_history_batches(
            auth,
            codec,
            &record.signed_batches,
            &body.accepted_actions,
            &seats,
            &body.context,
        )?;
        validate_history_roster_change(
            auth,
            codec,
            &verifier,
            referee,
            term,
            &game_id,
            &body.context,
            &record.certificate,
            record.roster_change.as_ref(),
            record.roster_change_signature.as_deref(),
            &mut roster,
            &mut seats,
        )?;
        previous_turn = Some(body.context.turn_id);
        expected_turn = expected_turn
            .checked_add(1)
            .ok_or_else(|| ClientError::message("restored turn history is too long"))?;
    }

    if expected_turn != state.turn_id.0
        || previous_turn != state.previous_turn
        || roster != state.roster
        || seats != state.seat_assignments.iter().copied().collect()
    {
        return Err(ClientError::message(
            "restored history does not produce the checkpoint roster and turn",
        ));
    }
    if let Some(proof) = &state.current_leadership_proof {
        let (proven_referee, proven_term) =
            LeadershipMachine::verify_active_proof(&game_id, &roster, proof, &verifier)
                .map_err(ClientError::new)?;
        if proven_referee != state.referee || proven_term != state.term || proven_term < term {
            return Err(ClientError::message(
                "current leadership proof conflicts with restored signed history",
            ));
        }
        if proven_term == term && proven_referee != referee {
            return Err(ClientError::message(
                "current leadership proof conflicts with the last historical referee",
            ));
        }
    } else if referee != state.referee || term != state.term {
        return Err(ClientError::message(
            "restored current leadership is not established by its signed history",
        ));
    }
    Ok((state.referee, state.term))
}

pub(super) fn validate_history_batches<A, C>(
    auth: &A,
    codec: &C,
    batches: &[SignedActionBatch<C::Action>],
    accepted_actions: &[ResolvedAction<C::Action>],
    seats: &BTreeMap<mesh::PeerId, SeatId>,
    context: &TurnContext,
) -> Result<(), ClientError>
where
    A: ClientAuth,
    C: ClientCodec,
    C::Action: Clone + Ord,
{
    let mut by_seat = BTreeMap::new();
    for batch in batches {
        // A replacement referee may finish a turn using batches signed earlier in that turn.
        if batch.batch.context.game_id != context.game_id
            || batch.batch.context.turn_id != context.turn_id
            || batch.batch.context.leadership_term > context.leadership_term
            || seats.values().all(|seat| *seat != batch.batch.seat)
            || by_seat.insert(batch.batch.seat, batch).is_some()
        {
            return Err(ClientError::message(
                "signed action batch has invalid context or seat",
            ));
        }
        let peer = seats
            .iter()
            .find_map(|(peer, seat)| (*seat == batch.batch.seat).then_some(*peer))
            .ok_or_else(|| ClientError::message("signed action batch names an unknown seat"))?;
        let statement = codec
            .action_batch_signing_bytes(&batch.batch)
            .map_err(ClientError::new)?;
        if !auth
            .verify(peer, &statement, &batch.signature)
            .map_err(ClientError::new)?
        {
            return Err(ClientError::message(
                "signed action batch has an invalid player signature",
            ));
        }
    }
    let mut matched_actions = BTreeMap::<SeatId, usize>::new();
    for action in accepted_actions
        .iter()
        .filter(|action| action.origin == super::ActionOrigin::Player)
    {
        let Action::Custom(action_value) = &action.action else {
            return Err(ClientError::message(
                "player action is not covered by a custom signed batch",
            ));
        };
        let batch = by_seat
            .get(&action.seat)
            .ok_or_else(|| ClientError::message("player action has no signed action batch"))?;
        let next_index = matched_actions.entry(action.seat).or_default();
        let Some(offset) = batch.batch.actions[*next_index..]
            .iter()
            .position(|candidate| candidate == action_value)
        else {
            return Err(ClientError::message(
                "player actions are not covered by their signed batch",
            ));
        };
        *next_index += offset + 1;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)] // Validate one exact roster boundary.
fn validate_history_roster_change<A, C>(
    auth: &A,
    codec: &C,
    verifier: &MeshAuthVerifier<A>,
    referee: mesh::PeerId,
    term: u64,
    game_id: &LeadershipGameId,
    context: &TurnContext,
    certificate: &SignedCertificate<C::TurnResult, C::Action>,
    committed: Option<&crate::CommittedRosterChange>,
    signature: Option<&[u8]>,
    roster: &mut Roster,
    seats: &mut BTreeMap<mesh::PeerId, SeatId>,
) -> Result<(), ClientError>
where
    A: ClientAuth + Clone,
    C: ClientCodec,
{
    match (committed, signature) {
        (None, None) => return Ok(()),
        (Some(committed), Some(signature)) => {
            let proposal = &committed.proposal;
            if proposal.game_id != game_id.as_bytes()
                || proposal.old_roster != *roster
                || proposal.proposer != referee
                || proposal.leadership_term != term
                || proposal.new_roster.epoch() != roster.epoch().saturating_add(1)
                || proposal.new_roster.len() != roster.len() + 1
                || !roster
                    .members()
                    .all(|peer| proposal.new_roster.contains(peer))
                || !proposal.new_roster.contains(proposal.added_peer)
                || roster.contains(proposal.added_peer)
                || proposal.seat_assignments.len() != proposal.new_roster.len()
            {
                return Err(ClientError::message(
                    "restored roster transition does not extend its previous roster",
                ));
            }
            let proposal_statement = super::roster_proposal_signing_bytes(proposal)?;
            if !auth
                .verify(
                    proposal.proposer,
                    &proposal_statement,
                    &proposal.proposer_signature,
                )
                .map_err(ClientError::new)?
            {
                return Err(ClientError::message(
                    "restored roster proposal has an invalid referee signature",
                ));
            }
            let roster_certificate = &committed.certificate;
            if roster_certificate.game_id().as_bytes() != game_id.as_bytes()
                || roster_certificate.proposer() != proposal.proposer
                || roster_certificate.added_peer() != proposal.added_peer
                || roster_certificate.old_roster() != &proposal.old_roster
                || roster_certificate.new_roster() != &proposal.new_roster
            {
                return Err(ClientError::message(
                    "restored roster certificate does not match its proposal",
                ));
            }
            roster_certificate
                .verify(verifier)
                .map_err(ClientError::new)?;
            let turn_statement = codec
                .turn_certificate_signing_bytes(&certificate.body)
                .map_err(ClientError::new)?;
            let boundary_statement = super::roster_boundary_signing_bytes(
                &turn_statement,
                &certificate.signature,
                committed,
            )?;
            if !auth
                .verify(referee, &boundary_statement, signature)
                .map_err(ClientError::new)?
            {
                return Err(ClientError::message(
                    "restored roster boundary has an invalid referee signature",
                ));
            }
            if context.game_id != certificate.body.context.game_id
                || context.turn_id != certificate.body.context.turn_id
            {
                return Err(ClientError::message(
                    "restored roster boundary is attached to a different turn",
                ));
            }
            let new_seats = proposal
                .seat_assignments
                .iter()
                .copied()
                .collect::<BTreeMap<_, _>>();
            if new_seats.len() != proposal.seat_assignments.len()
                || new_seats.len() != proposal.new_roster.len()
                || seats
                    .iter()
                    .any(|(peer, seat)| new_seats.get(peer) != Some(seat))
                || proposal
                    .new_roster
                    .members()
                    .any(|peer| !new_seats.contains_key(&peer))
                || new_seats
                    .values()
                    .map(|seat| seat.0)
                    .collect::<std::collections::BTreeSet<_>>()
                    .iter()
                    .copied()
                    .enumerate()
                    .any(|(expected, actual)| u32::try_from(expected).ok() != Some(actual))
            {
                return Err(ClientError::message(
                    "restored roster transition has invalid seat assignments",
                ));
            }
            *roster = proposal.new_roster.clone();
            *seats = new_seats;
        }
        _ => {
            return Err(ClientError::message(
                "restored roster transition is missing its boundary signature",
            ));
        }
    }
    Ok(())
}

fn validate_pending_signed_batches<A, C>(
    auth: &A,
    codec: &C,
    state: &RestoredGameState<C::Action, C::TurnResult>,
) -> Result<(), ClientError>
where
    A: ClientAuth,
    C: ClientCodec,
    C::Action: Clone + Ord,
{
    let Some(checkpoint) = &state.turn_checkpoint else {
        return if state.pending_signed_batches.is_empty() {
            Ok(())
        } else {
            Err(ClientError::message(
                "restored game has signed batches without an active turn",
            ))
        };
    };
    let logs = checkpoint
        .logs
        .iter()
        .flat_map(|log| {
            log.entries.iter().map(|entry| ResolvedAction {
                seat: log.seat,
                origin: log.origin,
                action: entry.action.clone(),
            })
        })
        .collect::<Vec<_>>();
    let seats = state
        .seat_assignments
        .iter()
        .copied()
        .collect::<BTreeMap<_, _>>();
    validate_history_batches(
        auth,
        codec,
        &state.pending_signed_batches,
        &logs,
        &seats,
        &checkpoint.context,
    )?;
    let logged_player_seats = checkpoint
        .logs
        .iter()
        .filter_map(|log| (log.origin == super::ActionOrigin::Player).then_some(log.seat))
        .collect::<std::collections::BTreeSet<_>>();
    let signed_player_seats = state
        .pending_signed_batches
        .iter()
        .map(|batch| batch.batch.seat)
        .collect::<std::collections::BTreeSet<_>>();
    if logged_player_seats != signed_player_seats {
        return Err(ClientError::message(
            "restored signed batches do not match the collected player logs",
        ));
    }
    Ok(())
}

fn restore_coordinator<A, R>(
    state: &RestoredGameState<A, R>,
    seats: &BTreeMap<mesh::PeerId, SeatId>,
    local_seat: Option<SeatId>,
) -> Result<(Option<TurnCoordinator<R, A>>, u64), ClientError>
where
    A: Clone + Ord,
    R: Clone,
{
    let checkpoint = state
        .turn_checkpoint
        .clone()
        .map(|checkpoint| {
            if checkpoint.context.turn_id != state.turn_id
                || checkpoint.previous_turn != state.previous_turn
            {
                return Err(ClientError::message(
                    "restored turn reducer does not match game turn continuity",
                ));
            }
            let participants = seats.values().copied().collect::<Vec<_>>();
            let checkpoint = super::turns::normalize_turn_checkpoint(
                checkpoint,
                &state.game_id,
                state.term,
                &participants,
            )?;
            TurnCoordinator::restore(checkpoint).map_err(ClientError::new)
        })
        .transpose()?;
    let local_ready_revision = checkpoint
        .as_ref()
        .and_then(|coordinator| {
            coordinator
                .checkpoint()
                .readiness
                .iter()
                .find_map(|(seat, revision, _)| (*seat == local_seat?).then_some(*revision))
        })
        .unwrap_or_default();
    Ok((checkpoint, local_ready_revision))
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use crate::{ActionBatch, ClientMessageFor};

    struct TestAuth;

    impl ClientAuth for TestAuth {
        type Error = std::convert::Infallible;

        fn peer_id(&self) -> mesh::PeerId {
            peer(1)
        }

        fn sign(&self, statement: &[u8]) -> Result<Vec<u8>, Self::Error> {
            Ok(statement.to_vec())
        }

        fn verify(
            &self,
            _peer: mesh::PeerId,
            statement: &[u8],
            signature: &[u8],
        ) -> Result<bool, Self::Error> {
            Ok(statement == signature)
        }
    }

    struct TestCodec;

    impl ClientCodec for TestCodec {
        type Action = String;
        type NonLoggedEvent = String;
        type TurnResult = String;
        type Error = std::convert::Infallible;

        fn encode(&self, _message: &ClientMessageFor<Self>) -> Result<Vec<u8>, Self::Error> {
            Ok(Vec::new())
        }

        fn decode(&self, _bytes: &[u8]) -> Result<ClientMessageFor<Self>, Self::Error> {
            Ok(ClientMessage::NonLogged(String::new()))
        }

        fn action_batch_signing_bytes(
            &self,
            batch: &ActionBatch<Self::Action>,
        ) -> Result<Vec<u8>, Self::Error> {
            Ok(format!("{batch:?}").into_bytes())
        }

        fn turn_certificate_signing_bytes(
            &self,
            body: &turnstate::CertificateBody<Self::TurnResult, Self::Action>,
        ) -> Result<Vec<u8>, Self::Error> {
            Ok(format!("{body:?}").into_bytes())
        }
    }

    fn peer(value: u8) -> mesh::PeerId {
        mesh::PeerId::from([value; 32])
    }

    fn state(assignments: Vec<(mesh::PeerId, SeatId)>) -> RestoredGameState<String, String> {
        RestoredGameState {
            game_id: b"recovery-test".to_vec(),
            initial_roster: Roster::new(1, [peer(1), peer(2)]).expect("roster"),
            initial_leadership_proof: Vec::new(),
            history: Vec::new(),
            roster: Roster::new(1, [peer(1), peer(2)]).expect("roster"),
            seat_assignments: assignments,
            referee: peer(1),
            term: 1,
            turn_id: TurnId(0),
            previous_turn: None,
            pending_signed_batches: Vec::new(),
            current_leadership_proof: None,
            turn_checkpoint: None,
        }
    }

    #[test]
    fn restored_seats_preserve_explicit_peer_to_seat_mapping() {
        let state = state(vec![(peer(2), SeatId(0)), (peer(1), SeatId(1))]);

        let (seats, local_seat) = restored_seats(&state, peer(1)).expect("valid seat mapping");

        assert_eq!(seats.get(&peer(2)), Some(&SeatId(0)));
        assert_eq!(local_seat, Some(SeatId(1)));
    }

    #[test]
    fn restored_seats_reject_duplicates_and_gaps() {
        for assignments in [
            vec![(peer(1), SeatId(0)), (peer(2), SeatId(0))],
            vec![(peer(1), SeatId(0)), (peer(2), SeatId(2))],
        ] {
            assert!(restored_seats(&state(assignments), peer(1)).is_err());
        }
    }

    #[test]
    fn signed_history_batches_must_authenticate_and_match_player_actions() {
        let codec = TestCodec;
        let auth = TestAuth;
        let context = TurnContext {
            game_id: turnstate::GameId::new(b"recovery-test".to_vec()),
            turn_id: TurnId(0),
            leadership_term: super::super::LeadershipTerm(1),
        };
        let batch = ActionBatch {
            context: context.clone(),
            seat: SeatId(0),
            actions: vec!["build".to_owned(), "rejected".to_owned()],
        };
        let signed_batch = SignedActionBatch {
            signature: codec
                .action_batch_signing_bytes(&batch)
                .expect("encode batch"),
            batch,
        };
        let seats = BTreeMap::from([(peer(1), SeatId(0))]);
        let accepted = [ResolvedAction {
            seat: SeatId(0),
            origin: super::super::ActionOrigin::Player,
            action: Action::Custom("build".to_owned()),
        }];

        validate_history_batches(
            &auth,
            &codec,
            std::slice::from_ref(&signed_batch),
            &accepted,
            &seats,
            &context,
        )
        .expect("valid batch history");

        let mut later_context = context.clone();
        later_context.leadership_term = super::super::LeadershipTerm(2);
        validate_history_batches(
            &auth,
            &codec,
            std::slice::from_ref(&signed_batch),
            &accepted,
            &seats,
            &later_context,
        )
        .expect("earlier-term batch remains valid for the same turn");

        let mut invalid_signature = signed_batch.clone();
        invalid_signature.signature.push(0);
        assert!(
            validate_history_batches(
                &auth,
                &codec,
                &[invalid_signature],
                &accepted,
                &seats,
                &context,
            )
            .is_err()
        );

        let changed_action = [ResolvedAction {
            seat: SeatId(0),
            origin: super::super::ActionOrigin::Player,
            action: Action::Custom("different".to_owned()),
        }];
        assert!(
            validate_history_batches(
                &auth,
                &codec,
                std::slice::from_ref(&signed_batch),
                &changed_action,
                &seats,
                &context,
            )
            .is_err()
        );

        let mut future_batch = signed_batch.clone();
        future_batch.batch.context.leadership_term = super::super::LeadershipTerm(3);
        future_batch.signature = codec
            .action_batch_signing_bytes(&future_batch.batch)
            .expect("encode future-term batch");
        assert!(
            validate_history_batches(
                &auth,
                &codec,
                &[future_batch],
                &accepted,
                &seats,
                &later_context,
            )
            .is_err()
        );
    }
}
