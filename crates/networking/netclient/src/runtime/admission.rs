//! Quorum-certified late admission and roster activation.

use std::collections::BTreeMap;

use super::{
    AdmissionProgress, ClientAuth, ClientCodec, ClientError, ClientEvent, ClientMessage,
    ClientTask, Clock, LeadershipGameId, LeadershipState, LeadershipStore, MeshAuthVerifier,
    PeerId, PendingAdmission, PendingRosterChange, PersistedState, Roster, RosterChangeCertificate,
    SeatId, SignedActionBatch, SignedCertificate, Transport, TurnContext, TurnId,
    roster_proposal_signing_bytes,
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
    /// Broadcast a request to join an active game.
    pub(super) async fn request_game_admission(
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

    /// Create, sign, and announce a one-peer roster expansion.
    pub(super) async fn propose_roster_addition(
        &mut self,
        added_peer: PeerId,
    ) -> Result<(), ClientError> {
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

    /// Persist and publish this peer's approval of a roster proposal.
    pub(super) async fn approve_roster_change(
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

    /// Check a proposed roster transition, seat mapping, and referee signature.
    pub(super) fn validate_roster_proposal(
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

    /// Verify and record one member's approval toward roster quorum.
    pub(super) async fn record_roster_approval(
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

    /// Build and announce a roster certificate once quorum is reached.
    pub(super) async fn try_commit_roster_change(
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

    /// Record application restoration and activate admission when its boundary is known.
    pub(super) async fn confirm_admission_state_restored(&mut self) -> Result<(), ClientError> {
        let Some(pending) = self.pending_admission.as_mut() else {
            return Err(ClientError::message(
                "no committed admission is awaiting state restoration",
            ));
        };
        pending.progress.confirm_state_restored()?;
        self.activate_pending_admission().await
    }

    /// Install a newly admitted peer after restoration and boundary confirmation.
    pub(super) async fn activate_pending_admission(&mut self) -> Result<(), ClientError> {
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

    /// Install a quorum-certified roster change at its signed turn boundary.
    pub(super) async fn activate_roster_change(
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

    /// Verify that a roster certificate is authorized for this exact boundary.
    pub(super) fn validate_roster_activation(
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

    /// Persist the new-epoch election baseline before broadcasting activation.
    pub(super) fn persist_roster_baseline(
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

    /// Validate and retain a roster proposal received from its proposer.
    pub(super) async fn handle_roster_proposal(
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

    /// Verify a quorum certificate and route it to current or joining members.
    pub(super) async fn handle_roster_change_certificate(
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

    /// Verify and record the signed turn boundary for a joining peer.
    pub(super) async fn handle_admission_boundary(
        &mut self,
        from: PeerId,
        certificate: SignedCertificate<K::TurnResult, K::Action>,
        signed_batches: Vec<SignedActionBatch<K::Action>>,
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
        let boundary_signature = roster_change_signature.ok_or_else(|| {
            ClientError::message("admission turn boundary has no roster signature")
        })?;
        self.verify_roster_boundary_signature(
            from,
            &certificate,
            Some(&committed),
            Some(&boundary_signature),
        )?;
        let seats = committed
            .proposal
            .seat_assignments
            .iter()
            .copied()
            .collect::<BTreeMap<_, _>>();
        super::game::validate_history_batches(
            &self.auth,
            &self.codec,
            &signed_batches,
            &certificate.body.accepted_actions,
            &seats,
            &certificate.body.context,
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
            self.emit(ClientEvent::AdmissionTurnBoundary {
                certificate,
                signed_batches,
                roster_change: committed,
                roster_change_signature: boundary_signature,
            })
            .await?;
        }
        if state_restored {
            self.activate_pending_admission().await?;
        }
        Ok(())
    }
}
