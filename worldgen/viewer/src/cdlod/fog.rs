//! Fog of the unknown: what the player has seen of the world, and the pass that draws the bank
//! over the rest.
//!
//! The renderer is given a `Vision` (each cell unknown, remembered or in sight) and nothing
//! else; who sees what is the game's to decide. From it this module keeps one texel per cell
//! (vision.wgsl `vision_map`): signed distances to the edges of the known and of the seen, and
//! the height the fog lies on. Within `HINT_M` of known land that is the broad lie of the real
//! ground, so mountain tops stand out of the bank as hints; further out it is guessed from known
//! land alone, so the bank's shape says nothing about what is under it. Changes roll out over a second or two: the
//! distances ease towards their new values, which moves the fog's edge across the ground.
//!
//! The bank is traced at one sample per art pixel into its own target (fog.wgsl `fs_fog`), and
//! the light pass lays it over the picture by depth. The look is in `art/fog.wgsl`.

use super::*;

/// What a player knows of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Sight {
    /// Never seen.
    Unknown = 0,
    /// Seen before, out of sight now.
    Remembered = 1,
    /// Seen now.
    Seen = 2,
}

/// What a player knows of the whole world, cell by cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vision {
    pub width: usize,
    pub height: usize,
    pub cells: Vec<Sight>,
}

impl Vision {
    pub fn unknown(width: usize, height: usize) -> Self {
        Self { width, height, cells: vec![Sight::Unknown; width * height] }
    }

    /// Nobody is looking any more: what was in sight is now remembered.
    pub fn look_away(&mut self) {
        for c in &mut self.cells {
            if *c == Sight::Seen {
                *c = Sight::Remembered;
            }
        }
    }

    /// Cells whose centre lies within `r` cells of (x, y) are now at least `sight`.
    pub fn reveal(&mut self, x: f64, y: f64, r: f64, sight: Sight) {
        let span = |c: f64, n: usize| {
            let lo = (c - r).floor().max(0.0) as usize;
            let hi = ((c + r).ceil().max(0.0) as usize).min(n);
            lo.min(hi)..hi
        };
        for cy in span(y, self.height) {
            for cx in span(x, self.width) {
                let (dx, dy) = (cx as f64 + 0.5 - x, cy as f64 + 0.5 - y);
                if dx * dx + dy * dy <= r * r {
                    let c = &mut self.cells[cy * self.width + cx];
                    *c = (*c).max(sight);
                }
            }
        }
    }

    /// Run lengths along the rows, "<n><u|r|s>" each, for view dumps.
    pub fn to_runs(&self) -> String {
        self.cells
            .chunk_by(|a, b| a == b)
            .map(|run| {
                let c = match run[0] {
                    Sight::Unknown => 'u',
                    Sight::Remembered => 'r',
                    Sight::Seen => 's',
                };
                format!("{}{c}", run.len())
            })
            .collect()
    }

    /// Reads `to_runs` back; `None` unless the runs fill the map exactly.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_runs(width: usize, height: usize, runs: &str) -> Option<Self> {
        let mut cells = Vec::with_capacity(width * height);
        let mut n = 0usize;
        for ch in runs.chars() {
            let sight = match ch {
                '0'..='9' => {
                    n = n.checked_mul(10)?.checked_add(ch as usize - '0' as usize)?;
                    continue;
                }
                'u' => Sight::Unknown,
                'r' => Sight::Remembered,
                's' => Sight::Seen,
                _ => return None,
            };
            if cells.len() + n > width * height {
                return None;
            }
            cells.resize(cells.len() + n, sight);
            n = 0;
        }
        (cells.len() == width * height && n == 0).then_some(Self { width, height, cells })
    }
}

/// Distances past this (m) don't change the look, so they are held here.
const FAR_M: f32 = 6000.0;
/// How fast a revealed edge rolls back over the ground (m/s).
const ROLL_M_S: f32 = 700.0;
/// The fog's top stands at most this far over the height it lies on (m): the body and every
/// octave of heaps at its tallest (art/fog.wgsl).
const FOG_TOP_M: f32 = 1100.0;
/// Land this far into the unknown (m) still hints at itself (vision.wgsl `HINT_M`).
const HINT_M: f32 = 3000.0;
/// And its search ends this far under the lowest.
const FOG_UNDER_M: f32 = 120.0;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct FogUniform {
    grid: [f32; 4],
    top: [f32; 4],
}

type Texel = [f32; 4];

pub struct Fog {
    /// What the player knows, as last given; `None`: no fog.
    vision: Option<Vision>,
    /// Texels wanted, and as drawn now (easing towards them).
    goal: Vec<Texel>,
    shown: Vec<Texel>,
    size: [u32; 2],
    moving: bool,
    last_time_s: f32,
    span_y: [f32; 2],
    tex: wgpu::Texture,
    pub vision_view: wgpu::TextureView,
    pub buf: wgpu::Buffer,
    bgl: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    target: Option<([u32; 2], wgpu::TextureView)>,
}

impl Fog {
    pub fn new(device: &wgpu::Device, light_shader: &wgpu::ShaderModule) -> Self {
        let frag = wgpu::ShaderStages::FRAGMENT;
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod fog bgl"),
            entries: &[
                uniform_entry(0, frag),
                texture_entry(16, frag, wgpu::TextureSampleType::Float { filterable: false }),
                uniform_entry(15, frag),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod fog layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod fog pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: light_shader,
                entry_point: Some("vs_fog"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: light_shader,
                entry_point: Some("fs_fog"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba32Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        // One texel of zeros until there is fog: w = 0 is off.
        let tex = vision_texture(device, [1, 1]);
        Self {
            vision: None,
            goal: Vec::new(),
            shown: Vec::new(),
            size: [1, 1],
            moving: false,
            last_time_s: 0.0,
            span_y: [0.0; 2],
            vision_view: tex.create_view(&Default::default()),
            tex,
            buf: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod fog uniform"),
                size: std::mem::size_of::<FogUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            bgl,
            pipeline,
            target: None,
        }
    }

    pub fn vision(&self) -> Option<&Vision> {
        self.vision.as_ref()
    }

    /// True once every revealed edge has finished moving.
    pub fn at_rest(&self) -> bool {
        !self.moving
    }

    /// Is this place (world m) one the player has never seen?
    pub fn hides(&self, p: glam::DVec2, cell_m: f64) -> bool {
        self.vision.as_ref().is_some_and(|v| {
            let at = |c: f64, n: usize| ((c / cell_m).max(0.0) as usize).min(n - 1);
            v.cells[at(p.y, v.height) * v.width + at(p.x, v.width)] == Sight::Unknown
        })
    }

    pub fn is_on(&self) -> bool {
        self.vision.is_some()
    }

    /// Takes what the player knows now. The first map shows at once; later changes roll out.
    /// `ground` is each cell's surface (m, as drawn). Returns true if anything changed.
    pub fn set(&mut self, device: &wgpu::Device, vision: Option<&Vision>, ground: &[f32], cell_m: f32) -> bool {
        if self.vision.as_ref() == vision {
            return false;
        }
        let Some(v) = vision.filter(|v| v.cells.len() == ground.len() && !ground.is_empty()) else {
            let was_on = self.vision.take().is_some();
            self.size = [1, 1];
            self.tex = vision_texture(device, self.size);
            self.vision_view = self.tex.create_view(&Default::default());
            self.goal.clear();
            self.shown.clear();
            return was_on;
        };
        self.goal = texels(v, ground, cell_m);
        let size = [v.width as u32, v.height as u32];
        if self.vision.is_none() || self.size != size {
            self.size = size;
            self.tex = vision_texture(device, size);
            self.vision_view = self.tex.create_view(&Default::default());
            self.shown = self.goal.clone();
        }
        self.moving = true;
        self.vision = Some(v.clone());
        true
    }

    /// Moves the edges on to `time_s` and readies the frame's uniform and target. Returns true
    /// while the known land is still changing on screen.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, f: &FogFrame) -> bool {
        let dt = (f.time_s - self.last_time_s).clamp(0.0, 0.1);
        self.last_time_s = f.time_s;
        let changed = self.moving && self.is_on();
        if changed {
            let ease = 1.0 - (-2.5 * dt).exp();
            let step = ROLL_M_S * dt;
            let mut left = false;
            for (s, g) in self.shown.iter_mut().zip(&self.goal) {
                for a in 0..2 {
                    s[a] += (g[a] - s[a]).clamp(-step, step);
                    left |= s[a] != g[a];
                }
                s[2] += (g[2] - s[2]) * ease;
                if (g[2] - s[2]).abs() < 0.05 {
                    s[2] = g[2];
                }
                left |= s[2] != g[2];
            }
            self.moving = left;
            let (lo, hi) = self
                .shown
                .iter()
                .fold((f32::MAX, f32::MIN), |(lo, hi), s| (lo.min(s[2]), hi.max(s[2])));
            self.span_y = [lo, hi];
            queue.write_texture(
                self.tex.as_image_copy(),
                bytemuck::cast_slice(&self.shown),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.size[0] * 16),
                    rows_per_image: Some(self.size[1]),
                },
                wgpu::Extent3d { width: self.size[0], height: self.size[1], depth_or_array_layers: 1 },
            );
        }
        // The grid of fog dabs is pinned to the world's origin, so it pans with the land.
        let side = ART_SCALE as f32;
        let phase = |v: f64| (v.rem_euclid(f64::from(side))) as f32 - side;
        let u = FogUniform {
            grid: [phase(f.world_origin_px[0]), phase(f.world_origin_px[1]), side, f.time_s],
            top: [
                self.span_y[1] + FOG_TOP_M,
                self.span_y[0] - FOG_UNDER_M,
                2.0 / f.out[0] as f32,
                2.0 / f.out[1] as f32,
            ],
        };
        queue.write_buffer(&self.buf, 0, bytemuck::bytes_of(&u));
        // Room for the grid's phase on both sides; a texel while there is no fog.
        let want = if self.is_on() { f.out.map(|n| n.div_ceil(ART_SCALE) + 2) } else { [1, 1] };
        if self.target.as_ref().is_none_or(|(s, _)| *s != want) {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("cdlod fog"),
                size: wgpu::Extent3d { width: want[0], height: want[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.target = Some((want, tex.create_view(&Default::default())));
        }
        changed
    }

    /// The traced bank, for the light pass (after `prepare`).
    pub fn target(&self) -> &wgpu::TextureView {
        &self.target.as_ref().expect("prepare makes the target").1
    }

    pub fn draw(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame_buf: &wgpu::Buffer,
        times: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        if !self.is_on() {
            return;
        }
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod fog bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 16, resource: wgpu::BindingResource::TextureView(&self.vision_view) },
                wgpu::BindGroupEntry { binding: 15, resource: self.buf.as_entire_binding() },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cdlod fog pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: self.target(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: times,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }
}

pub struct FogFrame {
    pub time_s: f32,
    pub out: [u32; 2],
    /// Where the world's origin lands on screen (pixels, right and down).
    pub world_origin_px: [f64; 2],
}

fn vision_texture(device: &wgpu::Device, size: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cdlod vision map"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// The vision map: see vision.wgsl.
fn texels(v: &Vision, ground: &[f32], cell_m: f32) -> Vec<Texel> {
    let (w, h) = (v.width, v.height);
    let known: Vec<bool> = v.cells.iter().map(|c| *c != Sight::Unknown).collect();
    let seen: Vec<bool> = v.cells.iter().map(|c| *c == Sight::Seen).collect();
    let unknown_d = signed_distance(&known, w, h, cell_m);
    let unseen_d = signed_distance(&seen, w, h, cell_m);
    // Fog finds its own level: it lies on the valley floors, so mountain tops stand out of it. Past `HINT_M` the ground is a guess from known land and hints at nothing.
    let guess = guess_heights(&known, ground, w, h);
    let hinted: Vec<f32> =
        (0..w * h).map(|i| if unknown_d[i] < HINT_M { ground[i] } else { guess[i] }).collect();
    let broad = blurred(&floors(&hinted, w, h), w, h);
    (0..w * h).map(|i| [unknown_d[i], unseen_d[i], broad[i], 1.0]).collect()
}

/// The lowest ground within a valley's reach of each cell.
fn floors(v: &[f32], w: usize, h: usize) -> Vec<f32> {
    const R: usize = 8;
    let lowest = |line: &[f32], i: usize| {
        line[i.saturating_sub(R)..(i + R + 1).min(line.len())].iter().copied().fold(f32::MAX, f32::min)
    };
    let mut rows = Vec::with_capacity(w * h);
    for row in v.chunks_exact(w) {
        rows.extend((0..w).map(|x| lowest(row, x)));
    }
    let mut out = vec![0.0; w * h];
    for x in 0..w {
        let col: Vec<f32> = (0..h).map(|y| rows[y * w + x]).collect();
        for y in 0..h {
            out[y * w + x] = lowest(&col, y);
        }
    }
    out
}

/// Each cell's mean over the cells round it, weighted towards it (three box passes).
fn blurred(v: &[f32], w: usize, h: usize) -> Vec<f32> {
    const R: usize = 5;
    let mut v = v.to_vec();
    let mut line = Vec::new();
    let mut pass = |v: &mut [f32], start: usize, stride: usize, n: usize| {
        line.clear();
        line.extend((0..n).map(|i| v[start + i * stride]));
        for i in 0..n {
            let sum: f32 = (0..=2 * R).map(|k| line[(i + k).saturating_sub(R).min(n - 1)]).sum();
            v[start + i * stride] = sum / (2 * R + 1) as f32;
        }
    };
    for _ in 0..3 {
        for y in 0..h {
            pass(&mut v, y * w, 1, w);
        }
        for x in 0..w {
            pass(&mut v, x, w, h);
        }
    }
    v
}

/// Metres from each cell's centre to the edge of the `inside` cells: negative inside.
fn signed_distance(inside: &[bool], w: usize, h: usize, cell_m: f32) -> Vec<f32> {
    let outside: Vec<bool> = inside.iter().map(|b| !b).collect();
    let to_in = distance_sq(inside, w, h);
    let to_out = distance_sq(&outside, w, h);
    to_in
        .iter()
        .zip(&to_out)
        .map(|(a, b)| {
            let cells = if *a > 0.0 { a.sqrt() - 0.5 } else { 0.5 - b.sqrt() };
            (cells * cell_m).clamp(-FAR_M, FAR_M)
        })
        .collect()
}

/// Squared distance (cells) from each cell to the nearest set one (Felzenszwalb and
/// Huttenlocher: a lower envelope of parabolas along rows, then columns).
fn distance_sq(set: &[bool], w: usize, h: usize) -> Vec<f32> {
    const NONE: f32 = 1.0e9;
    let mut d: Vec<f32> = set.iter().map(|s| if *s { 0.0 } else { NONE }).collect();
    let n = w.max(h);
    let (mut f, mut at, mut from) = (vec![0.0f32; n], vec![0usize; n], vec![0.0f32; n + 1]);
    let mut line = |d: &mut [f32], start: usize, stride: usize, len: usize| {
        for i in 0..len {
            f[i] = d[start + i * stride];
        }
        let mut k = 0;
        at[0] = 0;
        from[0] = f32::MIN;
        from[1] = f32::MAX;
        for q in 1..len {
            loop {
                let p = at[k];
                let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2 * (q - p)) as f32;
                if s <= from[k] && k > 0 {
                    k -= 1;
                    continue;
                }
                if s > from[k] {
                    k += 1;
                }
                at[k] = q;
                from[k] = if k == 0 { f32::MIN } else { s };
                from[k + 1] = f32::MAX;
                break;
            }
        }
        k = 0;
        for i in 0..len {
            while from[k + 1] < i as f32 {
                k += 1;
            }
            let off = i as f32 - at[k] as f32;
            d[start + i * stride] = off * off + f[at[k]];
        }
    };
    for y in 0..h {
        line(&mut d, y * w, 1, w);
    }
    for x in 0..w {
        line(&mut d, x, w, h);
    }
    d
}

/// The known cells' heights carried smoothly out over the unknown: averaged down a pyramid from
/// known cells alone, then filled back up where nothing is known, and smoothed there.
fn guess_heights(known: &[bool], ground: &[f32], w: usize, h: usize) -> Vec<f32> {
    struct Level {
        w: usize,
        h: usize,
        /// Sum of known heights, and how many.
        sum: Vec<(f32, f32)>,
    }
    let mut levels = vec![Level {
        w,
        h,
        sum: known.iter().zip(ground).map(|(k, g)| if *k { (*g, 1.0) } else { (0.0, 0.0) }).collect(),
    }];
    while let Some(l) = levels.last().filter(|l| l.w > 1 || l.h > 1) {
        let (nw, nh) = (l.w.div_ceil(2), l.h.div_ceil(2));
        let mut sum = vec![(0.0, 0.0); nw * nh];
        for y in 0..l.h {
            for x in 0..l.w {
                let (g, n) = l.sum[y * l.w + x];
                let s = &mut sum[y / 2 * nw + x / 2];
                s.0 += g;
                s.1 += n;
            }
        }
        levels.push(Level { w: nw, h: nh, sum });
    }
    let mean = |(g, n): (f32, f32)| if n > 0.0 { g / n } else { 0.0 };
    let mut up: Vec<f32> = vec![mean(levels.last().unwrap().sum[0])];
    for k in (0..levels.len() - 1).rev() {
        let (l, above) = (&levels[k], &levels[k + 1]);
        // Bilinear from the level above, cell centres aligned.
        let at = |x: usize, n: usize| {
            let c = ((x as f32 + 0.5) * 0.5 - 0.5).clamp(0.0, (n - 1) as f32);
            let i = c as usize;
            (i, (i + 1).min(n - 1), c - i as f32)
        };
        let mut out = vec![0.0; l.w * l.h];
        for y in 0..l.h {
            let (y0, y1, ty) = at(y, above.h);
            for x in 0..l.w {
                let i = y * l.w + x;
                out[i] = if l.sum[i].1 > 0.0 {
                    mean(l.sum[i])
                } else {
                    let (x0, x1, tx) = at(x, above.w);
                    let row = |r: usize| up[r * above.w + x0] * (1.0 - tx) + up[r * above.w + x1] * tx;
                    row(y0) * (1.0 - ty) + row(y1) * ty
                };
            }
        }
        for _ in 0..8 {
            let prev = out.clone();
            for y in 0..l.h {
                for x in 0..l.w {
                    let i = y * l.w + x;
                    if l.sum[i].1 == 0.0 {
                        out[i] = 0.25
                            * (prev[y * l.w + x.saturating_sub(1)]
                                + prev[y * l.w + (x + 1).min(l.w - 1)]
                                + prev[y.saturating_sub(1) * l.w + x]
                                + prev[(y + 1).min(l.h - 1) * l.w + x]);
                    }
                }
            }
        }
        up = out;
    }
    up
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_match_a_search_of_every_cell() {
        let (w, h) = (23, 17);
        let set: Vec<bool> = (0..w * h).map(|i| (i * 7919 + i * i * 31) % 29 == 0).collect();
        let d = distance_sq(&set, w, h);
        for y in 0..h {
            for x in 0..w {
                let near = (0..w * h)
                    .filter(|&i| set[i])
                    .map(|i| (i % w).abs_diff(x).pow(2) + (i / w).abs_diff(y).pow(2))
                    .min()
                    .unwrap();
                assert_eq!(d[y * w + x], near as f32, "at {x}, {y}");
            }
        }
    }

    /// Ground past the range of hints must not shape the fog.
    #[test]
    fn hidden_ground_does_not_shape_the_fog() {
        let (w, h) = (90, 90);
        let mut v = Vision::unknown(w, h);
        v.reveal(20.0, 20.0, 10.0, Sight::Remembered);
        v.reveal(20.0, 20.0, 3.0, Sight::Seen);
        let low: Vec<f32> = (0..w * h).map(|i| (i % w) as f32).collect();
        let was = texels(&v, &low, 100.0);
        let peaks: Vec<f32> = low.iter().zip(&was).map(|(g, t)| if t[0] >= HINT_M { g + 2000.0 } else { *g }).collect();
        assert_ne!(low, peaks);
        assert_eq!(was, texels(&v, &peaks, 100.0));
    }

    #[test]
    fn distances_change_sign_at_the_edges_of_the_known_and_the_seen() {
        let (w, h) = (33, 20);
        let mut v = Vision::unknown(w, h);
        v.reveal(8.0, 8.0, 5.0, Sight::Remembered);
        v.reveal(8.0, 8.0, 2.0, Sight::Seen);
        for (t, c) in texels(&v, &vec![7.0; w * h], 100.0).iter().zip(&v.cells) {
            assert_eq!(*c == Sight::Unknown, t[0] > 0.0);
            assert_eq!(*c == Sight::Seen, t[1] < 0.0);
        }
    }

    #[test]
    fn hint_range_matches_the_shader() {
        let want = format!("const HINT_M: f32 = {HINT_M:.1};");
        assert!(include_str!("vision.wgsl").contains(&want), "vision.wgsl should have `{want}`");
    }

    #[test]
    fn runs_round_trip() {
        let mut v = Vision::unknown(30, 9);
        v.reveal(10.0, 4.0, 3.5, Sight::Remembered);
        v.reveal(9.0, 4.0, 1.5, Sight::Seen);
        assert_eq!(Vision::from_runs(30, 9, &v.to_runs()), Some(v.clone()));
        assert_eq!(Vision::from_runs(30, 8, &v.to_runs()), None);
    }
}
