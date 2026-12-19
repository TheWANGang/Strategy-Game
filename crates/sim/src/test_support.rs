//! Shared fixtures for the crate's unit tests.

use crate::region::{Colour, GameState, ParcelId, Parcels, PlayerId, RegionId};

pub(crate) const RED: Colour = Colour([200, 40, 40]);
pub(crate) const BLUE: Colour = Colour([40, 60, 200]);
pub(crate) const ME: PlayerId = PlayerId(0);
pub(crate) const YOU: PlayerId = PlayerId(1);

pub(crate) const fn p(i: u32) -> ParcelId {
    ParcelId(i)
}

/// A row of land parcels 0-1-2-3-4, with water parcel 5 touching 2.
pub(crate) fn parcels() -> Parcels {
    let land = vec![true, true, true, true, true, false];
    let edges = [(0, 1), (1, 2), (2, 3), (3, 4), (2, 5)].map(|(a, b)| (p(a), p(b)));
    Parcels::new(land, edges)
}

/// An empty state over [`parcels`].
pub(crate) fn row_world() -> GameState {
    GameState::new(parcels())
}

/// [`row_world`] with region A at parcel 2 (player [`ME`]) and B at 3 ([`YOU`]).
pub(crate) fn two_regions() -> (GameState, RegionId, RegionId) {
    let mut state = row_world();
    let a = state.add_region("A", RED, p(2), ME).expect("seed A");
    let b = state.add_region("B", BLUE, p(3), YOU).expect("seed B");
    (state, a, b)
}

/// [`row_world`] with A at 1 ([`ME`]) and B at 3 ([`YOU`]): both touch parcel 2.
pub(crate) fn contested() -> (GameState, RegionId, RegionId) {
    let mut state = row_world();
    let a = state.add_region("A", RED, p(1), ME).expect("seed A");
    let b = state.add_region("B", BLUE, p(3), YOU).expect("seed B");
    (state, a, b)
}
