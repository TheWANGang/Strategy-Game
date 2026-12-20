//! Quorum-certified roster expansion between leadership epochs.

use std::collections::BTreeSet;

use mesh::PeerId;

use crate::auth::Verifier;
use crate::error::{LeadershipError, Result};
use crate::{GameId, Roster};

const ROSTER_CHANGE_DOMAIN: &[u8] = b"sg.game.v1.leadership.roster_change\0";

/// One old-roster member's signed approval of a roster expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterChangeApproval {
    voter: PeerId,
    signature: Vec<u8>,
}

impl RosterChangeApproval {
    /// Create an approval record received from the application protocol.
    #[must_use]
    pub fn new(voter: PeerId, signature: Vec<u8>) -> Self {
        Self { voter, signature }
    }

    /// Peer that approved the roster change.
    #[must_use]
    pub const fn voter(&self) -> PeerId {
        self.voter
    }

    /// Signature bytes for the canonical roster-change statement.
    #[must_use]
    pub fn signature(&self) -> &[u8] {
        &self.signature
    }
}

/// Strict-majority proof for adding exactly one peer in the next roster epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterChangeCertificate {
    game_id: GameId,
    proposer: PeerId,
    added_peer: PeerId,
    old_roster: Roster,
    new_roster: Roster,
    approvals: Vec<RosterChangeApproval>,
}

impl RosterChangeCertificate {
    /// Construct a roster-change certificate, validating its membership shape.
    ///
    /// Signature and quorum verification is performed by [`Self::verify`].
    ///
    /// # Errors
    ///
    /// Returns an error if the transition does not add exactly one peer in the
    /// next epoch, the proposer or an approval voter is not in the old roster,
    /// or an approval voter appears more than once.
    pub fn new(
        game_id: GameId,
        proposer: PeerId,
        added_peer: PeerId,
        old_roster: Roster,
        new_roster: Roster,
        approvals: Vec<RosterChangeApproval>,
    ) -> Result<Self> {
        validate_transition(&old_roster, &new_roster, proposer, added_peer)?;
        let mut voters = BTreeSet::new();
        for approval in &approvals {
            if !old_roster.contains(approval.voter) {
                return Err(LeadershipError::VoterNotMember(approval.voter));
            }
            if !voters.insert(approval.voter) {
                return Err(LeadershipError::DuplicateRosterChangeVoter(approval.voter));
            }
        }
        Ok(Self {
            game_id,
            proposer,
            added_peer,
            old_roster,
            new_roster,
            approvals,
        })
    }

    /// Build the domain-separated statement an old-roster member signs.
    ///
    /// The peer sets are encoded in stable `PeerId` order, independent of how
    /// their source collections were ordered.
    ///
    /// # Errors
    ///
    /// Returns an error if the proposed transition has an invalid shape, the
    /// voter is not in the old roster, or a length cannot be encoded.
    pub fn signing_bytes(
        game_id: &GameId,
        proposer: PeerId,
        added_peer: PeerId,
        old_roster: &Roster,
        new_roster: &Roster,
        voter: PeerId,
    ) -> Result<Vec<u8>> {
        validate_transition(old_roster, new_roster, proposer, added_peer)?;
        if !old_roster.contains(voter) {
            return Err(LeadershipError::VoterNotMember(voter));
        }
        let mut bytes = Vec::with_capacity(
            ROSTER_CHANGE_DOMAIN.len()
                + game_id.as_bytes().len()
                + (old_roster.len() + new_roster.len() + 3) * 32
                + 24,
        );
        bytes.extend_from_slice(ROSTER_CHANGE_DOMAIN);
        append_len(&mut bytes, game_id.as_bytes().len())?;
        bytes.extend_from_slice(game_id.as_bytes());
        bytes.extend_from_slice(&old_roster.epoch().to_be_bytes());
        bytes.extend_from_slice(&new_roster.epoch().to_be_bytes());
        // The proposer is a coordinator, not part of the approval decision.
        // This lets a new active leader continue an already-approved change.
        bytes.extend_from_slice(added_peer.as_bytes());
        append_members(&mut bytes, old_roster)?;
        append_members(&mut bytes, new_roster)?;
        bytes.extend_from_slice(voter.as_bytes());
        Ok(bytes)
    }

    /// Verify every approval and the old roster's strict-majority quorum.
    ///
    /// # Errors
    ///
    /// Returns an error if an approval signature is invalid or the certificate
    /// does not contain a strict majority of the old roster.
    pub fn verify(&self, verifier: &impl Verifier) -> Result<()> {
        for approval in &self.approvals {
            let statement = Self::signing_bytes(
                &self.game_id,
                self.proposer,
                self.added_peer,
                &self.old_roster,
                &self.new_roster,
                approval.voter,
            )?;
            verifier
                .verify(approval.voter, &statement, &approval.signature)
                .map_err(|_| LeadershipError::InvalidSignature(approval.voter))?;
        }
        let required = self.old_roster.quorum();
        if self.approvals.len() < required {
            return Err(LeadershipError::InsufficientQuorum {
                required,
                received: self.approvals.len(),
            });
        }
        Ok(())
    }

    /// Game session whose membership changes.
    #[must_use]
    pub fn game_id(&self) -> &GameId {
        &self.game_id
    }

    /// Old-roster member that coordinated the proposal.
    #[must_use]
    pub const fn proposer(&self) -> PeerId {
        self.proposer
    }

    /// Peer added by this transition.
    #[must_use]
    pub const fn added_peer(&self) -> PeerId {
        self.added_peer
    }

    /// Previous electorate and epoch.
    #[must_use]
    pub const fn old_roster(&self) -> &Roster {
        &self.old_roster
    }

    /// Expanded electorate and next epoch.
    #[must_use]
    pub const fn new_roster(&self) -> &Roster {
        &self.new_roster
    }

    /// Signed approvals included in the certificate.
    #[must_use]
    pub fn approvals(&self) -> &[RosterChangeApproval] {
        &self.approvals
    }
}

fn validate_transition(
    old_roster: &Roster,
    new_roster: &Roster,
    proposer: PeerId,
    added_peer: PeerId,
) -> Result<()> {
    if !old_roster.contains(proposer) {
        return Err(LeadershipError::VoterNotMember(proposer));
    }
    if old_roster.contains(added_peer) {
        return Err(LeadershipError::InvalidRosterChange(
            "the added peer is already in the old roster",
        ));
    }
    if old_roster.epoch().checked_add(1) != Some(new_roster.epoch()) {
        return Err(LeadershipError::InvalidRosterChange(
            "the new roster must use exactly the next epoch",
        ));
    }
    if new_roster.len() != old_roster.len() + 1
        || old_roster
            .members()
            .any(|member| !new_roster.contains(member))
        || !new_roster.contains(added_peer)
    {
        return Err(LeadershipError::InvalidRosterChange(
            "the new roster must contain every old member and exactly the added peer",
        ));
    }
    Ok(())
}

fn append_len(bytes: &mut Vec<u8>, len: usize) -> Result<()> {
    let len = u32::try_from(len)
        .map_err(|_| LeadershipError::InvalidRosterChange("a roster-change field is too large"))?;
    bytes.extend_from_slice(&len.to_be_bytes());
    Ok(())
}

fn append_members(bytes: &mut Vec<u8>, roster: &Roster) -> Result<()> {
    append_len(bytes, roster.len())?;
    for member in roster.members() {
        bytes.extend_from_slice(member.as_bytes());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SignatureError;

    struct TestVerifier;

    impl Verifier for TestVerifier {
        fn verify(
            &self,
            signer: PeerId,
            statement: &[u8],
            signature: &[u8],
        ) -> std::result::Result<(), SignatureError> {
            let mut expected = statement.to_vec();
            expected.extend_from_slice(signer.as_bytes());
            if expected == signature {
                Ok(())
            } else {
                Err(SignatureError::new("invalid test signature"))
            }
        }
    }

    fn peer(value: u8) -> PeerId {
        PeerId::from([value; 32])
    }

    fn certificate(approvers: &[u8]) -> RosterChangeCertificate {
        let game_id = GameId::new(b"game-1".to_vec()).expect("valid game id");
        let old = Roster::new(4, [peer(1), peer(2), peer(3)]).expect("old roster");
        let new = Roster::new(5, [peer(1), peer(2), peer(3), peer(4)]).expect("new roster");
        let approvals = approvers
            .iter()
            .map(|value| {
                let voter = peer(*value);
                let mut signature = RosterChangeCertificate::signing_bytes(
                    &game_id,
                    peer(1),
                    peer(4),
                    &old,
                    &new,
                    voter,
                )
                .expect("valid statement");
                signature.extend_from_slice(voter.as_bytes());
                RosterChangeApproval::new(voter, signature)
            })
            .collect();
        RosterChangeCertificate::new(game_id, peer(1), peer(4), old, new, approvals)
            .expect("valid certificate shape")
    }

    #[test]
    fn verifies_a_strict_majority_for_the_next_epoch() {
        certificate(&[1, 2])
            .verify(&TestVerifier)
            .expect("old roster quorum");
    }

    #[test]
    fn approval_subject_does_not_change_with_the_coordinator() {
        let game_id = GameId::new(b"game-1".to_vec()).expect("valid game id");
        let old = Roster::new(4, [peer(1), peer(2), peer(3)]).expect("old roster");
        let new = Roster::new(5, [peer(1), peer(2), peer(3), peer(4)]).expect("new roster");
        let first =
            RosterChangeCertificate::signing_bytes(&game_id, peer(1), peer(4), &old, &new, peer(2))
                .expect("first coordinator statement");
        let second =
            RosterChangeCertificate::signing_bytes(&game_id, peer(3), peer(4), &old, &new, peer(2))
                .expect("replacement coordinator statement");
        assert_eq!(first, second);
    }

    #[test]
    fn rejects_insufficient_quorum_and_invalid_signatures() {
        assert!(matches!(
            certificate(&[1]).verify(&TestVerifier),
            Err(LeadershipError::InsufficientQuorum {
                required: 2,
                received: 1
            })
        ));

        let mut invalid = certificate(&[1, 2]);
        invalid.approvals[0].signature[0] ^= 1;
        assert!(matches!(
            invalid.verify(&TestVerifier),
            Err(LeadershipError::InvalidSignature(voter)) if voter == peer(1)
        ));
    }

    #[test]
    fn rejects_duplicate_approvals_and_non_expansion_transitions() {
        let mut duplicate = certificate(&[1, 2]);
        duplicate.approvals[1].voter = peer(1);
        assert!(matches!(
            RosterChangeCertificate::new(
                duplicate.game_id,
                duplicate.proposer,
                duplicate.added_peer,
                duplicate.old_roster,
                duplicate.new_roster,
                duplicate.approvals,
            ),
            Err(LeadershipError::DuplicateRosterChangeVoter(voter)) if voter == peer(1)
        ));

        let old = Roster::new(4, [peer(1), peer(2)]).expect("old roster");
        let wrong_epoch = Roster::new(6, [peer(1), peer(2), peer(3)]).expect("new roster");
        assert!(matches!(
            RosterChangeCertificate::signing_bytes(
                &GameId::new(b"game-1".to_vec()).expect("game id"),
                peer(1),
                peer(3),
                &old,
                &wrong_epoch,
                peer(1),
            ),
            Err(LeadershipError::InvalidRosterChange(_))
        ));
    }
}
