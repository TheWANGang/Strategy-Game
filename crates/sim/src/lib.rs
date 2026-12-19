//! Pure, deterministic game rules: no IO, no clock, no floats, no unordered iteration.
//!
//! The contracts are described in `README.md` and
//! [ADR 0029](../../docs/adr/architecture/0029-game-programming-framework.md).
#![deny(clippy::float_arithmetic, clippy::float_cmp, clippy::disallowed_types)]

mod encode;
mod hash;
mod state;

pub mod event;
pub mod orders;
pub mod region;
pub mod rng;
pub mod turn;
pub mod view;

#[cfg(test)]
mod test_support;

pub use event::{Event, TurnReport};
pub use orders::OrderSet;
pub use region::{
    Action, ActionError, Colour, GameState, ParcelId, Parcels, PlayerId, Region, RegionId,
};
pub use rng::Rng;
pub use turn::FIRST_TURN;
pub use view::{PlayerView, PrivateState, RegionView};
