//! Typed leadership errors.

use mesh::PeerId;

use crate::SignatureError;

/// Result type used by the leadership library.
pub type Result<T> = std::result::Result<T, LeadershipError>;

/// Failure while validating or advancing leadership state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeadershipError {
    /// Game identity must not be empty.
    InvalidGameId,
    /// The voter roster must contain at least one peer.
    EmptyRoster,
    /// A peer appears more than once in the roster.
    DuplicateMember(PeerId),
    /// The local peer is not in the voter roster.
    LocalPeerNotMember(PeerId),
    /// The peer that cast a vote is not in the voter roster.
    VoterNotMember(PeerId),
    /// The referee or candidate is not in the voter roster.
    CandidateNotMember(PeerId),
    /// A ballot names a candidate who has not nominated themselves.
    CandidateNotNominated(PeerId),
    /// A payload was malformed or exceeded the leadership limit.
    InvalidMessage(&'static str),
    /// A message belongs to another game.
    WrongGame,
    /// A message belongs to another roster epoch.
    WrongRoster,
    /// A message belongs to a stale term.
    StaleTerm {
        /// Term carried by the rejected message.
        received: u64,
        /// Highest term accepted locally.
        current: u64,
    },
    /// A message is not valid in the current state.
    InvalidState(&'static str),
    /// The local peer already voted for another candidate in this term.
    AlreadyVoted {
        /// Term in which the local peer already voted.
        term: u64,
        /// Candidate selected by the earlier vote.
        candidate: PeerId,
    },
    /// A voter sent conflicting ballots for the same term.
    EquivocatingVote(PeerId),
    /// A peer appears more than once in a roster-change certificate.
    DuplicateRosterChangeVoter(PeerId),
    /// A proposed roster transition does not add exactly one peer in the next epoch.
    InvalidRosterChange(&'static str),
    /// A message was signed by a peer other than its mesh origin.
    SenderMismatch,
    /// A remote signature did not verify for the claimed peer.
    InvalidSignature(PeerId),
    /// The provided signer or verifier failed.
    Authentication(SignatureError),
    /// A storage completion did not match the outstanding persistence effect.
    PersistenceMismatch,
    /// Loaded leadership state belongs to another game or roster epoch.
    PersistedStateScopeMismatch,
    /// A persistence operation failed; the caller must reload durable state.
    PersistenceFailed,
    /// The election term could not be incremented.
    TermExhausted,
    /// The certificate did not contain a strict majority of valid voters.
    InsufficientQuorum {
        /// Strict-majority threshold for the configured roster.
        required: usize,
        /// Valid unique votes included in the certificate.
        received: usize,
    },
}

impl std::fmt::Display for LeadershipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidGameId => f.write_str("game id must not be empty"),
            Self::EmptyRoster => f.write_str("voter roster must not be empty"),
            Self::DuplicateMember(peer) => write!(f, "duplicate roster member {peer}"),
            Self::LocalPeerNotMember(peer) => {
                write!(f, "local peer {peer} is not a roster member")
            }
            Self::VoterNotMember(peer) => write!(f, "voter {peer} is not a roster member"),
            Self::CandidateNotMember(peer) => {
                write!(f, "candidate {peer} is not a roster member")
            }
            Self::CandidateNotNominated(peer) => {
                write!(f, "candidate {peer} has not nominated themselves")
            }
            Self::InvalidMessage(reason) => write!(f, "invalid leadership message: {reason}"),
            Self::WrongGame => f.write_str("message belongs to another game"),
            Self::WrongRoster => f.write_str("message belongs to another roster epoch"),
            Self::StaleTerm { received, current } => {
                write!(f, "stale term {received}; current term is {current}")
            }
            Self::InvalidState(reason) => write!(f, "invalid leadership state: {reason}"),
            Self::AlreadyVoted { term, candidate } => {
                write!(f, "already voted in term {term} for {candidate}")
            }
            Self::EquivocatingVote(peer) => {
                write!(f, "peer {peer} sent conflicting votes for one term")
            }
            Self::DuplicateRosterChangeVoter(peer) => {
                write!(
                    f,
                    "peer {peer} appears more than once in a roster-change certificate"
                )
            }
            Self::InvalidRosterChange(reason) => {
                write!(f, "invalid roster change: {reason}")
            }
            Self::SenderMismatch => f.write_str("mesh sender does not match message signer"),
            Self::InvalidSignature(peer) => write!(f, "invalid signature from {peer}"),
            Self::Authentication(err) => write!(f, "signature operation failed: {err}"),
            Self::PersistenceMismatch => {
                f.write_str("storage completion does not match pending state")
            }
            Self::PersistedStateScopeMismatch => {
                f.write_str("persisted leadership state belongs to another game or roster")
            }
            Self::PersistenceFailed => f.write_str("durable leadership storage failed"),
            Self::TermExhausted => f.write_str("leadership term exhausted"),
            Self::InsufficientQuorum { required, received } => {
                write!(
                    f,
                    "certificate has {received} votes; quorum requires {required}"
                )
            }
        }
    }
}

impl std::error::Error for LeadershipError {}
