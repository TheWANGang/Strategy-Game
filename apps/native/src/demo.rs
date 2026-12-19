//! The static demo world and the in-process session around it.
//!
//! The demo is an 8x8 grid of land parcels joined four-neighbour, with one
//! region per player seeded at two far-apart parcels. Only the human seat joins
//! the table, so ending a turn resolves once the human submits.

use bevy_ecs::prelude::Resource;
use client::LocalTable;
use egui::Color32;
use sim::{Colour, GameState, ParcelId, Parcels, PlayerId};

use crate::art::{ArtManifest, EventArt, EventKind, LabelStyle, ParcelArt, ParcelKey, RegionArt};
use crate::audio::SoundId;

/// The demo grid's width, in parcels.
pub const GRID_WIDTH: u32 = 8;
/// The demo grid's height, in parcels.
pub const GRID_HEIGHT: u32 = 8;

/// The red region's seed parcel.
const RED_SEED: u32 = 18;
/// The blue region's seed parcel.
const BLUE_SEED: u32 = 45;
/// The demo's random seed.
const SEED: u64 = 7;
/// The human's seat.
const HUMAN: PlayerId = PlayerId(0);

/// The static world as an ECS resource: shared input, never changed by play.
#[derive(Resource, Clone, Debug)]
pub struct StaticWorld(pub Parcels);

/// The local session and the seat the human controls.
#[derive(Resource, Debug)]
pub struct Session {
    /// The in-process table.
    pub table: LocalTable,
    /// The seat the human plays.
    pub human: PlayerId,
}

/// Parcel coordinates on the demo grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// Columns.
    pub width: u32,
    /// Rows.
    pub height: u32,
}

impl Grid {
    /// The column and row of `parcel`, if it is on the grid.
    #[must_use]
    pub fn cell(self, parcel: ParcelId) -> Option<(u32, u32)> {
        let (col, row) = (parcel.0 % self.width, parcel.0 / self.width);
        (row < self.height).then_some((col, row))
    }

    /// The parcel at `col`, `row`, if it is on the grid.
    #[must_use]
    pub fn index(self, col: u32, row: u32) -> Option<ParcelId> {
        if col >= self.width || row >= self.height {
            return None;
        }
        Some(ParcelId(row * self.width + col))
    }
}

/// Everything the demo app needs to start.
#[derive(Debug)]
pub struct Demo {
    /// The static world input every seat shares.
    pub parcels: Parcels,
    /// The grid the parcels are laid out on.
    pub grid: Grid,
    /// The local session.
    pub session: Session,
    /// The art manifest, with entries for the demo's ids.
    pub manifest: ArtManifest,
}

impl Demo {
    /// Builds the demo: two seeded regions and one human seat.
    ///
    /// Returns `None` if the fixed demo world is internally inconsistent (a
    /// seed parcel that cannot hold a region), after logging why.
    #[must_use]
    pub fn new() -> Option<Self> {
        let grid = Grid {
            width: GRID_WIDTH,
            height: GRID_HEIGHT,
        };
        let parcels = grid_parcels(grid)?;
        let mut state = GameState::with_seed(parcels.clone(), SEED);
        let red = match state.add_region(
            "Red",
            Colour([214, 69, 65]),
            ParcelId(RED_SEED),
            PlayerId(0),
        ) {
            Ok(id) => id,
            Err(error) => {
                log::error!("could not seed the red region: {error}");
                return None;
            }
        };
        let blue = match state.add_region(
            "Blue",
            Colour([64, 105, 214]),
            ParcelId(BLUE_SEED),
            PlayerId(1),
        ) {
            Ok(id) => id,
            Err(error) => {
                log::error!("could not seed the blue region: {error}");
                return None;
            }
        };
        let mut table = LocalTable::new(state);
        table.join(HUMAN);
        Some(Self {
            parcels,
            grid,
            session: Session {
                table,
                human: HUMAN,
            },
            manifest: demo_manifest(red, blue),
        })
    }
}

/// The palette the demo maps its semantic ids to.
fn demo_manifest(red: sim::RegionId, blue: sim::RegionId) -> ArtManifest {
    let mut manifest = ArtManifest::new();
    manifest.set_parcel(
        ParcelKey {
            land: true,
            owner: None,
        },
        ParcelArt {
            fill: Color32::from_rgb(74, 104, 74),
            outline: Color32::from_rgb(44, 64, 44),
        },
    );
    manifest.set_parcel(
        ParcelKey {
            land: false,
            owner: None,
        },
        ParcelArt {
            fill: Color32::from_rgb(48, 78, 120),
            outline: Color32::from_rgb(30, 50, 80),
        },
    );
    manifest.set_parcel(
        ParcelKey {
            land: true,
            owner: Some(red),
        },
        ParcelArt {
            fill: Color32::from_rgb(150, 64, 60),
            outline: Color32::from_rgb(214, 69, 65),
        },
    );
    manifest.set_parcel(
        ParcelKey {
            land: true,
            owner: Some(blue),
        },
        ParcelArt {
            fill: Color32::from_rgb(58, 82, 150),
            outline: Color32::from_rgb(64, 105, 214),
        },
    );
    manifest.set_region(
        red,
        RegionArt {
            colour: Color32::from_rgb(214, 69, 65),
            label: LabelStyle {
                colour: Color32::WHITE,
                size: 14,
            },
        },
    );
    manifest.set_region(
        blue,
        RegionArt {
            colour: Color32::from_rgb(64, 105, 214),
            label: LabelStyle {
                colour: Color32::WHITE,
                size: 14,
            },
        },
    );
    manifest.set_event(
        EventKind::RegionGrew,
        EventArt {
            flash: Color32::from_rgb(120, 220, 120),
            sound: SoundId::Grow,
        },
    );
    manifest.set_event(
        EventKind::RegionShrank,
        EventArt {
            flash: Color32::from_rgb(240, 180, 80),
            sound: SoundId::Shrink,
        },
    );
    manifest
}

/// The demo's grid as land parcels joined to their orthogonal neighbours.
fn grid_parcels(grid: Grid) -> Option<Parcels> {
    let width = usize::try_from(grid.width).ok()?;
    let height = usize::try_from(grid.height).ok()?;
    let land = vec![true; width * height];
    let mut edges = Vec::new();
    for row in 0..grid.height {
        for col in 0..grid.width {
            let here = grid.index(col, row)?;
            if let Some(right) = grid.index(col + 1, row) {
                edges.push((here, right));
            }
            if let Some(down) = grid.index(col, row + 1) {
                edges.push((here, down));
            }
        }
    }
    Some(Parcels::new(land, edges))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_world_is_a_connected_land_grid() {
        let demo = Demo::new().expect("demo world");
        assert_eq!(demo.parcels.len(), 64);
        assert!(demo.parcels.is_land(ParcelId(0)));
        assert_eq!(
            demo.parcels.neighbours(ParcelId(0)),
            &[ParcelId(1), ParcelId(8)]
        );
        assert_eq!(demo.parcels.neighbours(ParcelId(9)).len(), 4);
        assert_eq!(
            demo.parcels.neighbours(ParcelId(63)),
            &[ParcelId(55), ParcelId(62)]
        );
    }

    #[test]
    fn the_grid_round_trips() {
        let demo = Demo::new().expect("demo world");
        for index in 0..64 {
            let parcel = ParcelId(index);
            let (col, row) = demo.grid.cell(parcel).expect("on the grid");
            assert_eq!(demo.grid.index(col, row), Some(parcel));
        }
        assert_eq!(demo.grid.cell(ParcelId(64)), None);
        assert_eq!(demo.grid.index(8, 0), None);
    }

    #[test]
    fn one_human_seat_joins() {
        let demo = Demo::new().expect("demo world");
        assert_eq!(demo.session.human, PlayerId(0));
        assert!(demo.session.table.seat(PlayerId(0)).is_some());
        assert_eq!(demo.session.table.turn(), 0);
    }
}
