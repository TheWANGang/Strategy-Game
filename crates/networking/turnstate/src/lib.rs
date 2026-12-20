//! Pure game-level turn protocol state for the networking layer.
//!
//! The caller owns transport, timekeeping, persistence, cryptographic
//! operations, and game-rule validation. This crate consumes explicit inputs
//! and returns effects for the caller to execute. The turn log and resolution
//! types are generic over application action payloads; the default action type
//! preserves the built-in network action vocabulary for existing users.
#![warn(missing_docs)]

mod machine;
mod model;

pub use machine::{
    Effect, Input, TurnClosingReason, TurnCoordinator, TurnCoordinatorCheckpoint, TurnPhase,
    TurnstateError,
};
pub use model::{
    Action, ActionOrigin, AttributedLog, CertificateBody, GameId, LeadershipTerm, LocationId,
    LogEntry, ReadyUpdate, ResolvedAction, SeatId, SignedCertificate, StructureTypeId, TurnContext,
    TurnId, TurnLog, TurnResolution, UnitId, UnitTypeId,
};
