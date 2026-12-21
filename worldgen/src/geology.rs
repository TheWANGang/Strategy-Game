//! Bedrock geology: which rock lies at the surface, and how hard it is.
//!
//! Landscapes differ mostly because of what they are made of. Hard beds stand up as
//! scarps, plateaus and crags; soft beds wear down into broad vales; acid rocks give
//! heath and pine, lime-rich rocks give downland and beech. Noise alone can't produce
//! that structure, so the generator models rock in three dimensions:
//!
//! - Each tectonic plate becomes a **terrane** with its own geological story: a
//!   layer-cake of flat-lying sediments, a folded mountain belt, an old crystalline
//!   shield, or a pile of lava flows.
//! - Sedimentary terranes are a stack of **beds** of varying thickness and hardness.
//!   The beds are tilted (dip) and, in fold belts, folded. The rock exposed at a
//!   point depends on where the ground surface cuts the stack, so it changes as
//!   erosion lowers the ground. This is what makes escarpments, mesas, hogbacks and
//!   stepped valley sides appear on their own.
//!
//! Elevations here are in metres. Everything is deterministic from the seed.

use crate::grid::WorldGrid;
use crate::noise::{GradientNoise, Rng};
use crate::fmath::DetMath;

/// Bedrock type at the surface (`u8` in `terrain.bin`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rock {
    /// Coarse crystalline intrusive rock. Hard, acid, sheds sandy grit; tors and crags.
    Granite = 0,
    /// Metamorphic basement (gneiss, schist, slate). Hard, acid, rugged.
    Schist = 1,
    /// Lava flows. Hard, base-rich, fertile soils; columnar cliffs and flat-topped tables.
    Basalt = 2,
    /// Hard, acid, sandy; plateaus, edges and gorges.
    Sandstone = 3,
    /// Hard, lime-rich, dissolves: crags, gorges, pavements, dry valleys, sinkholes.
    Limestone = 4,
    /// Soft white limestone: smooth rolling downs and dry valleys.
    Chalk = 5,
    /// Soft mudrock and clay: broad wet vales, slumps, heavy fertile soils.
    Shale = 6,
}

impl Rock {
    pub const COUNT: usize = 7;

    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Granite,
            1 => Self::Schist,
            2 => Self::Basalt,
            3 => Self::Sandstone,
            4 => Self::Limestone,
            5 => Self::Chalk,
            _ => Self::Shale,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Granite => "granite",
            Self::Schist => "schist",
            Self::Basalt => "basalt",
            Self::Sandstone => "sandstone",
            Self::Limestone => "limestone",
            Self::Chalk => "chalk",
            Self::Shale => "shale",
        }
    }

    /// Relative erodibility for stream-power erosion (1.0 = average; lower is harder).
    pub fn erodibility(self) -> f32 {
        match self {
            Self::Granite => 0.30,
            Self::Schist => 0.50,
            Self::Basalt => 0.32,
            Self::Sandstone => 0.48,
            Self::Limestone => 0.40,
            Self::Chalk => 0.95,
            Self::Shale => 2.10,
        }
    }

    /// Steepest slope (rise over run) the rock holds before it fails and slides.
    /// Hard rock keeps cliffs; clay slumps into gentle slopes.
    pub fn critical_slope(self) -> f32 {
        match self {
            Self::Granite => 1.4,
            Self::Schist => 0.9,
            Self::Basalt => 2.0,
            Self::Sandstone => 1.5,
            Self::Limestone => 1.6,
            Self::Chalk => 0.45,
            Self::Shale => 0.30,
        }
    }

    /// Soil-forming character: 0 = strongly acid, 255 = lime-rich.
    pub fn base_richness(self) -> u8 {
        match self {
            Self::Granite => 40,
            Self::Schist => 70,
            Self::Basalt => 190,
            Self::Sandstone => 35,
            Self::Limestone => 235,
            Self::Chalk => 245,
            Self::Shale => 140,
        }
    }

    /// Soil texture the rock weathers into.
    pub fn weathered_texture(self) -> Texture {
        match self {
            Self::Granite | Self::Sandstone => Texture::Sand,
            Self::Schist | Self::Basalt => Texture::Loam,
            Self::Limestone | Self::Chalk => Texture::Loam,
            Self::Shale => Texture::Clay,
        }
    }
}

/// Soil texture class (`u8`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Texture {
    Sand = 0,
    Loam = 1,
    Clay = 2,
    Silt = 3,
    Peat = 4,
    Stony = 5,
}

/// The broad geological story of a terrane (one per tectonic plate).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerraneKind {
    /// Flat-lying sedimentary beds: plateaus, scarps and vales.
    LayerCake,
    /// Strongly folded sediments around a metamorphic core: ridge-and-valley country.
    FoldBelt,
    /// Old eroded crystalline basement with granite plutons: knolls, tors, lochans.
    Shield,
    /// Stacked lava flows over sediments: tablelands with cliffed edges.
    Volcanic,
}

#[derive(Debug, Clone)]
struct Terrane {
    kind: TerraneKind,
    /// Beds from the bottom of the stack upwards, with thickness in metres.
    beds: Vec<(Rock, f32)>,
    total: f32,
    /// Structural offset so the stack sits at a different level in each terrane.
    offset_m: f32,
    /// Dip: metres the beds drop per metre horizontally, along `dip_dir`.
    dip: f32,
    dip_dir: (f32, f32),
    /// Folding: amplitude (m) and wavelength (cells) across the strike.
    fold_amp: f32,
    fold_wavelength: f32,
}

/// Three-dimensional rock model for a world.
#[derive(Debug, Clone)]
pub struct Geology {
    terranes: Vec<Terrane>,
    /// Per-cell structural perturbation (m): gentle warps of the beds.
    warp_m: Vec<f32>,
    /// Per-cell sideways shift of fold axes (cells), so strike lines bend instead of running
    /// dead straight across a terrane.
    bend: Vec<f32>,
    /// Per-cell fold strength in [0, 1]: folds plunge and die out along their axes.
    plunge: Vec<f32>,
    /// Per-cell granite pluton strength in [0, 1].
    pluton: Vec<f32>,
    plate_id: Vec<u16>,
    width: usize,
    cell_m: f32,
}

impl Geology {
    /// Build terranes from the plates already in `grid`. `relief_m` is the expected
    /// height of the highest land, used to size the beds so every world shows several.
    pub fn new(grid: &WorldGrid, seed: u64, relief_m: f32, cell_m: f32) -> Self {
        let mut rng = Rng::from_seed(seed ^ 0x6E01_0617);
        let warp_noise = GradientNoise::new(rng.derive_seed(1));
        let pluton_noise = GradientNoise::new(rng.derive_seed(2));
        let relief = relief_m.max(150.0);

        let mut terranes = Vec::with_capacity(grid.plates.len().max(1));
        for plate in grid.plates.iter() {
            let roll = rng.next_f32();
            let kind = if plate.oceanic {
                // Oceanic crust that ended up above water is mostly lava and pillow basalt,
                // or scraped-up sediments.
                if roll < 0.55 {
                    TerraneKind::Volcanic
                } else {
                    TerraneKind::FoldBelt
                }
            } else if roll < 0.46 {
                TerraneKind::LayerCake
            } else if roll < 0.68 {
                TerraneKind::FoldBelt
            } else if roll < 0.88 {
                TerraneKind::Shield
            } else {
                TerraneKind::Volcanic
            };

            let mut beds = Vec::new();
            let bed = |rng: &mut Rng, lo: f32, hi: f32| relief * rng.range_f32(lo, hi);
            match kind {
                TerraneKind::LayerCake => {
                    // Classic sedimentary cycles. Each cycle repeats with fresh thicknesses
                    // so scarps differ in height.
                    let cycles: &[&[Rock]] = &[
                        &[Rock::Shale, Rock::Sandstone, Rock::Shale, Rock::Limestone],
                        &[Rock::Shale, Rock::Chalk, Rock::Shale, Rock::Sandstone],
                        &[Rock::Sandstone, Rock::Shale, Rock::Sandstone],
                        &[Rock::Shale, Rock::Limestone, Rock::Shale, Rock::Chalk],
                    ];
                    let cycle = cycles[rng.range_usize(0, cycles.len())];
                    for _ in 0..4 {
                        for &r in cycle {
                            let t = match r {
                                Rock::Shale => bed(&mut rng, 0.06, 0.20),
                                Rock::Chalk => bed(&mut rng, 0.10, 0.22),
                                _ => bed(&mut rng, 0.04, 0.12),
                            };
                            beds.push((r, t));
                        }
                    }
                }
                TerraneKind::FoldBelt => {
                    let seq = [
                        Rock::Sandstone,
                        Rock::Shale,
                        Rock::Limestone,
                        Rock::Shale,
                        Rock::Sandstone,
                        Rock::Shale,
                    ];
                    beds.push((Rock::Schist, relief * 1.5));
                    for _ in 0..3 {
                        for &r in &seq {
                            beds.push((r, bed(&mut rng, 0.12, 0.30)));
                        }
                    }
                }
                TerraneKind::Shield => {
                    beds.push((Rock::Schist, relief * 6.0));
                }
                TerraneKind::Volcanic => {
                    beds.push((Rock::Shale, bed(&mut rng, 0.2, 0.5)));
                    for _ in 0..6 {
                        beds.push((Rock::Basalt, bed(&mut rng, 0.08, 0.20)));
                        if rng.next_f32() < 0.5 {
                            beds.push((Rock::Shale, bed(&mut rng, 0.02, 0.05)));
                        }
                    }
                }
            }
            let total: f32 = beds.iter().map(|b| b.1).sum();

            let ang = rng.range_f32(0.0, std::f32::consts::TAU);
            let (dip, fold_amp, fold_wavelength) = match kind {
                TerraneKind::LayerCake => (rng.range_f32(0.002, 0.012), relief * 0.08, 90.0),
                TerraneKind::FoldBelt => (
                    rng.range_f32(0.005, 0.02),
                    relief * rng.range_f32(0.5, 1.0),
                    rng.range_f32(70.0, 140.0),
                ),
                TerraneKind::Shield => (0.0, 0.0, 1.0),
                TerraneKind::Volcanic => (rng.range_f32(0.0, 0.004), relief * 0.04, 120.0),
            };
            // Place the stack so the land surface cuts through its middle beds.
            let offset_m = match kind {
                TerraneKind::FoldBelt => relief * 2.0 + rng.range_f32(0.0, relief * 0.8),
                TerraneKind::Volcanic => relief * 0.2 + rng.range_f32(0.0, relief * 0.2),
                _ => rng.range_f32(relief * 0.2, total * 0.45),
            };
            terranes.push(Terrane {
                kind,
                beds,
                total,
                offset_m,
                dip,
                dip_dir: (ang.dcos(), ang.dsin()),
                fold_amp,
                fold_wavelength,
            });
        }
        if terranes.is_empty() {
            terranes.push(Terrane {
                kind: TerraneKind::Shield,
                beds: vec![(Rock::Granite, relief * 6.0)],
                total: relief * 6.0,
                offset_m: 0.0,
                dip: 0.0,
                dip_dir: (1.0, 0.0),
                fold_amp: 0.0,
                fold_wavelength: 1.0,
            });
        }

        let w = grid.width;
        let h = grid.height;
        let aspect = w as f32 / h as f32;
        let mut warp_m = vec![0.0; grid.len()];
        let mut pluton = vec![0.0; grid.len()];
        let mut bend = vec![0.0; grid.len()];
        let mut plunge = vec![1.0; grid.len()];
        // Plutons are a few kilometres across whatever the map size.
        let pluton_freq = (h as f32 / 60.0).max(1.0);
        for y in 0..h {
            let v = (y as f32 + 0.5) / h as f32;
            for x in 0..w {
                let u = (x as f32 + 0.5) / w as f32;
                let i = y * w + x;
                warp_m[i] =
                    warp_noise.fbm_map(u, v, pluton_freq * 0.35, aspect, 3, 2.0, 0.5, grid.wrap())
                        * relief
                        * 0.5;
                bend[i] = warp_noise.fbm_map(u + 0.53, v + 0.29, pluton_freq * 0.3, aspect, 3, 2.0, 0.5, grid.wrap())
                    * h as f32
                    * 0.25;
                let pl = warp_noise.fbm_map(u + 0.17, v + 0.71, pluton_freq * 0.5, aspect, 2, 2.0, 0.5, grid.wrap());
                plunge[i] = (0.55 + pl * 1.2).clamp(0.1, 1.0);
                let p = pluton_noise.fbm_map(u, v, pluton_freq, aspect, 3, 2.0, 0.5, grid.wrap());
                pluton[i] = ((p - 0.18) / 0.2).clamp(0.0, 1.0);
            }
        }

        // Terrane boundaries are faults and unconformities, not straight Voronoi edges:
        // look up the plate at a wobbling offset so the contacts meander.
        let wob_a = GradientNoise::new(rng.derive_seed(3));
        let wob_b = GradientNoise::new(rng.derive_seed(4));
        let wob_cells = (h as f32 / 24.0).max(3.0);
        let mut plate_id = grid.plate_id.clone();
        for y in 0..h {
            let v = (y as f32 + 0.5) / h as f32;
            for x in 0..w {
                let u = (x as f32 + 0.5) / w as f32;
                let dx = wob_a.fbm_map(u, v, pluton_freq * 0.8, aspect, 4, 2.0, 0.55, grid.wrap());
                let dy = wob_b.fbm_map(u, v, pluton_freq * 0.8, aspect, 4, 2.0, 0.55, grid.wrap());
                let sx = (x as f32 + dx * wob_cells * 2.0).round() as i32;
                let sy = (y as f32 + dy * wob_cells * 2.0).round() as i32;
                if let Some((nx, ny)) = grid.step(0, 0, sx, sy) {
                    plate_id[y * w + x] = grid.plate_id[ny * w + nx];
                }
            }
        }

        Self {
            terranes,
            warp_m,
            bend,
            plunge,
            pluton,
            plate_id,
            width: w,
            cell_m,
        }
    }

    pub fn terrane_kind(&self, i: usize) -> TerraneKind {
        self.terrane(i).kind
    }

    fn terrane(&self, i: usize) -> &Terrane {
        let t = self.plate_id[i] as usize;
        &self.terranes[t.min(self.terranes.len() - 1)]
    }

    /// Whether beds in this cell's terrane lie nearly flat, so soft beds strip off hard
    /// ones to leave benches, mesas and plateaus.
    pub fn flat_lying(&self, i: usize) -> bool {
        let t = self.terrane(i);
        matches!(t.kind, TerraneKind::LayerCake | TerraneKind::Volcanic) && t.dip < 0.008
    }

    /// If the ground at `z` is soft rock lying on a hard bed, the height of that hard
    /// bed's top surface.
    pub fn hard_top_below(&self, i: usize, z: f32) -> Option<f32> {
        let t = self.terrane(i);
        let s = self.stack_height(t, i, z);
        if s <= 0.0 {
            return None;
        }
        let cycle_base = (s / t.total.max(1.0)).floor() * t.total.max(1.0);
        let local = s - cycle_base;
        let mut acc = 0.0;
        let mut prev_hard_top: Option<f32> = None;
        for &(r, th) in &t.beds {
            if local < acc + th {
                // Inside bed `r`. Only soft beds strip.
                if r.erodibility() < 0.8 {
                    return None;
                }
                return prev_hard_top.map(|top| z - (local - top));
            }
            acc += th;
            if r.erodibility() < 0.8 {
                prev_hard_top = Some(acc);
            }
        }
        None
    }

    fn stack_height(&self, t: &Terrane, i: usize, z: f32) -> f32 {
        let x = (i % self.width) as f32;
        let y = (i / self.width) as f32;
        let along = x * t.dip_dir.0 + y * t.dip_dir.1 + self.bend[i] * 0.5;
        let across = -x * t.dip_dir.1 + y * t.dip_dir.0 + self.bend[i];
        let fold = if t.fold_amp > 0.0 {
            (across / t.fold_wavelength * std::f32::consts::TAU).dsin() * t.fold_amp * self.plunge[i]
        } else {
            0.0
        };
        z + t.offset_m + along * t.dip * self.cell_m + fold + self.warp_m[i]
    }

    /// Rock exposed at cell `i` when the ground is at `z` metres.
    pub fn rock_at(&self, i: usize, z: f32) -> Rock {
        let t = self.terrane(i);

        // Shields and fold-belt cores are intruded by granite plutons.
        let pl = self.pluton[i];
        if pl > 0.5 && matches!(t.kind, TerraneKind::Shield | TerraneKind::FoldBelt) {
            return Rock::Granite;
        }

        // Height of this point within the stack, measured up from its base.
        let s = self.stack_height(t, i, z);
        if s <= 0.0 {
            return t.beds[0].0;
        }
        let s = s.rem_euclid(t.total.max(1.0));
        let mut acc = 0.0;
        for &(r, th) in &t.beds {
            acc += th;
            if s < acc {
                return r;
            }
        }
        t.beds[t.beds.len() - 1].0
    }
}
