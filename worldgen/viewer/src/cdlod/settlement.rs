//! Procedural settlement layout for the CDLOD renderer (ADR 0028 §8, simplified).
//!
//! Decoration only (ADR 0023): the sim decides that a settlement exists and where its hearth
//! is; this module dresses it. The layout is deterministic from the hearth position and a
//! seed, grown in the order ADR 0028 describes: paths first (out from the hearth, wandering,
//! stopping at water), then plots along the paths, then a house on each plot, long side to the
//! path, with a worn yard and a garden behind.
//!
//! Scale note (ADR 0026 §7, amended 2026-12-20): houses and trees share one size
//! exaggeration that eases from true size close up to `HOUSE_SCALE` at village zoom
//! (`size_exaggeration` in mod.rs). The layout is made once at `HOUSE_SCALE` spacing, so
//! houses grow and shrink in place and never slide over the ground while zooming.

use glam::DVec2;

use crate::world::{World, flags};

/// Largest size exaggeration of houses and trees, and the spacing the layout is made at.
pub const HOUSE_SCALE: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct House {
    /// World position of the footprint centre (m).
    pub pos: DVec2,
    /// Direction of the long side, radians (0 = along +x).
    pub yaw: f32,
    pub length: f32,
    pub width: f32,
    pub wall_m: f32,
    pub roof_m: f32,
    /// +1 or −1: which long side faces the path (and has the door).
    pub door_side: f32,
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlotKind {
    Yard = 1,
    Garden = 2,
    Green = 3,
    /// A house's exact footprint, for contact shade on the ground around its walls.
    Footprint = 4,
    /// A field strip out along a path.
    Field = 5,
}

/// An oriented rectangle painted onto the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plot {
    pub pos: DVec2,
    pub yaw: f32,
    pub half: [f32; 2],
    pub kind: PlotKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settlement {
    pub hearth: DVec2,
    pub paths: Vec<Vec<DVec2>>,
    pub houses: Vec<House>,
    pub plots: Vec<Plot>,
    /// The big tree on the green.
    pub landmark_tree: Option<DVec2>,
}

impl Settlement {
    /// Radius around the hearth that holds everything in the layout.
    pub fn radius(&self) -> f64 {
        let mut r: f64 = 40.0;
        for p in self.paths.iter().flatten() {
            r = r.max(p.distance(self.hearth));
        }
        r + 30.0
    }
}

fn hash01(a: u32, b: u32, salt: u32) -> f32 {
    let mut h =
        a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h >> 8) as f32 / 16_777_216.0
}

fn cell(world: &World, cell_m: f64, p: DVec2) -> Option<usize> {
    world
        .terrain
        .index((p.x / cell_m).floor() as i64, (p.y / cell_m).floor() as i64)
}

/// Land a path can cross, judged from the 100 m sim grid: it stops at rivers (no fords yet).
fn walkable(world: &World, cell_m: f64, p: DVec2) -> bool {
    cell(world, cell_m, p).is_some_and(|i| {
        world.terrain.is_land(i) && (world.terrain.flags[i] & flags::IS_RIVER) == 0
    })
}

/// Dry land a house can stand on: away from river and coast cells.
fn buildable(world: &World, cell_m: f64, p: DVec2) -> bool {
    cell(world, cell_m, p).is_some_and(|i| {
        world.terrain.is_land(i)
            && (world.terrain.flags[i] & (flags::IS_RIVER | flags::IS_COAST)) == 0
    })
}

/// Grows a settlement of up to `max_houses` houses around `hearth`.
pub fn layout(
    world: &World,
    cell_m: f64,
    hearth: DVec2,
    seed: u32,
    max_houses: usize,
) -> Settlement {
    let s = HOUSE_SCALE;
    let tau = std::f64::consts::TAU;
    let mut paths: Vec<Vec<DVec2>> = Vec::new();
    let n_paths = 3 + (seed % 2) as usize;
    // The first path goes to water: the nearest river or shore within ~800 m.
    let water = nearest_water(world, cell_m, hearth, 8);
    let base = match water {
        Some(w) => (w - hearth).y.atan2((w - hearth).x),
        None => hash01(seed, 0, 1) as f64 * tau,
    };
    for k in 0..n_paths {
        let to_water = if k == 0 { water } else { None };
        let mut heading = if to_water.is_some() {
            base
        } else {
            base + k as f64 / n_paths as f64 * tau + (hash01(seed, k as u32, 2) as f64 - 0.5) * 0.7
        };
        let step = 6.0 * s;
        let mut len = (90.0 + hash01(seed, k as u32, 3) as f64 * 70.0) * s;
        if let Some(w) = to_water {
            len = len.max(w.distance(hearth) + step);
        }
        let mut p = hearth + DVec2::new(heading.cos(), heading.sin()) * 8.0 * s;
        let mut path = vec![p];
        let mut walked = 0.0;
        let mut j = 0u32;
        while walked < len {
            heading += (hash01(seed ^ 0xa5a5, k as u32 * 97 + j, 4) as f64 - 0.5) * 0.45;
            if let Some(w) = to_water {
                // Steer back toward the water so the path arrives somewhere.
                let want = (w - p).y.atan2((w - p).x);
                let d =
                    (want - heading + std::f64::consts::PI).rem_euclid(tau) - std::f64::consts::PI;
                heading += d * 0.35;
            }
            let next = p + DVec2::new(heading.cos(), heading.sin()) * step;
            if !walkable(world, cell_m, next) {
                break;
            }
            p = next;
            path.push(p);
            walked += step;
            j += 1;
        }
        if path.len() >= 3 {
            paths.push(path);
        }
    }

    let mut houses: Vec<House> = Vec::new();
    let mut plots: Vec<Plot> = vec![Plot {
        pos: hearth,
        yaw: 0.0,
        half: [(9.0 * s) as f32, (9.0 * s) as f32],
        kind: PlotKind::Green,
    }];
    let clear = |houses: &[House], p: DVec2, r: f64| houses.iter().all(|h| h.pos.distance(p) > r);

    // Plots along the paths, alternating sides, nearest the hearth first.
    let mut candidates: Vec<(f64, DVec2, f64, f64)> = Vec::new(); // (dist, pos on path, heading, side)
    for (k, path) in paths.iter().enumerate() {
        for (i, w) in path.windows(2).enumerate() {
            if i % 2 == 1 {
                continue;
            }
            let dir = (w[1] - w[0]).normalize();
            let side = if (i / 2 + k) % 2 == 0 { 1.0 } else { -1.0 };
            candidates.push((w[0].distance(hearth), w[0], dir.y.atan2(dir.x), side));
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (n, &(_, on_path, heading, side)) in candidates.iter().enumerate() {
        if houses.len() >= max_houses {
            break;
        }
        let h = n as u32;
        let length = ((6.5 + hash01(seed, h, 5) * 2.5) as f64 * s) as f32;
        let width = ((4.2 + hash01(seed, h, 6) * 0.8) as f64 * s) as f32;
        let normal = DVec2::new(-heading.sin(), heading.cos()) * side;
        let off = 3.5 * s + width as f64 * 0.5;
        let pos = on_path + normal * off;
        if !buildable(world, cell_m, pos)
            || !clear(&houses, pos, 9.0 * s)
            || pos.distance(hearth) < 10.0 * s
        {
            continue;
        }
        // The house's local +z axis is `(-sin yaw, cos yaw)`; the door faces the path.
        let yaw = heading as f32;
        let door_side = -side as f32;
        houses.push(House {
            pos,
            yaw,
            length,
            width,
            wall_m: ((2.3 + hash01(seed, h, 7) * 0.4) as f64 * s) as f32,
            roof_m: ((2.6 + hash01(seed, h, 8) * 0.8) as f64 * s) as f32,
            door_side,
            seed: seed ^ h.wrapping_mul(0x9E37_79B9),
        });
        plots.push(Plot {
            pos,
            yaw,
            half: [length * 0.5, width * 0.5],
            kind: PlotKind::Footprint,
        });
        plots.push(Plot {
            pos: pos - normal * 0.6 * s,
            yaw,
            half: [
                length * 0.5 + (2.5 * s) as f32,
                width * 0.5 + (2.8 * s) as f32,
            ],
            kind: PlotKind::Yard,
        });
        // Garden behind the house, away from the path.
        let gpos = pos + normal * (width as f64 * 0.5 + 5.5 * s);
        if buildable(world, cell_m, gpos) && hash01(seed, h, 9) > 0.2 {
            plots.push(Plot {
                pos: gpos,
                yaw,
                half: [length * 0.45, (3.6 * s) as f32],
                kind: PlotKind::Garden,
            });
        }
    }

    // Fields: strips along the outer half of the paths that don't lead to water.
    for (k, path) in paths.iter().enumerate() {
        if k == 0 && water.is_some() {
            continue;
        }
        for (i, w) in path.windows(2).enumerate().skip(path.len() / 2) {
            if i % 3 != 0 {
                continue;
            }
            let dir = (w[1] - w[0]).normalize();
            let heading = dir.y.atan2(dir.x);
            for (n, side) in [-1.0, 1.0].into_iter().enumerate() {
                let normal = DVec2::new(-dir.y, dir.x) * side;
                let pos = w[0] + normal * 9.0 * s;
                let roll = hash01(seed, (k * 64 + i) as u32, 10 + n as u32);
                if roll > 0.3 && buildable(world, cell_m, pos) && clear(&houses, pos, 10.0 * s) {
                    plots.push(Plot {
                        pos,
                        yaw: heading as f32,
                        half: [(8.0 * s) as f32, (5.0 * s) as f32],
                        kind: PlotKind::Field,
                    });
                }
            }
        }
    }

    // The big tree: on the edge of the green, away from the path to water.
    let a = base + std::f64::consts::PI + (hash01(seed, 3, 12) as f64 - 0.5) * 1.2;
    let tree = hearth + DVec2::new(a.cos(), a.sin()) * 12.0 * s;
    let landmark_tree =
        (buildable(world, cell_m, tree) && clear(&houses, tree, 8.0 * s)).then_some(tree);

    Settlement {
        hearth,
        paths,
        houses,
        plots,
        landmark_tree,
    }
}

/// The nearest river or shore cell centre within `max_cells` of `p`.
fn nearest_water(world: &World, cell_m: f64, p: DVec2, max_cells: i64) -> Option<DVec2> {
    let t = &world.terrain;
    let (cx, cy) = ((p.x / cell_m).floor() as i64, (p.y / cell_m).floor() as i64);
    let mut best: Option<(f64, DVec2)> = None;
    for dy in -max_cells..=max_cells {
        for dx in -max_cells..=max_cells {
            let Some(i) = t.index(cx + dx, cy + dy) else {
                continue;
            };
            if t.is_land(i) && (t.flags[i] & flags::IS_RIVER) == 0 {
                continue;
            }
            let c = DVec2::new((cx + dx) as f64 + 0.5, (cy + dy) as f64 + 0.5) * cell_m;
            let d = c.distance(p);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, c));
            }
        }
    }
    best.map(|b| b.1)
}

/// One vertex of the unit house mesh (see `houses.wgsl`).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct HouseVertex {
    /// x along the length, z across, and height as `yw * wall + yr * roof`.
    pub unit: [f32; 4],
    /// 0 wall, 1 roof, 2 chimney.
    pub part: u32,
}

/// The unit house: walls (with a foundation below the floor), gable ends, a two-slope roof
/// with eaves, and a chimney. Triangle list.
pub fn house_mesh() -> Vec<HouseVertex> {
    let mut v = Vec::new();
    let mut quad = |a: [f32; 4], b: [f32; 4], c: [f32; 4], d: [f32; 4], part: u32| {
        for p in [a, b, c, a, c, d] {
            v.push(HouseVertex { unit: p, part });
        }
    };
    let (lo, hi) = (-0.5_f32, 1.0_f32); // wall height range in wall units (below floor = footing)
    // Four walls.
    for (x0, z0, x1, z1) in [
        (-0.5, -0.5, 0.5, -0.5),
        (0.5, -0.5, 0.5, 0.5),
        (0.5, 0.5, -0.5, 0.5),
        (-0.5, 0.5, -0.5, -0.5),
    ] {
        quad(
            [x0, z0, lo, 0.0],
            [x1, z1, lo, 0.0],
            [x1, z1, hi, 0.0],
            [x0, z0, hi, 0.0],
            0,
        );
    }
    // Gable triangles (as degenerate quads) on both ends.
    for x in [-0.5_f32, 0.5] {
        quad(
            [x, -0.5, 1.0, 0.0],
            [x, 0.5, 1.0, 0.0],
            [x, 0.0, 1.0, 1.0],
            [x, 0.0, 1.0, 1.0],
            0,
        );
    }
    // Roof slopes with eaves: past the wall line the slope carries on down.
    let (ex, ez, drop) = (0.56_f32, 0.62_f32, -0.24_f32);
    for z in [-ez, ez] {
        quad(
            [-ex, z, 1.0, drop],
            [ex, z, 1.0, drop],
            [ex, 0.0, 1.0, 1.0],
            [-ex, 0.0, 1.0, 1.0],
            1,
        );
    }
    // Chimney: a small box near one gable, rising through the roof.
    let (cx0, cx1, cz0, cz1) = (0.30_f32, 0.38_f32, 0.06_f32, 0.18_f32);
    let (b, t) = (0.45_f32, 1.30_f32);
    for (x0, z0, x1, z1) in [
        (cx0, cz0, cx1, cz0),
        (cx1, cz0, cx1, cz1),
        (cx1, cz1, cx0, cz1),
        (cx0, cz1, cx0, cz0),
    ] {
        quad(
            [x0, z0, 1.0, b],
            [x1, z1, 1.0, b],
            [x1, z1, 1.0, t],
            [x0, z0, 1.0, t],
            2,
        );
    }
    quad(
        [cx0, cz0, 1.0, t],
        [cx1, cz0, 1.0, t],
        [cx1, cz1, 1.0, t],
        [cx0, cz1, 1.0, t],
        2,
    );
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_deterministic_and_grows_houses() {
        let w = crate::world::generate("continents", 42, 6, 1, &crate::world::Shape::default())
            .unwrap();
        let cell_m = 100.0;
        let s = &w.manifest.starts[0];
        let snapped = super::super::snap_dry_hearth_site(
            &w,
            &super::super::ScaleConfig::default(),
            s.x as i64,
            s.y as i64,
        );
        let hearth = DVec2::new(snapped.x, snapped.z);
        let a = layout(&w, cell_m, hearth, 7, 12);
        let b = layout(&w, cell_m, hearth, 7, 12);
        assert_eq!(a, b);
        assert!(!a.paths.is_empty(), "no paths grew");
        assert!(a.houses.len() >= 3, "only {} houses", a.houses.len());
        for (i, h) in a.houses.iter().enumerate() {
            for g in &a.houses[i + 1..] {
                assert!(h.pos.distance(g.pos) > 8.0 * HOUSE_SCALE, "houses overlap");
            }
        }
    }
}
