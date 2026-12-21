//! A hamlet grown on the detail field (ADR 0028): paths first, to water and to the
//! woods, then houses along the paths where the ground suits them, each with a yard and
//! a garden. Writes its marks (worn paths, yards, gardens, levelled plots, cleared
//! plants) into the chunk as edits.

use std::collections::BinaryHeap;

use crate::detail::{DetailChunk, hash01, mat};
use crate::fmath::DetMath;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Roof {
    Thatch,
    Turf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Walls {
    Daub,
    Stone,
    Logs,
}

/// A house: a rectangle `length` along its yaw and `width` across, door on the side
/// facing its path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct House {
    pub x: f32,
    pub z: f32,
    /// Direction of the long side, radians (0 = along +x).
    pub yaw: f32,
    pub length: f32,
    pub width: f32,
    pub wall_m: f32,
    /// Level of the floor, metres.
    pub floor_m: f32,
    pub roof: Roof,
    pub walls: Walls,
    /// The door is on the +across side (1) or the -across side (-1).
    pub door_side: f32,
    pub chimney: bool,
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Garden {
    pub x: f32,
    pub z: f32,
    pub yaw: f32,
    pub length: f32,
    pub width: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hamlet {
    pub fire: [f32; 2],
    pub houses: Vec<House>,
    pub paths: Vec<Vec<[f32; 2]>>,
    pub gardens: Vec<Garden>,
}

#[derive(PartialEq)]
struct Open(f32, usize);
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0)
    }
}

/// Least-cost walking route over the chunk on a coarse grid, avoiding water and steep
/// ground; ends at the first node `goal` accepts.
fn route(
    ch: &DetailChunk,
    from: [f32; 2],
    goal: &dyn Fn(f32, f32) -> bool,
    step: f32,
) -> Option<Vec<[f32; 2]>> {
    let n = (ch.size as f32 * ch.texel_m / step) as usize;
    let to_node = |p: [f32; 2]| {
        let i = ((p[0] - ch.origin_m[0]) / step).floor() as i64;
        let j = ((p[1] - ch.origin_m[1]) / step).floor() as i64;
        (i >= 0 && j >= 0 && (i as usize) < n && (j as usize) < n)
            .then(|| j as usize * n + i as usize)
    };
    let centre = |k: usize| {
        [
            ch.origin_m[0] + ((k % n) as f32 + 0.5) * step,
            ch.origin_m[1] + ((k / n) as f32 + 0.5) * step,
        ]
    };
    let start = to_node(from)?;
    let mut cost = vec![f32::INFINITY; n * n];
    let mut prev = vec![usize::MAX; n * n];
    let mut open = BinaryHeap::new();
    cost[start] = 0.0;
    open.push(Open(0.0, start));
    while let Some(Open(c, k)) = open.pop() {
        if c > cost[k] {
            continue;
        }
        let p = centre(k);
        if k != start && goal(p[0], p[1]) {
            let mut path = vec![p];
            let mut at = k;
            while prev[at] != usize::MAX {
                at = prev[at];
                path.push(centre(at));
            }
            path.reverse();
            path[0] = from;
            return Some(path);
        }
        let (i, j) = ((k % n) as i64, (k / n) as i64);
        for (di, dj) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ] {
            let (ni, nj) = (i + di, j + dj);
            if ni < 0 || nj < 0 || ni as usize >= n || nj as usize >= n {
                continue;
            }
            let nk = nj as usize * n + ni as usize;
            let q = centre(nk);
            if ch.is_water(q[0], q[1]) && !goal(q[0], q[1]) {
                continue;
            }
            let run = step
                * if di != 0 && dj != 0 {
                    std::f32::consts::SQRT_2
                } else {
                    1.0
                };
            let rise = (ch.ground_at(q[0], q[1]) - ch.ground_at(p[0], p[1])).abs() / run;
            let nc = c + run * (1.0 + rise * rise * 60.0 + rise * 4.0);
            if nc < cost[nk] {
                cost[nk] = nc;
                prev[nk] = k;
                open.push(Open(nc, nk));
            }
        }
    }
    None
}

/// Round a path's corners (Chaikin, twice).
fn smooth(path: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut p = path.to_vec();
    for _ in 0..2 {
        if p.len() < 3 {
            break;
        }
        let mut q = vec![p[0]];
        for w in p.windows(2) {
            let (a, b) = (w[0], w[1]);
            q.push([a[0] * 0.75 + b[0] * 0.25, a[1] * 0.75 + b[1] * 0.25]);
            q.push([a[0] * 0.25 + b[0] * 0.75, a[1] * 0.25 + b[1] * 0.75]);
        }
        q.push(*p.last().expect("non-empty"));
        p = q;
    }
    p
}

/// Points every `spacing` metres along a path, with the direction there.
fn along(path: &[[f32; 2]], spacing: f32) -> Vec<([f32; 2], [f32; 2])> {
    let mut out = Vec::new();
    let mut carry = 0.0;
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dz * dz).sqrt();
        if len < 1e-4 {
            continue;
        }
        let dir = [dx / len, dz / len];
        let mut t = carry;
        while t < len {
            out.push(([a[0] + dir[0] * t, a[1] + dir[1] * t], dir));
            t += spacing;
        }
        carry = t - len;
    }
    out
}

/// The chunk's texel layout, without borrowing its contents.
#[derive(Clone, Copy)]
struct Frame {
    origin_m: [f32; 2],
    size: usize,
    texel_m: f32,
}

impl Frame {
    fn of(ch: &DetailChunk) -> Self {
        Self {
            origin_m: ch.origin_m,
            size: ch.size,
            texel_m: ch.texel_m,
        }
    }
}

/// Every texel within `r` metres of `(x, z)`, with its distance.
fn texels_near(ch: Frame, x: f32, z: f32, r: f32, mut f: impl FnMut(usize, usize, f32)) {
    let i0 = ((x - r - ch.origin_m[0]) / ch.texel_m).floor().max(0.0) as usize;
    let j0 = ((z - r - ch.origin_m[1]) / ch.texel_m).floor().max(0.0) as usize;
    let i1 = (((x + r - ch.origin_m[0]) / ch.texel_m).ceil().max(0.0) as usize).min(ch.size);
    let j1 = (((z + r - ch.origin_m[1]) / ch.texel_m).ceil().max(0.0) as usize).min(ch.size);
    for j in j0..j1 {
        for i in i0..i1 {
            let px = ch.origin_m[0] + (i as f32 + 0.5) * ch.texel_m;
            let pz = ch.origin_m[1] + (j as f32 + 0.5) * ch.texel_m;
            let d = ((px - x).powi(2) + (pz - z).powi(2)).sqrt();
            if d < r {
                f(i, j, d);
            }
        }
    }
}

/// Texels inside a rotated rectangle grown by `pad`, with how far inside they are.
fn texels_in_rect(
    ch: Frame,
    c: [f32; 2],
    yaw: f32,
    len: f32,
    wid: f32,
    pad: f32,
    mut f: impl FnMut(usize, usize, f32),
) {
    let (s, co) = yaw.dsin_cos();
    let r = (len * len + wid * wid).sqrt() * 0.5 + pad;
    texels_near(ch, c[0], c[1], r, |i, j, _| {
        let px = ch.origin_m[0] + (i as f32 + 0.5) * ch.texel_m - c[0];
        let pz = ch.origin_m[1] + (j as f32 + 0.5) * ch.texel_m - c[1];
        let (u, v) = (px * co + pz * s, -px * s + pz * co);
        let out = (u.abs() - len * 0.5).max(v.abs() - wid * 0.5);
        if out < pad {
            f(i, j, out);
        }
    });
}

/// Grow a hamlet of up to `houses` houses around `centre` (world metres).
pub fn grow(
    ch: &mut DetailChunk,
    centre: [f32; 2],
    houses: usize,
    cold: bool,
    seed: u32,
) -> Hamlet {
    let mut paths = Vec::new();
    // To water: the nearest reachable shore.
    let to_water = route(ch, centre, &|x, z| ch.is_water(x, z), 4.0);
    if let Some(p) = to_water {
        let mut p = smooth(&p);
        p.pop();
        paths.push(p);
    }
    // To the woods (or just out to the fields): a point some way off in a seeded direction.
    let a = hash01(seed, 1, 11) * std::f32::consts::TAU;
    let far = [centre[0] + a.dcos() * 260.0, centre[1] + a.dsin() * 260.0];
    let to_woods = route(
        ch,
        centre,
        &|x, z| (x - far[0]).abs() < 6.0 && (z - far[1]).abs() < 6.0,
        4.0,
    );
    if let Some(p) = to_woods {
        paths.push(smooth(&p));
    }

    // Wear the paths into the ground: a worn core, with edges that mix into what was there.
    for path in &paths {
        for (p, _) in along(path, 0.7) {
            texels_near(Frame::of(ch), p[0], p[1], 2.4, |i, j, d| {
                let k = ch.index(i, j);
                if ch.water_m[k] > ch.ground_m[k] {
                    return;
                }
                if d < 1.1 {
                    ch.paint(i, j, mat::PATH, mat::SOIL, 200);
                } else if ch.mat_a[k] != mat::PATH {
                    let b = ((2.4 - d) / 1.3 * 140.0) as u8;
                    let a = ch.mat_a[k];
                    ch.paint(i, j, a, mat::PATH, 255 - b);
                }
            });
        }
    }

    // Houses: candidates along the paths and round the fire, on gentle dry ground.
    let mut cands: Vec<([f32; 2], f32, f32, f32)> = Vec::new(); // (pos, yaw, door side, preference)
    for path in &paths {
        for (n, (p, dir)) in along(path, 11.0).into_iter().enumerate().take(22) {
            for side in [-1.0_f32, 1.0] {
                let off = 9.0 + hash01(seed, n as u32 * 2 + (side > 0.0) as u32, 12) * 4.0;
                let q = [p[0] - dir[1] * side * off, p[1] + dir[0] * side * off];
                // Door towards the path: the path lies on -side across the house.
                cands.push((q, dir[1].datan2(dir[0]), -side, n as f32 * 8.0));
            }
        }
    }
    for k in 0..10 {
        let a = k as f32 / 10.0 * std::f32::consts::TAU + hash01(seed, k, 13) * 0.4;
        let q = [centre[0] + a.dcos() * 17.0, centre[1] + a.dsin() * 17.0];
        // Long side tangent to the ring, door facing the fire.
        cands.push((q, a + std::f32::consts::FRAC_PI_2, -1.0, 0.0));
    }
    let mut placed: Vec<House> = Vec::new();
    let mut scored: Vec<(f32, House)> = Vec::new();
    for (n, (q, yaw, side, pref)) in cands.into_iter().enumerate() {
        let hs = seed ^ (n as u32).wrapping_mul(0x9E37);
        let length = 7.0 + hash01(hs, 1, 14) * 4.5;
        let width = 4.5 + hash01(hs, 2, 14) * 1.5;
        let (mut lo, mut hi, mut wetness, mut stony, mut bad) = (f32::MAX, f32::MIN, 0.0, 0, false);
        texels_in_rect(Frame::of(ch), q, yaw, length, width, 1.0, |i, j, _| {
            let k = ch.index(i, j);
            if ch.water_m[k] > ch.ground_m[k] - 0.5 {
                bad = true;
            }
            lo = lo.min(ch.ground_m[k]);
            hi = hi.max(ch.ground_m[k]);
            wetness += f32::from(ch.wet[k]) / 255.0;
            if ch.mat_a[k] == mat::GRAVEL || ch.mat_a[k] == mat::ROCK {
                stony += 1;
            }
        });
        let rise = hi - lo;
        if bad || rise > 2.2 || lo == f32::MAX {
            continue;
        }
        let walls = if stony > 6 {
            Walls::Stone
        } else if hash01(hs, 3, 14) < 0.2 {
            Walls::Logs
        } else {
            Walls::Daub
        };
        let roof = if cold || hash01(hs, 4, 14) < 0.12 {
            Roof::Turf
        } else {
            Roof::Thatch
        };
        let house = House {
            x: q[0],
            z: q[1],
            yaw,
            length,
            width,
            wall_m: 2.0 + hash01(hs, 5, 14) * 0.6,
            floor_m: (lo + hi) * 0.5,
            roof,
            walls,
            door_side: side,
            chimney: hash01(hs, 6, 14) < 0.85,
            seed: hs,
        };
        scored.push((
            rise * 6.0 + wetness * 0.02 + pref + hash01(hs, 7, 14) * 6.0,
            house,
        ));
    }
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, h) in scored {
        if placed.len() >= houses {
            break;
        }
        let clear = placed.iter().all(|o| {
            let d = ((o.x - h.x).powi(2) + (o.z - h.z).powi(2)).sqrt();
            d > (o.length.max(o.width) + h.length.max(h.width)) * 0.5 + 4.0
        });
        let off_path = paths.iter().all(|p| {
            along(p, 2.0).iter().all(|(q, _)| {
                ((q[0] - h.x).powi(2) + (q[1] - h.z).powi(2)).sqrt() > h.width * 0.5 + 3.0
            })
        });
        if clear && off_path {
            placed.push(h);
        }
    }

    // Level each plot, wear a yard by the door, and dig a garden behind.
    let mut gardens = Vec::new();
    for h in &placed {
        texels_in_rect(
            Frame::of(ch),
            [h.x, h.z],
            h.yaw,
            h.length,
            h.width,
            3.5,
            |i, j, out| {
                let k = ch.index(i, j);
                let t = ((out - 0.5) / 3.0).clamp(0.0, 1.0);
                let t = t * t * (3.0 - 2.0 * t);
                ch.ground_m[k] = h.floor_m * (1.0 - t) + ch.ground_m[k] * t;
                if out < 1.2 {
                    ch.paint(i, j, mat::SOIL, mat::PATH, 200);
                }
            },
        );
        let (s, c) = h.yaw.dsin_cos();
        let across = [-s, c];
        let door = [
            h.x + across[0] * h.door_side * (h.width * 0.5 + 1.5),
            h.z + across[1] * h.door_side * (h.width * 0.5 + 1.5),
        ];
        texels_near(Frame::of(ch), door[0], door[1], 4.0, |i, j, d| {
            let k = ch.index(i, j);
            if ch.mat_a[k] != mat::PATH {
                let a = ch.mat_a[k];
                ch.paint(i, j, mat::SOIL, a, (255.0 - d / 4.0 * 170.0) as u8);
            }
        });
        let back = h.width * 0.5 + 6.0;
        let g = Garden {
            x: h.x - across[0] * h.door_side * back,
            z: h.z - across[1] * h.door_side * back,
            yaw: h.yaw,
            length: h.length * 0.9,
            width: 6.0,
        };
        let mut wet_garden = false;
        texels_in_rect(
            Frame::of(ch),
            [g.x, g.z],
            g.yaw,
            g.length,
            g.width,
            0.0,
            |i, j, _| {
                let k = ch.index(i, j);
                if ch.water_m[k] > ch.ground_m[k] - 0.3 {
                    wet_garden = true;
                }
            },
        );
        if !wet_garden {
            texels_in_rect(
                Frame::of(ch),
                [g.x, g.z],
                g.yaw,
                g.length,
                g.width,
                0.6,
                |i, j, out| {
                    if out < 0.0 {
                        ch.paint(i, j, mat::TILLED, mat::SOIL, 220);
                    } else {
                        let k = ch.index(i, j);
                        let a = ch.mat_a[k];
                        ch.paint(i, j, a, mat::SOIL, 150);
                    }
                },
            );
            gardens.push(g);
        }
    }

    // The fire: a trodden circle.
    texels_near(Frame::of(ch), centre[0], centre[1], 6.0, |i, j, d| {
        let a = if d < 3.5 { mat::PATH } else { mat::SOIL };
        let k = ch.index(i, j);
        let b = ch.mat_a[k];
        ch.paint(i, j, a, b, (255.0 - d / 6.0 * 120.0) as u8);
    });

    // Clear plants from plots, yards, gardens, paths and the fire.
    let near_path = |x: f32, z: f32, r: f32| {
        paths.iter().any(|p| {
            p.windows(2).any(|w| {
                let (a, b) = (w[0], w[1]);
                let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
                let l2 = (dx * dx + dz * dz).max(1e-6);
                let t = (((x - a[0]) * dx + (z - a[1]) * dz) / l2).clamp(0.0, 1.0);
                ((a[0] + dx * t - x).powi(2) + (a[1] + dz * t - z).powi(2)).sqrt() < r
            })
        })
    };
    ch.plants.retain(|p| {
        let r = match p.kind {
            crate::detail::PlantKind::Broadleaf | crate::detail::PlantKind::Conifer => 4.0,
            _ => 1.5,
        };
        let by_house = placed
            .iter()
            .any(|h| ((h.x - p.x).powi(2) + (h.z - p.z).powi(2)).sqrt() < h.length * 0.5 + r + 2.0);
        let by_garden = gardens
            .iter()
            .any(|g| ((g.x - p.x).powi(2) + (g.z - p.z).powi(2)).sqrt() < g.length * 0.5 + r);
        let by_fire = ((centre[0] - p.x).powi(2) + (centre[1] - p.z).powi(2)).sqrt() < 10.0 + r;
        !(by_house || by_garden || by_fire || near_path(p.x, p.z, r))
    });

    Hamlet {
        fire: centre,
        houses: placed,
        paths,
        gardens,
    }
}
