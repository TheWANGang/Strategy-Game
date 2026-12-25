//! Pure, deterministic game rules: no IO, no clock, no floats, no unordered iteration.
#![deny(clippy::float_arithmetic, clippy::float_cmp, clippy::disallowed_types)]

pub mod ambition;
pub mod ecs;
pub mod realm;
pub mod region;
pub mod town;

pub use region::{
    Action, ActionError, Colour, GameState, ParcelId, Parcels, PlayerId, Region, RegionId,
};
