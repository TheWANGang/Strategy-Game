//! Deterministic leadership state machine.

use std::collections::{BTreeMap, BTreeSet};

use mesh::{Event as MeshEvent, PeerId};
use prost::Message;

use crate::LEADERSHIP_PROTOCOL_VERSION;
use crate::auth::{Signer, Verifier};
use crate::error::{LeadershipError, Result};
use crate::roster::Roster;
use crate::wire::{
    ActivationStatement, ElectionCertificate as WireCertificate, LeadershipEnvelope,
    RefereeActivation, Vote as WireVote, VoteStatement, leadership_envelope,
};

const GAME_ID_MAX_BYTES: usize = 256;
const MAX_LEADERSHIP_MESSAGE_BYTES: usize = 16 * 1024;
const VOTE_DOMAIN: &str = "sg.game.v1.leadership.vote";
const ACTIVATION_DOMAIN: &str = "sg.game.v1.leadership.activation";

/// Opaque identifier for one game session.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GameId(Vec<u8>);

impl GameId {
    /// Create a game id containing between 1 and 256 bytes.
    ///
    /// # Errors
    /// Returns an error if `bytes` is empty or exceeds 256 bytes.
    pub fn new(bytes: impl Into<Vec<u8>>) -> Result<Self> {
        let bytes = bytes.into();
        if bytes.is_empty() || bytes.len() > GAME_ID_MAX_BYTES {
            return Err(LeadershipError::InvalidGameId);
        }
        Ok(Self(bytes))
    }

    /// Raw game-id bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Persisted highest term and local vote for that term.
///
/// The caller must durably save values emitted in [`Effect::PersistState`]
/// before passing them back with [`Input::StoragePersisted`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedState {
    game_id: GameId,
    roster_epoch: u64,
    highest_term: u64,
    voted_for: Option<PeerId>,
}

impl PersistedState {
    /// Create persisted state loaded by or returned from the application.
    ///
    /// The game id and roster epoch are checked when the state is supplied to
    /// [`LeadershipMachine::new`].
    #[must_use]
    pub fn new(
        game_id: GameId,
        roster_epoch: u64,
        highest_term: u64,
        voted_for: Option<PeerId>,
    ) -> Self {
        Self {
            game_id,
            roster_epoch,
            highest_term,
            voted_for,
        }
    }

    /// Game whose leadership record this state belongs to.
    #[must_use]
    pub fn game_id(&self) -> &GameId {
        &self.game_id
    }

    /// Roster epoch whose leadership record this state belongs to.
    #[must_use]
    pub const fn roster_epoch(&self) -> u64 {
        self.roster_epoch
    }

    /// Highest election term durably observed by this peer.
    #[must_use]
    pub const fn highest_term(&self) -> u64 {
        self.highest_term
    }

    /// Candidate this peer voted for in `highest_term`, if any.
    #[must_use]
    pub const fn voted_for(&self) -> Option<PeerId> {
        self.voted_for
    }
}

/// Observable phase of the local leadership protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeadershipState {
    /// No referee has been elected yet.
    AwaitingInitialElection,
    /// A referee is active for this leadership term.
    Active {
        /// Current referee.
        referee: PeerId,
        /// Current leadership term.
        term: u64,
    },
    /// The current referee is unreachable; no new turns should advance.
    Paused {
        /// Referee peers are waiting to return.
        referee: PeerId,
        /// Last active term.
        term: u64,
    },
    /// An explicit vote is in progress.
    Voting {
        /// Term being voted on.
        term: u64,
        /// Referee before the vote, if one existed.
        previous_referee: Option<PeerId>,
    },
    /// A quorum elected a referee, but the caller has not confirmed state
    /// recovery and activation yet.
    ElectedAwaitingActivation {
        /// Elected referee.
        referee: PeerId,
        /// Elected term.
        term: u64,
    },
}

/// A verified ballot from one roster member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoteRecord {
    voter: PeerId,
    candidate: PeerId,
    signature: Vec<u8>,
}

impl VoteRecord {
    /// Peer that cast the ballot.
    #[must_use]
    pub const fn voter(&self) -> PeerId {
        self.voter
    }

    /// Candidate named by the ballot.
    #[must_use]
    pub const fn candidate(&self) -> PeerId {
        self.candidate
    }

    /// Signature bytes carried by the ballot.
    #[must_use]
    pub fn signature(&self) -> &[u8] {
        &self.signature
    }
}

/// Strict-majority proof that one candidate was elected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElectionCertificate {
    roster_epoch: u64,
    term: u64,
    candidate: PeerId,
    votes: Vec<VoteRecord>,
}

impl ElectionCertificate {
    /// Roster epoch used to calculate the quorum.
    #[must_use]
    pub const fn roster_epoch(&self) -> u64 {
        self.roster_epoch
    }

    /// Election term.
    #[must_use]
    pub const fn term(&self) -> u64 {
        self.term
    }

    /// Elected candidate.
    #[must_use]
    pub const fn candidate(&self) -> PeerId {
        self.candidate
    }

    /// Valid ballots included in the certificate.
    #[must_use]
    pub fn votes(&self) -> &[VoteRecord] {
        &self.votes
    }
}

/// Input handled by [`LeadershipMachine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Start an election and nominate the local peer with its first ballot.
    StartElection {
        /// Must be the local peer.
        candidate: PeerId,
    },
    /// Cast a local vote after observing the candidate's self-nomination.
    CastVote {
        /// Election term displayed to the local player.
        term: u64,
        /// Candidate selected by the local player.
        candidate: PeerId,
    },
    /// Restart a split or expired election and self-nominate in the next term.
    RestartElection {
        /// Election term that expired or split.
        term: u64,
        /// Must be the local peer.
        candidate: PeerId,
    },
    /// Report that the requested state has been durably stored.
    StoragePersisted(PersistedState),
    /// Report that the requested state could not be durably stored.
    StorageFailed,
    /// Confirm that the elected local referee has recovered full game state.
    StateRestored {
        /// Term whose state has been recovered.
        term: u64,
    },
    /// Confirm that the current referee's application checkpoint has been
    /// restored after a same-term reconnect.
    CurrentRefereeRestored {
        /// Term of the referee whose checkpoint was verified.
        term: u64,
    },
    /// Forward one event from the mesh client.
    MeshEvent(MeshEvent),
}

/// Side effect for the caller to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// State that must be durably persisted before any associated vote is
    /// signed or sent.
    PersistState(PersistedState),
    /// Send an opaque leadership payload to one roster member with
    /// `Mesh::send`.
    SendTo {
        /// Destination roster member.
        peer: PeerId,
        /// Versioned Protobuf payload.
        payload: Vec<u8>,
    },
    /// The local observable state changed.
    StateChanged(LeadershipState),
    /// A roster member nominated themselves in this election term.
    CandidateNominated {
        /// Election term.
        term: u64,
        /// Self-nominated candidate.
        candidate: PeerId,
    },
    /// A strict-majority certificate is ready for the game layer.
    ElectionCertified(ElectionCertificate),
    /// Every roster member voted in an election, but no candidate received a
    /// strict majority.
    ElectionSplit {
        /// Election term with the split vote.
        term: u64,
    },
}

/// Stateless leadership state machine.
///
/// The caller owns the mesh event loop, durable storage, and cryptographic
/// implementation. A vote is not emitted until the caller acknowledges the
/// corresponding [`Effect::PersistState`].
#[derive(Debug)]
pub struct LeadershipMachine {
    game_id: GameId,
    local_peer: PeerId,
    roster: Roster,
    state: LeadershipState,
    current_term: u64,
    highest_term: u64,
    persisted: PersistedState,
    pending: Option<PendingPersistence>,
    votes: BTreeMap<PeerId, VoteRecord>,
    voter_choices: BTreeMap<PeerId, PeerId>,
    certificate: Option<ElectionCertificate>,
    activation_signature: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
struct PendingPersistence {
    expected: PersistedState,
    action: PendingAction,
}

#[derive(Debug, Clone)]
enum PendingAction {
    LocalVote {
        term: u64,
        candidate: PeerId,
        previous_referee: Option<PeerId>,
    },
    RemoteVote {
        term: u64,
        vote: VoteRecord,
        previous_referee: Option<PeerId>,
    },
    RemoteCertificate(ElectionCertificate),
    RemoteActivation {
        certificate: ElectionCertificate,
        referee: PeerId,
        signature: Vec<u8>,
    },
}

impl LeadershipMachine {
    /// Create a machine for a game with a fixed voter roster.
    ///
    /// `current_referee` and `current_term` are the game layer's last
    /// activated authority. A persisted term newer than that authority
    /// restores the machine into that election's non-active `Voting` state.
    ///
    /// # Errors
    ///
    /// Returns an error if the local peer, current referee, or persisted vote
    /// is not in the roster.
    pub fn new(
        game_id: GameId,
        local_peer: PeerId,
        roster: Roster,
        current_referee: Option<PeerId>,
        current_term: u64,
        persisted: PersistedState,
    ) -> Result<Self> {
        if !roster.contains(local_peer) {
            return Err(LeadershipError::LocalPeerNotMember(local_peer));
        }
        if persisted.game_id != game_id || persisted.roster_epoch != roster.epoch() {
            return Err(LeadershipError::PersistedStateScopeMismatch);
        }
        if let Some(referee) = current_referee
            && !roster.contains(referee)
        {
            return Err(LeadershipError::CandidateNotMember(referee));
        }
        if let Some(candidate) = persisted.voted_for
            && !roster.contains(candidate)
        {
            return Err(LeadershipError::CandidateNotMember(candidate));
        }
        if persisted.voted_for.is_some() && persisted.highest_term == 0 {
            return Err(LeadershipError::InvalidMessage(
                "a persisted vote requires a nonzero term",
            ));
        }

        let state = if persisted.highest_term > current_term {
            LeadershipState::Voting {
                term: persisted.highest_term,
                previous_referee: current_referee,
            }
        } else {
            match current_referee {
                None => LeadershipState::AwaitingInitialElection,
                Some(referee) => LeadershipState::Active {
                    referee,
                    term: current_term,
                },
            }
        };
        let highest_term = current_term.max(persisted.highest_term);
        Ok(Self {
            game_id,
            local_peer,
            roster,
            state,
            current_term,
            highest_term,
            persisted,
            pending: None,
            votes: BTreeMap::new(),
            voter_choices: BTreeMap::new(),
            certificate: None,
            activation_signature: None,
        })
    }

    /// Current observable leadership state.
    #[must_use]
    pub fn state(&self) -> &LeadershipState {
        &self.state
    }

    /// The roster used for leadership votes.
    #[must_use]
    pub const fn roster(&self) -> &Roster {
        &self.roster
    }

    /// Install a certified next-epoch roster while preserving the active
    /// referee and term.
    ///
    /// `persisted` must be the durable, vote-free baseline for the new epoch.
    /// The caller is responsible for saving it before calling this method.
    ///
    /// # Errors
    ///
    /// Returns an error if the transition is not an exact one-peer expansion,
    /// the local peer or active referee is missing, or the persisted baseline
    /// does not match the game, epoch, and active term.
    pub fn install_roster(&mut self, roster: Roster, persisted: PersistedState) -> Result<()> {
        let LeadershipState::Active { referee, term } = self.state else {
            return Err(LeadershipError::InvalidState(
                "roster changes require an active referee",
            ));
        };
        let is_one_peer_expansion = self.roster.epoch().checked_add(1) == Some(roster.epoch())
            && roster.len() == self.roster.len() + 1
            && self.roster.members().all(|member| roster.contains(member));
        if !is_one_peer_expansion {
            return Err(LeadershipError::InvalidRosterChange(
                "new roster must add exactly one peer in the next epoch",
            ));
        }
        if !roster.contains(self.local_peer) || !roster.contains(referee) {
            return Err(LeadershipError::InvalidRosterChange(
                "new roster omits the local peer or active referee",
            ));
        }
        if persisted.game_id != self.game_id
            || persisted.roster_epoch != roster.epoch()
            || persisted.highest_term != term
            || persisted.voted_for.is_some()
        {
            return Err(LeadershipError::PersistedStateScopeMismatch);
        }

        self.roster = roster;
        self.state = LeadershipState::Active { referee, term };
        self.current_term = term;
        self.highest_term = term;
        self.persisted = persisted;
        self.pending = None;
        self.votes.clear();
        self.voter_choices.clear();
        self.certificate = None;
        self.activation_signature = None;
        Ok(())
    }

    /// Candidates that have explicitly nominated themselves in the current
    /// election term.
    #[must_use]
    pub fn nominated_candidates(&self) -> Vec<PeerId> {
        self.voter_choices
            .iter()
            .filter_map(|(voter, candidate)| (voter == candidate).then_some(*candidate))
            .collect()
    }

    /// Whether a peer has nominated themselves in the current election term.
    #[must_use]
    pub fn is_nominated_candidate(&self, candidate: PeerId) -> bool {
        self.voter_choices.get(&candidate) == Some(&candidate)
    }

    /// Return the signed active-leadership proof for the current referee.
    ///
    /// # Errors
    /// Returns an error if encoding the proof exceeds the protocol size limit.
    pub fn active_proof(&self) -> Result<Option<Vec<u8>>> {
        let LeadershipState::Active { referee, term } = self.state else {
            return Ok(None);
        };
        let (Some(certificate), Some(signature)) = (
            self.certificate.as_ref(),
            self.activation_signature.as_ref(),
        ) else {
            return Ok(None);
        };
        let activation = RefereeActivation {
            referee: referee.to_vec(),
            certificate: Some(Self::certificate_to_wire(certificate)),
            signature: signature.clone(),
        };
        self.encode(term, leadership_envelope::Body::Activation(activation))
            .map(Some)
    }

    /// Verify a serialized activation envelope against a game and roster.
    ///
    /// # Errors
    /// Returns an error for an invalid envelope, certificate, quorum, or
    /// activation signature.
    pub fn verify_active_proof(
        game_id: &GameId,
        roster: &Roster,
        payload: &[u8],
        verifier: &impl Verifier,
    ) -> Result<(PeerId, u64)> {
        if payload.len() > MAX_LEADERSHIP_MESSAGE_BYTES {
            return Err(LeadershipError::InvalidMessage(
                "active proof exceeds size limit",
            ));
        }
        let envelope = LeadershipEnvelope::decode(payload)
            .map_err(|_| LeadershipError::InvalidMessage("malformed active proof"))?;
        if envelope.version != LEADERSHIP_PROTOCOL_VERSION {
            return Err(LeadershipError::InvalidMessage(
                "unsupported active proof version",
            ));
        }
        if envelope.game_id != game_id.0 {
            return Err(LeadershipError::WrongGame);
        }
        if envelope.roster_epoch != roster.epoch() {
            return Err(LeadershipError::WrongRoster);
        }
        let Some(leadership_envelope::Body::Activation(activation)) = envelope.body else {
            return Err(LeadershipError::InvalidMessage(
                "active proof does not contain an activation",
            ));
        };
        let referee = PeerId::from_slice(&activation.referee)
            .map_err(|_| LeadershipError::InvalidMessage("invalid active referee id"))?;
        let wire_certificate = activation
            .certificate
            .ok_or(LeadershipError::InvalidMessage(
                "active proof is missing its election certificate",
            ))?;
        let persisted = PersistedState::new(game_id.clone(), roster.epoch(), 0, None);
        let validator = Self::new(game_id.clone(), referee, roster.clone(), None, 0, persisted)?;
        let certificate =
            validator.verify_certificate(envelope.term, wire_certificate, verifier)?;
        if certificate.candidate != referee {
            return Err(LeadershipError::InvalidMessage(
                "activation referee does not match election certificate",
            ));
        }
        validator.verify_activation(referee, envelope.term, &activation.signature, verifier)?;
        Ok((referee, envelope.term))
    }

    /// Restore the machine to an active authority from a verified activation
    /// proof.
    ///
    /// The caller must separately authenticate the application game state
    /// associated with the proof before allowing game actions.
    ///
    /// # Errors
    ///
    /// Returns an error if the proof is invalid, stale, or conflicts with the
    /// durable vote recorded for this game and roster.
    pub fn restore_active_proof(
        &mut self,
        payload: &[u8],
        verifier: &impl Verifier,
    ) -> Result<(PeerId, u64)> {
        let (referee, term) =
            Self::verify_active_proof(&self.game_id, &self.roster, payload, verifier)?;
        if term < self.highest_term || self.persisted.highest_term > term {
            return Err(LeadershipError::StaleTerm {
                received: term,
                current: self.highest_term.max(self.persisted.highest_term),
            });
        }
        if self.persisted.highest_term == term
            && self
                .persisted
                .voted_for
                .is_some_and(|candidate| candidate != referee)
        {
            return Err(LeadershipError::InvalidMessage(
                "active proof conflicts with the durable election vote",
            ));
        }

        let envelope = LeadershipEnvelope::decode(payload)
            .map_err(|_| LeadershipError::InvalidMessage("malformed active proof"))?;
        let Some(leadership_envelope::Body::Activation(activation)) = envelope.body else {
            return Err(LeadershipError::InvalidMessage(
                "active proof does not contain an activation",
            ));
        };
        let wire_certificate = activation
            .certificate
            .ok_or(LeadershipError::InvalidMessage(
                "active proof is missing its election certificate",
            ))?;
        let certificate = self.verify_certificate(term, wire_certificate, verifier)?;
        self.verify_activation(referee, term, &activation.signature, verifier)?;

        self.current_term = term;
        self.highest_term = term;
        self.state = LeadershipState::Active { referee, term };
        self.votes = certificate
            .votes
            .iter()
            .cloned()
            .map(|vote| (vote.voter, vote))
            .collect();
        self.voter_choices = certificate
            .votes
            .iter()
            .map(|vote| (vote.voter, vote.candidate))
            .collect();
        self.certificate = Some(certificate);
        self.activation_signature = Some(activation.signature);
        Ok((referee, term))
    }

    /// Highest term observed by this machine.
    #[must_use]
    pub const fn highest_term(&self) -> u64 {
        self.highest_term
    }

    /// Process one local command, persistence completion, or mesh event.
    ///
    /// Authentication is supplied by the caller so the crate does not select
    /// a signing algorithm or own keys.
    ///
    /// # Errors
    ///
    /// Returns a typed error for invalid state transitions, malformed
    /// messages, failed persistence, or signature failures.
    pub fn handle(
        &mut self,
        input: Input,
        signer: &impl Signer,
        verifier: &impl Verifier,
    ) -> Result<Vec<Effect>> {
        if self.pending.is_some()
            && !matches!(&input, Input::StoragePersisted(_) | Input::StorageFailed)
        {
            return Err(LeadershipError::InvalidState(
                "waiting for durable storage completion",
            ));
        }

        match input {
            Input::StartElection { candidate } => self.start_election(candidate),
            Input::CastVote { term, candidate } => self.cast_vote(term, candidate, signer),
            Input::RestartElection { term, candidate } => self.restart_election(term, candidate),
            Input::StoragePersisted(state) => self.storage_persisted(state, signer),
            Input::StorageFailed => self.storage_failed(),
            Input::StateRestored { term } => self.activate(term, signer),
            Input::CurrentRefereeRestored { term } => self.current_referee_restored(term),
            Input::MeshEvent(event) => self.handle_mesh_event(event, verifier),
        }
    }

    fn current_referee_restored(&mut self, term: u64) -> Result<Vec<Effect>> {
        let LeadershipState::Paused {
            referee,
            term: paused_term,
        } = self.state
        else {
            return Err(LeadershipError::InvalidState(
                "current-referee restoration requires a paused leader",
            ));
        };
        if paused_term != term || self.highest_term != term {
            return Err(LeadershipError::StaleTerm {
                received: term,
                current: self.highest_term,
            });
        }
        self.state = LeadershipState::Active { referee, term };
        Ok(vec![Effect::StateChanged(self.state.clone())])
    }

    fn start_election(&mut self, candidate: PeerId) -> Result<Vec<Effect>> {
        if !matches!(
            &self.state,
            LeadershipState::AwaitingInitialElection | LeadershipState::Paused { .. }
        ) {
            return Err(LeadershipError::InvalidState(
                "an election may start only before initial leadership or while paused",
            ));
        }
        self.ensure_candidate(candidate)?;
        if candidate != self.local_peer {
            return Err(LeadershipError::InvalidState(
                "an election must be started by nominating the local peer",
            ));
        }
        let term = self
            .highest_term
            .checked_add(1)
            .ok_or(LeadershipError::TermExhausted)?;
        let previous_referee = self.current_referee();
        let expected = self.persisted_state(term, Some(candidate));
        self.pending = Some(PendingPersistence {
            expected: expected.clone(),
            action: PendingAction::LocalVote {
                term,
                candidate,
                previous_referee,
            },
        });
        Ok(vec![Effect::PersistState(expected)])
    }

    fn cast_vote(
        &mut self,
        term: u64,
        candidate: PeerId,
        signer: &impl Signer,
    ) -> Result<Vec<Effect>> {
        self.ensure_candidate(candidate)?;
        if !matches!(&self.state, LeadershipState::Voting { term: active, .. } if *active == term) {
            return Err(LeadershipError::InvalidState(
                "no matching election is in progress",
            ));
        }
        if term < self.highest_term {
            return Err(LeadershipError::StaleTerm {
                received: term,
                current: self.highest_term,
            });
        }
        if self.persisted.highest_term == term {
            return match self.persisted.voted_for {
                Some(previous) if previous == candidate => {
                    self.sign_and_record_local_vote(term, candidate, signer)
                }
                Some(previous) => Err(LeadershipError::AlreadyVoted {
                    term,
                    candidate: previous,
                }),
                None => {
                    if candidate != self.local_peer && !self.is_nominated_candidate(candidate) {
                        return Err(LeadershipError::CandidateNotNominated(candidate));
                    }
                    Ok(self.request_vote_persistence(term, candidate))
                }
            };
        }
        if self.persisted.highest_term > term {
            return Err(LeadershipError::StaleTerm {
                received: term,
                current: self.persisted.highest_term,
            });
        }
        if candidate != self.local_peer && !self.is_nominated_candidate(candidate) {
            return Err(LeadershipError::CandidateNotNominated(candidate));
        }
        Ok(self.request_vote_persistence(term, candidate))
    }

    fn restart_election(&mut self, term: u64, candidate: PeerId) -> Result<Vec<Effect>> {
        self.ensure_candidate(candidate)?;
        if candidate != self.local_peer {
            return Err(LeadershipError::InvalidState(
                "an election restart must nominate the local peer",
            ));
        }
        let LeadershipState::Voting {
            term: active_term, ..
        } = &self.state
        else {
            return Err(LeadershipError::InvalidState(
                "only an active election can be restarted",
            ));
        };
        if *active_term != term {
            return Err(LeadershipError::StaleTerm {
                received: term,
                current: self.highest_term,
            });
        }
        let next_term = self
            .highest_term
            .checked_add(1)
            .ok_or(LeadershipError::TermExhausted)?;
        Ok(self.request_vote_persistence(next_term, candidate))
    }

    fn request_vote_persistence(&mut self, term: u64, candidate: PeerId) -> Vec<Effect> {
        let previous_referee = self.current_referee();
        let expected = self.persisted_state(term, Some(candidate));
        self.pending = Some(PendingPersistence {
            expected: expected.clone(),
            action: PendingAction::LocalVote {
                term,
                candidate,
                previous_referee,
            },
        });
        vec![Effect::PersistState(expected)]
    }

    fn storage_persisted(
        &mut self,
        state: PersistedState,
        signer: &impl Signer,
    ) -> Result<Vec<Effect>> {
        let pending = self
            .pending
            .take()
            .ok_or(LeadershipError::PersistenceMismatch)?;
        if pending.expected != state {
            self.pending = Some(pending);
            return Err(LeadershipError::PersistenceMismatch);
        }
        let previous_highest_term = self.highest_term;
        self.persisted = state;
        self.highest_term = self.highest_term.max(self.persisted.highest_term);
        if self.highest_term > previous_highest_term {
            self.votes.clear();
            self.voter_choices.clear();
            self.certificate = None;
        }
        match pending.action {
            PendingAction::LocalVote {
                term,
                candidate,
                previous_referee,
            } => {
                self.state = LeadershipState::Voting {
                    term,
                    previous_referee,
                };
                let mut effects = vec![Effect::StateChanged(self.state.clone())];
                effects.extend(self.sign_and_record_local_vote(term, candidate, signer)?);
                Ok(effects)
            }
            PendingAction::RemoteVote {
                term,
                vote,
                previous_referee,
            } => {
                self.state = LeadershipState::Voting {
                    term,
                    previous_referee,
                };
                let mut effects = vec![Effect::StateChanged(self.state.clone())];
                effects.extend(self.record_vote(term, vote)?);
                Ok(effects)
            }
            PendingAction::RemoteCertificate(certificate) => self.apply_certificate(certificate),
            PendingAction::RemoteActivation {
                certificate,
                referee,
                signature,
            } => self.apply_activation(certificate, referee, signature),
        }
    }

    fn storage_failed(&mut self) -> Result<Vec<Effect>> {
        if self.pending.take().is_none() {
            return Err(LeadershipError::PersistenceMismatch);
        }
        Err(LeadershipError::PersistenceFailed)
    }

    fn handle_mesh_event(
        &mut self,
        event: MeshEvent,
        verifier: &impl Verifier,
    ) -> Result<Vec<Effect>> {
        match event {
            MeshEvent::PeerUnreachable(peer) => {
                if let LeadershipState::Active { referee, term } = &self.state
                    && *referee == peer
                {
                    self.state = LeadershipState::Paused {
                        referee: *referee,
                        term: *term,
                    };
                    return Ok(vec![Effect::StateChanged(self.state.clone())]);
                }
                Ok(Vec::new())
            }
            MeshEvent::Payload { from, bytes } => self.handle_payload(from, &bytes, verifier),
            _ => Ok(Vec::new()),
        }
    }

    fn handle_payload(
        &mut self,
        from: PeerId,
        bytes: &[u8],
        verifier: &impl Verifier,
    ) -> Result<Vec<Effect>> {
        if bytes.len() > MAX_LEADERSHIP_MESSAGE_BYTES {
            return Err(LeadershipError::InvalidMessage(
                "payload exceeds size limit",
            ));
        }
        let envelope = LeadershipEnvelope::decode(bytes)
            .map_err(|_| LeadershipError::InvalidMessage("invalid Protobuf"))?;
        if envelope.version != LEADERSHIP_PROTOCOL_VERSION {
            return Err(LeadershipError::InvalidMessage("unsupported version"));
        }
        if envelope.game_id != self.game_id.0 {
            return Err(LeadershipError::WrongGame);
        }
        if envelope.roster_epoch != self.roster.epoch() {
            return Err(LeadershipError::WrongRoster);
        }
        let term = envelope.term;
        if term == 0 {
            return Err(LeadershipError::InvalidMessage(
                "term must be greater than zero",
            ));
        }
        match envelope.body {
            Some(leadership_envelope::Body::Vote(vote)) => {
                let record = self.verify_vote(from, term, vote, verifier)?;
                self.receive_vote(term, record)
            }
            Some(leadership_envelope::Body::Certificate(certificate)) => {
                if !self.roster.contains(from) {
                    return Err(LeadershipError::SenderMismatch);
                }
                let certificate = self.verify_certificate(term, certificate, verifier)?;
                self.receive_certificate(certificate)
            }
            Some(leadership_envelope::Body::Activation(activation)) => {
                let referee = PeerId::from_slice(&activation.referee)
                    .map_err(|_| LeadershipError::InvalidMessage("invalid referee id"))?;
                if from != referee {
                    return Err(LeadershipError::SenderMismatch);
                }
                let certificate = self.verify_certificate(
                    term,
                    activation
                        .certificate
                        .ok_or(LeadershipError::InvalidMessage(
                            "activation is missing its election certificate",
                        ))?,
                    verifier,
                )?;
                self.verify_activation(referee, term, &activation.signature, verifier)?;
                self.receive_activation(certificate, referee, activation.signature)
            }
            None => Err(LeadershipError::InvalidMessage("missing message body")),
        }
    }

    fn verify_vote(
        &self,
        from: PeerId,
        term: u64,
        vote: WireVote,
        verifier: &impl Verifier,
    ) -> Result<VoteRecord> {
        let voter = PeerId::from_slice(&vote.voter)
            .map_err(|_| LeadershipError::InvalidMessage("invalid voter id"))?;
        let candidate = PeerId::from_slice(&vote.candidate)
            .map_err(|_| LeadershipError::InvalidMessage("invalid candidate id"))?;
        if from != voter {
            return Err(LeadershipError::SenderMismatch);
        }
        if !self.roster.contains(voter) {
            return Err(LeadershipError::VoterNotMember(voter));
        }
        self.ensure_candidate(candidate)?;
        let statement = self.vote_statement(term, voter, candidate);
        verifier
            .verify(voter, &statement.encode_to_vec(), &vote.signature)
            .map_err(|_| LeadershipError::InvalidSignature(voter))?;
        Ok(VoteRecord {
            voter,
            candidate,
            signature: vote.signature,
        })
    }

    fn receive_vote(&mut self, term: u64, vote: VoteRecord) -> Result<Vec<Effect>> {
        if term < self.highest_term {
            return Err(LeadershipError::StaleTerm {
                received: term,
                current: self.highest_term,
            });
        }
        if term > self.highest_term {
            if self.pending.is_some() {
                return Err(LeadershipError::InvalidState(
                    "another persistence operation is pending",
                ));
            }
            let previous_referee = self.current_referee();
            let expected = self.persisted_state(term, None);
            self.pending = Some(PendingPersistence {
                expected: expected.clone(),
                action: PendingAction::RemoteVote {
                    term,
                    vote,
                    previous_referee,
                },
            });
            return Ok(vec![Effect::PersistState(expected)]);
        }
        if !matches!(&self.state, LeadershipState::Voting { term: active, .. } if *active == term) {
            return Err(LeadershipError::InvalidState(
                "vote received without an active election",
            ));
        }
        self.record_vote(term, vote)
    }

    fn record_vote(&mut self, term: u64, vote: VoteRecord) -> Result<Vec<Effect>> {
        if let Some(previous) = self.voter_choices.get(&vote.voter) {
            return if *previous == vote.candidate {
                Ok(Vec::new())
            } else {
                Err(LeadershipError::EquivocatingVote(vote.voter))
            };
        }
        let voter = vote.voter;
        let voted_candidate = vote.candidate;
        let is_nomination = voter == voted_candidate;
        self.voter_choices.insert(voter, voted_candidate);
        self.votes.insert(voter, vote);
        let mut effects = if is_nomination {
            vec![Effect::CandidateNominated {
                term,
                candidate: voted_candidate,
            }]
        } else {
            Vec::new()
        };

        let candidate = self
            .voter_choices
            .iter()
            .filter_map(|(voter, candidate)| (voter == candidate).then_some(*candidate))
            .find(|candidate| {
                self.voter_choices
                    .values()
                    .filter(|choice| *choice == candidate)
                    .count()
                    >= self.roster.quorum()
            });
        let Some(candidate) = candidate else {
            if self.voter_choices.len() == self.roster.len() {
                effects.push(Effect::ElectionSplit { term });
            }
            return Ok(effects);
        };

        let certificate = self.make_certificate(term, candidate)?;
        let certificate_payload = match self.encode(
            term,
            leadership_envelope::Body::Certificate(Self::certificate_to_wire(&certificate)),
        ) {
            Ok(payload) => payload,
            Err(error) => {
                self.voter_choices.remove(&voter);
                self.votes.remove(&voter);
                return Err(error);
            }
        };
        effects.extend(self.set_elected(&certificate));
        effects.push(Effect::ElectionCertified(certificate.clone()));
        effects.extend(self.broadcast(&certificate_payload));
        Ok(effects)
    }

    fn receive_certificate(&mut self, certificate: ElectionCertificate) -> Result<Vec<Effect>> {
        if certificate.term < self.highest_term {
            return Err(LeadershipError::StaleTerm {
                received: certificate.term,
                current: self.highest_term,
            });
        }
        if certificate.term > self.highest_term {
            let expected = self.persisted_state(certificate.term, None);
            self.pending = Some(PendingPersistence {
                expected: expected.clone(),
                action: PendingAction::RemoteCertificate(certificate),
            });
            return Ok(vec![Effect::PersistState(expected)]);
        }
        self.apply_certificate(certificate)
    }

    fn verify_certificate(
        &self,
        term: u64,
        wire: WireCertificate,
        verifier: &impl Verifier,
    ) -> Result<ElectionCertificate> {
        let candidate = PeerId::from_slice(&wire.candidate)
            .map_err(|_| LeadershipError::InvalidMessage("invalid certificate candidate"))?;
        self.ensure_candidate(candidate)?;
        let mut unique = BTreeSet::new();
        let mut votes = Vec::with_capacity(wire.votes.len());
        for vote in wire.votes {
            let record = self.verify_vote(
                PeerId::from_slice(&vote.voter)
                    .map_err(|_| LeadershipError::InvalidMessage("invalid voter id"))?,
                term,
                vote,
                verifier,
            )?;
            if record.candidate != candidate {
                return Err(LeadershipError::InvalidMessage(
                    "certificate contains a vote for another candidate",
                ));
            }
            if !unique.insert(record.voter) {
                return Err(LeadershipError::InvalidMessage(
                    "certificate contains duplicate voters",
                ));
            }
            votes.push(record);
        }
        if votes.len() < self.roster.quorum() {
            return Err(LeadershipError::InsufficientQuorum {
                required: self.roster.quorum(),
                received: votes.len(),
            });
        }
        if !votes
            .iter()
            .any(|vote| vote.voter == candidate && vote.candidate == candidate)
        {
            return Err(LeadershipError::InvalidMessage(
                "certificate candidate did not nominate themselves",
            ));
        }
        Ok(ElectionCertificate {
            roster_epoch: self.roster.epoch(),
            term,
            candidate,
            votes,
        })
    }

    fn apply_certificate(&mut self, certificate: ElectionCertificate) -> Result<Vec<Effect>> {
        if certificate.term < self.highest_term {
            return Err(LeadershipError::StaleTerm {
                received: certificate.term,
                current: self.highest_term,
            });
        }
        if let Some(current) = &self.certificate
            && current.term == certificate.term
        {
            if current.candidate == certificate.candidate {
                return Ok(Vec::new());
            }
            return Err(LeadershipError::InvalidMessage(
                "conflicting certificates for one term",
            ));
        }
        if certificate.term <= self.current_term {
            return Err(LeadershipError::StaleTerm {
                received: certificate.term,
                current: self.current_term,
            });
        }
        self.highest_term = self.highest_term.max(certificate.term);
        self.votes.clear();
        self.voter_choices.clear();
        for vote in &certificate.votes {
            self.voter_choices.insert(vote.voter, vote.candidate);
            self.votes.insert(vote.voter, vote.clone());
        }
        let effects = self.set_elected(&certificate);
        let mut output = effects;
        output.push(Effect::ElectionCertified(certificate));
        Ok(output)
    }

    fn receive_activation(
        &mut self,
        certificate: ElectionCertificate,
        referee: PeerId,
        signature: Vec<u8>,
    ) -> Result<Vec<Effect>> {
        if certificate.term > self.highest_term {
            let expected = self.persisted_state(certificate.term, None);
            self.pending = Some(PendingPersistence {
                expected: expected.clone(),
                action: PendingAction::RemoteActivation {
                    certificate,
                    referee,
                    signature,
                },
            });
            return Ok(vec![Effect::PersistState(expected)]);
        }
        self.apply_activation(certificate, referee, signature)
    }

    fn apply_activation(
        &mut self,
        certificate: ElectionCertificate,
        referee: PeerId,
        signature: Vec<u8>,
    ) -> Result<Vec<Effect>> {
        if certificate.candidate != referee {
            return Err(LeadershipError::InvalidMessage(
                "activation referee does not match certificate",
            ));
        }
        if certificate.term < self.highest_term {
            return Err(LeadershipError::StaleTerm {
                received: certificate.term,
                current: self.highest_term,
            });
        }
        if let LeadershipState::Active {
            referee: active_referee,
            term: active_term,
        } = &self.state
            && *active_term == certificate.term
            && *active_referee == referee
        {
            self.certificate = Some(certificate);
            self.activation_signature = Some(signature);
            return Ok(Vec::new());
        }
        if let Some(current) = &self.certificate
            && current.term == certificate.term
            && current.candidate != referee
        {
            return Err(LeadershipError::InvalidMessage(
                "activation conflicts with the certificate for this term",
            ));
        }
        if certificate.term <= self.current_term {
            return Err(LeadershipError::StaleTerm {
                received: certificate.term,
                current: self.current_term,
            });
        }
        if self.local_peer == referee {
            return Err(LeadershipError::InvalidState(
                "local referee must confirm state restoration before activation",
            ));
        }
        self.highest_term = certificate.term;
        self.current_term = certificate.term;
        self.votes.clear();
        self.voter_choices.clear();
        for vote in &certificate.votes {
            self.voter_choices.insert(vote.voter, vote.candidate);
            self.votes.insert(vote.voter, vote.clone());
        }
        self.certificate = Some(certificate);
        self.activation_signature = Some(signature);
        self.state = LeadershipState::Active {
            referee,
            term: self.current_term,
        };
        Ok(vec![Effect::StateChanged(self.state.clone())])
    }

    fn activate(&mut self, term: u64, signer: &impl Signer) -> Result<Vec<Effect>> {
        let LeadershipState::ElectedAwaitingActivation {
            referee,
            term: elected_term,
        } = &self.state
        else {
            return Err(LeadershipError::InvalidState(
                "no elected referee is waiting for state restoration",
            ));
        };
        if term != *elected_term || *referee != self.local_peer {
            return Err(LeadershipError::InvalidState(
                "only the elected local referee can activate this term",
            ));
        }
        let certificate = self
            .certificate
            .clone()
            .ok_or(LeadershipError::InvalidState(
                "election certificate is unavailable",
            ))?;
        let referee = *referee;
        let statement = self.activation_statement(term, referee);
        let signature = signer
            .sign(&statement.encode_to_vec())
            .map_err(LeadershipError::Authentication)?;
        self.activation_signature = Some(signature.clone());
        let activation = RefereeActivation {
            referee: referee.to_vec(),
            certificate: Some(Self::certificate_to_wire(&certificate)),
            signature,
        };
        let payload = self.encode(term, leadership_envelope::Body::Activation(activation))?;
        self.current_term = term;
        self.state = LeadershipState::Active { referee, term };
        let mut effects = vec![Effect::StateChanged(self.state.clone())];
        effects.extend(self.broadcast(&payload));
        Ok(effects)
    }

    fn verify_activation(
        &self,
        referee: PeerId,
        term: u64,
        signature: &[u8],
        verifier: &impl Verifier,
    ) -> Result<()> {
        let statement = self.activation_statement(term, referee);
        verifier
            .verify(referee, &statement.encode_to_vec(), signature)
            .map_err(|_| LeadershipError::InvalidSignature(referee))
    }

    fn sign_and_record_local_vote(
        &mut self,
        term: u64,
        candidate: PeerId,
        signer: &impl Signer,
    ) -> Result<Vec<Effect>> {
        let statement = self.vote_statement(term, self.local_peer, candidate);
        let signature = signer
            .sign(&statement.encode_to_vec())
            .map_err(LeadershipError::Authentication)?;
        let vote = VoteRecord {
            voter: self.local_peer,
            candidate,
            signature,
        };
        let payload = self.encode(
            term,
            leadership_envelope::Body::Vote(Self::vote_to_wire(&vote)),
        )?;
        let mut effects = self.broadcast(&payload);
        effects.extend(self.record_vote(term, vote)?);
        Ok(effects)
    }

    fn make_certificate(&self, term: u64, candidate: PeerId) -> Result<ElectionCertificate> {
        let mut votes: Vec<_> = self
            .votes
            .values()
            .filter(|vote| vote.voter == candidate && vote.candidate == candidate)
            .cloned()
            .collect();
        let remaining = self.roster.quorum().saturating_sub(votes.len());
        votes.extend(
            self.votes
                .values()
                .filter(|vote| vote.candidate == candidate && vote.voter != candidate)
                .take(remaining)
                .cloned(),
        );
        if votes.len() < self.roster.quorum() {
            return Err(LeadershipError::InsufficientQuorum {
                required: self.roster.quorum(),
                received: votes.len(),
            });
        }
        Ok(ElectionCertificate {
            roster_epoch: self.roster.epoch(),
            term,
            candidate,
            votes,
        })
    }

    fn set_elected(&mut self, certificate: &ElectionCertificate) -> Vec<Effect> {
        self.highest_term = self.highest_term.max(certificate.term);
        self.certificate = Some(certificate.clone());
        self.state = LeadershipState::ElectedAwaitingActivation {
            referee: certificate.candidate,
            term: certificate.term,
        };
        vec![Effect::StateChanged(self.state.clone())]
    }

    fn broadcast(&self, payload: &[u8]) -> Vec<Effect> {
        self.roster
            .members()
            .filter(|peer| *peer != self.local_peer)
            .map(|peer| Effect::SendTo {
                peer,
                payload: payload.to_vec(),
            })
            .collect()
    }

    fn encode(&self, term: u64, body: leadership_envelope::Body) -> Result<Vec<u8>> {
        let envelope = LeadershipEnvelope {
            version: LEADERSHIP_PROTOCOL_VERSION,
            game_id: self.game_id.0.clone(),
            roster_epoch: self.roster.epoch(),
            term,
            body: Some(body),
        };
        let payload = envelope.encode_to_vec();
        if payload.len() > MAX_LEADERSHIP_MESSAGE_BYTES {
            return Err(LeadershipError::InvalidMessage(
                "encoded payload exceeds size limit",
            ));
        }
        Ok(payload)
    }

    fn vote_statement(&self, term: u64, voter: PeerId, candidate: PeerId) -> VoteStatement {
        VoteStatement {
            domain: VOTE_DOMAIN.to_owned(),
            version: LEADERSHIP_PROTOCOL_VERSION,
            game_id: self.game_id.0.clone(),
            roster_epoch: self.roster.epoch(),
            term,
            voter: voter.to_vec(),
            candidate: candidate.to_vec(),
        }
    }

    fn activation_statement(&self, term: u64, referee: PeerId) -> ActivationStatement {
        ActivationStatement {
            domain: ACTIVATION_DOMAIN.to_owned(),
            version: LEADERSHIP_PROTOCOL_VERSION,
            game_id: self.game_id.0.clone(),
            roster_epoch: self.roster.epoch(),
            term,
            referee: referee.to_vec(),
        }
    }

    fn vote_to_wire(vote: &VoteRecord) -> WireVote {
        WireVote {
            voter: vote.voter.to_vec(),
            candidate: vote.candidate.to_vec(),
            signature: vote.signature.clone(),
        }
    }

    fn certificate_to_wire(certificate: &ElectionCertificate) -> WireCertificate {
        WireCertificate {
            candidate: certificate.candidate.to_vec(),
            votes: certificate.votes.iter().map(Self::vote_to_wire).collect(),
        }
    }

    fn current_referee(&self) -> Option<PeerId> {
        match &self.state {
            LeadershipState::Active { referee, .. } | LeadershipState::Paused { referee, .. } => {
                Some(*referee)
            }
            LeadershipState::Voting {
                previous_referee, ..
            } => *previous_referee,
            LeadershipState::ElectedAwaitingActivation { referee, .. } => Some(*referee),
            LeadershipState::AwaitingInitialElection => None,
        }
    }

    fn ensure_candidate(&self, candidate: PeerId) -> Result<()> {
        if self.roster.contains(candidate) {
            Ok(())
        } else {
            Err(LeadershipError::CandidateNotMember(candidate))
        }
    }

    fn persisted_state(&self, highest_term: u64, voted_for: Option<PeerId>) -> PersistedState {
        PersistedState::new(
            self.game_id.clone(),
            self.roster.epoch(),
            highest_term,
            voted_for,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::auth::SignatureError;

    #[derive(Debug, Default)]
    struct TestSigner {
        calls: Cell<usize>,
    }

    impl Signer for TestSigner {
        fn sign(&self, statement: &[u8]) -> std::result::Result<Vec<u8>, SignatureError> {
            self.calls.set(self.calls.get() + 1);
            Ok(statement.to_vec())
        }
    }

    #[derive(Debug)]
    struct TestVerifier;

    impl Verifier for TestVerifier {
        fn verify(
            &self,
            _signer: PeerId,
            statement: &[u8],
            signature: &[u8],
        ) -> std::result::Result<(), SignatureError> {
            if statement == signature {
                Ok(())
            } else {
                Err(SignatureError::new("signature mismatch"))
            }
        }
    }

    fn assert_active_proof(
        game_id: &GameId,
        roster: &Roster,
        proof: &[u8],
        expected: PeerId,
        verifier: &TestVerifier,
    ) {
        assert_eq!(
            LeadershipMachine::verify_active_proof(game_id, roster, proof, verifier)
                .expect("verify active proof"),
            (expected, 1)
        );
        let mut tampered = proof.to_vec();
        tampered.push(0);
        assert!(
            LeadershipMachine::verify_active_proof(game_id, roster, &tampered, verifier).is_err()
        );
    }

    fn restore_proof(proof: &[u8], local: PeerId, members: &[PeerId]) -> LeadershipMachine {
        let verifier = TestVerifier;
        let mut restored = machine(local, members);
        assert_eq!(
            restored
                .restore_active_proof(proof, &verifier)
                .expect("restore active proof"),
            (peer(1), 1)
        );
        restored
    }

    fn rejects_conflicting_vote(proof: &[u8], local: PeerId, referee: PeerId, members: &[PeerId]) {
        let verifier = TestVerifier;
        let id = GameId::new(b"game-1".to_vec()).expect("valid game id");
        let roster = Roster::new(1, members.iter().copied()).expect("valid roster");
        let mut machine =
            LeadershipMachine::new(id, local, roster, None, 0, persisted_state(1, Some(local)))
                .expect("valid persisted vote");
        assert_ne!(local, referee);
        assert!(machine.restore_active_proof(proof, &verifier).is_err());
    }

    fn peer(value: u8) -> PeerId {
        PeerId::from([value; 32])
    }

    fn persisted_state(highest_term: u64, voted_for: Option<PeerId>) -> PersistedState {
        PersistedState::new(
            GameId::new(b"game-1".to_vec()).expect("valid game id"),
            1,
            highest_term,
            voted_for,
        )
    }

    fn machine(local: PeerId, members: &[PeerId]) -> LeadershipMachine {
        LeadershipMachine::new(
            GameId::new(b"game-1".to_vec()).expect("valid game id"),
            local,
            Roster::new(1, members.iter().copied()).expect("valid roster"),
            None,
            0,
            persisted_state(0, None),
        )
        .expect("valid machine")
    }

    fn active_machine(
        local: PeerId,
        members: &[PeerId],
        referee: PeerId,
        term: u64,
    ) -> LeadershipMachine {
        LeadershipMachine::new(
            GameId::new(b"game-1".to_vec()).expect("valid game id"),
            local,
            Roster::new(1, members.iter().copied()).expect("valid roster"),
            Some(referee),
            term,
            persisted_state(term, None),
        )
        .expect("valid active machine")
    }

    #[test]
    fn installing_next_roster_preserves_active_referee_and_term() {
        let referee = peer(1);
        let mut machine = active_machine(referee, &[referee, peer(2)], referee, 4);
        let new_roster = Roster::new(2, [referee, peer(2), peer(3)]).expect("valid roster");
        let baseline = PersistedState::new(
            GameId::new(b"game-1".to_vec()).expect("valid game id"),
            2,
            4,
            None,
        );

        machine
            .install_roster(new_roster.clone(), baseline)
            .expect("install roster");

        assert_eq!(machine.roster(), &new_roster);
        assert_eq!(
            machine.state(),
            &LeadershipState::Active { referee, term: 4 }
        );
        assert_eq!(machine.highest_term(), 4);
    }

    #[test]
    fn installing_roster_rejects_an_invalid_persisted_epoch() {
        let referee = peer(1);
        let mut machine = active_machine(referee, &[referee, peer(2)], referee, 4);
        let new_roster = Roster::new(2, [referee, peer(2), peer(3)]).expect("valid roster");
        let wrong_baseline = PersistedState::new(
            GameId::new(b"game-1".to_vec()).expect("valid game id"),
            1,
            4,
            None,
        );

        assert!(machine.install_roster(new_roster, wrong_baseline).is_err());
        assert_eq!(machine.roster().epoch(), 1);
        assert_eq!(
            machine.state(),
            &LeadershipState::Active { referee, term: 4 }
        );
    }

    #[test]
    fn installing_roster_cannot_resume_a_paused_referee() {
        let referee = peer(1);
        let mut machine = active_machine(referee, &[referee, peer(2)], referee, 4);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        machine
            .handle(
                Input::MeshEvent(MeshEvent::PeerUnreachable(referee)),
                &signer,
                &verifier,
            )
            .expect("pause referee");
        let new_roster = Roster::new(2, [referee, peer(2), peer(3)]).expect("valid roster");
        let baseline = PersistedState::new(
            GameId::new(b"game-1".to_vec()).expect("valid game id"),
            2,
            4,
            None,
        );

        assert!(machine.install_roster(new_roster, baseline).is_err());
        assert!(matches!(machine.state(), LeadershipState::Paused { .. }));
    }

    fn persisted_effect(effects: &[Effect]) -> PersistedState {
        effects
            .iter()
            .find_map(|effect| match effect {
                Effect::PersistState(state) => Some(state.clone()),
                _ => None,
            })
            .expect("persistence effect")
    }

    fn payload_for(effects: &[Effect], peer: PeerId, body: u32) -> Vec<u8> {
        effects
            .iter()
            .find_map(|effect| match effect {
                Effect::SendTo {
                    peer: destination,
                    payload,
                } if *destination == peer => {
                    let envelope =
                        LeadershipEnvelope::decode(payload.as_slice()).expect("valid envelope");
                    (envelope.body.as_ref().map(leadership_body_tag) == Some(body))
                        .then(|| payload.clone())
                }
                _ => None,
            })
            .expect("matching payload")
    }

    fn leadership_body_tag(body: &leadership_envelope::Body) -> u32 {
        match body {
            leadership_envelope::Body::Vote(_) => 10,
            leadership_envelope::Body::Certificate(_) => 11,
            leadership_envelope::Body::Activation(_) => 12,
        }
    }

    fn complete_persistence(
        machine: &mut LeadershipMachine,
        effects: &[Effect],
        signer: &impl Signer,
        verifier: &impl Verifier,
    ) -> Vec<Effect> {
        machine
            .handle(
                Input::StoragePersisted(persisted_effect(effects)),
                signer,
                verifier,
            )
            .expect("persistence completion")
    }

    #[test]
    fn local_vote_is_not_signed_before_durable_storage() {
        let local = peer(1);
        let signer = TestSigner::default();
        let mut machine = machine(local, &[local]);
        let effects = machine
            .handle(
                Input::StartElection { candidate: local },
                &signer,
                &TestVerifier,
            )
            .expect("start election");

        assert_eq!(effects.len(), 1);
        assert!(matches!(effects[0], Effect::PersistState(_)));
        assert_eq!(signer.calls.get(), 0);

        let effects = complete_persistence(&mut machine, &effects, &signer, &TestVerifier);
        assert_eq!(signer.calls.get(), 1);
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::ElectionCertified(_)))
        );
    }

    #[test]
    fn restored_vote_is_republished_without_allowing_a_second_candidate() {
        let p1 = peer(1);
        let p2 = peer(2);
        let signer = TestSigner::default();
        let roster = Roster::new(1, [p1, p2]).expect("valid roster");
        let mut machine = LeadershipMachine::new(
            GameId::new(b"game-1".to_vec()).expect("valid game id"),
            p1,
            roster,
            None,
            0,
            persisted_state(1, Some(p1)),
        )
        .expect("restore machine");

        assert!(matches!(
            machine.state(),
            LeadershipState::Voting { term: 1, .. }
        ));
        assert!(matches!(
            machine.handle(
                Input::CastVote {
                    term: 1,
                    candidate: p2,
                },
                &signer,
                &TestVerifier,
            ),
            Err(LeadershipError::AlreadyVoted { term: 1, candidate }) if candidate == p1
        ));

        let effects = machine
            .handle(
                Input::CastVote {
                    term: 1,
                    candidate: p1,
                },
                &signer,
                &TestVerifier,
            )
            .expect("republish persisted vote");
        assert_eq!(signer.calls.get(), 1);
        assert!(effects.iter().any(|effect| matches!(
            effect,
            Effect::SendTo { peer, .. } if *peer == p2
        )));
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::PersistState(_)))
        );
    }

    #[test]
    fn persisted_state_is_scoped_to_its_game_and_roster_epoch() {
        let local = peer(1);
        let game_id = GameId::new(b"game-1".to_vec()).expect("valid game id");
        let result = LeadershipMachine::new(
            game_id.clone(),
            local,
            Roster::new(2, [local]).expect("valid roster"),
            None,
            0,
            PersistedState::new(game_id, 1, 0, None),
        );
        assert!(matches!(
            result,
            Err(LeadershipError::PersistedStateScopeMismatch)
        ));
    }

    #[test]
    fn failed_persistence_does_not_sign_or_publish_a_vote() {
        let local = peer(1);
        let signer = TestSigner::default();
        let mut machine = machine(local, &[local]);
        machine
            .handle(
                Input::StartElection { candidate: local },
                &signer,
                &TestVerifier,
            )
            .expect("start election");

        assert_eq!(
            machine.handle(Input::StorageFailed, &signer, &TestVerifier),
            Err(LeadershipError::PersistenceFailed)
        );
        assert_eq!(signer.calls.get(), 0);
        assert_eq!(machine.state(), &LeadershipState::AwaitingInitialElection);
    }

    #[test]
    fn two_member_quorum_certifies_then_activates_only_after_state_restore() {
        let p1 = peer(1);
        let p2 = peer(2);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        let mut m1 = machine(p1, &[p1, p2]);
        let mut m2 = machine(p2, &[p1, p2]);

        let effects = m1
            .handle(Input::StartElection { candidate: p1 }, &signer, &verifier)
            .expect("start election");
        let vote_effects = complete_persistence(&mut m1, &effects, &signer, &verifier);
        let vote = payload_for(&vote_effects, p2, 10);
        let effects = m2
            .handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: vote.clone(),
                }),
                &signer,
                &verifier,
            )
            .expect("receive first vote");
        let _ = complete_persistence(&mut m2, &effects, &signer, &verifier);

        let effects = m2
            .handle(
                Input::CastVote {
                    term: 1,
                    candidate: p1,
                },
                &signer,
                &verifier,
            )
            .expect("cast second vote");
        let certification = complete_persistence(&mut m2, &effects, &signer, &verifier);
        assert!(matches!(
            m2.state(),
            LeadershipState::ElectedAwaitingActivation { referee, term: 1 } if *referee == p1
        ));

        let certificate = payload_for(&certification, p1, 11);
        let effects = m1
            .handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p2,
                    bytes: certificate,
                }),
                &signer,
                &verifier,
            )
            .expect("receive certificate from a non-candidate voter");
        assert!(matches!(
            m1.state(),
            LeadershipState::ElectedAwaitingActivation { referee, term: 1 } if *referee == p1
        ));
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::ElectionCertified(_)))
        );

        let activation = m1
            .handle(Input::StateRestored { term: 1 }, &signer, &verifier)
            .expect("activate after state restoration");
        assert!(matches!(
            m1.state(),
            LeadershipState::Active { referee, term: 1 } if *referee == p1
        ));
        let activation = payload_for(&activation, p2, 12);
        m2.handle(
            Input::MeshEvent(MeshEvent::Payload {
                from: p1,
                bytes: activation,
            }),
            &signer,
            &verifier,
        )
        .expect("receive activation");
        assert!(matches!(
            m2.state(),
            LeadershipState::Active { referee, term: 1 } if *referee == p1
        ));
        let proof = m1
            .active_proof()
            .expect("encode active proof")
            .expect("active machine has proof");
        let roster = Roster::new(1, [p1, p2]).expect("valid roster");
        assert_active_proof(
            &GameId::new(b"game-1".to_vec()).expect("valid game id"),
            &roster,
            &proof,
            p1,
            &verifier,
        );
        let restored = restore_proof(&proof, p2, &[p1, p2]);
        assert_eq!(
            restored.state(),
            &LeadershipState::Active {
                referee: p1,
                term: 1
            }
        );
        rejects_conflicting_vote(&proof, p2, p1, &[p1, p2]);
    }

    #[test]
    fn peers_must_self_nominate_before_their_candidate_can_receive_votes() {
        let p1 = peer(1);
        let p2 = peer(2);
        let p3 = peer(3);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        let mut candidate = machine(p1, &[p1, p2, p3]);
        let mut voter = machine(p2, &[p1, p2, p3]);

        assert!(matches!(
            voter.handle(Input::StartElection { candidate: p1 }, &signer, &verifier,),
            Err(LeadershipError::InvalidState(_))
        ));

        let start = candidate
            .handle(Input::StartElection { candidate: p1 }, &signer, &verifier)
            .expect("p1 self-nominates");
        let vote_effects = complete_persistence(&mut candidate, &start, &signer, &verifier);
        let received = voter
            .handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: payload_for(&vote_effects, p2, 10),
                }),
                &signer,
                &verifier,
            )
            .expect("receive p1 nomination");
        complete_persistence(&mut voter, &received, &signer, &verifier);

        assert!(matches!(
            voter.handle(
                Input::CastVote {
                    term: 1,
                    candidate: p3,
                },
                &signer,
                &verifier,
            ),
            Err(LeadershipError::CandidateNotNominated(candidate)) if candidate == p3
        ));

        let p2_vote = VoteRecord {
            voter: p2,
            candidate: p3,
            signature: signer
                .sign(
                    candidate
                        .vote_statement(1, p2, p3)
                        .encode_to_vec()
                        .as_slice(),
                )
                .expect("sign p2 vote"),
        };
        assert!(
            candidate
                .receive_vote(1, p2_vote)
                .expect("receive vote before nomination")
                .is_empty()
        );
        assert!(candidate.nominated_candidates().contains(&p1));

        let p3_nomination = VoteRecord {
            voter: p3,
            candidate: p3,
            signature: signer
                .sign(
                    candidate
                        .vote_statement(1, p3, p3)
                        .encode_to_vec()
                        .as_slice(),
                )
                .expect("sign p3 self-nomination"),
        };
        let effects = candidate
            .receive_vote(1, p3_nomination)
            .expect("receive p3 self-nomination");
        assert!(effects.contains(&Effect::CandidateNominated {
            term: 1,
            candidate: p3,
        }));
        assert!(matches!(
            candidate.state(),
            LeadershipState::ElectedAwaitingActivation { referee, term: 1 } if *referee == p3
        ));
        let certificate = effects.iter().find_map(|effect| match effect {
            Effect::ElectionCertified(certificate) => Some(certificate),
            _ => None,
        });
        assert!(certificate.is_some_and(|certificate| {
            certificate
                .votes()
                .iter()
                .any(|vote| vote.voter() == p3 && vote.candidate() == p3)
        }));
    }

    #[test]
    fn duplicate_vote_is_idempotent_and_invalid_signature_is_rejected() {
        let p1 = peer(1);
        let p2 = peer(2);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        let mut candidate = machine(p1, &[p1, p2]);
        let mut voter = machine(p2, &[p1, p2]);
        let start = candidate
            .handle(Input::StartElection { candidate: p1 }, &signer, &verifier)
            .expect("start election");
        let vote_effects = complete_persistence(&mut candidate, &start, &signer, &verifier);
        let vote = payload_for(&vote_effects, p2, 10);
        let received = voter
            .handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: vote.clone(),
                }),
                &signer,
                &verifier,
            )
            .expect("receive vote");
        complete_persistence(&mut voter, &received, &signer, &verifier);

        assert!(
            voter
                .handle(
                    Input::MeshEvent(MeshEvent::Payload {
                        from: p1,
                        bytes: vote.clone(),
                    }),
                    &signer,
                    &verifier,
                )
                .expect("duplicate vote")
                .is_empty()
        );

        let mut envelope =
            LeadershipEnvelope::decode(vote.as_slice()).expect("decode vote envelope");
        if let Some(leadership_envelope::Body::Vote(vote)) = &mut envelope.body {
            vote.signature.push(0);
        }
        assert!(matches!(
            voter.handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: envelope.encode_to_vec(),
                }),
                &signer,
                &verifier,
            ),
            Err(LeadershipError::InvalidSignature(peer)) if peer == p1
        ));
    }

    #[test]
    fn malformed_oversized_and_unknown_version_payloads_are_rejected() {
        let p1 = peer(1);
        let p2 = peer(2);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        let mut machine = machine(p2, &[p1, p2]);

        assert!(matches!(
            machine.handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: vec![0xff],
                }),
                &signer,
                &verifier,
            ),
            Err(LeadershipError::InvalidMessage("invalid Protobuf"))
        ));
        assert!(matches!(
            machine.handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: vec![0; MAX_LEADERSHIP_MESSAGE_BYTES + 1],
                }),
                &signer,
                &verifier,
            ),
            Err(LeadershipError::InvalidMessage(
                "payload exceeds size limit"
            ))
        ));

        let payload = LeadershipEnvelope {
            version: LEADERSHIP_PROTOCOL_VERSION + 1,
            game_id: b"game-1".to_vec(),
            roster_epoch: 1,
            term: 1,
            body: None,
        }
        .encode_to_vec();
        assert!(matches!(
            machine.handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: payload,
                }),
                &signer,
                &verifier,
            ),
            Err(LeadershipError::InvalidMessage("unsupported version"))
        ));

        let mut active = LeadershipMachine::new(
            GameId::new(b"game-1".to_vec()).expect("valid game id"),
            p2,
            Roster::new(1, [p1, p2]).expect("valid roster"),
            Some(p2),
            4,
            persisted_state(4, None),
        )
        .expect("valid active machine");
        let statement = active.vote_statement(3, p1, p2).encode_to_vec();
        let payload = LeadershipEnvelope {
            version: LEADERSHIP_PROTOCOL_VERSION,
            game_id: b"game-1".to_vec(),
            roster_epoch: 1,
            term: 3,
            body: Some(leadership_envelope::Body::Vote(WireVote {
                voter: p1.to_vec(),
                candidate: p2.to_vec(),
                signature: signer.sign(&statement).expect("sign stale vote"),
            })),
        }
        .encode_to_vec();
        assert!(matches!(
            active.handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: payload,
                }),
                &signer,
                &verifier,
            ),
            Err(LeadershipError::StaleTerm {
                received: 3,
                current: 4
            })
        ));
    }

    #[test]
    fn a_new_term_does_not_reuse_prior_term_votes() {
        let p1 = peer(1);
        let p2 = peer(2);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        let mut old_leader = machine(p1, &[p1, p2]);
        let mut follower = machine(p2, &[p1, p2]);

        let start = old_leader
            .handle(Input::StartElection { candidate: p1 }, &signer, &verifier)
            .expect("start first election");
        let first_vote = complete_persistence(&mut old_leader, &start, &signer, &verifier);
        let vote = payload_for(&first_vote, p2, 10);
        let received = follower
            .handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: vote,
                }),
                &signer,
                &verifier,
            )
            .expect("receive first vote");
        let _ = complete_persistence(&mut follower, &received, &signer, &verifier);
        let second_vote = follower
            .handle(
                Input::CastVote {
                    term: 1,
                    candidate: p1,
                },
                &signer,
                &verifier,
            )
            .expect("cast second vote");
        let certificate_effects =
            complete_persistence(&mut follower, &second_vote, &signer, &verifier);
        let certificate = payload_for(&certificate_effects, p1, 11);
        old_leader
            .handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p2,
                    bytes: certificate,
                }),
                &signer,
                &verifier,
            )
            .expect("receive certificate");
        let activation = old_leader
            .handle(Input::StateRestored { term: 1 }, &signer, &verifier)
            .expect("activate first term");
        let activation = payload_for(&activation, p2, 12);
        follower
            .handle(
                Input::MeshEvent(MeshEvent::Payload {
                    from: p1,
                    bytes: activation,
                }),
                &signer,
                &verifier,
            )
            .expect("receive activation");
        follower
            .handle(
                Input::MeshEvent(MeshEvent::PeerUnreachable(p1)),
                &signer,
                &verifier,
            )
            .expect("pause when referee is unavailable");

        let start = follower
            .handle(Input::StartElection { candidate: p2 }, &signer, &verifier)
            .expect("start second election");
        assert_eq!(persisted_effect(&start), persisted_state(2, Some(p2)));
        let effects = complete_persistence(&mut follower, &start, &signer, &verifier);
        assert!(matches!(
            follower.state(),
            LeadershipState::Voting { term: 2, .. }
        ));
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::ElectionCertified(_)))
        );
    }

    #[test]
    fn a_split_initial_election_can_restart_in_a_new_term() {
        let p1 = peer(1);
        let p2 = peer(2);
        let p3 = peer(3);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        let mut machine = machine(p1, &[p1, p2, p3]);
        let start = machine
            .handle(Input::StartElection { candidate: p1 }, &signer, &verifier)
            .expect("p1 self-nominates");
        let _ = complete_persistence(&mut machine, &start, &signer, &verifier);

        for (voter, expected_split) in [(p2, false), (p3, true)] {
            let vote = VoteRecord {
                voter,
                candidate: voter,
                signature: signer
                    .sign(
                        machine
                            .vote_statement(1, voter, voter)
                            .encode_to_vec()
                            .as_slice(),
                    )
                    .expect("sign self-nomination"),
            };
            let effects = machine.receive_vote(1, vote).expect("receive nomination");
            assert_eq!(
                effects.contains(&Effect::ElectionSplit { term: 1 }),
                expected_split
            );
        }

        let retry = machine
            .handle(
                Input::RestartElection {
                    term: 1,
                    candidate: p1,
                },
                &signer,
                &verifier,
            )
            .expect("restart split initial election");
        assert_eq!(persisted_effect(&retry), persisted_state(2, Some(p1)));
    }

    #[test]
    fn generated_certificate_always_includes_the_candidate_self_vote() {
        let p1 = peer(1);
        let p2 = peer(2);
        let p3 = peer(3);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        let mut machine = machine(p3, &[p1, p2, p3]);

        let first_vote = VoteRecord {
            voter: p1,
            candidate: p3,
            signature: signer
                .sign(machine.vote_statement(1, p1, p3).encode_to_vec().as_slice())
                .expect("sign first vote"),
        };
        let persist = machine
            .receive_vote(1, first_vote)
            .expect("receive first vote");
        let _ = complete_persistence(&mut machine, &persist, &signer, &verifier);
        let second_vote = VoteRecord {
            voter: p2,
            candidate: p3,
            signature: signer
                .sign(machine.vote_statement(1, p2, p3).encode_to_vec().as_slice())
                .expect("sign second vote"),
        };
        assert!(
            machine
                .receive_vote(1, second_vote)
                .expect("receive second vote")
                .is_empty()
        );

        let self_vote = machine
            .handle(
                Input::CastVote {
                    term: 1,
                    candidate: p3,
                },
                &signer,
                &verifier,
            )
            .expect("persist candidate self-vote");
        let effects = complete_persistence(&mut machine, &self_vote, &signer, &verifier);
        let certificate = effects.iter().find_map(|effect| match effect {
            Effect::ElectionCertified(certificate) => Some(certificate),
            _ => None,
        });
        assert!(certificate.is_some_and(|certificate| {
            certificate
                .votes()
                .iter()
                .any(|vote| vote.voter() == p3 && vote.candidate() == p3)
        }));
    }

    #[test]
    fn certificate_without_candidate_self_nomination_is_rejected() {
        let p1 = peer(1);
        let p2 = peer(2);
        let p3 = peer(3);
        let signer = TestSigner::default();
        let machine = machine(p1, &[p1, p2, p3]);
        let vote = |voter: PeerId| WireVote {
            voter: voter.to_vec(),
            candidate: p1.to_vec(),
            signature: signer
                .sign(
                    machine
                        .vote_statement(1, voter, p1)
                        .encode_to_vec()
                        .as_slice(),
                )
                .expect("sign candidate vote"),
        };
        assert!(matches!(
            machine.verify_certificate(
                1,
                WireCertificate {
                    candidate: p1.to_vec(),
                    votes: vec![vote(p2), vote(p3)],
                },
                &TestVerifier,
            ),
            Err(LeadershipError::InvalidMessage(
                "certificate candidate did not nominate themselves"
            ))
        ));
    }

    #[test]
    fn split_replacement_vote_signals_restart_and_next_term_persists_a_new_ballot() {
        let p1 = peer(1);
        let p2 = peer(2);
        let p3 = peer(3);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        let mut machine = active_machine(p2, &[p1, p2, p3], p1, 4);
        machine
            .handle(
                Input::MeshEvent(MeshEvent::PeerUnreachable(p1)),
                &signer,
                &verifier,
            )
            .expect("pause unreachable referee");

        let start = machine
            .handle(Input::StartElection { candidate: p2 }, &signer, &verifier)
            .expect("start replacement election");
        let local_vote = complete_persistence(&mut machine, &start, &signer, &verifier);
        assert!(local_vote.contains(&Effect::CandidateNominated {
            term: 5,
            candidate: p2
        }));
        assert!(matches!(
            machine.state(),
            LeadershipState::Voting {
                term: 5,
                previous_referee: Some(referee)
            } if *referee == p1
        ));

        let vote_for_p1 = VoteRecord {
            voter: p1,
            candidate: p1,
            signature: signer
                .sign(machine.vote_statement(5, p1, p1).encode_to_vec().as_slice())
                .expect("sign p1 nomination"),
        };
        assert!(
            machine
                .receive_vote(5, vote_for_p1)
                .expect("receive p1 nomination")
                .contains(&Effect::CandidateNominated {
                    term: 5,
                    candidate: p1
                })
        );
        let vote_for_p3 = VoteRecord {
            voter: p3,
            candidate: p3,
            signature: signer
                .sign(machine.vote_statement(5, p3, p3).encode_to_vec().as_slice())
                .expect("sign third ballot"),
        };
        let split = machine
            .receive_vote(5, vote_for_p3)
            .expect("receive final split ballot");
        assert!(split.contains(&Effect::ElectionSplit { term: 5 }));
        assert!(matches!(
            machine.state(),
            LeadershipState::Voting { term: 5, .. }
        ));

        let restart = machine
            .handle(
                Input::RestartElection {
                    term: 5,
                    candidate: p2,
                },
                &signer,
                &verifier,
            )
            .expect("start next replacement term");
        assert_eq!(persisted_effect(&restart), persisted_state(6, Some(p2)));
        let effects = complete_persistence(&mut machine, &restart, &signer, &verifier);
        assert!(matches!(
            machine.state(),
            LeadershipState::Voting {
                term: 6,
                previous_referee: Some(referee)
            } if *referee == p1
        ));
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::SendTo { .. }))
        );

        assert!(matches!(
            machine.handle(
                Input::RestartElection {
                    term: 5,
                    candidate: p2,
                },
                &signer,
                &verifier,
            ),
            Err(LeadershipError::StaleTerm { .. })
        ));
        assert!(
            local_vote
                .iter()
                .any(|effect| matches!(effect, Effect::SendTo { .. }))
        );
    }

    #[test]
    fn referee_loss_stays_paused_until_application_state_is_restored() {
        let referee = peer(1);
        let local = peer(2);
        let signer = TestSigner::default();
        let verifier = TestVerifier;
        let roster = Roster::new(1, [referee, local]).expect("valid roster");
        let mut machine = LeadershipMachine::new(
            GameId::new(b"game-1".to_vec()).expect("valid game id"),
            local,
            roster,
            Some(referee),
            4,
            persisted_state(4, None),
        )
        .expect("valid active machine");

        let effects = machine
            .handle(
                Input::MeshEvent(MeshEvent::PeerUnreachable(referee)),
                &signer,
                &verifier,
            )
            .expect("pause on referee loss");
        assert!(matches!(
            machine.state(),
            LeadershipState::Paused { referee: current, term: 4 } if *current == referee
        ));
        assert!(!effects.iter().any(|effect| matches!(
            effect,
            Effect::PersistState(_) | Effect::ElectionCertified(_)
        )));

        let effects = machine
            .handle(
                Input::MeshEvent(MeshEvent::PeerRelayed(referee)),
                &signer,
                &verifier,
            )
            .expect("mesh reachability alone does not resume the referee");
        assert!(effects.is_empty());
        assert!(matches!(
            machine.state(),
            LeadershipState::Paused { referee: current, term: 4 } if *current == referee
        ));

        machine
            .handle(
                Input::CurrentRefereeRestored { term: 4 },
                &signer,
                &verifier,
            )
            .expect("resume after validated application state restore");
        assert!(matches!(
            machine.state(),
            LeadershipState::Active { referee: current, term: 4 } if *current == referee
        ));
        assert!(matches!(
            machine.handle(
                Input::StartElection { candidate: local },
                &signer,
                &verifier,
            ),
            Err(LeadershipError::InvalidState(_))
        ));
    }
}
