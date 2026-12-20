//! The viewer's side of game state: it reads `sim::GameState` and turns clicks into sim
//! actions over worldgen's parcels. Everything here is a choice of this
//! presentation layer; the rules live in `sim`.

use sim::{Action, Colour, GameState, ParcelId, Parcels, PlayerId, RegionId};

use crate::world::World;

/// A game over the world's parcels, with no regions yet.
pub fn base_game(w: &World) -> GameState {
    let m = &w.manifest;
    let land = m.parcels.iter().map(|p| !p.water).collect();
    let edges = m
        .parcel_edges
        .iter()
        .map(|e| (ParcelId(e.a), ParcelId(e.b)));
    GameState::new(Parcels::new(land, edges))
}

/// A game with a single placeholder region around the first start site, for player 0.
pub fn dummy_game(w: &World) -> (GameState, Option<RegionId>) {
    let m = &w.manifest;
    let mut game = base_game(w);
    let Some(seed) = m
        .starts
        .first()
        .and_then(|s| w.terrain.index(i64::from(s.x), i64::from(s.y)))
    else {
        return (game, None);
    };
    let seed = ParcelId(w.terrain.parcel_id[seed]);
    let Ok(id) = game.add_region("Dummy region", Colour([214, 70, 52]), seed, PlayerId(0)) else {
        return (game, None);
    };
    // Take the land around it through the same actions a player would send.
    let around: Vec<Action> = game
        .parcels()
        .neighbours(seed)
        .iter()
        .filter_map(|&n| game.grow_into(id, n))
        .collect();
    for a in around {
        game.apply(PlayerId(0), &a).ok();
    }
    (game, Some(id))
}

/// The parcel under a generated cell.
pub fn parcel_at(w: &World, hover: (i64, i64)) -> Option<ParcelId> {
    let i = w.terrain.index(hover.0, hover.1)?;
    Some(ParcelId(w.terrain.parcel_id[i]))
}

/// What a click on the hovered parcel would do for the selected region.
pub struct Intent {
    pub add: Option<Action>,
    pub remove: Option<Action>,
}

pub fn intent(game: &GameState, selected: Option<RegionId>, p: ParcelId) -> Intent {
    match selected {
        Some(r) => Intent {
            add: game.grow_into(r, p),
            remove: game.shrink_from(r, p),
        },
        None => Intent {
            add: None,
            remove: None,
        },
    }
}
