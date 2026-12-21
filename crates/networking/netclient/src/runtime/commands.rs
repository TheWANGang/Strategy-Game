//! Application command dispatch for a running client session.

use super::{
    ClientAuth, ClientCodec, ClientError, ClientEvent, ClientTask, Clock, Command, LeadershipStore,
    Transport,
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
    /// Dispatch one application command to its session operation.
    #[allow(clippy::too_many_lines)]
    pub(super) async fn handle_command(
        &mut self,
        command: Command<K>,
    ) -> Result<bool, ClientError> {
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
            Command::GetTurnCheckpoint { reply } => {
                let checkpoint = self.game.as_ref().and_then(|game| {
                    game.coordinator
                        .as_ref()
                        .map(turnstate::TurnCoordinator::checkpoint)
                });
                let _ = reply.send(Ok(checkpoint));
            }
            Command::RestoreTurnCheckpoint {
                checkpoint,
                signed_batches,
                reply,
            } => {
                let result = self
                    .restore_turn_checkpoint(checkpoint, signed_batches)
                    .await;
                let _ = reply.send(result);
            }
            Command::RestoreGameState { state, reply } => {
                self.dispatch_restore_game_state(*state, reply).await;
            }
            Command::ValidateGameState { state, reply } => {
                let result = super::game::validate_restored_state(&self.auth, &self.codec, &state)
                    .map(|_| ());
                let _ = reply.send(result);
            }
            Command::GetLeadershipProof { reply } => {
                let _ = reply.send(self.active_leadership_proof());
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

    async fn dispatch_restore_game_state(
        &mut self,
        state: crate::RestoredGameState<K::Action, K::TurnResult>,
        reply: futures_channel::oneshot::Sender<Result<(), ClientError>>,
    ) where
        K::Action: Clone + Ord,
        K::TurnResult: Clone,
    {
        let _ = reply.send(self.restore_game_state(state).await);
    }

    fn active_leadership_proof(&self) -> Result<Option<Vec<u8>>, ClientError> {
        self.game
            .as_ref()
            .ok_or_else(|| ClientError::message("no game is active"))
            .and_then(|game| game.machine.active_proof().map_err(ClientError::new))
    }
}
