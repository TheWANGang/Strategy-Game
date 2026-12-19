//! Scale lab (ADR 0026): a representative band of people and a small settlement, placed
//! on the world with reference rings, so distances, relief and the size of drawn things
//! can be tuned together by eye.

use crate::renderer::{Look, Prop, PropKind, Ribbon};
use crate::world::{World, flags};

/// How drawn things are scaled. Real sizes are in metres; each kind of thing has its
/// own stated exaggeration, because true sizes are invisible at 100 m cells.
#[derive(Debug, Clone, PartialEq)]
pub struct Scales {
    /// Vertical exaggeration: 1.0 draws hills at true steepness.
    pub vertical: f32,
    /// How many times larger than life people are drawn.
    pub figure: f32,
    /// How many times larger than life buildings are drawn.
    pub building: f32,
    /// Size of drawn trees relative to the original look (about 60 m tall at 1.0
    /// on 100 m cells).
    pub tree: f32,
    /// People in the band.
    pub headcount: u32,
    /// Huts in the settlement.
    pub huts: u32,
    /// Show the band and settlement.
    pub show: bool,
    /// Draw the 1 km and 4 km working-range rings.
    pub rings: bool,
    /// Draw one person at true size beside the band, for comparison.
    pub true_size: bool,
}

impl Default for Scales {
    fn default() -> Self {
        Self {
            vertical: 1.5,
            figure: 6.0,
            building: 4.0,
            tree: 0.5,
            headcount: 12,
            huts: 5,
            show: true,
            rings: true,
            true_size: true,
        }
    }
}

/// Real sizes, in metres.
pub const PERSON_M: f32 = 1.7;
pub const HUT_M: f32 = 4.0;
pub const FIRE_M: f32 = 1.0;
pub const PLOT_M: f32 = 25.0;
/// Height of a drawn tree at `tree == 1.0`, in cells (from the renderer).
pub const TREE_CELLS: f32 = 0.6;

/// Ground distance per cell for this world.
pub fn metres_per_cell(w: &World) -> f32 {
    w.manifest.params.metres_per_cell
}

/// Apply the scales to the renderer's look.
pub fn apply(scales: &Scales, w: &World, look: &mut Look) {
    look.units_per_metre = scales.vertical / metres_per_cell(w);
    look.tree_scale = scales.tree;
}

/// Dry, gentle land with no river within two cells.
pub fn dry(w: &World, x: i64, z: i64) -> bool {
    let t = &w.terrain;
    let clear = (-2..=2).all(|dz| {
        (-2..=2).all(|dx| {
            t.index(x + dx, z + dz)
                .is_some_and(|i| t.is_land(i) && t.flags[i] & flags::IS_RIVER == 0)
        })
    });
    // `slope` is metres of rise per cell: keep below a 15% grade.
    clear
        && t.index(x, z)
            .is_some_and(|i| t.slope[i] < 0.15 * metres_per_cell(w))
}

/// Where the settlement sits: dry, gentle land near the first start site (start sites
/// favour rivers and coasts, so the settlement steps back from the water).
pub fn site(w: &World) -> [f32; 2] {
    let t = &w.terrain;
    let (cx, cz) = w
        .manifest
        .starts
        .first()
        .map_or((t.width as i64 / 2, t.height as i64 / 2), |s| {
            (i64::from(s.x), i64::from(s.y))
        });
    for r in 0..12_i64 {
        for dz in -r..=r {
            for dx in -r..=r {
                if (dx.abs() == r || dz.abs() == r) && dry(w, cx + dx, cz + dz) {
                    return [(cx + dx) as f32 + 0.5, (cz + dz) as f32 + 0.5];
                }
            }
        }
    }
    [cx as f32 + 0.5, cz as f32 + 0.5]
}

/// Where the band stands: a little way from the settlement, on land.
pub fn band_site(w: &World) -> [f32; 2] {
    let [sx, sz] = site(w);
    let away = 300.0 / metres_per_cell(w);
    for step in 0..12 {
        let r = away * (1.0 + step as f32 * 0.5);
        for k in 0..16 {
            let a = k as f32 / 16.0 * std::f32::consts::TAU + 0.6;
            let (x, z) = (sx + a.cos() * r, sz + a.sin() * r);
            if dry(w, x as i64, z as i64) {
                return [x, z];
            }
        }
    }
    [sx + away, sz]
}

/// Small deterministic jitter in [0, 1).
fn jitter(k: u32, salt: u32) -> f32 {
    let mut h = k.wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65536.0
}

/// The band, the settlement and the true-size comparison figure.
pub fn props(scales: &Scales, w: &World) -> Vec<Prop> {
    if !scales.show {
        return Vec::new();
    }
    let mpc = metres_per_cell(w);
    let cells = |m: f32| m / mpc;
    let mut out = Vec::new();

    // Settlement: huts round a fire, garden plots beyond them.
    let [sx, sz] = site(w);
    let hut = cells(HUT_M * scales.building);
    out.push(Prop {
        kind: PropKind::Fire,
        pos: [sx, sz],
        size: cells(FIRE_M * scales.building),
        yaw: 0.0,
        colour: [236, 128, 48],
    });
    let ring = hut * 1.6;
    for k in 0..scales.huts {
        let a = k as f32 / scales.huts.max(1) as f32 * std::f32::consts::TAU + jitter(k, 1) * 0.4;
        let r = ring * (1.0 + jitter(k, 2) * 0.3);
        let pos = [sx + a.cos() * r, sz + a.sin() * r];
        let size = hut * (0.85 + jitter(k, 3) * 0.3);
        out.push(Prop {
            kind: PropKind::Hut,
            pos,
            size,
            yaw: a,
            colour: [196, 170, 96],
        });
    }
    let plot = cells(PLOT_M);
    for k in 0..4u32 {
        let a = k as f32 * 1.7 + 0.4;
        let r = ring * 2.2 + plot * 0.8;
        let pos = [sx + a.cos() * r, sz + a.sin() * r];
        out.push(Prop {
            kind: PropKind::Plot,
            pos,
            size: plot,
            yaw: a,
            colour: [120, 92, 60],
        });
    }

    // The band: people standing loosely together.
    let [bx, bz] = band_site(w);
    let person = cells(PERSON_M * scales.figure);
    let spread = person * 0.9 * (scales.headcount as f32).sqrt();
    let clothes = [
        [150, 72, 52],
        [92, 110, 140],
        [160, 140, 92],
        [104, 120, 76],
    ];
    for k in 0..scales.headcount {
        let a = jitter(k, 4) * std::f32::consts::TAU;
        let r = spread * jitter(k, 5).sqrt();
        let pos = [bx + a.cos() * r, bz + a.sin() * r];
        let size = person * (0.85 + jitter(k, 6) * 0.25);
        out.push(Prop {
            kind: PropKind::Figure,
            pos,
            size,
            yaw: a,
            colour: clothes[k as usize % clothes.len()],
        });
    }
    if scales.true_size {
        out.push(Prop {
            kind: PropKind::Figure,
            pos: [bx + spread + person * 1.5, bz],
            size: cells(PERSON_M),
            yaw: 0.0,
            colour: [230, 60, 60],
        });
    }
    out
}

/// Working-range rings round the settlement: 1 km (daily field work) and 4 km
/// (woodland and grazing).
pub fn rings(scales: &Scales, w: &World) -> Vec<Ribbon> {
    if !scales.rings || !scales.show {
        return Vec::new();
    }
    let mpc = metres_per_cell(w);
    let [sx, sz] = site(w);
    let mut out = Vec::new();
    for (km, colour) in [(1.0, [250, 220, 120, 220]), (4.0, [140, 200, 250, 200])] {
        let r = km * 1000.0 / mpc;
        let n = ((r * 2.0).ceil() as usize).clamp(48, 512);
        for k in 0..n {
            let a0 = k as f32 / n as f32 * std::f32::consts::TAU;
            let a1 = (k + 1) as f32 / n as f32 * std::f32::consts::TAU;
            out.push(Ribbon {
                a: [sx + a0.cos() * r, sz + a0.sin() * r],
                b: [sx + a1.cos() * r, sz + a1.sin() * r],
                inward: [[-a0.cos(), -a0.sin()], [-a1.cos(), -a1.sin()]],
                solid: 0.12,
                width: 0.5,
                colour,
            });
        }
    }
    out
}

/// A short report of what the current scales mean.
pub fn report(scales: &Scales, w: &World) -> Vec<String> {
    let mpc = metres_per_cell(w);
    let t = &w.terrain;
    let peak = t.elevation_m.iter().copied().fold(0.0_f32, f32::max);
    let tree_m = TREE_CELLS * scales.tree * mpc;
    vec![
        format!(
            "World {:.0} × {:.0} km · {mpc:.0} m per cell",
            t.width as f32 * mpc / 1000.0,
            t.height as f32 * mpc / 1000.0
        ),
        format!(
            "Highest land {peak:.0} m, drawn {:.1}× steeper than life",
            scales.vertical
        ),
        format!(
            "People {:.0} m tall as drawn ({}× life)",
            PERSON_M * scales.figure,
            scales.figure
        ),
        format!(
            "Huts {:.0} m tall as drawn ({}× life)",
            HUT_M * scales.building,
            scales.building
        ),
        format!(
            "Trees {tree_m:.0} m tall as drawn (about {:.1}× a 20 m tree)",
            tree_m / 20.0
        ),
    ]
}
