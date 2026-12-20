use leadership::{
    GameId, LeadershipMachine, PersistedState, Roster, RosterChangeApproval,
    RosterChangeCertificate, Verifier,
};
use mesh::PeerId;

use crate::wire::{
    AcceptedAction, GameHistoryEntry, LeadershipContinuityProof, RosterChangeProof,
    UnsignedCertificate, action_bundle_bytes, decode_leadership_continuity_proof,
    encode_leadership_continuity_proof, unsigned_certificate_bytes,
};

const MAX_CONTINUITY_DEPTH: usize = mesh::protocol::MAX_PEERS;

pub(crate) fn validate_persisted_authority(
    persisted: &PersistedState,
    referee: PeerId,
    term: u64,
) -> Result<(), String> {
    if persisted.highest_term() > term {
        return Err(
            "A newer persisted election vote prevents preserving the established leader."
                .to_owned(),
        );
    }
    if persisted.highest_term() == term
        && persisted
            .voted_for()
            .is_some_and(|candidate| candidate != referee)
    {
        return Err(
            "The established leader conflicts with this peer's persisted election vote.".to_owned(),
        );
    }
    Ok(())
}

pub(crate) fn encode(
    previous_proof: Vec<u8>,
    certificate: RosterChangeProof,
    turn: UnsignedCertificate,
    turn_signature: Vec<u8>,
) -> Result<Vec<u8>, String> {
    encode_leadership_continuity_proof(&LeadershipContinuityProof {
        previous_proof,
        certificate,
        turn,
        turn_signature,
    })
    .map_err(|error| error.to_string())
}

pub(crate) fn verify(
    game_id: &str,
    roster: &Roster,
    proof: &[u8],
    history: &[GameHistoryEntry],
    verifier: &impl Verifier,
) -> Result<(PeerId, u64), String> {
    verify_at_depth(game_id, roster, proof, history, verifier, 0)
}

fn verify_at_depth(
    game_id: &str,
    roster: &Roster,
    proof: &[u8],
    history: &[GameHistoryEntry],
    verifier: &impl Verifier,
    depth: usize,
) -> Result<(PeerId, u64), String> {
    let continuity =
        decode_leadership_continuity_proof(proof).map_err(|error| error.to_string())?;
    let Some(continuity) = continuity else {
        let game_id =
            GameId::new(game_id.as_bytes().to_vec()).map_err(|error| error.to_string())?;
        return LeadershipMachine::verify_active_proof(&game_id, roster, proof, verifier)
            .map_err(|error| error.to_string());
    };
    if depth >= MAX_CONTINUITY_DEPTH {
        return Err("Leadership continuity proof exceeds the transition limit.".to_owned());
    }

    let added_peer = parse_peer(&continuity.certificate.proposal.added_peer)?;
    if !roster.contains(added_peer) || continuity.certificate.proposal.new_epoch != roster.epoch() {
        return Err("Leadership continuity proof has the wrong new roster.".to_owned());
    }
    let old_members: Vec<_> = roster
        .members()
        .filter(|member| *member != added_peer)
        .collect();
    let old_roster = Roster::new(continuity.certificate.proposal.old_epoch, old_members)
        .map_err(|error| error.to_string())?;
    let certificate = parse_roster_change_proof(&continuity.certificate, game_id, &old_roster)?;
    certificate
        .verify(verifier)
        .map_err(|error| error.to_string())?;
    if certificate.new_roster() != roster {
        return Err("Leadership continuity proof does not match the current roster.".to_owned());
    }

    let activation = GameHistoryEntry::RosterActivated {
        certificate: continuity.certificate.clone(),
        turn: continuity.turn.clone(),
        turn_signature: continuity.turn_signature.clone(),
    };
    let activation_index = history
        .iter()
        .rposition(|entry| entry == &activation)
        .ok_or_else(|| {
            "Leadership continuity proof is not present in the signed game history.".to_owned()
        })?;
    let boundary_turn = GameHistoryEntry::Turn {
        roster: old_roster.members().map(|peer| peer.to_string()).collect(),
        roster_epoch: old_roster.epoch(),
        leadership_proof: continuity.previous_proof.clone(),
        body: continuity.turn.clone(),
        signature: continuity.turn_signature.clone(),
    };
    if !history[..activation_index].contains(&boundary_turn) {
        return Err(
            "Leadership continuity proof does not match its signed turn boundary.".to_owned(),
        );
    }

    let (leader, term) = verify_at_depth(
        game_id,
        &old_roster,
        &continuity.previous_proof,
        &history[..activation_index],
        verifier,
        depth + 1,
    )?;
    if continuity.turn.game_id != game_id || continuity.turn.term != term {
        return Err("Leadership continuity proof has an invalid turn context.".to_owned());
    }
    validate_turn_body(&continuity.turn, &old_roster)?;
    for signed_bundle in &continuity.turn.bundles {
        let bundle_bytes =
            action_bundle_bytes(&signed_bundle.bundle).map_err(|error| error.to_string())?;
        verifier
            .verify(leader, &bundle_bytes, &signed_bundle.signature)
            .map_err(|error| error.to_string())?;
    }
    let turn_bytes =
        unsigned_certificate_bytes(&continuity.turn).map_err(|error| error.to_string())?;
    verifier
        .verify(leader, &turn_bytes, &continuity.turn_signature)
        .map_err(|error| error.to_string())?;

    Ok((leader, term))
}

pub(crate) fn parse_roster_change_proof(
    proof: &RosterChangeProof,
    expected_game_id: &str,
    old_roster: &Roster,
) -> Result<RosterChangeCertificate, String> {
    if proof.proposal.game_id != expected_game_id || proof.proposal.old_epoch != old_roster.epoch()
    {
        return Err("Roster-change certificate has the wrong game or old epoch.".to_owned());
    }
    if proof
        .approvals
        .iter()
        .any(|approval| approval.proposal != proof.proposal)
    {
        return Err("Roster-change certificate mixes proposals.".to_owned());
    }
    let new_roster = parse_roster(&proof.proposal.new_roster, proof.proposal.new_epoch)?;
    let mut approvals = Vec::with_capacity(proof.approvals.len());
    for approval in &proof.approvals {
        approvals.push(RosterChangeApproval::new(
            parse_peer(&approval.voter)?,
            approval.signature.clone(),
        ));
    }
    let certificate = RosterChangeCertificate::new(
        GameId::new(expected_game_id.as_bytes().to_vec()).map_err(|error| error.to_string())?,
        parse_peer(&proof.proposal.proposer)?,
        parse_peer(&proof.proposal.added_peer)?,
        old_roster.clone(),
        new_roster,
        approvals,
    )
    .map_err(|error| error.to_string())?;
    Ok(certificate)
}

pub(crate) fn parse_roster(peers: &[String], epoch: u64) -> Result<Roster, String> {
    if peers.is_empty() || peers.len() > mesh::protocol::MAX_PEERS {
        return Err("Roster-change certificate has an invalid roster size.".to_owned());
    }
    let parsed = peers
        .iter()
        .map(|peer| parse_peer(peer))
        .collect::<Result<Vec<_>, _>>()?;
    if parsed.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err("Roster-change certificate roster is not strictly sorted.".to_owned());
    }
    Roster::new(epoch, parsed).map_err(|error| error.to_string())
}

fn parse_peer(peer: &str) -> Result<PeerId, String> {
    PeerId::from_slice(&decode_hex(peer)?).map_err(|error| error.to_string())
}

fn decode_hex(value: &str) -> Result<Vec<u8>, String> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Roster-change certificate contains an invalid peer id.".to_owned());
    }
    (0..value.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&value[index..index + 2], 16).map_err(|error| error.to_string())
        })
        .collect()
}

pub(crate) fn validate_turn_body(
    turn: &UnsignedCertificate,
    roster: &Roster,
) -> Result<(), String> {
    if turn.previous_turn != turn.turn.checked_sub(1) {
        return Err("Turn certificate does not continue the completed turn history.".to_owned());
    }
    if turn.bundles.len() != roster.len() {
        return Err(
            "Turn certificate does not contain one bundle for every roster seat.".to_owned(),
        );
    }
    let mut bundled_actions = Vec::new();
    for (seat, signed_bundle) in turn.bundles.iter().enumerate() {
        let bundle = &signed_bundle.bundle;
        if usize::try_from(bundle.seat).ok() != Some(seat)
            || bundle.game_id != turn.game_id
            || bundle.roster_epoch != roster.epoch()
            || bundle.turn != turn.turn
            || bundle.term != turn.term
        {
            return Err("Turn certificate contains a bundle with invalid context.".to_owned());
        }
        bundled_actions.extend(bundle.actions.iter().cloned().map(|action| AcceptedAction {
            seat: bundle.seat,
            action,
            origin: "player".to_owned(),
        }));
    }
    if turn.accepted.iter().any(|action| {
        usize::try_from(action.seat).map_or(true, |seat| seat >= roster.len())
            || !matches!(action.origin.as_str(), "player" | "referee_ai")
    }) {
        return Err("Turn certificate contains an invalid action entry.".to_owned());
    }
    let accepted_player_actions: Vec<_> = turn
        .accepted
        .iter()
        .filter(|action| action.origin == "player")
        .cloned()
        .collect();
    if accepted_player_actions != bundled_actions {
        return Err("Turn certificate actions do not match the signed player bundles.".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use leadership::{
        Effect, Input, LeadershipState, PersistedState, SignatureError, Signer, Verifier,
    };
    use mesh::PeerId;

    use super::*;
    use crate::wire::{
        AcceptedAction, ActionBundle, DemoAction, RosterChangeProposal, SignedActionBundle,
        SignedRosterChangeApproval, UnsignedCertificate, action_bundle_bytes,
    };

    struct TestAuth;

    impl Signer for TestAuth {
        fn sign(&self, statement: &[u8]) -> Result<Vec<u8>, SignatureError> {
            Ok(statement.to_vec())
        }
    }

    impl Verifier for TestAuth {
        fn verify(
            &self,
            _signer: PeerId,
            statement: &[u8],
            signature: &[u8],
        ) -> Result<(), SignatureError> {
            if statement == signature {
                Ok(())
            } else {
                Err(SignatureError::new("signature mismatch"))
            }
        }
    }

    fn peer(value: u8) -> PeerId {
        PeerId::from([value; 32])
    }

    fn signed_bundle(
        game_id: &str,
        roster_epoch: u64,
        turn: u64,
        term: u64,
        seat: u32,
        actions: Vec<DemoAction>,
    ) -> SignedActionBundle {
        let bundle = ActionBundle {
            game_id: game_id.to_owned(),
            roster_epoch,
            turn,
            term,
            seat,
            actions,
        };
        let signature = action_bundle_bytes(&bundle).expect("action-bundle bytes");
        SignedActionBundle { bundle, signature }
    }

    #[test]
    fn persisted_election_state_cannot_override_the_active_authority() {
        let leader = peer(1);
        let other = peer(2);
        let game_id = GameId::new(b"continuity-game".to_vec()).expect("game id");

        assert!(
            validate_persisted_authority(
                &PersistedState::new(game_id.clone(), 2, 4, Some(other)),
                leader,
                3,
            )
            .expect_err("higher term must be rejected")
            .contains("newer persisted")
        );
        assert!(
            validate_persisted_authority(
                &PersistedState::new(game_id.clone(), 2, 3, Some(other)),
                leader,
                3,
            )
            .expect_err("conflicting same-term vote must be rejected")
            .contains("conflicts")
        );
        assert!(
            validate_persisted_authority(
                &PersistedState::new(game_id, 2, 3, Some(leader)),
                leader,
                3,
            )
            .is_ok()
        );
    }

    #[test]
    fn expanded_roster_keeps_the_existing_leader_active() {
        let leader = peer(1);
        let added = peer(2);
        let game_id = GameId::new(b"continuity-game".to_vec()).expect("game id");
        let roster = Roster::new(2, [leader, added]).expect("expanded roster");
        let persisted = PersistedState::new(game_id.clone(), 2, 0, None);
        let machine = LeadershipMachine::new(game_id, leader, roster, Some(leader), 3, persisted)
            .expect("restore current authority at new roster epoch");

        assert!(matches!(
            machine.state(),
            LeadershipState::Active { referee, term: 3 } if *referee == leader
        ));
    }

    fn active_proof(leader: PeerId, game_id: &str) -> Vec<u8> {
        let game_id = GameId::new(game_id.as_bytes().to_vec()).expect("valid game id");
        let roster = Roster::new(1, [leader]).expect("valid roster");
        let persisted = PersistedState::new(game_id.clone(), 1, 0, None);
        let mut machine = LeadershipMachine::new(game_id, leader, roster, None, 0, persisted)
            .expect("valid machine");
        let effects = machine
            .handle(
                Input::StartElection { candidate: leader },
                &TestAuth,
                &TestAuth,
            )
            .expect("start election");
        let persisted = effects
            .iter()
            .find_map(|effect| match effect {
                Effect::PersistState(state) => Some(state.clone()),
                _ => None,
            })
            .expect("persisted vote");
        let _effects = machine
            .handle(Input::StoragePersisted(persisted), &TestAuth, &TestAuth)
            .expect("complete persistence");
        assert!(matches!(
            machine.state(),
            LeadershipState::ElectedAwaitingActivation { referee, term: 1 } if *referee == leader
        ));
        machine
            .handle(Input::StateRestored { term: 1 }, &TestAuth, &TestAuth)
            .expect("activate elected leader");
        machine
            .active_proof()
            .expect("encode proof")
            .expect("active proof")
    }

    fn roster_change(leader: PeerId, added: PeerId, game_id: &str) -> RosterChangeProof {
        let old_roster = Roster::new(1, [leader]).expect("old roster");
        let new_roster = Roster::new(2, [leader, added]).expect("new roster");
        let game_id = GameId::new(game_id.as_bytes().to_vec()).expect("game id");
        let signature = RosterChangeCertificate::signing_bytes(
            &game_id,
            leader,
            added,
            &old_roster,
            &new_roster,
            leader,
        )
        .expect("approval bytes");
        let proposal = RosterChangeProposal {
            game_id: String::from_utf8_lossy(game_id.as_bytes()).into_owned(),
            old_epoch: old_roster.epoch(),
            new_epoch: new_roster.epoch(),
            proposer: leader.to_string(),
            added_peer: added.to_string(),
            new_roster: new_roster.members().map(|peer| peer.to_string()).collect(),
        };
        RosterChangeProof {
            proposal: proposal.clone(),
            approvals: vec![SignedRosterChangeApproval {
                proposal,
                voter: leader.to_string(),
                signature,
            }],
        }
    }

    fn boundary_turn(game_id: &str) -> (UnsignedCertificate, Vec<u8>) {
        let action = DemoAction::MoveUnit { unit: 1, to: 2 };
        let turn = UnsignedCertificate {
            game_id: game_id.to_owned(),
            turn: 0,
            term: 1,
            previous_turn: None,
            bundles: vec![signed_bundle(game_id, 1, 0, 1, 0, vec![action.clone()])],
            accepted: vec![AcceptedAction {
                seat: 0,
                action,
                origin: "player".to_owned(),
            }],
            result: "1 action accepted".to_owned(),
        };
        let signature = unsigned_certificate_bytes(&turn).expect("turn bytes");
        (turn, signature)
    }

    fn activation_history(
        leader: PeerId,
        previous_proof: Vec<u8>,
        certificate: RosterChangeProof,
        turn: UnsignedCertificate,
        turn_signature: Vec<u8>,
    ) -> Vec<GameHistoryEntry> {
        vec![
            GameHistoryEntry::Turn {
                roster: vec![leader.to_string()],
                roster_epoch: 1,
                leadership_proof: previous_proof,
                body: turn.clone(),
                signature: turn_signature.clone(),
            },
            GameHistoryEntry::RosterActivated {
                certificate,
                turn,
                turn_signature,
            },
        ]
    }

    #[test]
    fn certified_roster_expansion_preserves_the_active_leader_and_term() {
        let leader = peer(1);
        let added = peer(2);
        let game_id = "continuity-game";
        let previous_proof = active_proof(leader, game_id);
        let certificate = roster_change(leader, added, game_id);
        let (turn, turn_signature) = boundary_turn(game_id);
        let history = activation_history(
            leader,
            previous_proof.clone(),
            certificate.clone(),
            turn.clone(),
            turn_signature.clone(),
        );
        let proof = encode(previous_proof, certificate, turn, turn_signature)
            .expect("encode continuity proof");
        let roster = Roster::new(2, [leader, added]).expect("new roster");

        assert_eq!(
            verify(game_id, &roster, &proof, &history, &TestAuth).expect("verify continuity"),
            (leader, 1)
        );
    }

    #[test]
    fn continuity_proof_requires_its_exact_certified_turn_boundary() {
        let leader = peer(1);
        let added = peer(2);
        let game_id = "continuity-game";
        let previous_proof = active_proof(leader, game_id);
        let certificate = roster_change(leader, added, game_id);
        let (turn, turn_signature) = boundary_turn(game_id);
        let proof = encode(
            previous_proof.clone(),
            certificate.clone(),
            turn.clone(),
            turn_signature.clone(),
        )
        .expect("encode continuity proof");
        let roster = Roster::new(2, [leader, added]).expect("new roster");
        let mut invalid_history =
            activation_history(leader, previous_proof, certificate, turn, turn_signature);
        invalid_history.pop();

        assert!(
            verify(game_id, &roster, &proof, &invalid_history, &TestAuth)
                .expect_err("missing activation must be rejected")
                .contains("signed game history")
        );
    }

    #[test]
    fn continuity_proof_rejects_an_invalid_turn_signature() {
        let leader = peer(1);
        let added = peer(2);
        let game_id = "continuity-game";
        let previous_proof = active_proof(leader, game_id);
        let certificate = roster_change(leader, added, game_id);
        let (turn, mut turn_signature) = boundary_turn(game_id);
        turn_signature[0] ^= 1;
        let history = activation_history(
            leader,
            previous_proof.clone(),
            certificate.clone(),
            turn.clone(),
            turn_signature.clone(),
        );
        let proof = encode(previous_proof, certificate, turn, turn_signature)
            .expect("encode continuity proof");
        let roster = Roster::new(2, [leader, added]).expect("new roster");

        assert!(
            verify(game_id, &roster, &proof, &history, &TestAuth)
                .expect_err("invalid turn signature must be rejected")
                .contains("signature")
        );
    }

    #[test]
    fn continuity_proof_rejects_an_invalid_action_bundle_signature() {
        let leader = peer(1);
        let added = peer(2);
        let game_id = "continuity-game";
        let previous_proof = active_proof(leader, game_id);
        let certificate = roster_change(leader, added, game_id);
        let (mut turn, _) = boundary_turn(game_id);
        turn.bundles[0].signature[0] ^= 1;
        let turn_signature = unsigned_certificate_bytes(&turn).expect("turn bytes");
        let history = activation_history(
            leader,
            previous_proof.clone(),
            certificate.clone(),
            turn.clone(),
            turn_signature.clone(),
        );
        let proof = encode(previous_proof, certificate, turn, turn_signature)
            .expect("encode continuity proof");
        let roster = Roster::new(2, [leader, added]).expect("new roster");

        assert!(
            verify(game_id, &roster, &proof, &history, &TestAuth)
                .expect_err("invalid action-bundle signature must be rejected")
                .contains("signature mismatch")
        );
    }

    #[test]
    fn continuity_proof_rejects_actions_not_covered_by_bundles() {
        let leader = peer(1);
        let added = peer(2);
        let game_id = "continuity-game";
        let previous_proof = active_proof(leader, game_id);
        let certificate = roster_change(leader, added, game_id);
        let (mut turn, _) = boundary_turn(game_id);
        turn.accepted[0].action = DemoAction::MoveUnit { unit: 1, to: 7 };
        let turn_signature = unsigned_certificate_bytes(&turn).expect("turn bytes");
        let history = activation_history(
            leader,
            previous_proof.clone(),
            certificate.clone(),
            turn.clone(),
            turn_signature.clone(),
        );
        let proof = encode(previous_proof, certificate, turn, turn_signature)
            .expect("encode continuity proof");
        let roster = Roster::new(2, [leader, added]).expect("new roster");

        assert!(
            verify(game_id, &roster, &proof, &history, &TestAuth)
                .expect_err("uncovered player action must be rejected")
                .contains("do not match")
        );
    }

    #[test]
    fn continuity_proof_rejects_an_invalid_roster_approval() {
        let leader = peer(1);
        let added = peer(2);
        let game_id = "continuity-game";
        let previous_proof = active_proof(leader, game_id);
        let mut certificate = roster_change(leader, added, game_id);
        certificate.approvals[0].signature[0] ^= 1;
        let (turn, turn_signature) = boundary_turn(game_id);
        let history = activation_history(
            leader,
            previous_proof.clone(),
            certificate.clone(),
            turn.clone(),
            turn_signature.clone(),
        );
        let proof = encode(previous_proof, certificate, turn, turn_signature)
            .expect("encode continuity proof");
        let roster = Roster::new(2, [leader, added]).expect("new roster");

        assert!(
            verify(game_id, &roster, &proof, &history, &TestAuth)
                .expect_err("invalid admission approval must be rejected")
                .contains("signature")
        );
    }

    #[test]
    fn continuity_proof_supports_multiple_admissions() {
        let leader = peer(1);
        let first = peer(2);
        let second = peer(3);
        let game_id = "continuity-game";
        let initial_proof = active_proof(leader, game_id);
        let (first_turn, first_signature) = boundary_turn(game_id);
        let first_certificate = roster_change(leader, first, game_id);
        let first_history = activation_history(
            leader,
            initial_proof.clone(),
            first_certificate.clone(),
            first_turn.clone(),
            first_signature.clone(),
        );
        let first_proof = encode(
            initial_proof,
            first_certificate.clone(),
            first_turn.clone(),
            first_signature.clone(),
        )
        .expect("first continuity proof");
        let second_turn = UnsignedCertificate {
            game_id: game_id.to_owned(),
            turn: 1,
            term: 1,
            previous_turn: Some(0),
            bundles: vec![
                signed_bundle(game_id, 2, 1, 1, 0, Vec::new()),
                signed_bundle(game_id, 2, 1, 1, 1, Vec::new()),
            ],
            accepted: Vec::new(),
            result: "0 actions accepted".to_owned(),
        };
        let second_signature = unsigned_certificate_bytes(&second_turn).expect("second turn bytes");
        let mut history = first_history;
        history.push(GameHistoryEntry::Turn {
            roster: vec![leader.to_string(), first.to_string()],
            roster_epoch: 2,
            leadership_proof: first_proof.clone(),
            body: second_turn.clone(),
            signature: second_signature.clone(),
        });
        let second_proposal = RosterChangeProposal {
            game_id: game_id.to_owned(),
            old_epoch: 2,
            new_epoch: 3,
            proposer: leader.to_string(),
            added_peer: second.to_string(),
            new_roster: vec![leader.to_string(), first.to_string(), second.to_string()],
        };
        let old_roster = Roster::new(2, [leader, first]).expect("second old roster");
        let new_roster = Roster::new(3, [leader, first, second]).expect("second new roster");
        let second_certificate = RosterChangeProof {
            proposal: second_proposal.clone(),
            approvals: [leader, first]
                .into_iter()
                .map(|voter| {
                    let signature = RosterChangeCertificate::signing_bytes(
                        &GameId::new(game_id.as_bytes().to_vec()).expect("game id"),
                        leader,
                        second,
                        &old_roster,
                        &new_roster,
                        voter,
                    )
                    .expect("second approval bytes");
                    SignedRosterChangeApproval {
                        proposal: second_proposal.clone(),
                        voter: voter.to_string(),
                        signature,
                    }
                })
                .collect(),
        };
        history.push(GameHistoryEntry::RosterActivated {
            certificate: second_certificate.clone(),
            turn: second_turn.clone(),
            turn_signature: second_signature.clone(),
        });
        let proof = encode(
            first_proof,
            second_certificate,
            second_turn,
            second_signature,
        )
        .expect("second continuity proof");

        assert_eq!(
            verify(game_id, &new_roster, &proof, &history, &TestAuth)
                .expect("verify second continuity"),
            (leader, 1)
        );
    }
}
