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

/// What a player intends, in game terms. Each presentation layer owns its own input: how a
/// click, a brush stroke or a menu turns into an action is its choice, not the sim's. The sim
/// only sees the intent, through [`GameState::apply`]. Presentation layers never change state
/// themselves.
///
/// How actions travel between players is not decided yet (networking comes later). Actions
/// are plain data and idempotent, so that applying one twice gives the same state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Add `cells` to `region`. A cell owned by another region moves to this one.
    RegionAdd { region: RegionId, cells: Vec<Cell> },
    /// Remove `cells` from `region`, leaving them unowned. Cells it does not own are untouched.
    RegionSub { region: RegionId, cells: Vec<Cell> },
}

/// Why an action was refused. A refused action leaves the state unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionError {
    OutOfBounds(Cell),
    UnknownRegion(RegionId),
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds(c) => write!(f, "cell ({}, {}) is outside the grid", c.x, c.y),
            Self::UnknownRegion(r) => write!(f, "region {} does not exist", r.0),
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

    /// Create a region that owns no cells yet.
    pub fn add_region(&mut self, label: impl Into<String>, colour: Colour) -> RegionId {
        let id = RegionId(self.next_id);
        self.next_id += 1;
        self.regions.insert(
            id,
            Region {
                label: label.into(),
                colour,
            },
        );
        id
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

    /// Check an action and, if it is allowed, apply it.
    ///
    /// # Errors
    /// Returns why the action was refused; the state is then unchanged.
    pub fn apply(&mut self, action: &Action) -> Result<(), ActionError> {
        let (Action::RegionAdd { region, cells } | Action::RegionSub { region, cells }) = action;
        if !self.regions.contains_key(region) {
            return Err(ActionError::UnknownRegion(*region));
        }
        // Validate everything before changing anything, so a refusal leaves no trace.
        let indices = cells
            .iter()
            .map(|&c| self.index(c).ok_or(ActionError::OutOfBounds(c)))
            .collect::<Result<Vec<_>, _>>()?;
        let add = matches!(action, Action::RegionAdd { .. });
        for i in indices {
            if add {
                self.owners[i] = Some(*region);
            } else if self.owners[i] == Some(*region) {
                self.owners[i] = None;
            }
        }
        Ok(())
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

    fn add(region: RegionId, cells: &[Cell]) -> Action {
        Action::RegionAdd {
            region,
            cells: cells.to_vec(),
        }
    }

    fn sub(region: RegionId, cells: &[Cell]) -> Action {
        Action::RegionSub {
            region,
            cells: cells.to_vec(),
        }
    }

    const C: Cell = Cell { x: 2, y: 1 };

    #[test]
    fn a_cell_has_at_most_one_owner() {
        let mut s = GameState::new(4, 3);
        let a = s.add_region("A", RED);
        let b = s.add_region("B", BLUE);
        assert_eq!(s.apply(&add(a, &[C])), Ok(()));
        assert_eq!(s.apply(&add(b, &[C])), Ok(()));
        assert_eq!(s.owner(C), Some(b));
        assert_eq!(s.cells_of(a).count(), 0);
        assert_eq!(s.cells_of(b).collect::<Vec<_>>(), vec![C]);
    }

    #[test]
    fn sub_only_removes_own_cells() {
        let mut s = GameState::new(4, 3);
        let a = s.add_region("A", RED);
        let b = s.add_region("B", BLUE);
        let d = Cell { x: 0, y: 0 };
        s.apply(&add(a, &[C])).ok();
        s.apply(&add(b, &[d])).ok();
        assert_eq!(s.apply(&sub(a, &[C, d])), Ok(()));
        assert_eq!(s.owner(C), None);
        assert_eq!(s.owner(d), Some(b));
    }

    #[test]
    fn refused_actions_change_nothing() {
        let mut s = GameState::new(4, 3);
        let a = s.add_region("A", RED);
        let before = s.clone();
        let out = Cell { x: 4, y: 0 };
        assert_eq!(
            s.apply(&add(a, &[C, out])),
            Err(ActionError::OutOfBounds(out))
        );
        let ghost = RegionId(99);
        assert_eq!(
            s.apply(&add(ghost, &[C])),
            Err(ActionError::UnknownRegion(ghost))
        );
        assert_eq!(s, before);
    }

    #[test]
    fn actions_are_idempotent_and_ids_are_ordered() {
        let mut s = GameState::new(8, 8);
        let a = s.add_region("A", RED);
        let b = s.add_region("B", BLUE);
        for act in [add(a, &[C]), sub(a, &[C])] {
            s.apply(&act).ok();
            let once = s.clone();
            s.apply(&act).ok();
            assert_eq!(s, once);
        }
        assert_eq!(
            s.regions().map(|(id, _)| id).collect::<Vec<_>>(),
            vec![a, b]
        );
    }
}
