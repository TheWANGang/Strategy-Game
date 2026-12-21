//! Initial game setup and restoration of leadership state.

use super::{
    BTreeMap, ClientAuth, ClientCodec, ClientError, ClientEvent, ClientMessage, ClientTask, Clock,
    Game, LeadershipGameId, LeadershipInput, LeadershipMachine, LeadershipState, LeadershipStore,
    PersistedState, Roster, SeatId, Transport, TurnCoordinator, TurnId,
    referee_restored_signing_bytes,
};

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
