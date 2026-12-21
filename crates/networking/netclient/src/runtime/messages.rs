//! Client message framing, delivery, and receive-side handlers.

use super::{
    ClientAuth, ClientCodec, ClientError, ClientEvent, ClientMessage, ClientMessageFor, ClientTask,
    Clock, LeadershipGameId, LeadershipInput, LeadershipState, LeadershipStore, MeshEvent, PeerId,
    Roster, SignedActionBatch, SignedCertificate, Transport, TurnInput, TurnPhase,
    referee_restored_signing_bytes, roster_boundary_signing_bytes,
};

pub(super) const CLIENT_MESSAGE_MAGIC: [u8; 4] = *b"SGC\x02";

/// A peer may disconnect while a message is being sent.
fn is_expected_peer_disconnect(error: &mesh::Error) -> bool {
    matches!(
        error,
        mesh::Error::Unreachable(_)
            | mesh::Error::NotReady(_)
            | mesh::Error::Transport(mesh::transport::Error::Closed)
    )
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
    /// Send a client payload to one peer, tolerating a concurrent disconnect.
    ///
    /// A failed send marks closed mesh links unreachable and schedules repair.
    /// Higher-level protocols handle unavailable peers through their quorum,
    /// timeout, or retry rules.
    pub(super) async fn send_mesh_payload(
        &mut self,
        peer: PeerId,
        payload: &[u8],
    ) -> Result<(), ClientError> {
        if let Err(error) = self.mesh.send(peer, payload).await
            && !is_expected_peer_disconnect(&error)
        {
            return Err(ClientError::new(error));
        }
        Ok(())
    }

    /// Broadcast a transient application event to known mesh peers.
    pub(super) async fn broadcast_non_logged(
        &mut self,
        event: K::NonLoggedEvent,
    ) -> Result<(), ClientError> {
        let payload = self.encode_message(&ClientMessage::NonLogged(event))?;
        let peers: Vec<_> = self
            .mesh
            .peers()
            .filter_map(|(peer, status)| status.can_send().then_some(peer))
            .collect();
        for peer in peers {
            self.send_mesh_payload(peer, &payload).await?;
        }
        Ok(())
    }

    /// Send a transient application event directly to one peer.
    pub(super) async fn send_non_logged(
        &mut self,
        peer: PeerId,
        event: K::NonLoggedEvent,
    ) -> Result<(), ClientError> {
        self.send_message(peer, ClientMessage::NonLogged(event))
            .await
    }

    /// Encode a typed application message with the client frame prefix.
    pub(super) fn encode_message(
        &self,
        message: &ClientMessageFor<K>,
    ) -> Result<Vec<u8>, ClientError> {
        let body = self.codec.encode(message).map_err(ClientError::new)?;
        let mut bytes = Vec::with_capacity(CLIENT_MESSAGE_MAGIC.len() + body.len());
        bytes.extend_from_slice(&CLIENT_MESSAGE_MAGIC);
        bytes.extend_from_slice(&body);
        Ok(bytes)
    }

    /// Encode and send one client message to a specific peer.
    pub(super) async fn send_message(
        &mut self,
        peer: PeerId,
        message: ClientMessageFor<K>,
    ) -> Result<(), ClientError> {
        let payload = self.encode_message(&message)?;
        self.send_mesh_payload(peer, &payload).await
    }

    /// Send one client message to every other active roster member.
    pub(super) async fn broadcast_message(
        &mut self,
        message: ClientMessageFor<K>,
    ) -> Result<(), ClientError> {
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
            self.send_mesh_payload(peer, &payload).await?;
        }
        Ok(())
    }

    /// Send one client message to every currently known mesh peer.
    pub(super) async fn broadcast_mesh_message(
        &mut self,
        message: ClientMessageFor<K>,
    ) -> Result<(), ClientError> {
        let payload = self.encode_message(&message)?;
        let peers = self.mesh.peers().map(|(peer, _)| peer).collect::<Vec<_>>();
        for peer in peers {
            self.send_mesh_payload(peer, &payload).await?;
        }
        Ok(())
    }

    /// Send a certified roster transition to old and newly added members.
    pub(super) async fn broadcast_roster_change(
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
                self.send_mesh_payload(peer, &payload).await?;
            }
        }

        Ok(())
    }

    /// Dispatch one decoded client message to its protocol handler.
    pub(super) async fn handle_message(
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
                signed_batches,
                roster_change,
                roster_change_signature,
            } => {
                self.handle_turn_certificate(
                    from,
                    certificate,
                    signed_batches,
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

    /// Verify a returning referee's restoration signature and resume authority.
    pub(super) async fn handle_referee_restored(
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

    /// Validate and install a game roster announced by another member.
    pub(super) async fn handle_game_started(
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

    /// Verify and apply a signed turn certificate from the active referee.
    pub(super) async fn handle_turn_certificate(
        &mut self,
        from: PeerId,
        certificate: SignedCertificate<K::TurnResult, K::Action>,
        signed_batches: Vec<SignedActionBatch<K::Action>>,
        roster_change: Option<crate::CommittedRosterChange>,
        roster_change_signature: Option<Vec<u8>>,
    ) -> Result<(), ClientError> {
        if self.game.is_none() {
            return self
                .handle_admission_boundary(
                    from,
                    certificate,
                    signed_batches,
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
        let game = self
            .game
            .as_ref()
            .ok_or_else(|| ClientError::message("no game is active"))?;
        super::game::validate_history_batches(
            &self.auth,
            &self.codec,
            &signed_batches,
            &certificate.body.accepted_actions,
            &game.seats,
            &certificate.body.context,
        )?;
        self.advance_turn(
            certificate,
            signed_batches,
            roster_change,
            roster_change_signature,
        )
        .await
    }

    /// Verify the referee's signature binding a roster change to a turn certificate.
    pub(super) fn verify_roster_boundary_signature(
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

    /// Pass eligible mesh failures and payloads to the leadership reducer.
    pub(super) async fn forward_mesh_to_leadership(
        &mut self,
        event: MeshEvent,
    ) -> Result<(), ClientError> {
        if self.game.is_some() && !self.reconnect_grace_active() {
            self.handle_leadership_input(LeadershipInput::MeshEvent(event))
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::is_expected_peer_disconnect;
    use mesh::{Error as MeshError, PeerId};

    #[test]
    fn peer_sends_ignore_only_disconnect_errors() {
        assert!(is_expected_peer_disconnect(&MeshError::Unreachable(
            PeerId::from([1; 32])
        )));
        assert!(is_expected_peer_disconnect(&MeshError::NotReady(
            PeerId::from([1; 32])
        )));
        assert!(is_expected_peer_disconnect(&MeshError::Transport(
            mesh::transport::Error::Closed
        )));
        assert!(!is_expected_peer_disconnect(&MeshError::Closed));
        assert!(!is_expected_peer_disconnect(&MeshError::Transport(
            mesh::transport::Error::Backend("send failed".to_owned())
        )));
    }
}
