//! The cloud over land that nobody has seen: a pass over the finished picture (unknown.wgsl, its
//! look in `art/unknown.wgsl`). What has been seen is the game's to say (`sim::town::scouts`); here
//! is only how far each cell is from that. While all land is known the pass is not there.

use super::*;

/// Further than this (m) from the edge, nothing looks different.
const FAR_M: f32 = 8_000.0;
/// How fast the cloud draws back over the ground (m/s).
const DRAWS_BACK_M_S: f32 = 500.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Bank {
    grid: [f32; 4],
    world: [f32; 4],
}

pub struct Unknown {
    /// What has been seen, cell by cell, as last told. Empty while all land is known.
    seen: Vec<bool>,
    size: [u32; 2],
    cell_m: f32,
    /// How far into the unknown each cell is (m), and as it is drawn, on its way there.
    into: Vec<f32>,
    drawn: Vec<f32>,
    moves: bool,
    last_s: f32,
    /// Made when first wanted.
    /// Half the way from corner to corner of what has been seen.
    half_m: f32,
    gpu: Option<Gpu>,
}

struct Gpu {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    buf: wgpu::Buffer,
    map: wgpu::Texture,
}

/// What the pass reads of the frame.
pub struct Frame<'a> {
    pub uniform: &'a wgpu::Buffer,
    pub depth: &'a wgpu::TextureView,
    pub dab: &'a wgpu::TextureView,
    pub palette: &'a wgpu::TextureView,
    pub time_s: f32,
    /// The side of an art pixel, in screen pixels.
    pub art: u32,
    /// Where on the screen the middle of the world's first cell would be, in pixels.
    pub world_px: [f64; 2],
}

impl Unknown {
    pub fn new() -> Self {
        Self { seen: Vec::new(), size: [1, 1], cell_m: 1.0, into: Vec::new(), drawn: Vec::new(), moves: false, last_s: 0.0, half_m: 0.0, gpu: None }
    }

    /// Takes which cells have been seen, row by row, or that all land is known. Cheap when nothing
    /// has changed. What is new comes out of the cloud over a moment, but not in a new game.
    pub fn set(&mut self, seen: Option<(&[bool], [u32; 2])>, cell_m: f32) {
        let Some((seen, size)) = seen else {
            if !self.seen.is_empty() {
                (self.seen, self.into, self.drawn, self.moves) = (Vec::new(), Vec::new(), Vec::new(), false);
            }
            return;
        };
        if self.seen == seen && self.size == size {
            return;
        }
        let same_land = self.size == size && self.drawn.len() == seen.len();
        self.into = signed_distance(seen, size[0] as usize, size[1] as usize, cell_m);
        if !same_land {
            self.drawn.clone_from(&self.into);
        }
        self.half_m = half_across(seen, size[0] as usize) * cell_m;
        (self.seen, self.size, self.cell_m, self.moves) = (seen.to_vec(), size, cell_m, true);
    }

    /// Half the way from corner to corner of what has been seen (m).
    pub fn seen_half_m(&self) -> Option<f32> {
        (!self.seen.is_empty()).then_some(self.half_m)
    }

    /// Goes on to `time_s`. True if what is drawn has changed.
    fn draw_back(&mut self, time_s: f32) -> bool {
        let step = DRAWS_BACK_M_S * (time_s - self.last_s).clamp(0.0, 0.1);
        self.last_s = time_s;
        if !self.moves {
            return false;
        }
        self.moves = false;
        for (d, to) in self.drawn.iter_mut().zip(&self.into) {
            *d += (to - *d).clamp(-step, step);
            self.moves |= *d != *to;
        }
        true
    }

    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, f: &Frame, onto: &wgpu::TextureView) {
        if self.seen.is_empty() {
            return;
        }
        let size = wgpu::Extent3d { width: self.size[0], height: self.size[1], depth_or_array_layers: 1 };
        let is_new = self.gpu.as_ref().is_none_or(|g| g.map.size() != size);
        if is_new {
            self.gpu = Some(Gpu::new(device, size));
        }
        if self.draw_back(f.time_s) || is_new {
            let map = &self.gpu.as_ref().expect("made above").map;
            let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width * 4), rows_per_image: Some(size.height) };
            queue.write_texture(map.as_image_copy(), bytemuck::cast_slice(&self.drawn), layout, size);
        }
        let g = self.gpu.as_ref().expect("made above");
        let art = f64::from(f.art);
        let corner = f.world_px.map(|at| (at.rem_euclid(art) - art) as f32);
        let bank = Bank { grid: [corner[0], corner[1], f.art as f32, f.time_s], world: [self.cell_m, 0.0, 0.0, 0.0] };
        queue.write_buffer(&g.buf, 0, bytemuck::bytes_of(&bank));
        let map = g.map.create_view(&Default::default());
        let view = |binding, view| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod unknown bg"),
            layout: &g.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: f.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: g.buf.as_entire_binding() },
                view(2, f.depth),
                view(3, f.dab),
                view(4, f.palette),
                view(5, &map),
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cdlod unknown pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: onto,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&g.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl Gpu {
    fn new(device: &wgpu::Device, size: wgpu::Extent3d) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod unknown"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(5)),
        });
        let frag = wgpu::ShaderStages::FRAGMENT;
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod unknown bgl"),
            entries: &[
                uniform_entry(0, frag),
                uniform_entry(1, frag),
                texture_entry(2, frag, wgpu::TextureSampleType::Depth),
                texture_entry(3, frag, float),
                texture_entry(4, frag, float),
                texture_entry(5, frag, float),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod unknown layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod unknown pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_unknown"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_unknown"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod unknown uniform"),
            size: std::mem::size_of::<Bank>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let map = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod unknown map"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self { pipeline, bgl, buf, map }
    }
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

/// Half the diagonal of the box round all that has been seen, in cells.
fn half_across(seen: &[bool], width: usize) -> f32 {
    let rows = || seen.chunks(width.max(1)).enumerate().filter(|(_, r)| r.contains(&true));
    let span = |least: Option<usize>, most: Option<usize>| least.zip(most).map_or(0, |(a, b)| b + 1 - a) as f32;
    let down = span(rows().next().map(|r| r.0), rows().last().map(|r| r.0));
    let west = rows().filter_map(|(_, r)| r.iter().position(|c| *c)).min();
    let east = rows().filter_map(|(_, r)| r.iter().rposition(|c| *c)).max();
    0.5 * span(west, east).hypot(down)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disc of seen cells in the middle.
    fn disc(n: usize, r: f32) -> Vec<bool> {
        let c = n as f32 / 2.0;
        (0..n * n).map(|i| ((i % n) as f32 + 0.5 - c).hypot((i / n) as f32 + 0.5 - c) < r).collect()
    }

    #[test]
    fn the_unknown_deepens_with_the_way_from_known_land() {
        let n = 40;
        let d = signed_distance(&disc(n, 8.0), n, n, 100.0);
        let at = |x: usize| d[n / 2 * n + x];
        assert!(at(20) < -600.0 && at(0) > 1_000.0, "{} {}", at(20), at(0));
        assert!((20..39).all(|x| at(x + 1) > at(x)));
        let edge = (20..40).find(|x| at(*x) > 0.0).unwrap();
        assert!((27..=29).contains(&edge), "{edge}");
        let nothing = signed_distance(&vec![false; n * n], n, n, 100.0);
        assert!(nothing.iter().all(|d| *d == FAR_M));
    }

    #[test]
    fn what_is_new_comes_out_of_the_cloud_bit_by_bit() {
        let mut u = Unknown::new();
        let size = [40, 40];
        u.set(Some((&disc(40, 5.0), size)), 100.0);
        assert_eq!(u.drawn, u.into, "a new game does not begin in motion");
        u.draw_back(0.0);
        assert!(!u.draw_back(0.1));
        u.set(Some((&disc(40, 9.0), size)), 100.0);
        assert!(u.draw_back(0.15) && u.drawn != u.into);
        let frames = (0..200).take_while(|k| u.draw_back(0.2 + *k as f32 * 0.05)).count();
        assert!((5..60).contains(&frames), "{frames}");
        assert_eq!(u.drawn, u.into);
        u.set(None, 100.0);
        assert!(u.seen.is_empty() && !u.draw_back(20.0));
    }

    #[test]
    fn what_has_been_seen_is_as_large_as_the_box_round_it() {
        let mut seen = vec![false; 10 * 8];
        assert_eq!(half_across(&seen, 10), 0.0);
        seen[2 * 10 + 3] = true;
        assert!((half_across(&seen, 10) - 0.5 * 2f32.sqrt()).abs() < 1e-5);
        // Three cells across and four down.
        seen[5 * 10 + 5] = true;
        assert!((half_across(&seen, 10) - 2.5).abs() < 1e-5);
    }
}
