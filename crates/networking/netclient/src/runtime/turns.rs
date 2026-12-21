//! Turn lifecycle, action submission, readiness, and resolution.

use super::{
    Action, ActionBatch, ActionOrigin, ClientAuth, ClientCodec, ClientError, ClientEvent,
    ClientMessage, ClientTask, Clock, LeadershipState, LeadershipStore, LogEntry, PeerId,
    ReadyUpdate, SignedActionBatch, SignedCertificate, Transport, TurnCoordinator,
    TurnCoordinatorCheckpoint, TurnEffect, TurnId, TurnInput, TurnLog, TurnPhase, TurnResolution,
    TurnStatus, VecDeque, roster_boundary_signing_bytes,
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
    /// Validate and sign the local player's ordered action batch.
    ///
    /// Signing is valid while the turn is open or while the reducer is
    /// collecting final logs after turn close.
    pub(super) fn sign_action_batch(
        &self,
        batch: ActionBatch<K::Action>,
    ) -> Result<SignedActionBatch<K::Action>, ClientError> {
        self.validate_action_batch(&batch)?;
        let statement = self
            .codec
            .action_batch_signing_bytes(&batch)
            .map_err(ClientError::new)?;
        let signature = self.auth.sign(&statement).map_err(ClientError::new)?;
        Ok(SignedActionBatch { batch, signature })
    }

    /// Check that an action batch belongs to the local seat and active turn.
    pub(super) fn validate_action_batch(
        &self,
        batch: &ActionBatch<K::Action>,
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
        if !action_batch_phase_is_valid(phase) {
            return Err(ClientError::message(
                "action batches can only be signed during an open turn or final-log collection",
            ));
        }
        Ok(())
    }

    /// Submit a locally signed final action batch to the active referee.
    pub(super) async fn broadcast_signed_actions(
        &mut self,
        signed: SignedActionBatch<K::Action>,
    ) -> Result<(), ClientError> {
        self.validate_action_batch(&signed.batch)?;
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

    /// Verify, relay, and collect a roster member's final signed action batch.
    pub(super) async fn accept_signed_batch(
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
        self.game
            .as_mut()
            .ok_or_else(|| ClientError::message("no game is active"))?
            .signed_batches
            .insert(signed.batch.seat, signed.clone());
        self.emit(ClientEvent::SignedActionsReceived(signed.clone()))
            .await?;
        let turn_log = TurnLog::new(
            signed.batch.context,
            signed.batch.seat,
            signed.batch.actions.into_iter().map(Action::Custom),
        );
        self.handle_turn_input(TurnInput::FinalLog(turn_log)).await
    }

    /// Publish the local seat's next ready or unready revision.
    pub(super) async fn set_ready(&mut self, ready: bool) -> Result<(), ClientError> {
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

    /// Close action entry when the application's turn timer expires.
    pub(super) async fn expire_turn_timer(&mut self) -> Result<(), ClientError> {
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

    /// Notify the turn reducer that final-log collection has expired.
    pub(super) async fn expire_log_collection(&mut self) -> Result<(), ClientError> {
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

    /// Submit the referee-generated final log for a missing seat.
    pub(super) async fn submit_ai_log(
        &mut self,
        batch: ActionBatch<K::Action>,
    ) -> Result<(), ClientError> {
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

    /// Validate, relay, and apply one seat readiness update.
    pub(super) async fn handle_ready_update(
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

    /// Submit the application-validated resolution for the active turn.
    pub(super) async fn resolve_turn(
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

    /// Apply one turn-reducer input and publish resulting state and effects.
    pub(super) async fn handle_turn_input(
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

    /// Restore application-verified turn reducer state before the local turn
    /// has accepted any readiness updates or action logs.
    pub(super) async fn restore_turn_checkpoint(
        &mut self,
        mut checkpoint: TurnCoordinatorCheckpoint<K::TurnResult, K::Action>,
        signed_batches: Vec<SignedActionBatch<K::Action>>,
    ) -> Result<(), ClientError>
    where
        K::Action: Clone + Ord,
        K::TurnResult: Clone,
    {
        let local_peer = self.mesh.local_id();
        let (game_id, term, participants, local_seat, seats) = {
            let game = self
                .game
                .as_ref()
                .ok_or_else(|| ClientError::message("no game is active"))?;
            let term = match game.machine.state() {
                LeadershipState::Active { term, .. }
                | LeadershipState::Paused { term, .. }
                | LeadershipState::ElectedAwaitingActivation { term, .. } => *term,
                LeadershipState::AwaitingInitialElection | LeadershipState::Voting { .. } => {
                    return Err(ClientError::message(
                        "turn state cannot be restored during an election",
                    ));
                }
            };
            let participants = game.seats.values().copied().collect::<Vec<_>>();
            let local_seat = game.seat(local_peer);
            let seats = game.seats.clone();
            if let Some(coordinator) = &game.coordinator {
                let current = coordinator.checkpoint();
                if current.phase != TurnPhase::Open
                    || !current.readiness.is_empty()
                    || !current.logs.is_empty()
                {
                    return Err(ClientError::message(
                        "cannot replace a turn reducer that has already advanced",
                    ));
                }
            }
            (
                game.id.as_bytes().to_vec(),
                term,
                participants,
                local_seat,
                seats,
            )
        };

        let logged_actions = checkpoint
            .logs
            .iter()
            .flat_map(|log| {
                log.entries.iter().map(|entry| turnstate::ResolvedAction {
                    seat: log.seat,
                    origin: log.origin,
                    action: entry.action.clone(),
                })
            })
            .collect::<Vec<_>>();
        super::game::validate_history_batches(
            &self.auth,
            &self.codec,
            &signed_batches,
            &logged_actions,
            &seats,
            &checkpoint.context,
        )?;
        let logged_player_seats = checkpoint
            .logs
            .iter()
            .filter_map(|log| (log.origin == super::ActionOrigin::Player).then_some(log.seat))
            .collect::<std::collections::BTreeSet<_>>();
        let signed_player_seats = signed_batches
            .iter()
            .map(|batch| batch.batch.seat)
            .collect::<std::collections::BTreeSet<_>>();
        if logged_player_seats != signed_player_seats {
            return Err(ClientError::message(
                "restored signed batches do not match the collected player logs",
            ));
        }
        checkpoint = normalize_turn_checkpoint(checkpoint, &game_id, term, &participants)?;
        let local_ready_revision = local_seat
            .and_then(|seat| {
                checkpoint
                    .readiness
                    .iter()
                    .find_map(|(known_seat, revision, _)| {
                        (*known_seat == seat).then_some(*revision)
                    })
            })
            .unwrap_or_default();
        let coordinator = TurnCoordinator::restore(checkpoint.clone()).map_err(ClientError::new)?;

        let game = self
            .game
            .as_mut()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        game.turn_id = checkpoint.context.turn_id.0;
        game.previous_turn = checkpoint.previous_turn;
        game.local_ready_revision = local_ready_revision;
        game.coordinator = Some(coordinator);
        game.signed_batches = signed_batches
            .into_iter()
            .map(|batch| (batch.batch.seat, batch))
            .collect();

        self.refresh_turn_view().await?;
        self.resume_restored_turn().await
    }

    /// Resume reducer effects after a verified local referee becomes active.
    pub(super) async fn resume_restored_turn(&mut self) -> Result<(), ClientError> {
        if self
            .game
            .as_ref()
            .and_then(|game| match game.machine.state() {
                LeadershipState::Active { referee, .. } => Some(*referee),
                _ => None,
            })
            != Some(self.mesh.local_id())
        {
            return Ok(());
        }
        let effects = self
            .game
            .as_ref()
            .and_then(|game| game.coordinator.as_ref())
            .ok_or_else(|| ClientError::message("no turn is active"))?
            .resume_effects()
            .map_err(ClientError::new)?;
        self.handle_turn_effects(effects).await
    }

    /// Execute ordered turn effects, including signing and broadcasting certificates.
    pub(super) async fn handle_turn_effects(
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
                    self.broadcast_turn_certificate(certificate).await?;
                }
            }
        }
        self.refresh_turn_view().await
    }

    /// Broadcast a certified turn with its signed batches and optional roster boundary.
    async fn broadcast_turn_certificate(
        &mut self,
        certificate: SignedCertificate<K::TurnResult, K::Action>,
    ) -> Result<(), ClientError> {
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
        let signed_batches = self
            .game
            .as_ref()
            .ok_or_else(|| ClientError::message("no game is active"))?
            .signed_batches
            .values()
            .cloned()
            .collect::<Vec<_>>();
        let boundary_message = ClientMessage::TurnCertificate {
            certificate: certificate.clone(),
            signed_batches: signed_batches.clone(),
            roster_change: roster_change.clone(),
            roster_change_signature: roster_change_signature.clone(),
        };
        if let Some(committed) = &roster_change {
            self.persist_roster_baseline(committed)?;
        }
        self.broadcast_message(boundary_message.clone()).await?;
        if let Some(committed) = &roster_change {
            self.send_message(committed.proposal.added_peer, boundary_message)
                .await?;
        }
        self.advance_turn(
            certificate,
            signed_batches,
            roster_change,
            roster_change_signature,
        )
        .await
    }

    /// Validate a completed turn and initialize the following turn.
    pub(super) async fn advance_turn(
        &mut self,
        certificate: SignedCertificate<K::TurnResult, K::Action>,
        signed_batches: Vec<SignedActionBatch<K::Action>>,
        roster_change: Option<crate::CommittedRosterChange>,
        roster_change_signature: Option<Vec<u8>>,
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
        game.last_certificate = Some(certificate.clone());
        game.signed_batches.clear();
        game.coordinator = None;
        self.start_turn_if_needed()?;
        self.emit(ClientEvent::TurnResolved {
            context,
            result,
            certificate,
            signed_batches,
            roster_change,
            roster_change_signature,
        })
        .await?;
        self.refresh_turn_view().await
    }

    /// Publish the current turn identifier and reducer status to the client view.
    pub(super) async fn refresh_turn_view(&mut self) -> Result<(), ClientError> {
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
}

pub(super) fn action_batch_phase_is_valid(phase: Option<TurnPhase>) -> bool {
    matches!(phase, Some(TurnPhase::Open | TurnPhase::CollectingLogs))
}

pub(super) fn normalize_turn_checkpoint<R, A>(
    mut checkpoint: TurnCoordinatorCheckpoint<R, A>,
    game_id: &[u8],
    term: u64,
    participants: &[super::SeatId],
) -> Result<TurnCoordinatorCheckpoint<R, A>, ClientError> {
    if checkpoint.context.game_id.as_bytes() != game_id {
        return Err(ClientError::message(
            "turn checkpoint belongs to a different game",
        ));
    }
    if checkpoint.context.turn_id.0.checked_sub(1) != checkpoint.previous_turn.map(|id| id.0) {
        return Err(ClientError::message(
            "turn checkpoint has inconsistent previous-turn state",
        ));
    }
    if checkpoint.phase == TurnPhase::Certified {
        return Err(ClientError::message(
            "a certified turn must be recovered from its signed certificate",
        ));
    }
    let mut expected = participants.to_vec();
    expected.sort_unstable();
    let mut restored_participants = checkpoint.participants.clone();
    restored_participants.sort_unstable();
    if restored_participants != expected {
        return Err(ClientError::message(
            "turn checkpoint participants do not match the game roster",
        ));
    }

    checkpoint.context.leadership_term = super::LeadershipTerm(term);
    if let Some(certificate) = &mut checkpoint.pending_certificate {
        certificate.context.leadership_term = super::LeadershipTerm(term);
    }
    Ok(checkpoint)
}

#[cfg(test)]
mod checkpoint_tests {
    use super::*;
    use crate::TurnContext;

    fn checkpoint() -> TurnCoordinatorCheckpoint<String, String> {
        let context = TurnContext {
            game_id: turnstate::GameId::new(b"restore-test".to_vec()),
            turn_id: TurnId(0),
            leadership_term: turnstate::LeadershipTerm(3),
        };
        TurnCoordinator::new(context, None, [turnstate::SeatId(0)])
            .expect("turn coordinator")
            .checkpoint()
    }

    #[test]
    fn restore_rebinds_term_after_validating_game_and_roster() {
        let restored =
            normalize_turn_checkpoint(checkpoint(), b"restore-test", 4, &[turnstate::SeatId(0)])
                .expect("valid checkpoint");

        assert_eq!(
            restored.context.leadership_term,
            turnstate::LeadershipTerm(4)
        );
    }

    #[test]
    fn restore_rejects_a_checkpoint_for_a_different_roster() {
        let result =
            normalize_turn_checkpoint(checkpoint(), b"restore-test", 4, &[turnstate::SeatId(1)]);

        assert!(result.is_err());
    }
}
