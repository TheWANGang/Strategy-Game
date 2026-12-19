//! Labelled regions: a placeholder piece of game state that owns cells of the sim grid.
//!
//! This is the first baseline for game state. It shows how presentation layers read state
//! and how a player's action changes it. A region is drawn like a nation's border. Real
//! territory (ADR 0023) will replace it.
//!
//! The sim grid is the `TerrainSummary` grid: half the resolution of the generated world.
//! Each cell belongs to at most one region. That rule is held by storing one owner per cell.

use std::collections::BTreeMap;
use std::fmt;

/// Stable identity of a region. Ids are never reused within a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionId(pub u32);

/// An sRGB colour code carried by a region. How it is drawn is up to each presentation layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour(pub [u8; 3]);

/// A cell of the sim grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cell {
    pub x: u16,
    pub y: u16,
}

/// A labelled region. Its cells live in [`GameState`], so that ownership is exclusive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub label: String,
    pub colour: Colour,
}

/// One of the four directions to a neighbouring cell. Rows grow southward (`y + 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dir {
    North,
    East,
    South,
    West,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::North, Dir::East, Dir::South, Dir::West];
}

impl Cell {
    /// The neighbouring cell in `dir`, or `None` past the grid's top or left edge.
    #[must_use]
    pub fn step(self, dir: Dir) -> Option<Cell> {
        let Cell { x, y } = self;
        Some(match dir {
            Dir::North => Cell {
                x,
                y: y.checked_sub(1)?,
            },
            Dir::East => Cell {
                x: x.checked_add(1)?,
                y,
            },
            Dir::South => Cell {
                x,
                y: y.checked_add(1)?,
            },
            Dir::West => Cell {
                x: x.checked_sub(1)?,
                y,
            },
        })
    }
}

/// What a player intends, in game terms. Each presentation layer owns its own input: how a
/// click or a key turns into an action is its choice, not the sim's. The sim only sees the
/// intent, through [`GameState::apply`]. Presentation layers never change state themselves.
///
/// A region only grows into a neighbouring cell. That rule is part of the action's shape:
/// `Grow` names a cell the region already owns and a direction, so it cannot name a cell
/// further away. What is left to check is a fact of the state (that the region does own
/// `from`), which no shape can promise for an action that may come from another player.
///
/// How actions travel between players is not decided yet (networking comes later).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Take the unowned cell next to `from`, in direction `toward`.
    Grow {
        region: RegionId,
        from: Cell,
        toward: Dir,
    },
    /// Give up `cell`. A region keeps at least one cell, so it can always grow again.
    Shrink { region: RegionId, cell: Cell },
}

/// Why an action was refused. A refused action leaves the state unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionError {
    OutOfBounds(Cell),
    UnknownRegion(RegionId),
    /// The region does not own this cell.
    NotOwned(Cell),
    /// The cell already has an owner.
    Taken(Cell),
    /// The region's last cell cannot be given up.
    LastCell(Cell),
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds(c) => write!(f, "cell ({}, {}) is outside the grid", c.x, c.y),
            Self::UnknownRegion(r) => write!(f, "region {} does not exist", r.0),
            Self::NotOwned(c) => write!(f, "cell ({}, {}) is not the region's", c.x, c.y),
            Self::Taken(c) => write!(f, "cell ({}, {}) already has an owner", c.x, c.y),
            Self::LastCell(c) => write!(f, "cell ({}, {}) is the region's last", c.x, c.y),
        }
    }
}

impl std::error::Error for ActionError {}

/// The game state so far: a grid of cell owners and the regions that own them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameState {
    width: u16,
    height: u16,
    owners: Vec<Option<RegionId>>,
    regions: BTreeMap<RegionId, Region>,
    next_id: u32,
}

impl GameState {
    /// An empty state over a `width` × `height` sim grid.
    #[must_use]
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            owners: vec![None; usize::from(width) * usize::from(height)],
            regions: BTreeMap::new(),
            next_id: 0,
        }
    }

    #[must_use]
    pub fn width(&self) -> u16 {
        self.width
    }

    #[must_use]
    pub fn height(&self) -> u16 {
        self.height
    }

    /// Create a region that starts with the single cell `seed`. A region is never empty.
    ///
    /// # Errors
    /// Refused if `seed` is outside the grid or already owned.
    pub fn add_region(
        &mut self,
        label: impl Into<String>,
        colour: Colour,
        seed: Cell,
    ) -> Result<RegionId, ActionError> {
        let i = self.index(seed).ok_or(ActionError::OutOfBounds(seed))?;
        if self.owners[i].is_some() {
            return Err(ActionError::Taken(seed));
        }
        let id = RegionId(self.next_id);
        self.next_id += 1;
        self.regions.insert(
            id,
            Region {
                label: label.into(),
                colour,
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

    /// The owner of `cell`, or `None` if it is unowned or outside the grid.
    #[must_use]
    pub fn owner(&self, cell: Cell) -> Option<RegionId> {
        self.index(cell).and_then(|i| self.owners[i])
    }

    /// The owner of every cell, row by row from the top-left.
    #[must_use]
    pub fn owners(&self) -> &[Option<RegionId>] {
        &self.owners
    }

    /// The cells `id` owns, row by row.
    pub fn cells_of(&self, id: RegionId) -> impl Iterator<Item = Cell> + '_ {
        let w = usize::from(self.width.max(1));
        self.owners
            .iter()
            .enumerate()
            .filter(move |(_, o)| **o == Some(id))
            .map(move |(i, _)| Cell {
                x: u16::try_from(i % w).unwrap_or(u16::MAX),
                y: u16::try_from(i / w).unwrap_or(u16::MAX),
            })
    }

    /// The action that would add `cell` to `region`, if the rules allow it now: the cell is
    /// unowned and next to one of the region's cells. Presentation layers use this to show
    /// what a click would do, then send the action it returns.
    #[must_use]
    pub fn grow_into(&self, region: RegionId, cell: Cell) -> Option<Action> {
        if self.index(cell).is_none() || self.owner(cell).is_some() {
            return None;
        }
        // Look back from the target: a neighbour the region owns, and the way from it.
        [
            (Dir::South, Dir::North),
            (Dir::West, Dir::East),
            (Dir::North, Dir::South),
            (Dir::East, Dir::West),
        ]
        .into_iter()
        .find_map(|(back, toward)| {
            let from = cell.step(back)?;
            (self.owner(from) == Some(region)).then_some(Action::Grow {
                region,
                from,
                toward,
            })
        })
    }

    /// The action that would remove `cell` from `region`, if the rules allow it now.
    #[must_use]
    pub fn shrink_from(&self, region: RegionId, cell: Cell) -> Option<Action> {
        let action = Action::Shrink { region, cell };
        self.check(&action).ok().map(|_| action)
    }

    /// Check an action and, if it is allowed, apply it.
    ///
    /// # Errors
    /// Returns why the action was refused; the state is then unchanged.
    pub fn apply(&mut self, action: &Action) -> Result<(), ActionError> {
        let (i, owner) = self.check(action)?;
        self.owners[i] = owner;
        Ok(())
    }

    /// Validate an action without changing anything: the cell it changes and its new owner.
    fn check(&self, action: &Action) -> Result<(usize, Option<RegionId>), ActionError> {
        match *action {
            Action::Grow {
                region,
                from,
                toward,
            } => {
                self.owned(region, from)?;
                let to = from.step(toward).ok_or(ActionError::OutOfBounds(from))?;
                let i = self.index(to).ok_or(ActionError::OutOfBounds(to))?;
                if self.owners[i].is_some() {
                    return Err(ActionError::Taken(to));
                }
                Ok((i, Some(region)))
            }
            Action::Shrink { region, cell } => {
                let i = self.owned(region, cell)?;
                if self.cells_of(region).nth(1).is_none() {
                    return Err(ActionError::LastCell(cell));
                }
                Ok((i, None))
            }
        }
    }

    /// The index of `cell` if `region` exists and owns it.
    fn owned(&self, region: RegionId, cell: Cell) -> Result<usize, ActionError> {
        if !self.regions.contains_key(&region) {
            return Err(ActionError::UnknownRegion(region));
        }
        let i = self.index(cell).ok_or(ActionError::OutOfBounds(cell))?;
        if self.owners[i] != Some(region) {
            return Err(ActionError::NotOwned(cell));
        }
        Ok(i)
    }

    fn index(&self, cell: Cell) -> Option<usize> {
        (cell.x < self.width && cell.y < self.height)
            .then(|| usize::from(cell.y) * usize::from(self.width) + usize::from(cell.x))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Colour = Colour([200, 40, 40]);
    const BLUE: Colour = Colour([40, 60, 200]);
    const fn c(x: u16, y: u16) -> Cell {
        Cell { x, y }
    }

    fn state() -> (GameState, RegionId) {
        let mut s = GameState::new(6, 5);
        let a = s.add_region("A", RED, c(2, 2)).expect("seed");
        (s, a)
    }

    #[test]
    fn grows_only_into_neighbours() {
        let (mut s, a) = state();
        assert_eq!(s.grow_into(a, c(4, 2)), None, "two cells away");
        assert_eq!(s.grow_into(a, c(3, 3)), None, "diagonal");
        let act = s.grow_into(a, c(3, 2)).expect("neighbour");
        assert_eq!(s.apply(&act), Ok(()));
        assert_eq!(s.owner(c(3, 2)), Some(a));
        // Now (4, 2) is a neighbour.
        assert!(s.grow_into(a, c(4, 2)).is_some());
    }

    #[test]
    fn grow_needs_an_owned_origin_and_a_free_target() {
        let (mut s, a) = state();
        let b = s.add_region("B", BLUE, c(3, 2)).expect("seed");
        let before = s.clone();
        let east = |from| Action::Grow {
            region: a,
            from,
            toward: Dir::East,
        };
        assert_eq!(s.apply(&east(c(0, 0))), Err(ActionError::NotOwned(c(0, 0))));
        assert_eq!(s.apply(&east(c(2, 2))), Err(ActionError::Taken(c(3, 2))));
        assert_eq!(s.grow_into(a, c(3, 2)), None, "owned by B");
        assert_eq!(s.grow_into(b, c(4, 2)).map(|_| ()), Some(()));
        assert_eq!(s, before);
    }

    #[test]
    fn grow_stops_at_the_edge() {
        let mut s = GameState::new(3, 3);
        let a = s.add_region("A", RED, c(0, 0)).expect("seed");
        let west = Action::Grow {
            region: a,
            from: c(0, 0),
            toward: Dir::West,
        };
        assert_eq!(s.apply(&west), Err(ActionError::OutOfBounds(c(0, 0))));
        assert_eq!(s.grow_into(a, c(3, 0)), None);
    }

    #[test]
    fn shrink_keeps_one_cell() {
        let (mut s, a) = state();
        let grow = s.grow_into(a, c(2, 1)).expect("neighbour");
        s.apply(&grow).expect("grow");
        assert_eq!(s.shrink_from(a, c(4, 4)), None, "not owned");
        let shrink = s.shrink_from(a, c(2, 2)).expect("owned");
        assert_eq!(s.apply(&shrink), Ok(()));
        assert_eq!(s.cells_of(a).collect::<Vec<_>>(), vec![c(2, 1)]);
        let last = Action::Shrink {
            region: a,
            cell: c(2, 1),
        };
        assert_eq!(s.apply(&last), Err(ActionError::LastCell(c(2, 1))));
    }

    #[test]
    fn seeds_must_be_free_and_ids_are_ordered() {
        let (mut s, a) = state();
        assert_eq!(
            s.add_region("B", BLUE, c(2, 2)),
            Err(ActionError::Taken(c(2, 2)))
        );
        assert_eq!(
            s.add_region("B", BLUE, c(9, 0)),
            Err(ActionError::OutOfBounds(c(9, 0)))
        );
        let b = s.add_region("B", BLUE, c(0, 0)).expect("seed");
        assert_eq!(
            s.regions().map(|(id, _)| id).collect::<Vec<_>>(),
            vec![a, b]
        );
    }
}
