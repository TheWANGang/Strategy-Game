//! The viewer's side of game state: it reads `sim::GameState` and turns clicks into sim
//! actions over worldgen's parcels. Everything here is a choice of this
//! presentation layer; the rules live in `sim`.

use sim::{Action, Colour, GameState, ParcelId, Parcels, PlayerId, RegionId};

use crate::cdlod::fog::{Sight, Vision};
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

/// How far a settlement and a scout see (cells): placeholders until the game decides who sees
/// what (ADR 0007 pillar 6 is only the principle).
const TOWN_SIGHT: f64 = 14.0;
const SCOUT_SIGHT: f64 = 7.0;

/// What a player sees now, added to what they knew: round their home and over their regions.
pub fn look_from_home(w: &World, game: Option<&GameState>, player: PlayerId, v: &mut Vision) {
    v.look_away();
    if let Some(s) = w.manifest.starts.get(usize::from(player.0)) {
        v.reveal(f64::from(s.x) + 0.5, f64::from(s.y) + 0.5, TOWN_SIGHT, Sight::Seen);
    }
    let Some(game) = game else { return };
    let owners = game.owners();
    for i in 0..w.terrain.parcel_id.len() {
        let owner = owners.get(w.terrain.parcel_id[i] as usize).copied().flatten();
        if owner.and_then(|r| game.region(r)).is_some_and(|r| r.player == player) {
            let (x, y) = (i % w.terrain.width, i / w.terrain.width);
            v.reveal(x as f64 + 0.5, y as f64 + 0.5, SCOUT_SIGHT, Sight::Seen);
        }
    }
}

/// A scout stands at a cell and looks round: further from high ground, up to a point. A
/// placeholder too; being seen up there is for the game's rules.
pub fn look_from(w: &World, x: f64, y: f64, v: &mut Vision) {
    const ROUND: i64 = 8;
    const CELLS_PER_M: f64 = 1.0 / 25.0;
    const MOST: f64 = 10.0;
    let t = &w.terrain;
    let at = |dx: i64, dy: i64| t.index(x as i64 + dx, y as i64 + dy).map(|i| f64::from(t.surface_m(i)));
    let ring = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
    let around: Vec<f64> = ring.iter().filter_map(|(a, b)| at(a * ROUND, b * ROUND)).collect();
    let mean = around.iter().sum::<f64>() / around.len().max(1) as f64;
    let above = at(0, 0).map_or(0.0, |h| h - mean);
    v.reveal(x, y, SCOUT_SIGHT + (above * CELLS_PER_M).clamp(0.0, MOST), Sight::Seen);
}

/// Where a made-up scout is after walking `gone` cells from the first start towards the second.
#[cfg(not(target_arch = "wasm32"))]
pub fn scout_at(w: &World, gone: f64) -> (f64, f64) {
    let at = |k: usize| w.manifest.starts.get(k).map_or((0.0, 0.0), |s| (f64::from(s.x), f64::from(s.y)));
    let (a, b) = (at(0), at(1));
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1.0);
    let (dx, dy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let side = 9.0 * (gone / 13.0).sin();
    (a.0 + dx * gone - dy * side, a.1 + dy * gone + dx * side)
}

/// What player 0 knows once that scout has walked `gone` cells, for judging the fog.
#[cfg(not(target_arch = "wasm32"))]
pub fn scouted(w: &World, gone: f64) -> Vision {
    let mut v = Vision::unknown(w.terrain.width, w.terrain.height);
    if let Some(s) = w.manifest.starts.first() {
        v.reveal(f64::from(s.x) + 0.5, f64::from(s.y) + 0.5, TOWN_SIGHT * 1.8, Sight::Remembered);
    }
    for k in 0..=gone.max(0.0) as u32 {
        let (x, y) = scout_at(w, f64::from(k));
        look_from(w, x, y, &mut v);
    }
    look_from_home(w, None, PlayerId(0), &mut v);
    let (x, y) = scout_at(w, gone);
    look_from(w, x, y, &mut v);
    v
}
