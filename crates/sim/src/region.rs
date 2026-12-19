//! Labelled regions: a placeholder piece of game state that owns parcels.
//!
//! This is the first baseline for game state. It shows how presentation layers read state
//! and how a player's action changes it. A region is drawn like a nation's border. Real
//! territory (ADR 0023) will replace it.
//!
//! Parcels are small natural areas that worldgen outputs (`worldgen/FORMAT.md`). The sim only
//! needs to know which parcels touch and which are land; their shapes are for presentation.

use std::collections::BTreeMap;
use std::fmt;

use crate::encode::{put_u8, put_u16, put_u32};
use crate::event::Event;
use crate::rng::Rng;

/// A parcel, as numbered by worldgen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParcelId(pub u32);

/// Which parcels touch, and which are land. Fixed for a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parcels {
    land: Vec<bool>,
    /// Each parcel's neighbours, in id order.
    neighbours: Vec<Vec<ParcelId>>,
}

impl Parcels {
    /// Parcels `0..land.len()`, where `land[p]` says whether parcel `p` is land, joined by
    /// `edges`. Edges naming unknown parcels, or a parcel and itself, are ignored.
    #[must_use]
    pub fn new(land: Vec<bool>, edges: impl IntoIterator<Item = (ParcelId, ParcelId)>) -> Self {
        let mut neighbours = vec![Vec::new(); land.len()];
        for (a, b) in edges {
            let (ia, ib) = (a.0 as usize, b.0 as usize);
            if a != b && ia < land.len() && ib < land.len() {
                neighbours[ia].push(b);
                neighbours[ib].push(a);
            }
        }
        for n in &mut neighbours {
            n.sort_unstable();
            n.dedup();
        }
        Self { land, neighbours }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.land.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.land.is_empty()
    }

    #[must_use]
    pub fn is_land(&self, p: ParcelId) -> bool {
        self.land.get(p.0 as usize).copied().unwrap_or(false)
    }

    /// The parcels touching `p`, in id order.
    #[must_use]
    pub fn neighbours(&self, p: ParcelId) -> &[ParcelId] {
        self.neighbours.get(p.0 as usize).map_or(&[], Vec::as_slice)
    }
}

/// A player (a seat at the table). Who sits where is decided outside the sim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayerId(pub u8);

/// Stable identity of a region. Ids are never reused within a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionId(pub u32);

/// An sRGB colour code carried by a region. How it is drawn is up to each presentation layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour(pub [u8; 3]);

/// A labelled region. Which parcels it owns lives in [`GameState`], so ownership is exclusive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub label: String,
    pub colour: Colour,
    /// The player who may change this region.
    pub player: PlayerId,
}

/// What a player intends, in game terms. Each presentation layer owns its own input: how a
/// click or a key turns into an action is its choice, not the sim's. The sim only sees the
/// intent, through [`GameState::apply`]. Presentation layers never change state themselves.
///
/// A region only grows into a neighbouring parcel. That rule is part of the action's shape:
/// `Grow` names a parcel the region owns and one of *that parcel's* neighbours by its
/// position in [`Parcels::neighbours`], so it cannot name a parcel further away. What is left
/// to check is a fact of the state (that the region does own `from`), which no shape can
/// promise for an action that may come from another player.
///
/// How actions travel between players is not decided yet (networking comes later).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Take the `via`-th neighbour of `from`, which must be unowned land.
    Grow {
        region: RegionId,
        from: ParcelId,
        via: u16,
    },
    /// Give up `parcel`. A region keeps at least one parcel, so it can always grow again.
    Shrink { region: RegionId, parcel: ParcelId },
}

impl Action {
    /// Appends this action's canonical encoding: a kind tag, then its fields.
    pub fn encode(&self, out: &mut Vec<u8>) {
        match *self {
            Self::Grow { region, from, via } => {
                put_u8(out, 0);
                put_u32(out, region.0);
                put_u32(out, from.0);
                put_u16(out, via);
            }
            Self::Shrink { region, parcel } => {
                put_u8(out, 1);
                put_u32(out, region.0);
                put_u32(out, parcel.0);
            }
        }
    }
}

/// Why an action was refused. A refused action leaves the state unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionError {
    UnknownRegion(RegionId),
    UnknownParcel(ParcelId),
    /// `from` has fewer neighbours than `via` asks for.
    NoSuchNeighbour {
        from: ParcelId,
        via: u16,
    },
    /// The region does not own this parcel.
    NotOwned(ParcelId),
    /// The parcel already has an owner.
    Taken(ParcelId),
    /// Regions hold land only.
    Water(ParcelId),
    /// The region's last parcel cannot be given up.
    LastParcel(ParcelId),
    /// The acting player does not control the region.
    NotYours(RegionId),
    /// The order set names a different player than the one checking it.
    WrongPlayer {
        expected: PlayerId,
        got: PlayerId,
    },
    /// The order set is for a different turn.
    WrongTurn {
        expected: u32,
        got: u32,
    },
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownRegion(r) => write!(f, "region {} does not exist", r.0),
            Self::UnknownParcel(p) => write!(f, "parcel {} does not exist", p.0),
            Self::NoSuchNeighbour { from, via } => {
                write!(f, "parcel {} has no neighbour {via}", from.0)
            }
            Self::NotOwned(p) => write!(f, "parcel {} is not the region's", p.0),
            Self::Taken(p) => write!(f, "parcel {} already has an owner", p.0),
            Self::Water(p) => write!(f, "parcel {} is water", p.0),
            Self::LastParcel(p) => write!(f, "parcel {} is the region's last", p.0),
            Self::NotYours(r) => write!(f, "region {} belongs to another player", r.0),
            Self::WrongPlayer { expected, got } => {
                write!(
                    f,
                    "orders for player {} checked as player {}",
                    got.0, expected.0
                )
            }
            Self::WrongTurn { expected, got } => {
                write!(
                    f,
                    "orders for turn {got}, but the game is on turn {expected}"
                )
            }
        }
    }
}

impl std::error::Error for ActionError {}

/// The game state so far: who owns each parcel, the regions that own them, and
/// the framework fields every mechanic shares (turn and seeded randomness).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameState {
    pub(crate) parcels: Parcels,
    pub(crate) owners: Vec<Option<RegionId>>,
    pub(crate) regions: BTreeMap<RegionId, Region>,
    pub(crate) next_id: u32,
    pub(crate) turn: u32,
    pub(crate) rng: Rng,
}

impl GameState {
    /// An empty state over a world's parcels, starting at the first turn with
    /// seed 0.
    #[must_use]
    pub fn new(parcels: Parcels) -> Self {
        Self::with_seed(parcels, 0)
    }

    /// An empty state over a world's parcels, starting at the first turn with
    /// the given random seed.
    #[must_use]
    pub fn with_seed(parcels: Parcels, seed: u64) -> Self {
        Self {
            owners: vec![None; parcels.len()],
            parcels,
            regions: BTreeMap::new(),
            next_id: 0,
            turn: crate::turn::FIRST_TURN,
            rng: Rng::new(seed),
        }
    }

    #[must_use]
    pub fn parcels(&self) -> &Parcels {
        &self.parcels
    }

    /// Create a region for `player` that starts with the single parcel `seed`. A region is
    /// never empty.
    ///
    /// # Errors
    /// Refused unless `seed` is unowned land.
    pub fn add_region(
        &mut self,
        label: impl Into<String>,
        colour: Colour,
        seed: ParcelId,
        player: PlayerId,
    ) -> Result<RegionId, ActionError> {
        let i = self.claimable(seed)?;
        let id = RegionId(self.next_id);
        self.next_id += 1;
        self.regions.insert(
            id,
            Region {
                label: label.into(),
                colour,
                player,
            },
        );
        self.owners[i] = Some(id);
        Ok(id)
    }

    /// Regions in id order.
    pub fn regions(&self) -> impl Iterator<Item = (RegionId, &Region)> {
        self.regions.iter().map(|(id, r)| (*id, r))
    }

    #[must_use]
    pub fn region(&self, id: RegionId) -> Option<&Region> {
        self.regions.get(&id)
    }

    /// The owner of parcel `p`, or `None` if it is unowned or unknown.
    #[must_use]
    pub fn owner(&self, p: ParcelId) -> Option<RegionId> {
        self.owners.get(p.0 as usize).copied().flatten()
    }

    /// The owner of every parcel, by parcel id.
    #[must_use]
    pub fn owners(&self) -> &[Option<RegionId>] {
        &self.owners
    }

    /// The parcels `id` owns, in id order.
    pub fn parcels_of(&self, id: RegionId) -> impl Iterator<Item = ParcelId> + '_ {
        self.owners
            .iter()
            .enumerate()
            .filter(move |(_, o)| **o == Some(id))
            .map(|(i, _)| ParcelId(u32::try_from(i).unwrap_or(u32::MAX)))
    }

    /// The action that would add `p` to `region`, if the rules allow it now. Presentation
    /// layers use this to show what a click would do, then send the action it returns.
    #[must_use]
    pub fn grow_into(&self, region: RegionId, p: ParcelId) -> Option<Action> {
        self.claimable(p).ok()?;
        // From the lowest-numbered neighbour the region owns.
        let from = self
            .parcels
            .neighbours(p)
            .iter()
            .copied()
            .find(|&n| self.owner(n) == Some(region))?;
        let via = self.parcels.neighbours(from).binary_search(&p).ok()?;
        Some(Action::Grow {
            region,
            from,
            via: u16::try_from(via).ok()?,
        })
    }

    /// The action that would remove `p` from `region`, if the rules allow it now.
    #[must_use]
    pub fn shrink_from(&self, region: RegionId, p: ParcelId) -> Option<Action> {
        let action = Action::Shrink { region, parcel: p };
        self.check(&action).ok().map(|_| action)
    }

    /// Check an action by `player` and, if it is allowed, apply it.
    ///
    /// # Errors
    /// Returns why the action was refused; the state is then unchanged.
    pub fn apply(&mut self, player: PlayerId, action: &Action) -> Result<Event, ActionError> {
        let region = match *action {
            Action::Grow { region, .. } | Action::Shrink { region, .. } => region,
        };
        let r = self
            .regions
            .get(&region)
            .ok_or(ActionError::UnknownRegion(region))?;
        if r.player != player {
            return Err(ActionError::NotYours(region));
        }
        let (i, owner) = self.check(action)?;
        self.owners[i] = owner;
        Ok(match *action {
            Action::Grow { region, from, .. } => Event::RegionGrew {
                region,
                from,
                to: ParcelId(u32::try_from(i).unwrap_or(u32::MAX)),
                player,
            },
            Action::Shrink { region, parcel } => Event::RegionShrank {
                region,
                parcel,
                player,
            },
        })
    }

    /// Validate an action without changing anything: the parcel it changes and its new owner.
    fn check(&self, action: &Action) -> Result<(usize, Option<RegionId>), ActionError> {
        match *action {
            Action::Grow { region, from, via } => {
                self.owned(region, from)?;
                let to = *self
                    .parcels
                    .neighbours(from)
                    .get(usize::from(via))
                    .ok_or(ActionError::NoSuchNeighbour { from, via })?;
                Ok((self.claimable(to)?, Some(region)))
            }
            Action::Shrink { region, parcel } => {
                let i = self.owned(region, parcel)?;
                if self.parcels_of(region).nth(1).is_none() {
                    return Err(ActionError::LastParcel(parcel));
                }
                Ok((i, None))
            }
        }
    }

    /// The index of `p` if it exists and is unowned land.
    fn claimable(&self, p: ParcelId) -> Result<usize, ActionError> {
        let i = self.index(p)?;
        if !self.parcels.is_land(p) {
            return Err(ActionError::Water(p));
        }
        if self.owners[i].is_some() {
            return Err(ActionError::Taken(p));
        }
        Ok(i)
    }

    /// The index of `p` if `region` exists and owns it.
    fn owned(&self, region: RegionId, p: ParcelId) -> Result<usize, ActionError> {
        if !self.regions.contains_key(&region) {
            return Err(ActionError::UnknownRegion(region));
        }
        let i = self.index(p)?;
        if self.owners[i] != Some(region) {
            return Err(ActionError::NotOwned(p));
        }
        Ok(i)
    }

    fn index(&self, p: ParcelId) -> Result<usize, ActionError> {
        let i = p.0 as usize;
        (i < self.owners.len())
            .then_some(i)
            .ok_or(ActionError::UnknownParcel(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{BLUE, ME, RED, YOU, p, row_world};

    /// The row world with region A seeded at parcel 2 for [`ME`].
    fn state() -> (GameState, RegionId) {
        let mut s = row_world();
        let a = s.add_region("A", RED, p(2), ME).expect("seed");
        (s, a)
    }

    #[test]
    fn grows_only_into_neighbours() {
        let (mut s, a) = state();
        assert_eq!(s.grow_into(a, p(0)), None, "two parcels away");
        let act = s.grow_into(a, p(1)).expect("neighbour");
        assert_eq!(
            s.apply(ME, &act),
            Ok(Event::RegionGrew {
                region: a,
                from: p(2),
                to: p(1),
                player: ME,
            })
        );
        assert_eq!(s.owner(p(1)), Some(a));
        assert!(s.grow_into(a, p(0)).is_some(), "now a neighbour");
    }

    #[test]
    fn grow_is_checked_against_the_state() {
        let (mut s, a) = state();
        let b = s.add_region("B", BLUE, p(3), YOU).expect("seed");
        let before = s.clone();
        let grow = |from, via| Action::Grow {
            region: a,
            from,
            via,
        };
        assert_eq!(
            s.apply(ME, &grow(p(0), 0)),
            Err(ActionError::NotOwned(p(0)))
        );
        // Parcel 2's neighbours are [1, 3, 5].
        assert_eq!(s.apply(ME, &grow(p(2), 1)), Err(ActionError::Taken(p(3))));
        assert_eq!(s.apply(ME, &grow(p(2), 2)), Err(ActionError::Water(p(5))));
        assert_eq!(
            s.apply(ME, &grow(p(2), 3)),
            Err(ActionError::NoSuchNeighbour { from: p(2), via: 3 })
        );
        assert_eq!(s.grow_into(a, p(3)), None, "owned by B");
        let b_grow = s.grow_into(b, p(4)).expect("B's neighbour");
        assert_eq!(s.apply(ME, &b_grow), Err(ActionError::NotYours(b)));
        assert!(s.grow_into(b, p(4)).is_some());
        assert_eq!(s, before);
    }

    #[test]
    fn shrink_keeps_one_parcel() {
        let (mut s, a) = state();
        let grow = s.grow_into(a, p(1)).expect("neighbour");
        s.apply(ME, &grow).expect("grow");
        assert_eq!(s.shrink_from(a, p(4)), None, "not owned");
        let shrink = s.shrink_from(a, p(2)).expect("owned");
        assert_eq!(
            s.apply(ME, &shrink),
            Ok(Event::RegionShrank {
                region: a,
                parcel: p(2),
                player: ME,
            })
        );
        assert_eq!(s.parcels_of(a).collect::<Vec<_>>(), vec![p(1)]);
        let last = Action::Shrink {
            region: a,
            parcel: p(1),
        };
        assert_eq!(s.apply(ME, &last), Err(ActionError::LastParcel(p(1))));
    }

    #[test]
    fn state_hash_tracks_ownership() {
        let (mut s, a) = state();
        let h0 = s.state_hash();
        let grow = s.grow_into(a, p(1)).expect("neighbour");
        s.apply(ME, &grow).expect("grow");
        assert_ne!(s.state_hash(), h0);
        let shrink = s.shrink_from(a, p(1)).expect("owned");
        s.apply(ME, &shrink).expect("shrink");
        assert_eq!(s.state_hash(), h0);
    }

    #[test]
    fn seeds_must_be_free_land_and_ids_are_ordered() {
        let (mut s, a) = state();
        assert_eq!(
            s.add_region("B", BLUE, p(2), YOU),
            Err(ActionError::Taken(p(2)))
        );
        assert_eq!(
            s.add_region("B", BLUE, p(5), YOU),
            Err(ActionError::Water(p(5)))
        );
        assert_eq!(
            s.add_region("B", BLUE, p(9), YOU),
            Err(ActionError::UnknownParcel(p(9)))
        );
        let b = s.add_region("B", BLUE, p(0), YOU).expect("seed");
        assert_eq!(
            s.regions().map(|(id, _)| id).collect::<Vec<_>>(),
            vec![a, b]
        );
    }
}
