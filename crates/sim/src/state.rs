//! Canonical encoding and hashing of the public state.

use crate::encode::{put_len, put_str, put_u8, put_u32, put_u64};
use crate::hash::fnv1a;
use crate::region::GameState;

impl GameState {
    /// Appends the canonical encoding of the public state.
    ///
    /// This is everything that is not a player's private slice: the turn, the
    /// random generator's state, the next region id, region identities, and
    /// parcel ownership. The static world is an input to the game, not mutable
    /// state, so it is not encoded. Private slices are never encoded here.
    pub fn encode_public(&self, out: &mut Vec<u8>) {
        put_u8(out, b'P');
        put_u32(out, self.turn);
        put_u32(out, self.next_id);
        put_u64(out, self.rng.state());
        put_len(out, self.owners.len());
        for owner in &self.owners {
            match owner {
                Some(region) => {
                    put_u8(out, 1);
                    put_u32(out, region.0);
                }
                None => put_u8(out, 0),
            }
        }
        put_len(out, self.regions.len());
        for (id, region) in &self.regions {
            put_u32(out, id.0);
            put_u8(out, region.player.0);
            out.extend_from_slice(&region.colour.0);
            put_str(out, &region.label);
        }
    }

    /// A stable hash of the public state, for detecting divergence between two
    /// peers or a replay. Equal states hash equal on every platform.
    ///
    /// This is a cheap check, not a commitment: it is FNV-1a, not a
    /// cryptographic hash.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        let mut out = Vec::new();
        self.encode_public(&mut out);
        fnv1a(&out)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::{ME, p, two_regions};

    #[test]
    fn public_encoding_is_deterministic_and_tracks_the_state() {
        let (mut state, a, _) = two_regions();
        let start = state.state_hash();

        let mut again = Vec::new();
        state.encode_public(&mut again);
        let mut other = Vec::new();
        state.clone().encode_public(&mut other);
        assert_eq!(again, other);

        let grow = state.grow_into(a, p(1)).expect("neighbour");
        state.apply(ME, &grow).expect("grow");
        assert_ne!(state.state_hash(), start);
        let grown = state.state_hash();

        state.next_random();
        assert_ne!(state.state_hash(), grown);

        let drew = state.state_hash();
        let _ = state.resolve_turn(&[]);
        assert_ne!(state.state_hash(), drew, "the turn is part of the state");
    }
}
