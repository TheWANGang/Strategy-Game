//! Shared fixtures for the crate's unit tests.

use sim::{Colour, GameState, ParcelId, Parcels, PlayerId, RegionId};

use crate::table::LocalTable;

pub(crate) const RED: Colour = Colour([200, 40, 40]);
pub(crate) const BLUE: Colour = Colour([40, 60, 200]);
pub(crate) const ME: PlayerId = PlayerId(0);
pub(crate) const YOU: PlayerId = PlayerId(1);

pub(crate) const fn p(i: u32) -> ParcelId {
    ParcelId(i)
}

/// A row of land parcels 0-1-2-3-4.
pub(crate) fn parcels() -> Parcels {
    Parcels::new(
        vec![true; 5],
        [(0, 1), (1, 2), (2, 3), (3, 4)].map(|(a, b)| (p(a), p(b))),
    )
}

/// An empty state over [`parcels`], seeded so every run is reproduced.
pub(crate) fn world() -> GameState {
    GameState::with_seed(parcels(), 7)
}

/// [`world`] with region A at parcel 1 ([`ME`]) and B at 3 ([`YOU`]).
pub(crate) fn two_regions() -> (GameState, RegionId, RegionId) {
    let mut state = world();
    let a = state.add_region("A", RED, p(1), ME).expect("seed A");
    let b = state.add_region("B", BLUE, p(3), YOU).expect("seed B");
    (state, a, b)
}

/// A table over [`two_regions`].
pub(crate) fn table() -> (LocalTable, RegionId, RegionId) {
    let (state, a, b) = two_regions();
    (LocalTable::new(state), a, b)
}
