//! The session plane: a seat's runtime and the local table around it.
//!
//! A [`Seat`] holds what one player may know, drafts and seals orders, and takes in
//! views and turn reports. A [`LocalTable`] is an in-process authority for tests and
//! the first demo: it owns the `sim::GameState`, collects one sealed submission from
//! every joined seat, and resolves a turn once they are all in.
//!
//! This milestone is free of IO, threads and clocks. Mesh transport, encrypted view
//! delivery, proofs and reconnect come later behind the same API: the table already
//! takes [`SealedOrders`] and hands out `sim::PlayerView`s and `sim::TurnReport`s,
//! which is exactly what a network will carry.
//!
//! The contract is described in `README.md` and
//! [ADR 0029](../../docs/adr/architecture/0029-game-programming-framework.md).

#![warn(missing_docs)]

mod commit;
mod seat;
mod table;

#[cfg(test)]
mod test_support;

pub use commit::Commitment;
pub use seat::{Phase, SealedOrders, Seat, SubmitError};
pub use table::{LocalTable, Refusal, ResolvedTurn, SeatUpdate};
