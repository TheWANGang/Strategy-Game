//! Meshes for the close view: the ground, buildings, plants, people and water. Simple
//! shapes: the shader turns them into art pixels.

use glam::{Mat3, Vec3};
use worldgen::detail::{DetailChunk, Plant, PlantKind, hash01};
use worldgen::hamlet::{House, Roof, Walls};

use super::{CloseScene, Doing, FLOOD_CELL, Flood, Person};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TerrainVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ObjectVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    /// rgb, and the surface kind / 255 in alpha.
    pub colour: [f32; 4],
    /// How much it sways in the wind, and its phase.
    pub sway: [f32; 2],
}

/// One tree of the world's single population of trees, drawn as a cloud of leaf cards.
/// Its level says which lattice it came from: finer levels give way as the view widens
/// (render.rs, `forest`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TreeInstance {
    /// Base (view metres) and natural height (m).
    pub pos_size: [f32; 4],
    /// x: kind | level << 8 | snowy << 16; y: seed; z: colour (sRGB, packed RGBA); w: unused.
    pub info: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WaterVertex {
    pub pos: [f32; 3],
    /// Depth, and how much of it is flood water.
    pub info: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ParticleInstance {
    pub pos_size: [f32; 4],
    pub colour: [f32; 4],
}

/// Surface kinds the object shader knows.
pub mod kind {
    pub const PLAIN: u8 = 0;
    pub const THATCH: u8 = 1;
    pub const DAUB: u8 = 2;
    pub const STONE: u8 = 3;
    pub const WOOD: u8 = 4;
    pub const LEAVES: u8 = 5;
    pub const BARK: u8 = 6;
    pub const TURF: u8 = 7;
    pub const EMBERS: u8 = 11;
}

/// Ground mesh every `step` texels, with smooth normals.
pub fn terrain(ch: &DetailChunk, step: usize) -> (Vec<TerrainVertex>, Vec<u32>) {
    let n = ch.size / step + 1;
    let at = |i: usize, j: usize| {
        let (i, j) = ((i * step).min(ch.size - 1), (j * step).min(ch.size - 1));
        ch.ground_m[ch.index(i, j)]
    };
    let s = step as f32 * ch.texel_m;
    let mut v = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let h = at(i, j);
            let dx = at((i + 1).min(n - 1), j) - at(i.saturating_sub(1), j);
            let dz = at(i, (j + 1).min(n - 1)) - at(i, j.saturating_sub(1));
            let normal = Vec3::new(-dx, 2.0 * s, -dz).normalize();
            v.push(TerrainVertex {
                pos: [i as f32 * s, h, j as f32 * s],
                normal: normal.into(),
            });
        }
    }
    (v, grid_indices(n))
}

pub fn grid_indices(n: usize) -> Vec<u32> {
    let mut idx = Vec::with_capacity((n - 1) * (n - 1) * 6);
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let a = (j * n + i) as u32;
            let b = a + 1;
            let c = a + n as u32;
            let d = c + 1;
            idx.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    idx
}

/// The rivers' usual water, every `step` texels.
pub fn still_water(ch: &DetailChunk, step: usize) -> Vec<WaterVertex> {
    let n = ch.size / step + 1;
    let mut v = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let (ti, tj) = ((i * step).min(ch.size - 1), (j * step).min(ch.size - 1));
            let t = ch.index(ti, tj);
            let g = ch.ground_m[t];
            let w = ch.water_m[t];
            let (h, d) = if w.is_finite() && w > g {
                (w, w - g)
            } else {
                (g - 0.4, -0.6)
            };
            v.push(WaterVertex {
                pos: [ti as f32 * ch.texel_m, h, tj as f32 * ch.texel_m],
                info: [d, 0.0],
            });
        }
    }
    v
}

/// The flood water, one vertex per flood cell corner.
pub fn flood_water(f: &Flood) -> Vec<WaterVertex> {
    let n = f.n;
    let mut v = Vec::with_capacity((n + 1) * (n + 1));
    for j in 0..=n {
        for i in 0..=n {
            // Average the cells that meet at this corner.
            let (mut d, mut b, mut k) = (0.0, 0.0, 0.0);
            let mut dmax: f32 = 0.0;
            for (ci, cj) in [
                (i, j),
                (i.wrapping_sub(1), j),
                (i, j.wrapping_sub(1)),
                (i.wrapping_sub(1), j.wrapping_sub(1)),
            ] {
                if ci < n && cj < n {
                    let c = cj * n + ci;
                    d += f.depth[c];
                    b += f.base[c];
                    dmax = dmax.max(f.depth[c]);
                    k += 1.0;
                }
            }
            let (d, b) = (d / k, b / k);
            let (h, info) = if dmax > 0.015 {
                (b + d + 0.03, d)
            } else {
                (b - 0.5, -0.4)
            };
            v.push(WaterVertex {
                pos: [i as f32 * FLOOD_CELL, h, j as f32 * FLOOD_CELL],
                info: [info, 1.0],
            });
        }
    }
    v
}

/// Adds shapes to a vertex list.
pub struct Builder {
    pub v: Vec<ObjectVertex>,
    colour: [f32; 3],
    kind: u8,
    sway: [f32; 2],
    /// Sway at the base and top of the next shapes, by height above `sway_base`.
    sway_base: f32,
    sway_height: f32,
}

impl Default for Builder {
    fn default() -> Self {
        Self {
            v: Vec::new(),
            colour: [1.0; 3],
            kind: kind::PLAIN,
            sway: [0.0; 2],
            sway_base: 0.0,
            sway_height: 0.0,
        }
    }
}

impl Builder {
    pub fn paint(&mut self, colour: [f32; 3], kind: u8) -> &mut Self {
        self.colour = colour;
        self.kind = kind;
        self
    }

    /// Next shapes sway, more the higher they are above `base` (up to `height`).
    pub fn swaying(&mut self, amount: f32, phase: f32, base: f32, height: f32) -> &mut Self {
        self.sway = [amount, phase];
        self.sway_base = base;
        self.sway_height = height;
        self
    }

    pub fn still(&mut self) -> &mut Self {
        self.sway = [0.0; 2];
        self
    }

    pub fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        let n = (b - a).cross(c - a).normalize_or_zero();
        self.tri_n([a, b, c], [n; 3]);
    }

    /// A triangle with its own normal at each corner, for shapes lit as smooth volumes.
    pub fn tri_n(&mut self, p: [Vec3; 3], n: [Vec3; 3]) {
        for (p, n) in p.into_iter().zip(n) {
            let s = if self.sway_height > 0.0 {
                ((p.y - self.sway_base) / self.sway_height)
                    .clamp(0.0, 1.0)
                    .powi(2)
                    * self.sway[0]
            } else {
                0.0
            };
            self.v.push(ObjectVertex {
                pos: p.into(),
                normal: n.into(),
                colour: [
                    self.colour[0],
                    self.colour[1],
                    self.colour[2],
                    f32::from(self.kind) / 255.0,
                ],
                sway: [s, self.sway[1]],
            });
        }
    }

    pub fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }

    /// A box: centre, half sizes along its own axes, turned by `rot`.
    pub fn cuboid(&mut self, centre: Vec3, half: Vec3, rot: Mat3) {
        let p =
            |x: f32, y: f32, z: f32| centre + rot * Vec3::new(x * half.x, y * half.y, z * half.z);
        let c = [
            p(-1.0, -1.0, -1.0),
            p(1.0, -1.0, -1.0),
            p(1.0, 1.0, -1.0),
            p(-1.0, 1.0, -1.0),
            p(-1.0, -1.0, 1.0),
            p(1.0, -1.0, 1.0),
            p(1.0, 1.0, 1.0),
            p(-1.0, 1.0, 1.0),
        ];
        self.quad(c[4], c[5], c[6], c[7]); // +z
        self.quad(c[1], c[0], c[3], c[2]); // -z
        self.quad(c[5], c[1], c[2], c[6]); // +x
        self.quad(c[0], c[4], c[7], c[3]); // -x
        self.quad(c[3], c[7], c[6], c[2]); // +y
        self.quad(c[0], c[1], c[5], c[4]); // -y
    }

    /// A rounded blob (a low sphere), squashed by `radii`, with lumps from `seed`.
    pub fn blob(&mut self, centre: Vec3, radii: Vec3, seed: u32, rings: usize, segs: usize) {
        let pt = |r: usize, s: usize| {
            let lat = std::f32::consts::PI * (r as f32 / rings as f32 - 0.5);
            let lon = std::f32::consts::TAU * s as f32 / segs as f32;
            let lump = if r == 0 || r == rings {
                1.0
            } else {
                0.85 + 0.3 * hash01(seed, (r * 31 + s % segs) as u32, 77)
            };
            centre
                + Vec3::new(lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin()) * radii * lump
        };
        for r in 0..rings {
            for s in 0..segs {
                let (a, b, c, d) = (pt(r, s), pt(r, s + 1), pt(r + 1, s + 1), pt(r + 1, s));
                if r == 0 {
                    self.tri(a, c, d);
                } else if r == rings - 1 {
                    self.tri(a, b, d);
                } else {
                    self.quad(a, d, c, b);
                }
            }
        }
    }

    /// A cone, base at `base`, `segs` sides.
    /// A clump of foliage: a lumpy ball lit as a smooth volume, its normals leaning away
    /// from `whole` (the centre of the crown it belongs to) so the crown reads as one mass
    /// made of clumps.
    pub fn clump(&mut self, centre: Vec3, radii: Vec3, seed: u32, whole: Vec3) {
        let (rings, segs) = (4usize, 6usize);
        let turn = hash01(seed, 5, 78) * std::f32::consts::TAU;
        let pt = |r: usize, s: usize| {
            let lat = std::f32::consts::PI * (r as f32 / rings as f32 - 0.5);
            let lon = turn + std::f32::consts::TAU * s as f32 / segs as f32;
            let lump = if r == 0 || r == rings {
                1.0
            } else {
                0.8 + 0.4 * hash01(seed, (r * 31 + s % segs) as u32, 77)
            };
            let d = Vec3::new(lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin());
            let p = centre + d * radii * lump;
            let n = (d * 0.6 + (p - whole).normalize_or_zero() * 0.4 + Vec3::Y * 0.15).normalize();
            (p, n)
        };
        for r in 0..rings {
            for s in 0..segs {
                let (a, b, c, d) = (pt(r, s), pt(r, s + 1), pt(r + 1, s + 1), pt(r + 1, s));
                if r != 0 {
                    self.tri_n([a.0, d.0, c.0], [a.1, d.1, c.1]);
                }
                if r != rings - 1 {
                    self.tri_n([a.0, c.0, b.0], [a.1, c.1, b.1]);
                }
            }
        }
    }

    /// A cone of foliage with a ragged, drooping rim, lit as a smooth volume.
    pub fn bough(&mut self, base: Vec3, radius: f32, height: f32, segs: usize, seed: u32) {
        let top = base + Vec3::Y * height;
        let slope = (radius / height).atan();
        let rim = |s: usize| {
            let a = std::f32::consts::TAU * (s % segs) as f32 / segs as f32 + seed as f32;
            let r = radius * (0.8 + 0.4 * hash01(seed, (s % segs) as u32, 79));
            let p = base
                + Vec3::new(
                    a.cos() * r,
                    -0.15 * r * hash01(seed, (s % segs) as u32, 80),
                    a.sin() * r,
                );
            let n =
                Vec3::new(a.cos() * slope.cos(), slope.sin(), a.sin() * slope.cos()).normalize();
            (p, n)
        };
        for s in 0..segs {
            let (p0, p1) = (rim(s), rim(s + 1));
            let nt = ((p0.1 + p1.1) * 0.5).normalize();
            self.tri_n([p0.0, top, p1.0], [p0.1, nt, p1.1]);
            self.tri_n([p1.0, base, p0.0], [-Vec3::Y; 3]);
        }
    }
}

fn yaw_rot(yaw: f32) -> Mat3 {
    // Turn +x to point along `yaw` in the x–z plane (z is south, so this is about -y).
    Mat3::from_rotation_y(-yaw)
}

fn rgb(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 255) as f32 / 255.0,
        ((hex >> 8) & 255) as f32 / 255.0,
        (hex & 255) as f32 / 255.0,
    ]
}

fn vary(c: [f32; 3], seed: u32, salt: u32, amount: f32) -> [f32; 3] {
    let t = 1.0 + (hash01(seed, salt, 91) - 0.5) * amount;
    let w = (hash01(seed, salt, 92) - 0.5) * amount * 0.5;
    [(c[0] * t + w).min(1.0), c[1] * t, (c[2] * t - w).max(0.0)]
}

/// Top of a house's chimney, where its smoke comes out.
pub fn chimney_top(h: &House) -> Vec3 {
    let rot = yaw_rot(h.yaw);
    let local = Vec3::new(h.length * 0.32, 0.0, -h.door_side * h.width * 0.12);
    let top = h.floor_m + h.wall_m + roof_rise(h) + 0.9;
    Vec3::new(h.x, 0.0, h.z) + rot * local + Vec3::Y * top
}

fn roof_rise(h: &House) -> f32 {
    let pitch: f32 = match h.roof {
        Roof::Thatch => 50.0,
        Roof::Turf => 32.0,
    };
    (h.width * 0.5 + 0.5) * pitch.to_radians().tan()
}

/// A house from its parts: walls, a roof, a door and windows, maybe a chimney.
pub fn house(b: &mut Builder, h: &House, ground: &dyn Fn(f32, f32) -> f32) {
    let rot = yaw_rot(h.yaw);
    let at = |x: f32, y: f32, z: f32| {
        Vec3::new(h.x, 0.0, h.z) + rot * Vec3::new(x, 0.0, z) + Vec3::Y * y
    };
    let (hl, hw) = (h.length * 0.5, h.width * 0.5);
    let floor = h.floor_m;
    let top = floor + h.wall_m;
    // Footing down to the lowest ground under the house.
    let low = [(-hl, -hw), (hl, -hw), (hl, hw), (-hl, hw)]
        .iter()
        .map(|&(x, z)| {
            let p = at(x, 0.0, z);
            ground(p.x, p.z)
        })
        .fold(floor, f32::min);
    let s = h.seed;
    let (wall_col, wall_kind) = match h.walls {
        Walls::Daub => (vary(rgb(0xb4a07e), s, 1, 0.12), kind::DAUB),
        Walls::Stone => (vary(rgb(0x9d958a), s, 1, 0.12), kind::STONE),
        Walls::Logs => (vary(rgb(0x7d5a3c), s, 1, 0.15), kind::WOOD),
    };
    // Plinth of field stones.
    b.paint(vary(rgb(0x7e786e), s, 2, 0.1), kind::STONE);
    b.cuboid(
        at(0.0, (low - 0.3 + floor + 0.25) * 0.5, 0.0),
        Vec3::new(hl + 0.12, (floor + 0.25 - low + 0.3) * 0.5, hw + 0.12),
        rot,
    );
    b.paint(wall_col, wall_kind);
    b.cuboid(
        at(0.0, (floor + top) * 0.5, 0.0),
        Vec3::new(hl, (top - floor) * 0.5, hw),
        rot,
    );
    // Timber frame on daub houses: corner posts and a top beam.
    if h.walls == Walls::Daub {
        b.paint(vary(rgb(0x5a3f2a), s, 3, 0.1), kind::WOOD);
        for (x, z) in [(-hl, -hw), (hl, -hw), (hl, hw), (-hl, hw)] {
            b.cuboid(
                at(x, (floor + top) * 0.5, z),
                Vec3::new(0.14, (top - floor) * 0.5, 0.14),
                rot,
            );
        }
        for z in [-hw, hw] {
            b.cuboid(at(0.0, top - 0.1, z), Vec3::new(hl, 0.1, 0.08), rot);
        }
    }
    // Roof: two slopes with overhangs, gables filled with wall.
    let rise = roof_rise(h);
    let (ox, oz) = (0.45, 0.5);
    let ridge = top + rise;
    let eave = top - 0.25;
    let (roof_col, roof_kind) = match h.roof {
        Roof::Thatch => (vary(rgb(0x9c8450), s, 4, 0.14), kind::THATCH),
        Roof::Turf => (vary(rgb(0x6f8a44), s, 4, 0.14), kind::TURF),
    };
    let thick = 0.28;
    b.paint(roof_col, roof_kind);
    // Old roofs sag between the gables and their eaves wander: a few segments along the
    // ridge, each a little lower in the middle.
    let segs = 4;
    let sag = 0.2 + 0.35 * hash01(s, 15, 14);
    let xs = |i: usize| -hl - ox + (2.0 * (hl + ox)) * i as f32 / segs as f32;
    let dip = |i: usize| {
        let t = i as f32 / segs as f32 * 2.0 - 1.0;
        sag * (1.0 - t * t)
    };
    let ridge_at = |i: usize| ridge - dip(i);
    let eave_at = |i: usize, side: f32| {
        eave - dip(i) * 0.5
            + (hash01(s, 20 + i as u32 + if side > 0.0 { 10 } else { 0 }, 14) - 0.5) * 0.16
    };
    let d = Vec3::Y * -thick;
    for side in [-1.0_f32, 1.0] {
        for i in 0..segs {
            let e0 = at(xs(i), eave_at(i, side), side * (hw + oz));
            let e1 = at(xs(i + 1), eave_at(i + 1, side), side * (hw + oz));
            let r0 = at(xs(i), ridge_at(i), 0.0);
            let r1 = at(xs(i + 1), ridge_at(i + 1), 0.0);
            // Top, underside, and the thickness at the eaves, so the roof has an edge.
            if side > 0.0 {
                b.quad(e0, e1, r1, r0);
                b.quad(e0 + d, r0 + d, r1 + d, e1 + d);
                b.quad(e0 + d, e1 + d, e1, e0);
            } else {
                b.quad(e1, e0, r0, r1);
                b.quad(e1 + d, r1 + d, r0 + d, e0 + d);
                b.quad(e1 + d, e0 + d, e0, e1);
            }
        }
    }
    // Roof ends: a thick rim of roof along the slope.
    for end in [-1.0_f32, 1.0] {
        let i = if end > 0.0 { segs } else { 0 };
        let x = xs(i);
        let a = at(x, eave_at(i, -1.0), -(hw + oz));
        let c = at(x, eave_at(i, 1.0), hw + oz);
        let r = at(x, ridge_at(i), 0.0);
        if end > 0.0 {
            b.quad(a, r, r + d, a + d);
            b.quad(r, c, c + d, r + d);
        } else {
            b.quad(r, a, a + d, r + d);
            b.quad(c, r, r + d, c + d);
        }
    }
    b.paint(wall_col, wall_kind);
    for end in [-1.0_f32, 1.0] {
        let x = end * hl;
        let a = at(x, top, -hw);
        let c = at(x, top, hw);
        let r = at(x, ridge - 0.2, 0.0);
        if end > 0.0 {
            b.tri(a, r, c);
        } else {
            b.tri(c, r, a);
        }
    }
    if h.roof == Roof::Thatch {
        // A ridge of bound straw.
        b.paint(vary(rgb(0x8c7440), s, 5, 0.1), kind::THATCH);
        let seg = (hl + ox) / segs as f32;
        for i in 0..segs {
            let y = (ridge_at(i) + ridge_at(i + 1)) * 0.5;
            b.cuboid(
                at((xs(i) + xs(i + 1)) * 0.5, y + 0.05, 0.0),
                Vec3::new(seg + 0.05, 0.16, 0.26),
                rot,
            );
        }
    }
    // Door: a dark recess and a plank door, on the path side.
    let ds = h.door_side;
    let door_x = (hash01(s, 7, 14) - 0.5) * (hl - 1.2);
    b.paint(vary(rgb(0x5b3b24), s, 6, 0.15), kind::WOOD);
    b.cuboid(
        at(door_x, floor + 0.95, ds * (hw + 0.03)),
        Vec3::new(0.5, 0.95, 0.06),
        rot,
    );
    b.paint(rgb(0x3c2a1c), kind::WOOD);
    b.cuboid(
        at(door_x, floor + 1.95, ds * (hw + 0.06)),
        Vec3::new(0.62, 0.09, 0.08),
        rot,
    );
    b.paint(rgb(0x6e6a62), kind::STONE);
    let step = at(door_x, 0.0, ds * (hw + 0.45));
    b.cuboid(
        Vec3::new(step.x, floor - 0.05, step.z),
        Vec3::new(0.6, 0.12, 0.3),
        rot,
    );
    // Windows: small shuttered openings.
    let windows = 1 + (hash01(s, 8, 14) * 2.0) as usize;
    for k in 0..windows {
        let x = if windows == 1 {
            if door_x > 0.0 { -hl * 0.5 } else { hl * 0.5 }
        } else {
            -hl * 0.55 + hl * 1.1 * k as f32
        };
        if (x - door_x).abs() < 1.1 {
            continue;
        }
        b.paint(rgb(0x2a2420), kind::PLAIN);
        b.cuboid(
            at(x, floor + 1.35, ds * (hw + 0.02)),
            Vec3::new(0.32, 0.28, 0.04),
            rot,
        );
        b.paint(vary(rgb(0x6a4a30), s, 9, 0.1), kind::WOOD);
        b.cuboid(
            at(x - 0.48, floor + 1.35, ds * (hw + 0.05)),
            Vec3::new(0.15, 0.3, 0.03),
            rot,
        );
    }
    // A back window too.
    b.paint(rgb(0x2a2420), kind::PLAIN);
    b.cuboid(
        at(-door_x * 0.5, floor + 1.35, -ds * (hw + 0.02)),
        Vec3::new(0.28, 0.25, 0.04),
        rot,
    );
    if h.chimney {
        let c = chimney_top(h);
        let base = floor + h.wall_m * 0.5;
        b.paint(vary(rgb(0x8a8378), s, 10, 0.1), kind::STONE);
        b.cuboid(
            Vec3::new(c.x, (base + c.y) * 0.5, c.z),
            Vec3::new(0.38, (c.y - base) * 0.5, 0.38),
            rot,
        );
        b.paint(rgb(0x2b2622), kind::PLAIN);
        b.cuboid(
            Vec3::new(c.x, c.y + 0.02, c.z),
            Vec3::new(0.22, 0.03, 0.22),
            rot,
        );
    }
    // Woodpile against a wall.
    if hash01(s, 11, 14) < 0.7 {
        let side = -ds;
        b.paint(vary(rgb(0x8d6a45), s, 12, 0.12), kind::WOOD);
        let p = at(hl * 0.3, 0.0, side * (hw + 0.45));
        b.cuboid(
            Vec3::new(p.x, floor + 0.45, p.z),
            Vec3::new(1.1, 0.45, 0.3),
            rot,
        );
    }
}

/// Fence posts around a garden, and rows of crops.
pub fn garden(
    b: &mut Builder,
    g: &worldgen::hamlet::Garden,
    ground: &dyn Fn(f32, f32) -> f32,
    seed: u32,
) {
    let rot = yaw_rot(g.yaw);
    let at = |x: f32, z: f32| Vec3::new(g.x, 0.0, g.z) + rot * Vec3::new(x, 0.0, z);
    let (hl, hw) = (g.length * 0.5, g.width * 0.5);
    b.paint(rgb(0x6b5236), kind::WOOD);
    let corners = [(-hl, -hw), (hl, -hw), (hl, hw), (-hl, hw)];
    for k in 0..4 {
        let (a, c) = (corners[k], corners[(k + 1) % 4]);
        let len = ((c.0 - a.0).powi(2) + (c.1 - a.1).powi(2)).sqrt();
        let n = (len / 1.6).ceil() as usize;
        for s in 0..n {
            // Leave a gap for a gate.
            if k == 0 && s == n / 2 {
                continue;
            }
            let t = s as f32 / n as f32;
            let p = at(a.0 + (c.0 - a.0) * t, a.1 + (c.1 - a.1) * t);
            let y = ground(p.x, p.z);
            b.cuboid(
                Vec3::new(p.x, y + 0.45, p.z),
                Vec3::new(0.06, 0.45, 0.06),
                rot,
            );
        }
        // Wattle rail.
        let m = at((a.0 + c.0) * 0.5, (a.1 + c.1) * 0.5);
        let y = ground(m.x, m.z);
        let along = Vec3::new(c.0 - a.0, 0.0, c.1 - a.1).normalize();
        let r = rot * Mat3::from_cols(along, Vec3::Y, along.cross(Vec3::Y));
        b.cuboid(
            Vec3::new(m.x, y + 0.62, m.z),
            Vec3::new(len * 0.5, 0.05, 0.04),
            r,
        );
    }
    // Crops: little green clumps in rows.
    let rows = (g.width / 0.9) as usize;
    for r in 0..rows {
        let z = -hw + 0.6 + r as f32 * 0.9;
        if z > hw - 0.4 {
            break;
        }
        let mut x = -hl + 0.6;
        let mut k = 0;
        while x < hl - 0.5 {
            let p = at(x, z);
            let y = ground(p.x, p.z);
            let h = 0.25 + hash01(seed, (r * 97 + k) as u32, 33) * 0.25;
            b.paint(
                vary(rgb(0x5f8f3a), seed, (r * 7 + k) as u32, 0.25),
                kind::LEAVES,
            );
            b.swaying(0.4, p.x * 0.3 + p.z * 0.2, y, h);
            b.blob(
                Vec3::new(p.x, y + h * 0.5, p.z),
                Vec3::new(0.25, h * 0.6, 0.25),
                seed ^ k as u32,
                2,
                4,
            );
            b.still();
            x += 0.7;
            k += 1;
        }
    }
}

/// The fire: a ring of stones, logs and embers, with logs to sit on around it.
pub fn fire(b: &mut Builder, at: [f32; 2], ground: &dyn Fn(f32, f32) -> f32) {
    let y = ground(at[0], at[1]);
    for k in 0..9 {
        let a = k as f32 / 9.0 * std::f32::consts::TAU;
        let p = Vec3::new(at[0] + a.cos() * 0.95, y + 0.12, at[1] + a.sin() * 0.95);
        b.paint(vary(rgb(0x8a857c), k, 1, 0.2), kind::STONE);
        b.cuboid(p, Vec3::new(0.2, 0.15, 0.17), yaw_rot(a));
    }
    b.paint(rgb(0x4a3322), kind::WOOD);
    for k in 0..3 {
        let a = k as f32 * 1.1;
        b.cuboid(
            Vec3::new(at[0], y + 0.12, at[1]),
            Vec3::new(0.55, 0.07, 0.07),
            yaw_rot(a),
        );
    }
    b.paint([1.0, 0.6, 0.2], kind::EMBERS);
    b.blob(
        Vec3::new(at[0], y + 0.1, at[1]),
        Vec3::new(0.4, 0.14, 0.4),
        5,
        2,
        6,
    );
    // Sitting logs.
    b.paint(rgb(0x6e5034), kind::WOOD);
    for k in 0..3 {
        let a = 0.4 + k as f32 * 2.1;
        let (x, z) = (at[0] + a.cos() * 3.3, at[1] + a.sin() * 3.3);
        let yy = ground(x, z);
        b.cuboid(
            Vec3::new(x, yy + 0.2, z),
            Vec3::new(1.1, 0.2, 0.2),
            yaw_rot(a + std::f32::consts::FRAC_PI_2),
        );
    }
}

/// Trees, bushes and rocks.
pub fn plants(b: &mut Builder, ch: &DetailChunk) {
    // Trees and bushes belong to the world's one population of trees (render.rs); rocks are
    // shapes.
    for p in ch.plants.iter().filter(|p| p.kind == PlantKind::Rock) {
        plant(b, p, ch.ground_at(p.x, p.z), false);
    }
    b.still();
}

/// One plant standing on ground at height `y`; `simple` gives a low-detail shape for
/// wide views.
pub fn plant(b: &mut Builder, p: &Plant, y: f32, simple: bool) {
    {
        let s = p.seed;
        let phase = hash01(s, 1, 50) * std::f32::consts::TAU;
        if simple {
            simple_plant(b, p, y, phase);
            return;
        }
        match p.kind {
            PlantKind::Broadleaf => {
                let h = p.size;
                let trunk_h = h * 0.3;
                let r = h * 0.38;
                let crown = Vec3::new(p.x, y + trunk_h + r * 0.7, p.z);
                b.still();
                b.paint(vary(rgb(0x5a4436), s, 2, 0.2), kind::BARK);
                b.swaying(0.3, phase, y, h);
                let tw = h * 0.03 + 0.08;
                b.cuboid(
                    Vec3::new(p.x, y + trunk_h * 0.5, p.z),
                    Vec3::new(tw, trunk_h * 0.5 + 0.1, tw),
                    yaw_rot(phase),
                );
                // Clumps of leaves around the crown, more on top, each on a branch.
                let n = 6 + (hash01(s, 6, 50) * 4.0) as u32;
                let mut spots = Vec::new();
                for k in 0..n {
                    let a = k as f32 * 2.4 + hash01(s, 10 + k, 50) * 0.9;
                    let up = -0.25 + 0.95 * hash01(s, 30 + k, 50);
                    let out = (1.0 - up * up).sqrt();
                    let d = Vec3::new(a.cos() * out, up * 0.8, a.sin() * out);
                    let at = crown + d * r * 0.62;
                    let cr = r * (0.36 + 0.2 * hash01(s, 50 + k, 50));
                    spots.push((at, cr));
                }
                b.swaying(0.6, phase, y, h);
                for &(at, _) in spots.iter().take(4) {
                    let from = Vec3::new(p.x, y + trunk_h * 0.9, p.z);
                    let mid = (from + at) * 0.5;
                    let dir = (at - from).normalize();
                    let x = dir.cross(Vec3::Y).normalize_or_zero();
                    let rot = Mat3::from_cols(x, dir, x.cross(dir));
                    b.cuboid(
                        mid,
                        Vec3::new(tw * 0.5, (at - from).length() * 0.5, tw * 0.5),
                        rot,
                    );
                }
                let leaf = vary(rgb(0x55803a), s, 3, 0.3);
                b.paint(leaf, kind::LEAVES);
                b.swaying(1.0, phase, y, h);
                b.clump(
                    crown,
                    Vec3::new(r * 0.62, r * 0.55, r * 0.62),
                    s ^ 3,
                    crown - Vec3::Y * r,
                );
                for (k, &(at, cr)) in spots.iter().enumerate() {
                    b.clump(
                        at,
                        Vec3::new(cr, cr * 0.82, cr),
                        s.wrapping_add(k as u32 * 7919),
                        crown - Vec3::Y * r * 0.4,
                    );
                }
            }
            PlantKind::Conifer => {
                let h = p.size;
                b.paint(vary(rgb(0x4e3a2a), s, 2, 0.2), kind::BARK);
                b.swaying(0.2, phase, y, h);
                b.cuboid(
                    Vec3::new(p.x, y + h * 0.12, p.z),
                    Vec3::new(0.12, h * 0.12, 0.12),
                    yaw_rot(phase),
                );
                b.paint(vary(rgb(0x2f5a3c), s, 3, 0.25), kind::LEAVES);
                b.swaying(0.8, phase, y, h);
                let tiers = 4;
                for t in 0..tiers {
                    let f = t as f32 / tiers as f32;
                    let base = y + h * (0.14 + f * 0.5);
                    let r = h * (0.27 - f * 0.055);
                    b.bough(
                        Vec3::new(p.x, base, p.z),
                        r,
                        h * (0.36 - f * 0.04),
                        9,
                        s.wrapping_add(t),
                    );
                }
            }
            PlantKind::Bush => {
                let h = p.size.max(0.6);
                b.paint(vary(rgb(0x5a7e3a), s, 3, 0.3), kind::LEAVES);
                b.swaying(0.5, phase, y, h);
                let c = Vec3::new(p.x, y + h * 0.35, p.z);
                b.clump(
                    c,
                    Vec3::new(h * 0.55, h * 0.45, h * 0.5),
                    s,
                    c - Vec3::Y * h,
                );
                let a = hash01(s, 4, 50) * std::f32::consts::TAU;
                let o = Vec3::new(a.cos(), 0.0, a.sin()) * h * 0.45;
                b.clump(
                    c + o - Vec3::Y * h * 0.1,
                    Vec3::new(h * 0.4, h * 0.35, h * 0.4),
                    s ^ 5,
                    c - Vec3::Y * h,
                );
            }
            PlantKind::Rock => {
                let w = p.size;
                b.still();
                b.paint(vary(rgb(0x8a8781), s, 3, 0.15), kind::STONE);
                b.blob(
                    Vec3::new(p.x, y + w * 0.15, p.z),
                    Vec3::new(w * 0.6, w * 0.4, w * 0.5),
                    s,
                    3,
                    6,
                );
            }
        }
    }
    b.still();
}

/// A plant as a wide view sees it: a trunk and one or two masses of leaves.
fn simple_plant(b: &mut Builder, p: &Plant, y: f32, phase: f32) {
    let h = p.size;
    let s = p.seed;
    match p.kind {
        PlantKind::Conifer => {
            b.paint(vary(rgb(0x2f5a3c), s, 3, 0.25), kind::LEAVES);
            b.swaying(0.5, phase, y, h);
            b.bough(Vec3::new(p.x, y + h * 0.12, p.z), h * 0.27, h * 0.9, 6, s);
        }
        PlantKind::Rock => {}
        _ => {
            b.paint(vary(rgb(0x5a4436), s, 2, 0.2), kind::BARK);
            b.swaying(0.3, phase, y, h);
            b.cuboid(
                Vec3::new(p.x, y + h * 0.2, p.z),
                Vec3::new(h * 0.04 + 0.08, h * 0.2, h * 0.04 + 0.08),
                yaw_rot(phase),
            );
            b.paint(vary(rgb(0x55803a), s, 3, 0.3), kind::LEAVES);
            b.swaying(1.0, phase, y, h);
            let c = Vec3::new(p.x, y + h * 0.62, p.z);
            let r = h * 0.38;
            b.clump(c, Vec3::new(r, r * 0.85, r), s, c - Vec3::Y * r);
        }
    }
    b.still();
}

/// The fixed scenery: plants, houses, gardens and the fire.
pub fn scenery(scene: &CloseScene) -> Vec<ObjectVertex> {
    let mut b = Builder::default();
    let ground = |x: f32, z: f32| scene.chunk.ground_at(x, z);
    plants(&mut b, &scene.chunk);
    for (k, g) in scene.hamlet.gardens.iter().enumerate() {
        garden(&mut b, g, &ground, k as u32 * 131 + 7);
    }
    for h in &scene.hamlet.houses {
        house(&mut b, h, &ground);
    }
    fire(&mut b, scene.hamlet.fire, &ground);
    b.v
}

/// A person, posed for what they are doing.
pub fn person(b: &mut Builder, p: &Person, ground: f32, wade: f32) {
    let u = p.height / 1.7; // body units: 1.0 for an adult of 1.7 m
    let face = Mat3::from_rotation_y(-p.facing);
    let base = Vec3::new(p.pos[0], ground - wade.min(0.6 * u), p.pos[1]);
    let (swing, bend, sit) = match p.doing {
        Doing::Walking => (p.phase.sin() * 0.55, 0.05, false),
        Doing::Working => (0.0, 0.35 + p.phase.sin().max(0.0) * 0.35, false),
        Doing::Resting => (0.0, 0.0, p.sits),
    };
    let bob = if p.doing == Doing::Walking {
        (p.phase * 2.0).cos().abs() * 0.03 * u
    } else {
        0.0
    };
    let hip_y = if sit { 0.42 * u } else { 0.82 * u + bob };
    let hip = base + Vec3::Y * hip_y;
    let side = face * Vec3::Z;
    let fwd = face * Vec3::X;
    // Legs.
    b.paint(p.legs, kind::PLAIN);
    for (k, s) in [-1.0_f32, 1.0].iter().enumerate() {
        let a = if sit {
            1.45
        } else {
            swing * if k == 0 { 1.0 } else { -1.0 }
        };
        let dir = (fwd * a.sin() - Vec3::Y * a.cos()).normalize();
        let len = 0.8 * u;
        let top = hip + side * (0.1 * u * s);
        let mid = top + dir * len * 0.5;
        let r = face * Mat3::from_rotation_z(a);
        b.cuboid(mid, Vec3::new(0.08 * u, len * 0.5, 0.075 * u), r);
        if sit {
            // Shins down to the ground.
            let knee = top + dir * len;
            b.cuboid(
                Vec3::new(knee.x, (knee.y + base.y) * 0.5, knee.z),
                Vec3::new(0.075 * u, (knee.y - base.y) * 0.5, 0.07 * u),
                face,
            );
        }
    }
    // Body, leaning forward when working.
    let lean = Mat3::from_rotation_z(-bend);
    let rot = face * lean;
    let torso_h = 0.6 * u;
    let up = rot * Vec3::Y;
    let chest = hip + up * torso_h * 0.5;
    b.paint(p.tunic, kind::PLAIN);
    b.cuboid(
        chest,
        Vec3::new(0.11 * u, torso_h * 0.5 + 0.04 * u, 0.17 * u),
        rot,
    );
    // Arms: swing opposite the legs; working arms hold a hoe.
    let shoulder = hip + up * torso_h * 0.92;
    for (k, s) in [-1.0_f32, 1.0].iter().enumerate() {
        let a = match p.doing {
            Doing::Walking => -swing * 0.8 * if k == 0 { 1.0 } else { -1.0 },
            Doing::Working => 0.9 + p.phase.sin() * 0.5,
            Doing::Resting if sit => 0.7,
            Doing::Resting => 0.08,
        };
        let r = rot * Mat3::from_rotation_z(a);
        let dir = r * -Vec3::Y;
        let len = 0.58 * u;
        let top = shoulder + side * (0.22 * u * s);
        b.cuboid(
            top + dir * len * 0.5,
            Vec3::new(0.06 * u, len * 0.5, 0.06 * u),
            r,
        );
        b.paint(p.skin, kind::PLAIN);
        b.cuboid(
            top + dir * (len + 0.03 * u),
            Vec3::new(0.05 * u, 0.05 * u, 0.05 * u),
            r,
        );
        b.paint(p.tunic, kind::PLAIN);
    }
    if p.doing == Doing::Working {
        // The hoe, from the hands down to the ground in front.
        let hands =
            shoulder + rot * Mat3::from_rotation_z(0.9 + p.phase.sin() * 0.5) * -Vec3::Y * 0.6 * u;
        let tip = base + fwd * 0.9 * u;
        let mid = (hands + tip) * 0.5;
        let d = (hands - tip).normalize();
        let x = d.cross(Vec3::Y).normalize_or_zero();
        let z = x.cross(d);
        b.paint([0.45, 0.32, 0.2], kind::WOOD);
        b.cuboid(
            mid,
            Vec3::new(0.03 * u, (hands - tip).length() * 0.5, 0.03 * u),
            Mat3::from_cols(x, d, z),
        );
    }
    // Head and hair.
    let neck = hip + up * (torso_h + 0.06 * u);
    b.paint(p.skin, kind::PLAIN);
    b.cuboid(
        neck + up * 0.12 * u,
        Vec3::new(0.1 * u, 0.12 * u, 0.1 * u),
        rot,
    );
    b.paint(p.hair, kind::PLAIN);
    b.cuboid(
        neck + up * 0.22 * u - rot * Vec3::X * 0.02 * u,
        Vec3::new(0.11 * u, 0.05 * u, 0.11 * u),
        rot,
    );
}

/// Everyone, each moved whole by `snap` so they step from pixel to pixel.
pub fn people(scene: &CloseScene, snap: impl Fn(Vec3) -> Vec3) -> Vec<ObjectVertex> {
    let mut b = Builder::default();
    for p in &scene.people {
        let g = scene.ground(p.pos[0], p.pos[1]);
        let wade = scene.flood.depth_at(p.pos[0], p.pos[1]);
        let start = b.v.len();
        person(&mut b, p, g, wade);
        let at = Vec3::new(p.pos[0], g, p.pos[1]);
        let d = snap(at) - at;
        for v in &mut b.v[start..] {
            v.pos = (Vec3::from(v.pos) + d).into();
        }
    }
    b.v
}

/// Smoke and sparks as pixel particles.
/// Each puff is placed on a pixel corner and sized in whole pixels (`art` metres each).
pub fn particles(
    scene: &CloseScene,
    snap: impl Fn(Vec3) -> Vec3,
    art: f32,
) -> Vec<ParticleInstance> {
    scene
        .particles
        .iter()
        .map(|p| {
            let t = p.age / p.life;
            let mut p = *p;
            p.pos = snap(p.pos);
            p.size = ((p.size / art).round() * art).max(art);
            if p.spark {
                ParticleInstance {
                    pos_size: [p.pos.x, p.pos.y, p.pos.z, p.size],
                    colour: [1.0, 0.75 - t * 0.4, 0.3, -(1.0 - t * 0.7)],
                }
            } else {
                let grey = 0.72 + t * 0.12;
                ParticleInstance {
                    pos_size: [p.pos.x, p.pos.y, p.pos.z, p.size],
                    colour: [grey, grey, grey * 1.02, (1.0 - t).powf(1.3) * 0.75],
                }
            }
        })
        .collect()
}

/// Ground wetness to show: the detail field's own, plus what floods left behind.
pub fn wetness(scene: &CloseScene) -> Vec<u8> {
    let ch = &scene.chunk;
    let k = (FLOOD_CELL / ch.texel_m) as usize;
    let n = scene.flood.n;
    let mut out = ch.wet.clone();
    for j in 0..ch.size {
        for i in 0..ch.size {
            let (ci, cj) = ((i / k).min(n - 1), (j / k).min(n - 1));
            let s = scene.soaked[cj * n + ci];
            if s > 0.0 {
                let t = ch.index(i, j);
                out[t] = out[t].max((s * 255.0) as u8);
            }
        }
    }
    out
}
