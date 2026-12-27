//! The ground's stages on the CPU side: each frame places the lattice window over the view,
//! then the GPU expands new lattice points and their look (`cs_expand`, `cs_look`), lights
//! every dab after the shadow map (`cs_light_dab`), and draws the surface mesh into the
//! G-buffer and the shadow map (`vs_lattice`, `vs_lattice_shadow`). The WGSL lives in
//! ground_expand / ground_material / ground_light / ground_surface.wgsl.

use wgpu::util::DeviceExt;

use super::gpu::*;

/// The surface mesh puts a vertex every this many lattice points, in 8x8-quad tiles.
const MESH_STEP: i32 = 4;
/// The least margin round the ground in view (points): the neighbours a dab's light and slope read.
const LEAST_MARGIN: f32 = 12.0;
/// Indices of one 8x8-quad tile.
const TILE_INDICES: u32 = 384;
/// The point store's sides grow in steps of this many lattice points.
const STORE_STEP: i32 = 256;

pub(super) struct Ground {
    surface_pipeline: wgpu::RenderPipeline,
    plants_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    blocks_new_pipeline: wgpu::ComputePipeline,
    blocks_see_pipeline: wgpu::ComputePipeline,
    blocks_work_pipeline: wgpu::ComputePipeline,
    expand_pipeline: wgpu::ComputePipeline,
    look_pipeline: wgpu::ComputePipeline,
    light_pipeline: wgpu::ComputePipeline,
    octave_keep_pipeline: wgpu::ComputePipeline,
    octave_carry_pipeline: wgpu::ComputePipeline,
    tufts_pipeline: wgpu::ComputePipeline,
    surface_bgl: wgpu::BindGroupLayout,
    store_bgl: wgpu::BindGroupLayout,
    octave_bgl: wgpu::BindGroupLayout,
    tufts_bgl: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    /// The tufts in view and their draw (ground_plants.wgsl `Tuft`, `TuftArgs`).
    tufts: wgpu::Buffer,
    tuft_args: wgpu::Buffer,
    tile_ib: wgpu::Buffer,
    /// The lattice point store (ground_expand.wgsl `LatPoint`, 64 bytes) and its sides: slots
    /// are laid out by them, and the buffer has room for at least that many points.
    store: Option<(wgpu::Buffer, [i32; 2])>,
    /// Its blocks (ground_expand.wgsl `Block`) and the lists of those to work on (`BlockWork`).
    blocks: Option<(wgpu::Buffer, wgpu::Buffer)>,
    work_args: wgpu::Buffer,
    /// The points carried over a doubling or halving of the spacing (ground_expand.wgsl
    /// `Kept`): only in the frame it happens.
    kept: Option<wgpu::Buffer>,
    /// How often settlements have changed the ground (from 1; whole numbers that a float holds).
    changes: u32,
    /// The last frame's lattice spacing: `fine` is 2^(octave - 1) m.
    octave: Option<i32>,
    /// Goes up when the store is laid out anew, which leaves every block to be synthesised.
    layout_rev: i32,
    /// Go up when every dab's look, or its light, must be worked out again.
    look_rev: i32,
    light_rev: i32,
    pub spread: GroundSpread,
    /// Frames drawn, and those since the view last moved.
    frame: i32,
    at_rest: i32,
    /// The last frame's window into it.
    window: Option<Window>,
    /// How much ground it had round the picture (m).
    margin: Option<f32>,
}

/// The most points a window holds (~300 MB at 64 bytes each).
const STORE_MAX_POINTS: i64 = 2164 * 2164;
/// The most points the store grows to (~420 MB): room for a window near the most to change its
/// shape, as it does with every bit of pan and turn, without moving every point's slot.
const STORE_ROOM_POINTS: i64 = 2560 * 2560;

/// Frames that work on the ground is spread over while the view moves, block by block: 1 does
/// it all at once, and every frame is then what a still view would show.
#[derive(Clone, Copy)]
pub struct GroundSpread {
    /// A zoom step's synthesis: until its turn a block keeps the last step's points.
    pub synth: i32,
    /// Looks after a zoom or a turn, and their light while the shadow map stays.
    pub look: i32,
    /// Moving water.
    pub water: i32,
}

impl Default for GroundSpread {
    fn default() -> Self {
        Self { synth: 1, look: 1, water: 1 }
    }
}

impl GroundSpread {
    /// For play: a fast move's frames cost about a fifth less, and what they show late (small
    /// streams, finer rock) comes within a few frames. Water moves on every other frame, half its
    /// blocks at a time. The rest of a still view is exact.
    pub const PLAY: Self = Self { synth: 8, look: 8, water: 2 };
}

/// ground_expand.wgsl `Kept`. A quarter of the store's points at most are carried over (92 MB).
const KEPT_BYTES: u64 = 56;
const KEPT_MAX_POINTS: i64 = STORE_ROOM_POINTS / 4;

/// ground_expand.wgsl `Lattice`, and where in it the light and the looks that have to be renewed are.
const UNIFORM_BYTES: usize = 1184;
const RELIGHT_AT: usize = 140;
const RELOOK_AT: usize = 656;

/// Points a block's side holds.
const BLOCK: i32 = 8;
/// ground_expand.wgsl `Block`, and `BlockWork`'s header: three passes' dispatch sizes.
const BLOCK_BYTES: u64 = 48;
const WORK_ARGS_BYTES: u64 = 48;

/// What the ground needs to know about the view.
pub(super) struct GroundView<'a> {
    pub art_px_m: f32,
    pub out: [u32; 2],
    pub reach: GroundReach,
    /// Nothing but the clock changed since the last frame.
    pub still: bool,
    /// All that a dab's look depends on besides its place (zoom, turn, season, settlements) is
    /// as it was in the last frame.
    pub same_look: bool,
    /// Where settlements have changed the ground's look since the last frame (`GroundBox`).
    pub changed: &'a [GroundBox],
}

/// Ground from one corner to the other (world x, z; m).
pub(super) type GroundBox = [[f32; 2]; 2];

/// Art pixel (m) from which no tuft is drawn, and the lattice tufts stand on. Keep in step with
/// ground_plants.wgsl.
const TUFT_PX_MAX_M: f32 = 0.3;
const TUFT_M: f32 = 0.55;
const TUFT_SIDE_MAX: u32 = 360;
const TUFT_BYTES: u64 = 32;

/// Tufts a side of the square round the focus that covers the view.
fn tuft_side(half_width_m: f32) -> u32 {
    ((half_width_m * 3.2 / TUFT_M).ceil() as u32).clamp(8, TUFT_SIDE_MAX)
}

/// The finest art pixel the ground is drawn for (m). Keep in step with frame.wgsl.
const GROUND_PX_MIN_M: f32 = super::DAB_MIN_M;

/// The strip of ground a view can show: a rectangle lying along the line of sight.
#[derive(Clone, Copy, Debug)]
pub(super) struct GroundReach {
    /// World metres (x, z) the strip is measured from.
    pub at: [f32; 2],
    /// Unit direction (x, z) on the ground towards the eye.
    pub toward_eye: [f32; 2],
    /// First and last metre along `toward_eye`.
    pub along: [f32; 2],
    /// Half the strip's width that the screen shows (m).
    pub half_across: f32,
    /// Ground wanted round the strip for shadows cast into view (m): the first thing given up
    /// where the store is too small.
    pub margin: f32,
}

impl GroundReach {
    /// Less what lies beyond the world (sides in m): there is no ground there.
    pub fn within(mut self, world_m: [f32; 2]) -> Self {
        let [dx, dz] = self.toward_eye;
        let corners = [[0.0, 0.0], [world_m[0], 0.0], [0.0, world_m[1]], world_m].map(|c| [c[0] - self.at[0], c[1] - self.at[1]]);
        let along = corners.map(|[x, z]| x * dx + z * dz);
        let across = corners.map(|[x, z]| (z * dx - x * dz).abs());
        let most = |v: [f32; 4]| v.into_iter().fold(f32::MIN, f32::max);
        let first = self.along[0].max(-most(along.map(|a| -a)));
        let last = self.along[1].min(most(along));
        if first < last {
            self.along = [first, last];
        }
        // (Tufts are looked for across the whole of a close view.)
        self.half_across = self.half_across.min(most(across).max(500.0));
        self
    }

    /// Its corners (world m), with what shows up to `beyond` metres outside the picture.
    pub fn corners(&self, beyond: f32) -> [[f32; 2]; 4] {
        let [dx, dz] = self.toward_eye;
        // (As much on screen is up to twice as far along the ground, at our pitch.)
        let [from, to] = [self.along[0] - 2.0 * beyond, self.along[1] + 2.0 * beyond];
        let half = self.half_across + beyond;
        [[from, -half], [from, half], [to, -half], [to, half]].map(|[a, b]| [self.at[0] + dx * a - dz * b, self.at[1] + dz * a + dx * b])
    }
}

/// Where the lattice window lies: its first point, sides, lean and mesh tiles
/// (ground_expand.wgsl `Lattice`, `lat_shift`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Window {
    lo: [i32; 2],
    n: [i32; 2],
    lean: f32,
    /// Rows run along x (the strip lies nearer to x than to z).
    along_x: bool,
    /// The ground wanted, up to half of the window (ground_expand.wgsl `in_strip`): a point on
    /// its axis and the axis' direction (m), then its first and last metre and half its width.
    strip: [f32; 7],
}

impl Window {
    /// Points one mesh tile spans.
    const TILE: i32 = 8 * MESH_STEP;

    /// Points a window has room for that hold `tiles` mesh tiles a side: the mesh's last row
    /// of vertices and a neighbour for its slopes.
    fn side(tiles: i32) -> i32 {
        tiles * Self::TILE + MESH_STEP
    }

    /// The smallest leaning window over `reach` with `margin` metres round it, lattice spacing
    /// `fine`.
    fn over(reach: &GroundReach, margin: f32, fine: f32) -> Window {
        let [dx, dz] = reach.toward_eye;
        let half = reach.half_across + margin;
        let corners: Vec<[f32; 2]> = [reach.along[0] - margin, reach.along[1] + margin]
            .iter()
            .flat_map(|a| [-half, half].map(|b| [(reach.at[0] + dx * a - dz * b) / fine, (reach.at[1] + dz * a + dx * b) / fine]))
            .collect();
        // (Clearly nearer: at 45 degrees, where the camera rests, the last bits would settle it
        // anew each frame, and turning the window over moves every point's slot.)
        let along_x = dx.abs() > dz.abs() * 1.001;
        let (l, c) = if along_x { (0, 1) } else { (1, 0) };
        let full = if along_x { dz / dx } else { dx / dz };
        let span = |f: &dyn Fn(&[f32; 2]) -> f32| {
            corners.iter().map(f).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)))
        };
        let (l0, l1) = span(&|p| p[l]);
        let tiles_l = ((l1 - l0) / Self::TILE as f32).ceil() as i32 + 1;
        // World-fixed starts (whole 8-point blocks), so panning keeps the mesh's vertices.
        let start = |lo: f32, hi: f32, tiles: i32| {
            let slack = (tiles * Self::TILE) as f32 - (hi - lo);
            ((lo - 0.5 * slack) / 8.0).floor() as i32 * 8 - 2
        };
        let lo_l = start(l0, l1, tiles_l);
        let [at, d] = [reach.at, reach.toward_eye];
        let strip = [at[0], at[1], d[0], d[1], reach.along[0] - margin, reach.along[1] + margin, half];
        let mut best: Option<Window> = None;
        for k in 0..=4 {
            let lean = full * k as f32 / 4.0;
            // Across, measured from the leaning rows; a row of tiles shares one shift, so the
            // corners may lie up to a tile's lean off it.
            let (c0, c1) = span(&|p| p[c] - lean * (p[l] - lo_l as f32));
            let off = lean.abs() * Self::TILE as f32 + MESH_STEP as f32;
            let (c0, c1) = (c0 - off, c1 + off);
            let tiles_c = ((c1 - c0) / Self::TILE as f32).ceil() as i32 + 1;
            let mut w = Window { lo: [0; 2], n: [0; 2], lean, along_x, strip };
            w.lo[l] = lo_l;
            w.lo[c] = start(c0, c1, tiles_c);
            w.n[l] = Self::side(tiles_l);
            w.n[c] = Self::side(tiles_c);
            if best.is_none_or(|b| w.points() < b.points()) {
                best = Some(w);
            }
        }
        best.unwrap()
    }

    fn points(&self) -> i64 {
        self.n[0] as i64 * self.n[1] as i64
    }

    /// The blocks to go through to find all of the window's, along its rows and across them
    /// (ground_expand.wgsl `window_block`).
    fn blocks(&self) -> [i32; 2] {
        let (l, c) = if self.along_x { (0, 1) } else { (1, 0) };
        // One row of blocks may straddle two rows of tiles, shifted by one tile's lean.
        let shift = (self.lean.abs() * Self::TILE as f32).ceil() as i32 + MESH_STEP;
        [self.n[l] / BLOCK + 2, (self.n[c] + shift) / BLOCK + 2]
    }

    /// The side of the cells that `moved_cells` marks (m): one covers a block at least, and the 64
    /// of them the window.
    fn cell_m(&self, fine: f32) -> f32 {
        (self.n[0].max(self.n[1]) as f32 * fine / 64.0).max(BLOCK as f32 * fine)
    }

    /// The ground it holds round what the screen shows (m).
    fn margin(&self, reach: &GroundReach) -> f32 {
        self.strip[6] - reach.half_across
    }

    /// This window while the view moves, with its margin grown by at most a share of the whole a
    /// frame from the `last` one (m), and cut to the store's sides where that is enough to `keep`
    /// them. When the spacing doubles there is suddenly room for all of the margin again: that
    /// much ground in one frame is a stutter, and only shadows from out of view want it.
    fn eased(self, reach: &GroundReach, fine: f32, last: f32, frames: i32, keep: Option<[i32; 2]>, max_points: i64) -> Window {
        let least = LEAST_MARGIN * fine;
        let whole = self.margin(reach);
        let margin = whole.min(last + reach.margin / frames as f32).max(least);
        let mut w = self;
        if margin < whole * 0.999 {
            w = Self::over(reach, margin, fine);
            if w.points() > max_points {
                return self;
            }
        }
        let fits = |w: &Window| keep.is_none_or(|n| w.room()[0] <= n[0] && w.room()[1] <= n[1]);
        if fits(&w) || whole <= least * 1.001 {
            return w;
        }
        let narrower = (0..8).rev().map(|k| Self::over(reach, least + (margin - least) * k as f32 / 8.0, fine));
        narrower.into_iter().find(fits).unwrap_or(w)
    }

    /// The store's least sides (x, z) for each of those blocks to have a slot of its own.
    fn room(&self) -> [i32; 2] {
        let [l, c] = self.blocks().map(|n| n * BLOCK);
        if self.along_x { [l, c] } else { [c, l] }
    }

    /// The sides (x, z) of the ring that carries the coarser lattice's points to this window
    /// from one of half its spacing (`doubled`) or twice (ground_expand.wgsl `cs_octave_keep`).
    /// Going out, a big view's window wants more points than the `store` ever held, so the ring
    /// follows the store: every second slot of it, so what it holds never meets.
    fn kept_sides(&self, doubled: bool, store: [i32; 2]) -> [i32; 2] {
        if doubled { store.map(|n| n / 2) } else { self.room().map(|n| n / 2 + 1) }
    }

    /// The window's point `i` (counted from its first): each row starts where the lean puts it
    /// (`lat_shift`, `lat_point_of`).
    #[cfg(not(target_arch = "wasm32"))]
    fn point(&self, i: [i32; 2]) -> [i32; 2] {
        let (l, c) = if self.along_x { (0, 1) } else { (1, 0) };
        let row = (i[l] / Self::TILE) as f32;
        let mut p = [self.lo[0] + i[0], self.lo[1] + i[1]];
        p[c] += MESH_STEP * (self.lean * 8.0 * row).round_ties_even() as i32;
        p
    }

    /// The lattice for a view, within `max_points`: its spacing is 2^(k - 1) m, and `grow` of its
    /// finer points have grown in (0..1). Where a big screen's finer points do not all fit, they
    /// come in later in the zoom; until then the coarser ones, a little larger than an art pixel,
    /// stand alone. No ground in view is ever left out for want of room.
    fn lattice(reach: &GroundReach, art_px_m: f32, max_points: i64) -> (f32, f32, Window) {
        let f = art_px_m.log2();
        let (mut k, mut grow) = (f.ceil(), f.ceil() - f);
        loop {
            let fine = (k - 1.0).exp2();
            let least = Self::over(reach, LEAST_MARGIN * fine, fine).points();
            // From which `grow` on they fit: the view's points go with the square of the zoom.
            // (With a little over, as a window grows by whole tiles.)
            let from = grow + 0.5 * (1.06 * least as f32 / max_points as f32).log2();
            if grow >= from {
                // All in by the end of the octave, though never in under half of one.
                let from = from.max(0.0);
                let span = (1.0 - from).max(0.5);
                return (k, ((grow - from) / span).clamp(0.0, 1.0), Self::place(reach, fine, max_points));
            }
            (k, grow) = (k + 1.0, grow + 1.0);
        }
    }

    /// The window for a view, within `max_points`: with as much margin as there is room for.
    fn place(reach: &GroundReach, fine: f32, max_points: i64) -> Window {
        let whole = Self::over(reach, reach.margin, fine);
        if whole.points() <= max_points {
            return whole;
        }
        let least = LEAST_MARGIN * fine;
        for k in (0..8).rev() {
            let w = Self::over(reach, least + (reach.margin - least).max(0.0) * k as f32 / 8.0, fine);
            if w.points() <= max_points {
                return w;
            }
        }
        // More ground than the store holds: its two ends go, alike.
        let mut r = *reach;
        loop {
            let cut = 0.02 * (r.along[1] - r.along[0]);
            r.along = [r.along[0] + cut, r.along[1] - cut];
            let w = Self::over(&r, least, fine);
            if w.points() <= max_points || r.along[1] - r.along[0] < fine {
                return w;
            }
        }
    }
}

/// The store's sides for a window of sides `want`: the present ones while it fits them, else
/// grown in steps of STORE_STEP, as far as `max_points` allows. `ahead`: how many times as wide
/// the window gets by the end of this zoom octave (new sides mean all of it synthesised anew).
fn store_sides(have: [i32; 2], want: [i32; 2], ahead: f32, max_points: i64) -> [i32; 2] {
    if want[0] <= have[0] && want[1] <= have[1] {
        return have;
    }
    let points = |n: [i32; 2]| n[0] as i64 * n[1] as i64;
    // (The window's sides grow by whole tiles.)
    let up = |by: f32, tiles: i32| {
        want.map(|n| ((n as f32 * by) as i32 + tiles * Window::TILE + STORE_STEP - 1) / STORE_STEP * STORE_STEP)
    };
    // Where not all of that fits: as much more, alike each way, as there is room for.
    let most = (max_points as f32 / points(want).max(1) as f32).sqrt().max(1.0);
    let full = want.map(|n| ((n as f32 * most) as i32 / BLOCK * BLOCK).max(n));
    let wide = up(ahead, 2);
    let step = if points(wide) <= max_points { wide } else { full };
    let grown = [step[0].max(have[0]), step[1].max(have[1])];
    // A strip that turned from one axis to the other needs no square to hold both.
    if points(grown) <= max_points && points(grown) <= 2 * points(step) {
        grown
    } else if points(step) <= max_points {
        step
    } else {
        want
    }
}

/// The cells of ground, 64x64 over and over, that the boxes touch (ground_expand.wgsl
/// `is_marked`).
fn moved_cells(boxes: &[GroundBox], cell: f32) -> [u32; 128] {
    let mut bits = [0u32; 128];
    for &[lo, hi] in boxes {
        let at = |v: f32| (v / cell).floor() as i32;
        // (64 of them are all there are.)
        let last = |a: usize| at(hi[a]).min(at(lo[a]) + 63);
        for j in at(lo[1])..=last(1) {
            for i in at(lo[0])..=last(0) {
                let bit = (j.rem_euclid(64) * 64 + i.rem_euclid(64)) as usize;
                bits[bit / 32] |= 1 << (bit % 32);
            }
        }
    }
    bits
}

/// One frame's bindings for the ground passes.
pub(super) struct GroundFrame {
    surface_bg: wgpu::BindGroup,
    store_bg: wgpu::BindGroup,
    /// Points are carried over from a lattice twice as fine or as coarse, over so many blocks.
    octave: Option<(wgpu::BindGroup, [u32; 2])>,
    /// The sites tufts may stand on, in workgroups a side.
    tufts: Option<(wgpu::BindGroup, u32)>,
    instances: u32,
    groups: [u32; 2],
    still: bool,
}

impl Ground {
    pub fn new(device: &wgpu::Device, scene_bgl: &wgpu::BindGroupLayout, terrain_shader: &wgpu::ShaderModule) -> Self {
        let lattice_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod lattice bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE),
                storage_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
                // The palette, for dabs split along steep faces (ground_surface.wgsl).
                texture_entry(5, wgpu::ShaderStages::FRAGMENT, wgpu::TextureSampleType::Float { filterable: false }),
            ],
        });
        let expand_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod lattice expand bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                texture_entry(5, wgpu::ShaderStages::COMPUTE, wgpu::TextureSampleType::Float { filterable: false }),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage_rw_entry(6),
                storage_rw_entry(7),
            ],
        });
        let expand_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cdlod lattice expand"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cdlod lattice expand layout"),
                bind_group_layouts: &[Some(scene_bgl), Some(&expand_bgl)],
                immediate_size: 0,
            })),
            module: terrain_shader,
            entry_point: Some("cs_expand"),
            compilation_options: Default::default(),
            cache: None,
        });
        let block_pass = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("cdlod lattice blocks layout"),
                    bind_group_layouts: &[Some(scene_bgl), Some(&expand_bgl)],
                    immediate_size: 0,
                })),
                module: terrain_shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let octave_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod lattice octave bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                storage_rw_entry(2),
                storage_rw_entry(6),
                storage_rw_entry(8),
            ],
        });
        let octave_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod lattice octave layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(&octave_bgl)],
            immediate_size: 0,
        });
        let octave_pass = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&octave_layout),
                module: terrain_shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let octave_keep_pipeline = octave_pass("cs_octave_keep");
        let octave_carry_pipeline = octave_pass("cs_octave_carry");
        let tufts_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod ground tufts bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                storage_entry(1, wgpu::ShaderStages::COMPUTE),
                storage_rw_entry(9),
                storage_rw_entry(10),
            ],
        });
        let tufts_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cs_tufts"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cdlod ground tufts layout"),
                bind_group_layouts: &[Some(scene_bgl), Some(&tufts_bgl)],
                immediate_size: 0,
            })),
            module: terrain_shader,
            entry_point: Some("cs_tufts"),
            compilation_options: Default::default(),
            cache: None,
        });
        let tufts = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod ground tufts"),
            size: u64::from(TUFT_SIDE_MAX * TUFT_SIDE_MAX) * TUFT_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
        let tuft_args = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod ground tufts draw"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let blocks_new_pipeline = block_pass("cs_blocks_new");
        let blocks_see_pipeline = block_pass("cs_blocks_see");
        let blocks_work_pipeline = block_pass("cs_blocks_work");
        let work_args = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod lattice work args"),
            size: WORK_ARGS_BYTES,
            usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let look_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cdlod lattice look"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cdlod lattice look layout"),
                bind_group_layouts: &[Some(scene_bgl), Some(&expand_bgl)],
                immediate_size: 0,
            })),
            module: terrain_shader,
            entry_point: Some("cs_look"),
            compilation_options: Default::default(),
            cache: None,
        });
        let light_dab_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cdlod lattice light"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cdlod lattice light layout"),
                bind_group_layouts: &[Some(scene_bgl), Some(&expand_bgl)],
                immediate_size: 0,
            })),
            module: terrain_shader,
            entry_point: Some("cs_light_dab"),
            compilation_options: Default::default(),
            cache: None,
        });
        let lattice_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod lattice layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(&lattice_bgl)],
            immediate_size: 0,
        });
        let lattice_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod lattice pipeline"),
            layout: Some(&lattice_layout),
            vertex: wgpu::VertexState {
                module: terrain_shader,
                entry_point: Some("vs_lattice"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: terrain_shader,
                entry_point: Some("fs_lattice"),
                targets: &gbuf_targets(),
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(depth_state()),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        // What grows on it close up, stood on the same points (ground_plants.wgsl).
        let plants_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod ground plants pipeline"),
            layout: Some(&lattice_layout),
            vertex: wgpu::VertexState {
                module: terrain_shader,
                entry_point: Some("vs_tuft"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: TUFT_BYTES,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: terrain_shader,
                entry_point: Some("fs_tuft"),
                targets: &gbuf_targets(),
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: Some(depth_state()),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        // The ground in the shadow map: the same lattice mesh, seen from the sun.
        let lattice_shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod lattice shadow pipeline"),
            layout: Some(&lattice_layout),
            vertex: wgpu::VertexState {
                module: terrain_shader,
                entry_point: Some("vs_lattice_shadow"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: Some(depth_state()),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let lattice_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod lattice"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // One tile: 9x9 vertices, 8x8 quads split along the (i+1, j)-(i, j+1) diagonal, so
        // colour (i - j) mod 3 gives every triangle one vertex of each colour.
        let mut lat_idx: Vec<u32> = Vec::with_capacity(384);
        for j in 0..8u32 {
            for i in 0..8u32 {
                let v = |a: u32, b: u32| (j + b) * 9 + i + a;
                lat_idx.extend_from_slice(&[v(0, 0), v(1, 0), v(0, 1), v(1, 0), v(1, 1), v(0, 1)]);
            }
        }
        let lattice_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod lattice tile"),
            contents: bytemuck::cast_slice(&lat_idx),
            usage: wgpu::BufferUsages::INDEX,
        });

        Self {
            surface_pipeline: lattice_pipeline,
            plants_pipeline,
            shadow_pipeline: lattice_shadow_pipeline,
            blocks_new_pipeline,
            blocks_see_pipeline,
            blocks_work_pipeline,
            expand_pipeline,
            look_pipeline,
            light_pipeline: light_dab_pipeline,
            octave_keep_pipeline,
            octave_carry_pipeline,
            tufts_pipeline,
            surface_bgl: lattice_bgl,
            store_bgl: expand_bgl,
            octave_bgl,
            tufts_bgl,
            uniform: lattice_buf,
            tufts,
            tuft_args,
            tile_ib: lattice_ib,
            store: None,
            blocks: None,
            work_args,
            kept: None,
            changes: 1,
            octave: None,
            layout_rev: 0,
            look_rev: 0,
            light_rev: 0,
            spread: GroundSpread::default(),
            frame: 0,
            at_rest: 0,
            window: None,
            margin: None,
        }
    }

    /// Drops every synthesised point, so the next frame synthesises the window afresh (a new
    /// world, or new river levels).
    pub fn forget(&mut self) {
        self.drop_store();
        self.margin = None;
    }

    /// Frees the store at once. Dropping the handle is not enough in the browser, which frees a
    /// buffer only when its garbage collector runs: hundreds of MB each, they filled the GPU.
    fn drop_store(&mut self) {
        if let Some((buf, _)) = self.store.take() {
            buf.destroy();
        }
        if let Some((blocks, work)) = self.blocks.take() {
            blocks.destroy();
            work.destroy();
        }
        self.drop_kept();
    }

    fn drop_kept(&mut self) {
        if let Some(buf) = self.kept.take() {
            buf.destroy();
        }
    }

    /// Places the lattice over the ground the view can show (`Window::lattice`)
    /// and makes the frame's bindings.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        v: &GroundView<'_>,
        shadow_view: &wgpu::TextureView,
        shadow_samp: &wgpu::Sampler,
        palette_view: &wgpu::TextureView,
    ) -> GroundFrame {
        // Never past what one storage binding holds (64 B a point).
        let bound = (device.limits().max_storage_buffer_binding_size as i64) / 64;
        // (Whole blocks round a window take a few percent more points than it has.)
        let max_points = STORE_MAX_POINTS.min(bound * 9 / 10);
        let (k, grow, mut win) = Window::lattice(&v.reach, v.art_px_m.max(GROUND_PX_MIN_M), max_points);
        let fine = (k - 1.0).exp2();
        let have = self.store.as_ref().map_or([0; 2], |(_, n)| *n);
        if let (true, Some(last)) = (self.spread.synth > 1, self.margin) {
            // (At rest it gets its whole margin, whatever the store's sides.)
            let keep = (!v.same_look).then_some(have);
            win = win.eased(&v.reach, fine, last, self.spread.synth, keep, max_points);
        }
        self.margin = Some(win.margin(&v.reach));
        let moved = self.window != Some(win);
        self.window = Some(win);
        // The window's sides change with every bit of zoom, so the store has its own. New sides
        // move every slot (each point says which it is, so what is left behind is synthesised
        // again), so they leave it room to spare; only a store that is too small is allocated anew.
        let sides = store_sides(have, win.room(), grow.exp2(), STORE_ROOM_POINTS.min(bound));
        let bytes_wanted = sides[0] as u64 * sides[1] as u64 * 64;
        if self.store.as_ref().is_none_or(|(b, _)| b.size() < bytes_wanted) {
            self.drop_store();
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod lattice points"),
                size: bytes_wanted,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            self.store = Some((buf, sides));
            let of = |label, size, usage| {
                device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
            };
            let n = bytes_wanted / 64 / (BLOCK * BLOCK) as u64;
            self.blocks = Some((
                of("cdlod lattice blocks", n * BLOCK_BYTES, wgpu::BufferUsages::STORAGE),
                of(
                    "cdlod lattice work",
                    WORK_ARGS_BYTES + 3 * n * 8,
                    wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                ),
            ));
        }
        if sides != have {
            self.layout_rev += 1;
        }
        self.drop_kept();
        let octave = k as i32;
        let step = self.octave.replace(octave).map_or(0, |last| octave - last);
        let kept_sides = win.kept_sides(step > 0, have);
        let kept_points = kept_sides[0] as i64 * kept_sides[1] as i64;
        let carries = self.spread.synth > 1 && sides == have && step.abs() == 1 && kept_points <= KEPT_MAX_POINTS.min(bound);
        if carries {
            self.kept = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod lattice kept points"),
                size: kept_points as u64 * KEPT_BYTES,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }));
        }
        self.frame = (self.frame + 1) % (1 << 20);
        self.at_rest = if v.same_look && v.still { self.at_rest + 1 } else { 0 };
        // (Once spread synthesis is all in, looks are worked out from the whole of it.)
        if !v.same_look || (self.settles() && self.at_rest == self.spread.synth + 1) {
            self.look_rev += 1;
        }
        self.light_rev += 1; // unless `keep_light` takes it back
        let (store, held) = self.store.as_mut().unwrap();
        *held = sides;
        let (blocks, work) = self.blocks.as_ref().unwrap();
        let list_room = (blocks.size() / BLOCK_BYTES) as i32;
        let args = [[256u32, 0, 1, 0]; 3];
        queue.write_buffer(work, 0, bytemuck::cast_slice(&args));
        let [along, across] = win.blocks();
        let mut bytes = [0u8; UNIFORM_BYTES];
        bytes[0..16].copy_from_slice(bytemuck::cast_slice(&[win.lo[0], win.lo[1], win.n[0], win.n[1]]));
        bytes[16..32].copy_from_slice(bytemuck::cast_slice(&[fine, k, grow, MESH_STEP as f32]));
        let along_x = if win.along_x { 1.0f32 } else { 0.0 };
        bytes[32..48].copy_from_slice(bytemuck::cast_slice(&[v.out[0] as f32, v.out[1] as f32, win.lean, along_x]));
        bytes[48..64].copy_from_slice(bytemuck::cast_slice(&[sides[0], sides[1], self.look_rev, self.light_rev]));
        let layout = self.layout_rev * 256 + k as i32 + 128;
        bytes[64..80].copy_from_slice(bytemuck::cast_slice(&[layout, along, across, list_room]));
        let s = self.spread;
        bytes[80..96].copy_from_slice(bytemuck::cast_slice(&[self.frame * 2 + moved as i32, s.synth, s.look, s.water]));
        bytes[96..112].copy_from_slice(bytemuck::cast_slice(&[step, kept_sides[0], kept_sides[1], 0]));
        bytes[112..RELIGHT_AT].copy_from_slice(bytemuck::cast_slice(&win.strip));
        let last_changes = self.changes;
        let cell = win.cell_m(fine);
        if !v.changed.is_empty() {
            self.changes = self.changes % (1 << 20) + 1;
            bytes[RELOOK_AT + 16..].copy_from_slice(bytemuck::cast_slice(&moved_cells(v.changed, cell)));
        }
        bytes[RELOOK_AT..RELOOK_AT + 16].copy_from_slice(bytemuck::cast_slice(&[cell, self.changes as f32, last_changes as f32, 0.0]));
        queue.write_buffer(&self.uniform, 0, &bytes);
        let surface_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod lattice bg"),
            layout: &self.surface_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: store.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(palette_view) },
            ],
        });
        let store_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod lattice expand bg"),
            layout: &self.store_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: store.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: blocks.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: work.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(shadow_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(shadow_samp) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(palette_view) },
            ],
        });
        let octave = self.kept.as_ref().map(|kept| {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod lattice octave bg"),
                layout: &self.octave_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: store.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: blocks.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 8, resource: kept.as_entire_binding() },
                ],
            });
            (bg, win.blocks().map(|n| n as u32))
        });
        let tufts = (v.art_px_m < TUFT_PX_MAX_M).then(|| {
            queue.write_buffer(&self.tuft_args, 0, bytemuck::cast_slice(&[6u32, 0, 0, 0]));
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod ground tufts bg"),
                layout: &self.tufts_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: store.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 9, resource: self.tufts.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 10, resource: self.tuft_args.as_entire_binding() },
                ],
            });
            (bg, tuft_side(v.reach.half_across).div_ceil(8))
        });
        GroundFrame {
            surface_bg,
            store_bg,
            octave,
            tufts,
            instances: ((win.n[0] / Window::TILE) * (win.n[1] / Window::TILE)) as u32,
            groups: win.blocks().map(|n| (n as u32).div_ceil(8)),
            still: v.still && (self.spread.synth <= 1 || self.at_rest > self.spread.synth),
        }
    }

    /// Whether what a move spread over frames has just come in: its synthesis, or then the
    /// looks, which the light round them reads. The light, and the shadow map, are made anew.
    pub fn settles(&self) -> bool {
        let s = self.spread;
        (s.synth > 1 || s.look > 1) && (self.at_rest == s.synth + 1 || self.at_rest == s.synth + 1 + s.look)
    }

    /// Lets dabs that keep their look keep their light too: the shadow map is the last frame's,
    /// but for small shadows that moved over `changed`.
    pub fn keep_light(&mut self, queue: &wgpu::Queue, changed: &[GroundBox]) {
        if self.settles() {
            return;
        }
        self.light_rev -= 1;
        queue.write_buffer(&self.uniform, 60, bytemuck::bytes_of(&self.light_rev));
        if let (false, Some(win), Some(fine)) = (changed.is_empty(), &self.window, self.octave.map(|k| (k as f32 - 1.0).exp2())) {
            let cell = win.cell_m(fine);
            let mut bytes = [0u8; RELOOK_AT - RELIGHT_AT];
            bytes[..4].copy_from_slice(bytemuck::bytes_of(&cell));
            bytes[4..].copy_from_slice(bytemuck::cast_slice(&moved_cells(changed, cell)));
            queue.write_buffer(&self.uniform, RELIGHT_AT as u64, &bytes);
        }
    }

    /// Makes the block lists' counts the next pass's dispatch sizes.
    fn hand_on(&self, encoder: &mut wgpu::CommandEncoder) {
        let (_, work) = self.blocks.as_ref().unwrap();
        encoder.copy_buffer_to_buffer(work, 0, &self.work_args, 0, WORK_ARGS_BYTES);
    }

    /// One ground compute pass: `pipelines` over the window's blocks, or (`list`) over the
    /// blocks handed on in that list.
    fn pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_bg: &wgpu::BindGroup,
        f: &GroundFrame,
        pipelines: &[&wgpu::ComputePipeline],
        list: Option<u64>,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let mut cpass = encoder
            .begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("cdlod lattice pass"), timestamp_writes });
        cpass.set_bind_group(0, scene_bg, &[]);
        cpass.set_bind_group(1, &f.store_bg, &[]);
        for p in pipelines {
            cpass.set_pipeline(p);
            match list {
                Some(i) => cpass.dispatch_workgroups_indirect(&self.work_args, 16 * i),
                None => cpass.dispatch_workgroups(f.groups[0], f.groups[1], 1),
            }
        }
    }

    /// Stages 1-2: lattice points that newly entered the window (`cs_expand`), then the look
    /// of each dab that can show (`cs_look`).
    pub fn expand(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_bg: &wgpu::BindGroup,
        f: &GroundFrame,
        expand_times: Option<wgpu::ComputePassTimestampWrites<'_>>,
        look_times: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        // Each timer spans a pass over the window's blocks and the pass over those it hands on.
        type Times<'a> = Option<wgpu::ComputePassTimestampWrites<'a>>;
        fn ends(t: Times<'_>) -> (Times<'_>, Times<'_>) {
            let first = t.clone().map(|t| wgpu::ComputePassTimestampWrites { end_of_pass_write_index: None, ..t });
            (first, t.map(|t| wgpu::ComputePassTimestampWrites { beginning_of_pass_write_index: None, ..t }))
        }
        // A still window has all its points already.
        if !f.still {
            let (mut first, last) = ends(expand_times);
            if let Some((bg, groups)) = &f.octave {
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("cdlod lattice octave pass"),
                    timestamp_writes: first.take(),
                });
                cpass.set_bind_group(0, scene_bg, &[]);
                cpass.set_bind_group(1, bg, &[]);
                for p in [&self.octave_keep_pipeline, &self.octave_carry_pipeline] {
                    cpass.set_pipeline(p);
                    cpass.dispatch_workgroups(groups[0], groups[1], 1);
                }
            }
            self.pass(encoder, scene_bg, f, &[&self.blocks_new_pipeline], None, first);
            self.hand_on(encoder);
            self.pass(encoder, scene_bg, f, &[&self.expand_pipeline], Some(0), last);
        }
        let (first, last) = ends(look_times);
        self.pass(encoder, scene_bg, f, &[&self.blocks_see_pipeline, &self.blocks_work_pipeline], None, first);
        self.hand_on(encoder);
        self.pass(encoder, scene_bg, f, &[&self.look_pipeline], Some(1), last);
    }

    /// Stage 3: light each dab (after the shadow map), and find the tufts on them.
    pub fn light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_bg: &wgpu::BindGroup,
        f: &GroundFrame,
        timestamps: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let mut cpass = encoder
            .begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("cdlod lattice light pass"), timestamp_writes: timestamps });
        cpass.set_bind_group(0, scene_bg, &[]);
        cpass.set_bind_group(1, &f.store_bg, &[]);
        cpass.set_pipeline(&self.light_pipeline);
        cpass.dispatch_workgroups_indirect(&self.work_args, 32);
        if let Some((bg, side)) = &f.tufts {
            cpass.set_bind_group(1, bg, &[]);
            cpass.set_pipeline(&self.tufts_pipeline);
            cpass.dispatch_workgroups(*side, *side, 1);
        }
    }

    /// Stage 4: the surface mesh into the G-buffer (scene group 0 already bound).
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, f: &GroundFrame) {
        pass.set_pipeline(&self.surface_pipeline);
        self.draw_mesh(pass, f);
    }

    /// Grass and flowers standing on the ground just drawn. Close views only: from further off
    /// a tuft is under a few dabs, and the ground's own colour stands for it.
    pub fn draw_plants(&self, pass: &mut wgpu::RenderPass<'_>, f: &GroundFrame) {
        if f.tufts.is_some() {
            pass.set_pipeline(&self.plants_pipeline);
            pass.set_bind_group(1, &f.surface_bg, &[]);
            pass.set_vertex_buffer(0, self.tufts.slice(..));
            pass.draw_indirect(&self.tuft_args, 0);
        }
    }

    /// The same mesh into the shadow map.
    pub fn draw_shadow(&self, pass: &mut wgpu::RenderPass<'_>, f: &GroundFrame) {
        pass.set_pipeline(&self.shadow_pipeline);
        self.draw_mesh(pass, f);
    }

    fn draw_mesh(&self, pass: &mut wgpu::RenderPass<'_>, f: &GroundFrame) {
        pass.set_bind_group(1, &f.surface_bg, &[]);
        pass.set_index_buffer(self.tile_ib.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..TILE_INDICES, 0, 0..f.instances);
    }

    /// Reads back the last frame's window of the point store (`ground_expand.wgsl` `LatPoint`)
    /// for sub-cell evaluation tools. Zero overhead when unused.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn read_store(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Option<Vec<LatPointCpu>>, String> {
        let (Some((store_buf, sides)), Some(win)) = (&self.store, &self.window) else {
            return Ok(None);
        };
        let byte_size = store_buf.size();
        let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod lattice readback"),
            size: byte_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cdlod lattice readback copy"),
        });
        encoder.copy_buffer_to_buffer(store_buf, 0, &read_buf, 0, byte_size);
        queue.submit([encoder.finish()]);

        let slice = read_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("lattice map failed: {e}"))?;

        let data = slice
            .get_mapped_range()
            .map_err(|e| format!("lattice map range failed: {e}"))?;
        let all: &[LatPointCpu] = bytemuck::cast_slice(&data);
        let mut pts = Vec::with_capacity(win.points() as usize);
        for j in 0..win.n[1] {
            for i in 0..win.n[0] {
                let [x, z] = win.point([i, j]);
                pts.push(all[(z.rem_euclid(sides[1]) * sides[0] + x.rem_euclid(sides[0])) as usize]);
            }
        }
        drop(data);
        read_buf.unmap();
        Ok(Some(pts))
    }
}

/// CPU mirror of `ground_expand.wgsl` `LatPoint` (64 bytes, 16-byte aligned).
#[cfg(not(target_arch = "wasm32"))]
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LatPointCpu {
    /// `(bed_m, water_surface_m, signed_bank_dist_m, moisture)`
    pub f0: [f32; 4],
    /// `(flow_x, flow_z, bank_feat, white_plume)`
    pub f1: [f32; 4],
    /// `(cx, cz, spacing_f32_bits, valid_1)`
    pub key: [i32; 4],
    /// Packed rgba8: `pk[0]` = material/albedo, `pk[1]` = normal/surfclass, `pk[2]` = lit colour.
    pub pk: [u32; 4],
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::naga;

    fn holds(w: &Window, p: [i32; 2]) -> bool {
        let (l, c) = if w.along_x { (0, 1) } else { (1, 0) };
        let mut first = [0; 2];
        first[l] = p[l] - w.lo[l];
        (0..w.n[l]).contains(&first[l]) && (0..w.n[c]).contains(&(p[c] - w.point(first)[c]))
    }

    fn reach(yaw_deg: f32, along: [f32; 2]) -> GroundReach {
        let (s, c) = yaw_deg.to_radians().sin_cos();
        GroundReach { at: [12_345.0, 6_789.0], toward_eye: [s, c], along, half_across: 70.0, margin: 40.0 }
    }

    /// The window holds every point of the strip it is laid over, at any turn, and a long
    /// strip costs about its own area, not the square round it.
    #[test]
    fn the_window_covers_the_strip_at_any_turn() {
        for yaw in (0..360).step_by(15) {
            for (along, fine) in [([-90.0, 90.0], 0.25), ([-500.0, 300.0], 0.25), ([-60.0, 900.0], 0.5)] {
                let r = reach(yaw as f32, along);
                let w = Window::over(&r, 10.0, fine);
                for i in 0..=40 {
                    for j in 0..=40 {
                        let a = along[0] - 10.0 + (along[1] - along[0] + 20.0) * i as f32 / 40.0;
                        let b = -80.0 + 160.0 * j as f32 / 40.0;
                        let x = (r.at[0] + r.toward_eye[0] * a - r.toward_eye[1] * b) / fine;
                        let z = (r.at[1] + r.toward_eye[1] * a + r.toward_eye[0] * b) / fine;
                        assert!(holds(&w, [x.round() as i32, z.round() as i32]), "yaw {yaw} along {a} across {b}: {w:?}");
                    }
                }
                let strip = (along[1] - along[0] + 20.0) * 160.0 / (fine * fine);
                assert!((w.points() as f32) < strip * 2.6, "yaw {yaw}: {} points for a strip of {strip}", w.points());
            }
        }
    }

    /// However long the strip, the window stays inside the store, and gives up its margin
    /// before any ground that shows.
    #[test]
    fn the_window_fits_the_store() {
        let max = 2_000_000;
        for yaw in (0..360).step_by(15) {
            for len in [100.0, 500.0, 900.0, 4_000.0] {
                let w = Window::place(&reach(yaw as f32, [-len * 0.5, len * 0.5]), 0.25, max);
                assert!(w.points() <= max, "yaw {yaw}, {len} m: {w:?}");
            }
        }
    }

    /// Close zooms down a mountainside: the longest strips a view meets still fit whole.
    #[test]
    fn a_long_steep_view_fits_whole() {
        for yaw in (0..360).step_by(45) {
            let r = GroundReach { half_across: 40.0, ..reach(yaw as f32, [-520.0, 80.0]) };
            let w = Window::over(&r, 12.0 * 0.125, 0.125);
            assert!(w.points() <= STORE_MAX_POINTS, "yaw {yaw}: {} points", w.points());
        }
    }

    /// Panning and zooming keep the store's sides, so points already synthesised hold.
    #[test]
    fn panning_and_zooming_keep_the_store() {
        let mut r = reach(45.0, [-120.0, 110.0]);
        let first = store_sides([0; 2], Window::place(&r, 0.25, STORE_MAX_POINTS).room(), 1.2, STORE_ROOM_POINTS);
        for k in 0..50 {
            r.at[0] += 3.7;
            r.along[1] = 110.0 - k as f32;
            r.half_across = 70.0 - k as f32 * 0.5;
            assert_eq!(store_sides(first, Window::place(&r, 0.25, STORE_MAX_POINTS).room(), 1.2, STORE_ROOM_POINTS), first);
        }
    }

    /// Zooming out from anywhere in an octave to its end needs no new sides on the way.
    #[test]
    fn zooming_out_an_octave_keeps_the_store() {
        for from in [1.0f32, 1.3, 1.7] {
            let window = |zoom: f32| {
                let mut r = reach(45.0, [-60.0 * zoom, 55.0 * zoom]);
                r.half_across = 45.0 * zoom;
                r.margin = 30.0 * zoom;
                Window::place(&r, 0.25, STORE_MAX_POINTS).room()
            };
            let first = store_sides([0; 2], window(from), 2.0 / from, STORE_ROOM_POINTS);
            for k in 0..=20 {
                let zoom = from + (2.0 - from) * k as f32 / 20.0;
                assert_eq!(store_sides(first, window(zoom), 2.0 / zoom, STORE_ROOM_POINTS), first, "from {from} to {zoom}");
            }
        }
    }

    /// The coarser points that a finer window's blocks are carried over from share no slots.
    #[test]
    fn kept_points_have_slots_of_their_own() {
        for yaw in (0..360).step_by(15) {
            let w = Window::place(&reach(yaw as f32, [-150.0, 60.0]), 0.5, STORE_MAX_POINTS);
            let blocks: std::collections::HashSet<[i32; 2]> = (0..w.n[1])
                .flat_map(|j| (0..w.n[0]).map(move |i| [i, j]))
                .map(|i| w.point(i).map(|c| c.div_euclid(BLOCK)))
                .collect();
            let have = w.kept_sides(false, w.room());
            let mut slots = std::collections::HashMap::new();
            for b in &blocks {
                for i in 0..25 {
                    let c = [b[0] * 4 + i % 5, b[1] * 4 + i / 5];
                    let slot = [c[0].rem_euclid(have[0]), c[1].rem_euclid(have[1])];
                    assert_eq!(*slots.entry(slot).or_insert(c), c, "yaw {yaw}");
                }
            }
        }
    }

    /// Any screen's points can be carried over, both ways.
    #[test]
    fn big_screens_carry_their_points_over_too() {
        for [w, h] in [[1390.0f32, 1606.0], [2816.0, 1762.0], [3840.0, 2160.0]] {
            for yaw in (0..360).step_by(15) {
                let half = w / 6.0;
                let level = half * h / w / 0.588 + 22.0;
                let mut r = reach(yaw as f32, [-level, level]);
                r.half_across = half;
                r.margin = 0.25 * half + 24.0;
                let window = |fine| Window::place(&r, fine, STORE_MAX_POINTS);
                let store = store_sides([0; 2], window(0.5).room(), 1.0, STORE_ROOM_POINTS);
                assert!(store.iter().all(|n| n % 2 == 0));
                for kept in [window(1.0).kept_sides(true, store), window(0.5).kept_sides(false, store)] {
                    assert!(kept[0] as i64 * kept[1] as i64 <= KEPT_MAX_POINTS, "{w}x{h}, yaw {yaw}: {kept:?}");
                }
            }
        }
    }

    /// Every cell under a box is marked, and nothing far from it.
    #[test]
    fn moved_shadows_mark_the_ground_they_touch() {
        let bits = moved_cells(&[[[-13.0, 997.0], [-7.0, 1003.0]]], 4.0);
        let marked = |x: f32, z: f32| {
            let c = [x, z].map(|v| ((v / 4.0).floor() as i32).rem_euclid(64));
            let bit = (c[1] * 64 + c[0]) as usize;
            bits[bit / 32] >> (bit % 32) & 1 == 1
        };
        assert!(marked(-10.0, 1000.0) && marked(-12.9, 1000.0) && marked(-10.0, 1002.9));
        assert!(!marked(10.0, 1000.0) && !marked(-10.0, 1020.0));
        assert_eq!(moved_cells(&[], 4.0), [0; 128]);
        assert_eq!(moved_cells(&[[[-1e6, -1e6], [1e6, 1e6]]], 4.0), [u32::MAX; 128]);
    }

    #[test]
    fn the_shader_finds_what_has_changed_where_it_is_written() {
        let m = naga::front::wgsl::parse_str(super::super::shaders::TERRAIN).unwrap();
        let lattice = m.types.iter().find(|(_, t)| t.name.as_deref() == Some("Lattice")).unwrap().1;
        let naga::TypeInner::Struct { members, span } = &lattice.inner else { panic!() };
        let at = |name: &str| members.iter().find(|m| m.name.as_deref() == Some(name)).unwrap().offset as usize;
        assert_eq!((at("i") + 12, at("j"), *span as usize), (RELIGHT_AT, RELOOK_AT, UNIFORM_BYTES));
    }

    /// Trimming a view to the world loses none of the world.
    #[test]
    fn a_reach_within_the_world_keeps_its_ground() {
        let world = [6_000.0, 4_000.0];
        for yaw in (0..360).step_by(15) {
            let mut r = reach(yaw as f32, [-20_000.0, 20_000.0]);
            (r.at, r.half_across) = ([5_000.0, 700.0], 20_000.0);
            let r = r.within(world);
            assert!(r.along[1] - r.along[0] < 7_300.0);
            for c in [[0.0, 0.0], [6_000.0, 0.0], [0.0, 4_000.0], world] {
                let [x, z] = [c[0] - r.at[0], c[1] - r.at[1]];
                let [dx, dz] = r.toward_eye;
                let (a, b) = (x * dx + z * dz, (z * dx - x * dz).abs());
                assert!(a >= r.along[0] - 1.0 && a <= r.along[1] + 1.0 && b <= r.half_across + 1.0, "yaw {yaw}");
            }
        }
    }

    /// Every screen shows all of its ground at every zoom, whatever the store holds, and the
    /// finer points come and go at nothing.
    #[test]
    fn no_ground_in_view_is_left_out() {
        for max_points in [STORE_MAX_POINTS, (128 << 20) / 64 * 9 / 10] {
            for [w, h] in [[960.0f32, 600.0], [1390.0, 1606.0], [2816.0, 1762.0], [3840.0, 2160.0]] {
                let mut last: Option<(f32, f32)> = None;
                for i in 0..480 {
                    let half = crate::view::MIN_HALF_W_M * (i as f32 / 48.0).exp2();
                    let dab = super::super::dab_px(half, w as u32) as f32;
                    let level = half * h / w / 0.588 + 12.0;
                    let mut r = reach([0.0, 20.0, 45.0][i % 3 * usize::from(i % 7 == 0)], [-level, level * 1.1]);
                    r.half_across = half;
                    r.margin = 0.25 * half + 24.0;
                    let (k, grow, win) = Window::lattice(&r, half * 2.0 * dab / w, max_points);
                    let [first, end, across] = [win.strip[4], win.strip[5], win.strip[6]];
                    assert!(first <= -level && end >= level * 1.1 && across >= half, "{w}x{h}, {half} m: {:?}", win.strip);
                    assert!(win.points() <= max_points && (0.0..=1.0).contains(&grow));
                    if let Some((k0, g0)) = last.filter(|_| i % 7 > 1) {
                        // (A step of the zoom is 1/48 octave.)
                        let jump = if k == k0 { (grow - g0).abs() } else { g0 + (1.0 - grow) };
                        assert!(jump < 0.3 && k >= k0, "{w}x{h}, {half} m: {k0} {g0} to {k} {grow}");
                    }
                    last = Some((k, grow));
                }
            }
        }
    }

    /// A zoom takes in the margin that a doubled spacing makes room for bit by bit, never at the
    /// cost of ground in view, and has all of it a few frames after it stops.
    #[test]
    fn a_zoom_step_brings_its_margin_in_bit_by_bit() {
        const FRAMES: i32 = 8;
        for max_points in [STORE_MAX_POINTS, (128 << 20) / 64 * 9 / 10] {
            for yaw in [0.0, 20.0, 45.0] {
                let view = |zoom: f32| {
                    let half = 70.0 * zoom;
                    let level = half * 1762.0 / 2816.0 / 0.588 + 12.0;
                    let mut r = reach(yaw, [-level, level * 1.1]);
                    (r.half_across, r.margin) = (half, 0.25 * half + 24.0);
                    let (k, _, whole) = Window::lattice(&r, half * 6.0 / 2816.0, max_points);
                    (r, (k - 1.0).exp2(), whole)
                };
                let (r, _, first) = view(1.0);
                let mut last = first.margin(&r);
                let mut jumps = 0;
                for i in 1..160 {
                    let (r, fine, whole) = view((i as f32 / 20.0).exp2());
                    let w = whole.eased(&r, fine, last, FRAMES, None, max_points);
                    assert!(w.points() <= max_points && w.strip[6] >= r.half_across);
                    assert!(w.strip[4] <= r.along[0] && w.strip[5] >= r.along[1]);
                    let most = r.margin / FRAMES as f32;
                    assert!(w.margin(&r) <= (last + most * 1.01).max(LEAST_MARGIN * fine * 1.01), "yaw {yaw}, frame {i}");
                    jumps += i32::from(whole.margin(&r) > last + 4.0 * most);
                    last = w.margin(&r);
                }
                assert!(jumps > 3, "yaw {yaw}: no step to ease");
                let (r, fine, whole) = view(200.0);
                let mut last = LEAST_MARGIN * fine;
                for _ in 0..FRAMES {
                    last = whole.eased(&r, fine, last, FRAMES, None, max_points).margin(&r);
                }
                assert_eq!(whole.eased(&r, fine, last, FRAMES, None, max_points), whole);
            }
        }
    }

    /// A window near the most a store holds gives up margin before it moves every point's slot.
    #[test]
    fn a_moving_window_keeps_to_the_store() {
        let mut r = reach(45.0, [-150.0, 150.0]);
        r.margin = 60.0;
        let whole = Window::place(&r, 0.25, STORE_MAX_POINTS);
        let have = whole.room().map(|n| n - 8 * BLOCK);
        let w = whole.eased(&r, 0.25, r.margin, 8, Some(have), STORE_MAX_POINTS);
        assert!(w.room()[0] <= have[0] && w.room()[1] <= have[1] && w.margin(&r) >= LEAST_MARGIN * 0.25);
        assert_eq!(whole.eased(&r, 0.25, r.margin, 8, None, STORE_MAX_POINTS), whole);
    }

    /// The store holds any window at once: no two of its points share a slot.
    #[test]
    fn window_points_have_slots_of_their_own() {
        let mut have = [0; 2];
        for yaw in (0..360).step_by(15) {
            let w = Window::place(&reach(yaw as f32, [-150.0, 60.0]), 0.5, STORE_MAX_POINTS);
            have = store_sides(have, w.room(), 1.2, STORE_ROOM_POINTS);
            assert!(have[0] as i64 * have[1] as i64 <= STORE_ROOM_POINTS);
            let mut taken = vec![false; (have[0] * have[1]) as usize];
            for j in 0..w.n[1] {
                for i in 0..w.n[0] {
                    let [x, z] = w.point([i, j]);
                    let slot = (z.rem_euclid(have[1]) * have[0] + x.rem_euclid(have[0])) as usize;
                    assert!(!std::mem::replace(&mut taken[slot], true), "yaw {yaw}: slot {slot} twice");
                }
            }
        }
    }
}
