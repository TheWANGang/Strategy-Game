//! Game-level quorum leadership for a peer mesh.
//!
//! The crate consumes mesh events and returns effects for the caller to
//! execute. It does not own the mesh event loop, game state, turn validation,
//! AI simulation, or state recovery.

#![warn(missing_docs)]

mod auth;
mod error;
mod machine;
mod membership;
mod roster;

mod wire {
    include!(concat!(env!("OUT_DIR"), "/sg.game.v1.rs"));
}

pub use auth::{SignatureError, Signer, Verifier};
pub use error::{LeadershipError, Result};
pub use machine::{
    Effect, ElectionCertificate, GameId, Input, LeadershipMachine, LeadershipState, PersistedState,
    VoteRecord,
};
pub use membership::{RosterChangeApproval, RosterChangeCertificate};
pub use roster::Roster;

/// Leadership wire protocol version.
pub const LEADERSHIP_PROTOCOL_VERSION: u32 = 1;
