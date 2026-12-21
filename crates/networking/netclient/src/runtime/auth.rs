//! Authentication adapters and canonical signing encodings.

use super::{ClientAuth, ClientError, MeshSignatureError, MeshSigner, MeshVerifier, PeerId};

/// Signer adapter for the application-provided authenticator.
#[derive(Clone)]
pub(super) struct MeshAuthSigner<A>(
    /// Application authenticator used for mesh signing.
    pub(super) A,
);

/// Adapt the application authenticator to the mesh signing interface.
impl<A: ClientAuth> MeshSigner for MeshAuthSigner<A> {
    /// Return the application authenticator's peer identity.
    fn peer_id(&self) -> PeerId {
        self.0.peer_id()
    }

    /// Sign the mesh or leadership statement using the application authenticator.
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, MeshSignatureError> {
        self.0
            .sign(message)
            .map_err(|error| MeshSignatureError::new(error.to_string()))
    }
}

/// Verifier adapter for the application-provided authenticator.
#[derive(Clone)]
pub(super) struct MeshAuthVerifier<A>(
    /// Application authenticator used for mesh signature verification.
    pub(super) A,
);

/// Adapt the application authenticator to the mesh verification interface.
impl<A: ClientAuth> MeshVerifier for MeshAuthVerifier<A> {
    /// Verify a mesh or leadership statement using the application authenticator.
    fn verify(
        &self,
        signer: PeerId,
        message: &[u8],
        signature: &[u8],
    ) -> Result<bool, MeshSignatureError> {
        self.0
            .verify(signer, message, signature)
            .map_err(|error| MeshSignatureError::new(error.to_string()))
    }
}

/// Adapt the application authenticator to leadership statement signing.
impl<A: ClientAuth> leadership::Signer for MeshAuthSigner<A> {
    /// Sign the mesh or leadership statement using the application authenticator.
    fn sign(&self, statement: &[u8]) -> Result<Vec<u8>, leadership::SignatureError> {
        self.0
            .sign(statement)
            .map_err(|error| leadership::SignatureError::new(error.to_string()))
    }
}

/// Adapt the application authenticator to leadership statement verification.
impl<A: ClientAuth> leadership::Verifier for MeshAuthVerifier<A> {
    /// Verify a mesh or leadership statement using the application authenticator.
    fn verify(
        &self,
        signer: PeerId,
        statement: &[u8],
        signature: &[u8],
    ) -> Result<(), leadership::SignatureError> {
        match self.0.verify(signer, statement, signature) {
            Ok(true) => Ok(()),
            Ok(false) => Err(leadership::SignatureError::new("invalid signature")),
            Err(error) => Err(leadership::SignatureError::new(error.to_string())),
        }
    }
}

/// Encode the domain-separated statement signed when a referee restores authority.
pub(super) fn referee_restored_signing_bytes(
    game_id: &[u8],
    term: u64,
) -> Result<Vec<u8>, ClientError> {
    let mut statement = b"sg.client.v1.referee_restored\0".to_vec();
    append_length_prefixed(&mut statement, game_id)?;
    statement.extend_from_slice(&term.to_be_bytes());
    Ok(statement)
}

/// Encode every proposal field covered by the proposer's signature.
pub(super) fn roster_proposal_signing_bytes(
    proposal: &crate::RosterChangeProposal,
) -> Result<Vec<u8>, ClientError> {
    let mut statement = b"sg.client.v1.roster_proposal\0".to_vec();
    append_length_prefixed(&mut statement, &proposal.game_id)?;
    statement.extend_from_slice(proposal.proposer.as_bytes());
    statement.extend_from_slice(proposal.added_peer.as_bytes());
    statement.extend_from_slice(&proposal.old_roster.epoch().to_be_bytes());
    statement.extend_from_slice(&proposal.new_roster.epoch().to_be_bytes());
    statement.extend_from_slice(&proposal.leadership_term.to_be_bytes());
    for (roster, tag) in [(&proposal.old_roster, 0_u8), (&proposal.new_roster, 1_u8)] {
        statement.push(tag);
        statement.extend_from_slice(
            &u32::try_from(roster.len())
                .map_err(ClientError::new)?
                .to_be_bytes(),
        );
        for peer in roster.members() {
            statement.extend_from_slice(peer.as_bytes());
        }
    }
    let mut assignments = proposal.seat_assignments.clone();
    assignments.sort_unstable_by_key(|(peer, _)| *peer);
    statement.extend_from_slice(
        &u32::try_from(assignments.len())
            .map_err(ClientError::new)?
            .to_be_bytes(),
    );
    for (peer, seat) in assignments {
        statement.extend_from_slice(peer.as_bytes());
        statement.extend_from_slice(&seat.0.to_be_bytes());
    }
    Ok(statement)
}

/// Encode the turn and roster certificate binding signed at activation.
pub(super) fn roster_boundary_signing_bytes(
    turn_statement: &[u8],
    turn_signature: &[u8],
    committed: &crate::CommittedRosterChange,
) -> Result<Vec<u8>, ClientError> {
    let proposal = &committed.proposal;
    let mut statement = b"sg.client.v1.roster_turn_boundary\0".to_vec();
    append_length_prefixed(&mut statement, turn_statement)?;
    append_length_prefixed(&mut statement, turn_signature)?;
    append_length_prefixed(&mut statement, &proposal.game_id)?;
    statement.extend_from_slice(proposal.proposer.as_bytes());
    statement.extend_from_slice(proposal.added_peer.as_bytes());
    statement.extend_from_slice(&proposal.old_roster.epoch().to_be_bytes());
    statement.extend_from_slice(&proposal.new_roster.epoch().to_be_bytes());
    statement.extend_from_slice(&proposal.leadership_term.to_be_bytes());
    for roster in [&proposal.old_roster, &proposal.new_roster] {
        statement.extend_from_slice(
            &u32::try_from(roster.len())
                .map_err(ClientError::new)?
                .to_be_bytes(),
        );
        for peer in roster.members() {
            statement.extend_from_slice(peer.as_bytes());
        }
    }
    let mut assignments = proposal.seat_assignments.clone();
    assignments.sort_unstable_by_key(|(peer, _)| *peer);
    statement.extend_from_slice(
        &u32::try_from(assignments.len())
            .map_err(ClientError::new)?
            .to_be_bytes(),
    );
    for (peer, seat) in assignments {
        statement.extend_from_slice(peer.as_bytes());
        statement.extend_from_slice(&seat.0.to_be_bytes());
    }
    append_length_prefixed(&mut statement, &proposal.proposer_signature)?;
    let mut approvals = committed.certificate.approvals().to_vec();
    approvals.sort_unstable_by_key(crate::RosterChangeApproval::voter);
    statement.extend_from_slice(
        &u32::try_from(approvals.len())
            .map_err(ClientError::new)?
            .to_be_bytes(),
    );
    for approval in approvals {
        statement.extend_from_slice(approval.voter().as_bytes());
        append_length_prefixed(&mut statement, approval.signature())?;
    }
    Ok(statement)
}

/// Append bytes with a checked big-endian length prefix.
pub(super) fn append_length_prefixed(
    output: &mut Vec<u8>,
    bytes: &[u8],
) -> Result<(), ClientError> {
    let length = u32::try_from(bytes.len()).map_err(ClientError::new)?;
    output.extend_from_slice(&length.to_be_bytes());
    output.extend_from_slice(bytes);
    Ok(())
}
