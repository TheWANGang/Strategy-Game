//! The viewer's side of game state: it reads `sim::GameState`, turns clicks into sim actions
//! and draws regions. Everything here is a choice of this presentation layer; the rules live
//! in `sim`.

use sim::{Action, Cell, Colour, Dir, GameState, RegionId};

use crate::renderer::Ribbon;
use crate::world::World;

/// Generated cells per side of a sim cell (the sim grid is `TerrainSummary`, half resolution).
pub const SIM_SCALE: usize = 2;

/// A game with a single placeholder region around the first start site.
pub fn dummy_game(w: &World) -> (GameState, Option<RegionId>) {
    let t = &w.terrain;
    let size = |n: usize| u16::try_from(n / SIM_SCALE).unwrap_or(u16::MAX);
    let mut game = GameState::new(size(t.width), size(t.height));
    let Some(start) = w.manifest.starts.first() else {
        return (game, None);
    };
    let seed = Cell { x: start.x / SIM_SCALE as u16, y: start.y / SIM_SCALE as u16 };
    let Ok(id) = game.add_region("Dummy region", Colour([214, 70, 52]), seed) else {
        return (game, None);
    };
    // Grow a small patch of land through the same actions a player would send.
    for _ in 0..2 {
        let frontier: Vec<Action> = cells_of(&game, id)
            .into_iter()
            .flat_map(|c| Dir::ALL.into_iter().filter_map(move |d| c.step(d)))
            .filter(|&n| is_land(w, n))
            .filter_map(|n| game.grow_into(id, n))
            .collect();
        for a in frontier {
            game.apply(&a).ok(); // a cell reached twice is refused the second time
        }
    }
    (game, Some(id))
}

fn cells_of(game: &GameState, id: RegionId) -> Vec<Cell> {
    game.cells_of(id).collect()
}

/// Whether most of a sim cell's generated cells are land.
fn is_land(w: &World, c: Cell) -> bool {
    let t = &w.terrain;
    let mut land = 0;
    for dz in 0..SIM_SCALE {
        for dx in 0..SIM_SCALE {
            let (x, z) = (usize::from(c.x) * SIM_SCALE + dx, usize::from(c.y) * SIM_SCALE + dz);
            if x < t.width && z < t.height && t.is_land(z * t.width + x) {
                land += 1;
            }
        }
    }
    land * 2 >= SIM_SCALE * SIM_SCALE
}

/// The sim cell under a generated cell.
pub fn sim_cell(game: &GameState, w: &World, hover: (i64, i64)) -> Option<Cell> {
    let i = w.terrain.index(hover.0, hover.1)?;
    let (x, z) = (i % w.terrain.width / SIM_SCALE, i / w.terrain.width / SIM_SCALE);
    let c = Cell { x: u16::try_from(x).ok()?, y: u16::try_from(z).ok()? };
    (c.x < game.width() && c.y < game.height()).then_some(c)
}

/// What a click on the hovered cell would do for the selected region.
pub struct Intent {
    pub add: Option<Action>,
    pub remove: Option<Action>,
}

pub fn intent(game: &GameState, selected: Option<RegionId>, cell: Cell) -> Intent {
    match selected {
        Some(r) => Intent { add: game.grow_into(r, cell), remove: game.shrink_from(r, cell) },
        None => Intent { add: None, remove: None },
    }
}

/// One side of a sim cell, in world coordinates, with the direction pointing into the cell.
fn side(c: Cell, d: Dir) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let s = SIM_SCALE as f32;
    let (x0, z0) = (f32::from(c.x) * s, f32::from(c.y) * s);
    let (x1, z1) = (x0 + s, z0 + s);
    match d {
        Dir::North => ([x0, z0], [x1, z0], [0.0, 1.0]),
        Dir::South => ([x0, z1], [x1, z1], [0.0, -1.0]),
        Dir::West => ([x0, z0], [x0, z1], [1.0, 0.0]),
        Dir::East => ([x1, z0], [x1, z1], [-1.0, 0.0]),
    }
}

/// Region borders, and an outline around the hovered cell showing what a click would do.
pub fn ribbons(game: &GameState, selected: Option<RegionId>, hover: Option<Cell>) -> Vec<Ribbon> {
    let mut out = Vec::new();
    for (id, region) in game.regions() {
        let [r, g, b] = region.colour.0;
        let strong = selected == Some(id);
        for c in game.cells_of(id) {
            for d in Dir::ALL {
                if c.step(d).and_then(|n| game.owner(n)) != Some(id) {
                    let (a, b2, inward) = side(c, d);
                    out.push(Ribbon {
                        a,
                        b: b2,
                        inward,
                        solid: if strong { 0.2 } else { 0.14 },
                        width: 0.8,
                        colour: [r, g, b, 235],
                    });
                }
            }
        }
    }
    if let Some(c) = hover {
        let i = intent(game, selected, c);
        let colour = if i.add.is_some() {
            [255, 255, 255, 240]
        } else if i.remove.is_some() {
            [255, 200, 120, 240]
        } else {
            [160, 160, 170, 150]
        };
        for d in Dir::ALL {
            let (a, b, inward) = side(c, d);
            out.push(Ribbon { a, b, inward, solid: 0.14, width: 0.14, colour });
        }
    }
    out
}
