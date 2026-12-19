//! What one player is allowed to see.

use crate::encode::{put_len, put_str, put_u8, put_u32};
use crate::hash::fnv1a;
use crate::region::{Colour, GameState, ParcelId, PlayerId, RegionId};

/// A player's private slice, as it appears in that player's view.
///
/// Empty until networking v2 defines what each seat holds privately (hidden
/// resources, unsealed plans, and so on). It is never part of the public
/// encoding, and each seat's view carries only that seat's slice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrivateState {}

/// A region as one player sees it: identity, look, owner and holdings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionView {
    pub id: RegionId,
    pub label: String,
    pub colour: Colour,
    pub player: PlayerId,
    /// The parcels the region owns, in id order.
    pub parcels: Vec<ParcelId>,
}

/// One seat's projection of the state: everything that player may know.
///
/// The projection is explicit, field by field. A new field on [`GameState`]
/// cannot reach a view without a decision here, so hidden information cannot
/// leak by construction. The static world is an input every seat already has
/// and is not repeated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerView {
    /// The seat this view is for.
    pub player: PlayerId,
    /// The turn the view was made for.
    pub turn: u32,
    /// This seat's private slice.
    pub private: PrivateState,
    /// The regions this seat can see, in id order.
    pub regions: Vec<RegionView>,
}

impl PlayerView {
    /// Appends the canonical encoding: seat, turn, private slice, then regions.
    pub fn encode(&self, out: &mut Vec<u8>) {
        put_u8(out, b'V');
        put_u8(out, self.player.0);
        put_u32(out, self.turn);
        // The private slice writes nothing until it has fields of its own.
        put_len(out, self.regions.len());
        for region in &self.regions {
            put_u32(out, region.id.0);
            put_u8(out, region.player.0);
            out.extend_from_slice(&region.colour.0);
            put_str(out, &region.label);
            put_len(out, region.parcels.len());
            for parcel in &region.parcels {
                put_u32(out, parcel.0);
            }
        }
    }

    /// A stable hash of the encoded view, for checking that two seats agree.
    #[must_use]
    pub fn hash(&self) -> u64 {
        let mut out = Vec::new();
        self.encode(&mut out);
        fnv1a(&out)
    }
}

impl GameState {
    /// Projects the state for `player`.
    ///
    /// Only the fields listed on [`PlayerView`] are copied. Everything is
    /// visible today; a fog rule narrows the visibility rule in one place.
    #[must_use]
    pub fn view(&self, player: PlayerId) -> PlayerView {
        let mut regions = Vec::new();
        for (&id, region) in &self.regions {
            if self.visible(player, id) {
                regions.push(RegionView {
                    id,
                    label: region.label.clone(),
                    colour: region.colour,
                    player: region.player,
                    parcels: self.parcels_of(id).collect(),
                });
            }
        }
        PlayerView {
            player,
            turn: self.turn,
            private: PrivateState {},
            regions,
        }
    }

    /// Whether `player` may see `region`. Everything is public for now; a fog
    /// rule (ADR 0007, pillar 6) changes only this function and the fields a
    /// view copies.
    fn visible(&self, _player: PlayerId, region: RegionId) -> bool {
        self.regions.contains_key(&region)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ME, YOU, p, two_regions};

    #[test]
    fn a_view_encodes_deterministically() {
        let (state, a, _) = two_regions();
        let view = state.view(ME);
        let mut first = Vec::new();
        view.encode(&mut first);
        let mut second = Vec::new();
        state.view(ME).encode(&mut second);
        assert_eq!(first, second);
        assert_eq!(view.hash(), fnv1a(&first));
        assert_eq!(view.turn, state.turn());
        assert_eq!(view.player, ME);
        assert_eq!(view.regions.len(), 2);
        assert_eq!(view.regions[0].id, a);
        assert_eq!(view.regions[0].parcels, vec![p(2)]);
    }

    #[test]
    fn a_view_follows_the_turn_and_the_seat() {
        let (mut state, a, _) = two_regions();
        let before = state.view(ME);
        let grow = state.grow_into(a, p(1)).expect("neighbour");
        let _ = state.resolve_turn(&[crate::OrderSet {
            player: ME,
            turn: state.turn(),
            orders: vec![grow],
        }]);
        let after = state.view(ME);
        assert_ne!(before.hash(), after.hash());
        assert_eq!(after.turn, before.turn + 1);
        assert_eq!(after.regions[0].parcels, vec![p(1), p(2)]);

        let other = state.view(YOU);
        assert_eq!(other.player, YOU);
        assert_ne!(other.hash(), after.hash());
    }
}
