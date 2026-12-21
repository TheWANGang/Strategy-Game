//! Leadership reducer inputs, effects, and state updates.

use super::{
    ClientAuth, ClientCodec, ClientError, ClientEvent, ClientTask, Clock, LeadershipEffect,
    LeadershipInput, LeadershipState, LeadershipStore, MeshAuthSigner, MeshAuthVerifier, Transport,
    VecDeque,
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
    /// Apply one leadership-reducer input and process its effects.
    pub(super) async fn handle_leadership_input(
        &mut self,
        input: LeadershipInput,
    ) -> Result<(), ClientError> {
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

    /// Persist and execute leadership reducer effects in order.
    pub(super) async fn handle_leadership_effects(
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
                        self.resume_restored_turn().await?;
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
}
