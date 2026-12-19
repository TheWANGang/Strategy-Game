//! The viewer's side of game state: it reads `sim::GameState`, turns clicks into sim actions
//! and draws regions over worldgen's parcels. Everything here is a choice of this
//! presentation layer; the rules live in `sim`.

use std::collections::BTreeMap;

use sim::{Action, Colour, GameState, ParcelId, Parcels, PlayerId, RegionId};

use crate::world::{ParcelEdgeKind, World};

/// A strip lying on the ground along one side of an edge, in world cell coordinates: used
/// for region borders and the hovered-cell outline. Solid for its first `solid` units from
/// the edge, then a faint glow fading out over the rest of `width`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ribbon {
    pub a: [f32; 2],
    pub b: [f32; 2],
    /// Unit vectors from the edge into the side the strip lies on, at `a` and at `b`
    /// (they differ where strips join round a bend).
    pub inward: [[f32; 2]; 2],
    pub solid: f32,
    pub width: f32,
    pub colour: [u8; 4],
}

/// The world's parcels as the viewer needs them: each parcel's cells, for outlines.
pub struct ParcelMap {
    cells: Vec<Vec<u32>>,
    kinds: BTreeMap<(u32, u32), ParcelEdgeKind>,
}

impl ParcelMap {
    pub fn new(w: &World) -> Self {
        let mut cells = vec![Vec::new(); w.manifest.parcels.len()];
        for (i, &p) in w.terrain.parcel_id.iter().enumerate() {
            if let Some(c) = cells.get_mut(p as usize) {
                c.push(i as u32);
            }
        }
        let kinds = w
            .manifest
            .parcel_edges
            .iter()
            .map(|e| ((e.a, e.b), e.kind))
            .collect();
        Self { cells, kinds }
    }
}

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

/// Smoothed outlines of a set of parcels, each point with the direction into the set.
fn outline(
    w: &World,
    map: &ParcelMap,
    inside: impl Fn(u32) -> bool,
    parcels: &[u32],
) -> Vec<Vec<[f32; 2]>> {
    let t = &w.terrain;
    let in_set = |x: i64, z: i64| t.index(x, z).is_some_and(|i| inside(t.parcel_id[i]));
    // Cell sides with the set on their left (inward = (-dz, dx)), as grid corners.
    let mut edges: Vec<([i64; 2], [i64; 2])> = Vec::new();
    for &p in parcels {
        for &i in map.cells.get(p as usize).map_or(&[][..], Vec::as_slice) {
            let (x, z) = ((i as usize % t.width) as i64, (i as usize / t.width) as i64);
            if !in_set(x, z - 1) {
                edges.push(([x, z], [x + 1, z]));
            }
            if !in_set(x, z + 1) {
                edges.push(([x + 1, z + 1], [x, z + 1]));
            }
            if !in_set(x - 1, z) {
                edges.push(([x, z + 1], [x, z]));
            }
            if !in_set(x + 1, z) {
                edges.push(([x + 1, z], [x + 1, z + 1]));
            }
        }
    }
    // Chain sides into polylines.
    let mut from: BTreeMap<[i64; 2], Vec<usize>> = BTreeMap::new();
    for (k, e) in edges.iter().enumerate() {
        from.entry(e.0).or_default().push(k);
    }
    let mut used = vec![false; edges.len()];
    let mut lines = Vec::new();
    for start in 0..edges.len() {
        if used[start] {
            continue;
        }
        let mut pts = vec![edges[start].0];
        let mut k = start;
        loop {
            used[k] = true;
            let end = edges[k].1;
            pts.push(end);
            match from
                .get(&end)
                .and_then(|ks| ks.iter().copied().find(|&n| !used[n]))
            {
                Some(n) => k = n,
                None => break,
            }
        }
        let closed = pts.first() == pts.last();
        // Midpoints of the cell sides turn 45° staircases into straight diagonals.
        let mid =
            |a: [i64; 2], b: [i64; 2]| [(a[0] + b[0]) as f32 * 0.5, (a[1] + b[1]) as f32 * 0.5];
        let mut line: Vec<[f32; 2]> = pts.windows(2).map(|w| mid(w[0], w[1])).collect();
        if closed {
            line.push(line[0]);
        } else {
            let f = |p: [i64; 2]| [p[0] as f32, p[1] as f32];
            line.insert(0, f(pts[0]));
            line.push(f(pts[pts.len() - 1]));
        }
        // Two rounds of corner cutting turn the cell staircase into a smooth line.
        for _ in 0..2 {
            line = chaikin(&line, closed);
        }
        lines.push(line);
    }
    lines
}

fn chaikin(pts: &[[f32; 2]], closed: bool) -> Vec<[f32; 2]> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let lerp =
        |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let mut out = Vec::with_capacity(pts.len() * 2);
    if !closed {
        out.push(pts[0]);
    }
    for pair in pts.windows(2) {
        out.push(lerp(pair[0], pair[1], 0.25));
        out.push(lerp(pair[0], pair[1], 0.75));
    }
    if closed {
        out.push(out[0]);
    } else {
        out.push(pts[pts.len() - 1]);
    }
    out
}

fn ribbons_along(
    lines: &[Vec<[f32; 2]>],
    solid: f32,
    width: f32,
    colour: [u8; 4],
    out: &mut Vec<Ribbon>,
) {
    // Normal of a segment, pointing into the set (the set is on the left).
    let normal = |a: [f32; 2], b: [f32; 2]| {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dz * dz).sqrt().max(1e-6);
        [-dz / len, dx / len]
    };
    for line in lines {
        let n = line.len();
        if n < 2 {
            continue;
        }
        let closed = line[0] == line[n - 1];
        // Average neighbouring segments' normals at each point, so strips join smoothly.
        let at = |k: usize| -> [f32; 2] {
            let prev = if k > 0 {
                Some(normal(line[k - 1], line[k]))
            } else if closed {
                Some(normal(line[n - 2], line[n - 1]))
            } else {
                None
            };
            let next = if k + 1 < n {
                Some(normal(line[k], line[k + 1]))
            } else if closed {
                Some(normal(line[0], line[1]))
            } else {
                None
            };
            match (prev, next) {
                (Some(a), Some(b)) => {
                    let v = [a[0] + b[0], a[1] + b[1]];
                    let l = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-4);
                    [v[0] / l, v[1] / l]
                }
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => [0.0, 0.0],
            }
        };
        for k in 0..n - 1 {
            if line[k] != line[k + 1] {
                out.push(Ribbon {
                    a: line[k],
                    b: line[k + 1],
                    inward: [at(k), at(k + 1)],
                    solid,
                    width,
                    colour,
                });
            }
        }
    }
}

/// Region borders. Rebuild only when the game state changes.
pub fn region_ribbons(
    w: &World,
    map: &ParcelMap,
    game: &GameState,
    selected: Option<RegionId>,
) -> Vec<Ribbon> {
    let mut out = Vec::new();
    for (id, region) in game.regions() {
        let [r, g, b] = region.colour.0;
        let owned: Vec<u32> = game.parcels_of(id).map(|p| p.0).collect();
        let lines = outline(w, map, |p| game.owner(ParcelId(p)) == Some(id), &owned);
        let solid = if selected == Some(id) { 0.35 } else { 0.25 };
        ribbons_along(&lines, solid, 1.6, [r, g, b, 235], &mut out);
    }
    out
}

/// An outline around the hovered parcel showing what a click would do.
pub fn hover_ribbons(
    w: &World,
    map: &ParcelMap,
    game: &GameState,
    selected: Option<RegionId>,
    p: ParcelId,
) -> Vec<Ribbon> {
    let i = intent(game, selected, p);
    let colour = if i.add.is_some() {
        [255, 255, 255, 240]
    } else if i.remove.is_some() {
        [255, 200, 120, 240]
    } else {
        [160, 160, 170, 150]
    };
    let mut out = Vec::new();
    ribbons_along(
        &outline(w, map, |q| q == p.0, &[p.0]),
        0.18,
        0.18,
        colour,
        &mut out,
    );
    out
}

/// Every parcel border, coloured by what lies along it. A diagnostic for worldgen's parcels.
pub fn parcel_ribbons(w: &World, map: &ParcelMap) -> Vec<Ribbon> {
    let t = &w.terrain;
    let mut out = Vec::new();
    for z in 0..t.height {
        for x in 0..t.width {
            let a = t.parcel_id[z * t.width + x];
            for (dx, dz) in [(1usize, 0usize), (0, 1)] {
                let (nx, nz) = (x + dx, z + dz);
                if nx >= t.width || nz >= t.height {
                    continue;
                }
                let b = t.parcel_id[nz * t.width + nx];
                if a == b {
                    continue;
                }
                let colour = match map.kinds.get(&(a.min(b), a.max(b))) {
                    Some(ParcelEdgeKind::River) => [70, 150, 255, 230],
                    Some(ParcelEdgeKind::Ridge) => [150, 90, 40, 230],
                    Some(ParcelEdgeKind::Coast) => [255, 255, 255, 200],
                    Some(ParcelEdgeKind::Sea) => [40, 70, 140, 150],
                    _ => [40, 40, 40, 170],
                };
                // A thin strip straddling the cell side between the two parcels.
                let (x1, z1) = ((x + 1) as f32, (z + 1) as f32);
                let (a, b, n) = if dx == 1 {
                    ([x1 - 0.06, z as f32], [x1 - 0.06, z1], [1.0, 0.0])
                } else {
                    ([x as f32, z1 - 0.06], [x1, z1 - 0.06], [0.0, 1.0])
                };
                out.push(Ribbon {
                    a,
                    b,
                    inward: [n, n],
                    solid: 0.12,
                    width: 0.12,
                    colour,
                });
            }
        }
    }
    out
}
