//! Landmarks: the few local features that make one place unlike the next.
//!
//! Each kind has a *site rule* (where the land would plausibly offer it) and a *shape*
//! (a smooth, deliberate form, not noise). Shaped landmarks are cut into the height field
//! before hydrology, so rivers, lakes, soils and habitats respond to them. Found landmarks
//! (waterfalls, gorges) are read off the finished land afterwards. Every landmark is
//! recorded as a place, so the game can name it.
//!
//! Counts are small on purpose: a landmark that appears everywhere is texture, not a place.

use crate::coast::{Place, PlaceKind};
use crate::geology::Rock;
use crate::grid::{D8_DX, D8_DY, WorldGrid};
use crate::noise::Rng;
use crate::types::{WorldParams, cell_flags};

/// A rock form smaller than a cell, stored as a point and drawn as a solid: a sea stack
/// standing from the sea floor, or a granite tor on a hilltop.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RockForm {
    pub kind: RockKind,
    /// Position in cells (fractional; cell centres at +0.5).
    pub x: f32,
    pub y: f32,
    /// Radius at the base (m).
    pub radius_m: f32,
    /// Height of its top (m): above sea level for a stack (it stands from the sea floor),
    /// above the ground beneath it for a tor.
    pub height_m: f32,
    /// Seed for its shape.
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RockKind {
    Stack,
    Tor,
}

/// Shape landmarks into the terrain (call after coasts, before hydrology).
pub fn shape_landmarks(grid: &mut WorldGrid, params: &WorldParams, seed: u64) {
    let mut rng = Rng::from_seed(seed ^ 0x1A4D_4A12);
    let cell_m = params.metres_per_cell.max(1.0);
    let land_km2 = (0..grid.len()).filter(|&i| grid.is_land(i)).count() as f32 * cell_m * cell_m / 1e6;
    let coast_km = coast_distance_km(grid, cell_m);
    let relief = local_relief(grid, (2000.0 / cell_m).round().max(1.0) as i32);
    let mut taken: Vec<(usize, usize)> = grid.places.iter().map(|p| (p.x, p.y)).collect();
    let want = |per_km2: f32, max: usize| ((land_km2 / per_km2).round() as usize).clamp(1, max);

    // Lone hills (inselbergs): a granite dome standing out of a plain.
    let r_m = 700.0;
    if cell_m * 2.0 <= r_m {
        let sites = pick_sites(grid, &mut taken, &mut rng, want(900.0, 3), 4000.0 / cell_m, |i| {
            let flat = relief[i] < 70.0 && grid.elevation_m[i] - grid.sea_level_m < 500.0;
            (grid.is_land(i) && coast_km[i] > 2.5 && flat).then(|| 1.0 - relief[i] / 70.0)
        });
        for (x, y) in sites {
            let r = rng.range_f32(0.6, 1.3) * r_m / cell_m;
            let h = rng.range_f32(120.0, 260.0);
            // A bornhardt: two or three granite domes in a row, the tallest in the middle.
            let dir = rng.range_f32(0.0, 6.283);
            let domes: Vec<(f32, f32, f32, f32, Outline)> = (0..rng.range_usize(1, 4))
                .map(|k| {
                    let off = if k == 0 { 0.0 } else { (k as f32 * 2.0 - 3.0) * r * rng.range_f32(0.45, 0.7) };
                    let size = if k == 0 { 1.0 } else { rng.range_f32(0.5, 0.8) };
                    (off * dir.cos(), off * dir.sin(), size, size.powf(1.5), Outline::new(&mut rng, 1.5, 1.4, (0, 2)))
                })
                .collect();
            stamp(grid, x, y, r * 2.4, |d, a| {
                let (px, py) = (d * a.cos(), d * a.sin());
                let mut best = (0.0f32, false);
                for (ox, oy, size, tall, outline) in &domes {
                    let (qx, qy) = (px - ox, py - oy);
                    let dq = (qx * qx + qy * qy).sqrt();
                    let q = dq / (r * size * outline.at(qy.atan2(qx)));
                    // Steep flanks, rounded crown, short apron.
                    let crown = (1.0 - q * q).max(0.0).sqrt();
                    let apron = 0.12 * (1.0 - smoothstep(1.0, 1.3, q));
                    let v = h * tall * (crown * 0.88 + apron);
                    if v > best.0 {
                        best = (v, q < 1.05);
                    }
                }
                best
            }, Some(Rock::Granite))
            .raise(grid);
            // Tors: blocks of jointed granite left standing on the crown.
            for _ in 0..rng.range_usize(3, 7) {
                let (ox, oy, ..) = &domes[rng.range_usize(0, domes.len())];
                let (ox, oy) = (*ox, *oy);
                let (a, d) = (rng.range_f32(0.0, 6.283), rng.range_f32(0.0, 0.45) * r);
                grid.rock_forms.push(RockForm {
                    kind: RockKind::Tor,
                    x: x as f32 + 0.5 + ox + d * a.cos(),
                    y: y as f32 + 0.5 + oy + d * a.sin(),
                    radius_m: rng.range_f32(5.0, 12.0),
                    height_m: rng.range_f32(5.0, 14.0),
                    seed: rng.next_u64() as u32,
                });
            }
            grid.places.push(Place { kind: PlaceKind::LoneHill, x, y });
        }
    }

    // Mesas and buttes: a hard caprock table with a cliff edge and a scree apron.
    let r_m = 900.0;
    if cell_m * 2.0 <= r_m {
        let sites = pick_sites(grid, &mut taken, &mut rng, want(1200.0, 2), 5000.0 / cell_m, |i| {
            let rock = Rock::from_u8(grid.rock[i]);
            let caprock = matches!(rock, Rock::Sandstone | Rock::Basalt | Rock::Limestone);
            let rolling = relief[i] > 40.0 && relief[i] < 220.0;
            (grid.is_land(i) && coast_km[i] > 2.0 && caprock && rolling).then(|| 1.0 - (relief[i] - 120.0).abs() / 120.0)
        });
        for (x, y) in sites {
            let r = rng.range_f32(0.35, 0.8) * r_m / cell_m;
            let h = rng.range_f32(90.0, 180.0);
            let (dip, dip_dir) = (rng.range_f32(4.0, 12.0) * cell_m / 100.0, rng.range_f32(0.0, 6.283));
            let i = grid.idx(x, y);
            let top = grid.elevation_m[i] + h;
            let rock = Rock::from_u8(grid.rock[i]);
            let outline = Outline::new(&mut rng, 2.0, 2.0, (2, 5));
            let edge = (60.0 / cell_m).max(0.35);
            stamp(grid, x, y, r * 1.8, |d, a| {
                let rr = r * outline.at(a);
                let table = 1.0 - smoothstep(rr - edge, rr + edge, d);
                let scree = 0.35 * (1.0 - smoothstep(rr, rr * 1.7, d));
                (table.max(scree), d < rr + edge)
            }, Some(rock))
            .flat_to(grid, |dx, dy| top + dip * (dx * dip_dir.cos() + dy * dip_dir.sin()));
            grid.places.push(Place { kind: PlaceKind::Mesa, x, y });
        }
    }

    // Crater lakes: a rimmed bowl in volcanic upland; hydrology fills it.
    let r_m = 600.0;
    if cell_m * 2.5 <= r_m {
        let sites = pick_sites(grid, &mut taken, &mut rng, want(2500.0, 1), 6000.0 / cell_m, |i| {
            let basalt = Rock::from_u8(grid.rock[i]) == Rock::Basalt;
            let up = grid.elevation_m[i] - grid.sea_level_m > 150.0;
            (grid.is_land(i) && basalt && up && relief[i] < 250.0).then(|| 1.0)
        });
        for (x, y) in sites {
            let r = rng.range_f32(0.7, 1.3) * r_m / cell_m;
            let floor = grid.elevation_m[grid.idx(x, y)] - 40.0;
            let rim_h = rng.range_f32(60.0, 110.0);
            let outline = Outline::new(&mut rng, 1.0, 1.25, (1, 1));
            let wall = (r * 0.25).max(1.0);
            stamp(grid, x, y, r * 2.2, |d, a| {
                let rr = r * outline.at(a);
                let ring = (-((d - rr) / wall).powi(2)).exp();
                let outer = (-((d - rr).max(0.0) / (r * 0.6)).powi(2)).exp();
                (rim_h * ring.max(outer * 0.6), false)
            }, Some(Rock::Basalt))
            .raise(grid);
            // Bowl below the original ground, so the rim holds water all round.
            let rr = r * 0.85;
            for (j, d) in disc(grid, x, y, rr) {
                let t = smoothstep(rr * 0.5, rr, d);
                grid.elevation_m[j] = grid.elevation_m[j].min(floor + t * (rim_h * 0.5));
            }
            grid.places.push(Place { kind: PlaceKind::CraterLake, x, y });
        }
    }

    // Sea stacks: a hard-rock headland with a few pillars left standing offshore.
    let stacks = pick_sites(grid, &mut taken, &mut rng, want(1500.0, 2), 4000.0 / cell_m, |i| {
        if !grid.is_land(i) || coast_km[i] > cell_m / 1000.0 + 0.01 {
            return None;
        }
        let hard = Rock::from_u8(grid.rock[i]).erodibility() < 0.6;
        let high = grid.elevation_m[i] - grid.sea_level_m > 25.0;
        // A headland with body (not a spit): sea all round at a distance, land close by.
        let sea = water_fraction(grid, i, 5);
        let body = water_fraction(grid, i, 2) < 0.45;
        (hard && high && body && sea > 0.5).then_some(sea)
    });
    for (x, y) in stacks {
        let (nx, ny) = seaward(grid, x, y, 5);
        let top = grid.elevation_m[grid.idx(x, y)] - grid.sea_level_m;
        let gap = 80.0 / cell_m;
        let mut placed = 0;
        for k in 0..rng.range_usize(2, 6) {
            let off = 0.9 + gap * (1.0 + k as f32 * rng.range_f32(0.6, 1.4));
            let side = rng.range_f32(-1.5, 1.5) * gap;
            let (sx, sy) = (x as f32 + 0.5 + nx * off - ny * side, y as f32 + 0.5 + ny * off + nx * side);
            let Some((cx, cy)) = grid.step(x, y, (sx.floor() as i32) - x as i32, (sy.floor() as i32) - y as i32) else {
                continue;
            };
            let j = grid.idx(cx, cy);
            if grid.is_land(j) {
                continue;
            }
            // The further out, the lower: the sea has had longer at it.
            let height = (top.clamp(30.0, 80.0) * rng.range_f32(0.7, 1.15) / (1.0 + 0.2 * k as f32)).max(18.0);
            grid.rock_forms.push(RockForm {
                kind: RockKind::Stack,
                x: sx,
                y: sy,
                radius_m: rng.range_f32(5.0, 11.0),
                height_m: height,
                seed: rng.next_u64() as u32,
            });
            placed += 1;
        }
        if placed == 0 {
            continue;
        }
        grid.places.push(Place { kind: PlaceKind::SeaStacks, x, y });
    }
}

/// Find landmarks the finished land already holds (call after hydrology and landscape).
pub fn find_landmarks(grid: &mut WorldGrid, params: &WorldParams) {
    let cell_m = params.metres_per_cell.max(1.0);
    let n = grid.len();
    let mut falls: Vec<(f32, usize)> = Vec::new();
    let mut gorges: Vec<(f32, usize)> = Vec::new();
    for i in 0..n {
        if grid.flags[i] & cell_flags::IS_RIVER == 0 || !grid.is_land(i) {
            continue;
        }
        let d = grid.flow_dir[i];
        if d >= 8 {
            continue;
        }
        let (x, y) = grid.coords(i);
        let Some((x1, y1)) = grid.step(x, y, D8_DX[d as usize], D8_DY[d as usize]) else { continue };
        let j = grid.idx(x1, y1);
        // Waterfall: a sudden step in the bed, on hard rock (a knickpoint).
        let drop = grid.elevation_m[i] - grid.elevation_m[j].max(grid.water_level_m[j]);
        let hard = Rock::from_u8(grid.rock[i]).erodibility() < 0.8;
        let flow = (grid.flow_accum[i] as f32).sqrt();
        if hard && drop > 12.0 * (cell_m / 100.0).sqrt() {
            falls.push((drop * flow, i));
        }
        // Gorge: both sides rise steeply within a few hundred metres of the channel.
        let reach = (300.0 / cell_m).round().max(1.0) as i32;
        let (px, py) = (-D8_DY[d as usize], D8_DX[d as usize]);
        let side = |s: i32| {
            grid.step(x, y, px * s * reach, py * s * reach)
                .map(|(a, b)| grid.elevation_m[grid.idx(a, b)] - grid.elevation_m[i])
                .unwrap_or(0.0)
        };
        let walls = side(1).min(side(-1));
        if hard && walls > 80.0 {
            gorges.push((walls * flow, i));
        }
    }
    let mut taken: Vec<(usize, usize)> = grid.places.iter().map(|p| (p.x, p.y)).collect();
    for (list, kind, max) in [(falls, PlaceKind::Waterfall, 3), (gorges, PlaceKind::Gorge, 2)] {
        let mut list = list;
        list.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut got = 0;
        for (_, i) in list {
            if got >= max {
                break;
            }
            let (x, y) = grid.coords(i);
            if far_from(grid, &taken, x, y, 3000.0 / cell_m) {
                taken.push((x, y));
                grid.places.push(Place { kind, x, y });
                got += 1;
            }
        }
    }
}

/// A deliberate outline: an ellipse, a few low harmonics, and some deep notches where
/// gullies bite back into the form. Never a squiggle.
struct Outline {
    terms: [(f32, f32); 3],
    stretch: f32,
    turn: f32,
    notches: Vec<(f32, f32, f32)>,
}

impl Outline {
    fn new(rng: &mut Rng, amount: f32, stretch: f32, notches: (usize, usize)) -> Self {
        let notches = rng.range_usize(notches.0, notches.1 + 1);
        let mut t = |k: f32| (rng.range_f32(0.03, 0.09) * amount / k, rng.range_f32(0.0, 6.283));
        let terms = [t(1.0), t(1.5), t(2.5)];
        let notches = (0..notches)
            .map(|_| (rng.range_f32(0.0, 6.283), rng.range_f32(0.08, 0.2), rng.range_f32(0.2, 0.45)))
            .collect();
        Self { terms, stretch: rng.range_f32(1.0, stretch), turn: rng.range_f32(0.0, 3.1416), notches }
    }

    fn at(&self, angle: f32) -> f32 {
        let mut r = 1.0;
        for (k, (a, p)) in self.terms.iter().enumerate() {
            r += a * ((k as f32 + 1.0) * angle + p).cos();
        }
        for &(a0, w, depth) in &self.notches {
            let da = (angle - a0 + 3.1416).rem_euclid(6.2832) - 3.1416;
            r *= 1.0 - depth * (-(da / w).powi(2)).exp();
        }
        // Ellipse of equal area: semi-axes sqrt(s) and 1/sqrt(s).
        let (c, s) = ((angle - self.turn).cos(), (angle - self.turn).sin());
        let s2 = self.stretch;
        r / ((c * c / s2) + (s * s * s2)).sqrt()
    }
}

/// Stamped cells: index, value, offset from the centre in cells.
struct Stamped(Vec<(usize, f32, f32, f32)>);

impl Stamped {
    /// Add the stamped values as metres.
    fn raise(self, grid: &mut WorldGrid) {
        for (j, v, _, _) in self.0 {
            grid.elevation_m[j] += v;
        }
    }

    /// Pull stamped cells toward a flat level by their weight (for tables).
    fn flat_to(self, grid: &mut WorldGrid, top: impl Fn(f32, f32) -> f32) {
        for (j, w, dx, dy) in self.0 {
            let (e, top) = (grid.elevation_m[j], top(dx, dy));
            grid.elevation_m[j] = e + (top - e).max(0.0) * w;
        }
    }
}

/// Evaluate `f(distance, angle) -> (value, core)` around (x, y) and set `rock` on core
/// cells; the values are then applied as metres (`raise`) or flattening weights (`flat_to`).
fn stamp(
    grid: &mut WorldGrid,
    x: usize,
    y: usize,
    radius: f32,
    f: impl Fn(f32, f32) -> (f32, bool),
    rock: Option<Rock>,
) -> Stamped {
    let mut out = Vec::new();
    for (j, d) in disc(grid, x, y, radius) {
        let (cx, cy) = grid.coords(j);
        let (dx, dy) = (grid.delta_x(x as f32, cx as f32), grid.delta_y(y as f32, cy as f32));
        let (v, core) = f(d, dy.atan2(dx));
        out.push((j, v, dx, dy));
        if core {
            if let Some(r) = rock {
                grid.rock[j] = r as u8;
            }
        }
    }
    Stamped(out)
}

fn disc(grid: &WorldGrid, x: usize, y: usize, radius: f32) -> Vec<(usize, f32)> {
    let r = radius.ceil() as i32;
    let mut out = Vec::new();
    for dy in -r..=r {
        for dx in -r..=r {
            let d = ((dx * dx + dy * dy) as f32).sqrt();
            if d > radius {
                continue;
            }
            if let Some((a, b)) = grid.step(x, y, dx, dy) {
                out.push((grid.idx(a, b), d));
            }
        }
    }
    out
}

/// Best-scoring cells, spaced apart from each other and from earlier places.
/// Ties are broken by a random jitter so the same land doesn't always pick the same spot.
fn pick_sites(
    grid: &WorldGrid,
    taken: &mut Vec<(usize, usize)>,
    rng: &mut Rng,
    count: usize,
    spacing: f32,
    score: impl Fn(usize) -> Option<f32>,
) -> Vec<(usize, usize)> {
    let mut cands: Vec<(f32, usize)> = (0..grid.len())
        .filter_map(|i| {
            let (x, y) = grid.coords(i);
            if grid.on_open_edge(x, y) || near_frame(grid, x, y) {
                return None;
            }
            score(i).map(|s| (s + rng.range_f32(0.0, 0.5), i))
        })
        .collect();
    cands.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = Vec::new();
    for (_, i) in cands {
        if out.len() >= count {
            break;
        }
        let (x, y) = grid.coords(i);
        if far_from(grid, taken, x, y, spacing) {
            taken.push((x, y));
            out.push((x, y));
        }
    }
    out
}

fn near_frame(grid: &WorldGrid, x: usize, y: usize) -> bool {
    let m = grid.width.min(grid.height) / 12;
    (!grid.wrap_x && (x < m || x + m >= grid.width)) || (!grid.wrap_y && (y < m || y + m >= grid.height))
}

fn far_from(grid: &WorldGrid, taken: &[(usize, usize)], x: usize, y: usize, cells: f32) -> bool {
    taken
        .iter()
        .all(|&(a, b)| grid.dist_sq(a as f32, b as f32, x as f32, y as f32) > cells * cells)
}

fn water_fraction(grid: &WorldGrid, i: usize, r: i32) -> f32 {
    let (x, y) = grid.coords(i);
    let (mut w, mut n) = (0, 0);
    for dy in -r..=r {
        for dx in -r..=r {
            if let Some((a, b)) = grid.step(x, y, dx, dy) {
                n += 1;
                w += usize::from(!grid.is_land(grid.idx(a, b)));
            }
        }
    }
    w as f32 / n.max(1) as f32
}

/// Unit vector from (x, y) toward the open sea, from the mean of water cells nearby.
fn seaward(grid: &WorldGrid, x: usize, y: usize, r: i32) -> (f32, f32) {
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    for dy in -r..=r {
        for dx in -r..=r {
            if let Some((a, b)) = grid.step(x, y, dx, dy) {
                if !grid.is_land(grid.idx(a, b)) {
                    sx += dx as f32;
                    sy += dy as f32;
                }
            }
        }
    }
    let l = (sx * sx + sy * sy).sqrt().max(1e-3);
    (sx / l, sy / l)
}

/// Distance to the nearest sea cell, in km (multi-source breadth-first, 8-connected).
fn coast_distance_km(grid: &WorldGrid, cell_m: f32) -> Vec<f32> {
    let n = grid.len();
    let mut dist = vec![u32::MAX; n];
    let mut queue = std::collections::VecDeque::new();
    for i in 0..n {
        if !grid.is_land(i) {
            dist[i] = 0;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        let (x, y) = grid.coords(i);
        for k in 0..8 {
            if let Some((a, b)) = grid.step(x, y, D8_DX[k], D8_DY[k]) {
                let j = grid.idx(a, b);
                if dist[j] == u32::MAX {
                    dist[j] = dist[i] + 1;
                    queue.push_back(j);
                }
            }
        }
    }
    dist.iter().map(|&d| d.min(100_000) as f32 * cell_m / 1000.0).collect()
}

/// Max minus min height in a square window (sampled sparsely for speed).
fn local_relief(grid: &WorldGrid, r: i32) -> Vec<f32> {
    let s = (r / 4).max(1);
    (0..grid.len())
        .map(|i| {
            let (x, y) = grid.coords(i);
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            let mut dy = -r;
            while dy <= r {
                let mut dx = -r;
                while dx <= r {
                    if let Some((a, b)) = grid.step(x, y, dx, dy) {
                        let e = grid.elevation_m[grid.idx(a, b)];
                        lo = lo.min(e);
                        hi = hi.max(e);
                    }
                    dx += s;
                }
                dy += s;
            }
            hi - lo
        })
        .collect()
}

fn smoothstep(e0: f32, e1: f32, v: f32) -> f32 {
    let t = ((v - e0) / (e1 - e0).max(1e-4)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
