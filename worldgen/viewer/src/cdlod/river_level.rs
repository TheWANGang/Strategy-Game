//! River levels from the drawn ground (river_sdf.rs `RiverLevels`).
//!
//! Once per world, `cs_river_ground` (synth.wgsl) reads the ground the renderer draws, before
//! any stream cuts it, at points across each stream's line; `RiverLevels::settle` turns that
//! into water levels that lie on the bed and fall downstream. The read comes back natively at
//! once; in the browser it arrives a frame or two later, and the streams sit on their cell
//! levels until then.

use std::cell::OnceCell;
use std::sync::{Arc, Mutex};

use wgpu::util::DeviceExt;

/// Band limit for the probed ground (m): finer relief is a fraction of a metre high, inside
/// the freeboard.
pub(super) const PROBE_TEXEL_M: f32 = 1.0;

pub(super) struct RiverGround {
    pipeline: wgpu::ComputePipeline,
    /// The same probes over the whole drawn ground, for railways (`cs_rail_ground`).
    rail_pipeline: OnceCell<wgpu::ComputePipeline>,
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    bgl: wgpu::BindGroupLayout,
}

/// A ground read on its way back from the GPU.
pub(super) struct Pending {
    read: wgpu::Buffer,
    done: Arc<Mutex<Option<Result<(), String>>>>,
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    entry: &str,
) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: Some(layout),
        module: shader,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl RiverGround {
    pub fn new(device: &wgpu::Device, scene_bgl: &wgpu::BindGroupLayout, terrain_shader: &wgpu::ShaderModule) -> Self {
        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod river ground probes"),
            entries: &[storage(0, true), storage(1, false)],
        });
        let empty = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod empty"),
            entries: &[],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod river ground layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(&empty), Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = pipeline(device, &layout, terrain_shader, "cs_river_ground");
        Self { pipeline, rail_pipeline: OnceCell::new(), shader: terrain_shader.clone(), layout, bgl }
    }

    /// Reads the ground at each of `points`, or with `on_streams` where the stream line
    /// through it is drawn (synth.wgsl `river_warp`); `scene_bg` must hold this world.
    pub fn start(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene_bg: &wgpu::BindGroup,
        points: &[[f32; 2]],
        on_streams: bool,
    ) -> Pending {
        self.read(device, queue, scene_bg, points, on_streams, &self.pipeline, 1)
    }

    /// Reads the drawn ground, streams included, at each of `points`: four values a point (bed,
    /// water level, bank distance, moisture).
    pub fn start_rail(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene_bg: &wgpu::BindGroup,
        points: &[[f32; 2]],
    ) -> Pending {
        let rail = self.rail_pipeline.get_or_init(|| pipeline(device, &self.layout, &self.shader, "cs_rail_ground"));
        self.read(device, queue, scene_bg, points, false, rail, 4)
    }

    #[allow(clippy::too_many_arguments)]
    fn read(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene_bg: &wgpu::BindGroup,
        points: &[[f32; 2]],
        on_streams: bool,
        pipeline: &wgpu::ComputePipeline,
        values: usize,
    ) -> Pending {
        let n = points.len().max(1);
        let probes: Vec<[f32; 4]> = (0..n)
            .map(|i| {
                let p = points.get(i).copied().unwrap_or([0.0, 0.0]);
                [p[0], p[1], PROBE_TEXEL_M, if on_streams { 1.0 } else { 0.0 }]
            })
            .collect();
        let probe_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod river probes"),
            contents: bytemuck::cast_slice(&probes),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let size = (n * 4 * values) as u64;
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod river ground"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod river ground readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod river probes"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: probe_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: out.as_entire_binding() },
            ],
        });
        let empty = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod empty"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cdlod river ground"),
        });
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cdlod river ground"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(pipeline);
            cpass.set_bind_group(0, scene_bg, &[]);
            cpass.set_bind_group(1, &empty, &[]);
            cpass.set_bind_group(2, &bg, &[]);
            let groups = (n as u32).div_ceil(64);
            // One dimension holds at most 65535 groups.
            cpass.dispatch_workgroups(groups.min(65_535), groups.div_ceil(65_535), 1);
        }
        encoder.copy_buffer_to_buffer(&out, 0, &read, 0, size);
        queue.submit([encoder.finish()]);

        let done = Arc::new(Mutex::new(None));
        let d2 = done.clone();
        read.slice(..).map_async(wgpu::MapMode::Read, move |res| {
            *d2.lock().unwrap() = Some(res.map_err(|e| e.to_string()));
        });
        Pending { read, done }
    }
}

impl Pending {
    /// The ground read, once it is back (`wait` blocks until it is; not in the browser).
    pub fn take(&self, device: &wgpu::Device, wait: bool) -> Option<Result<Vec<f32>, String>> {
        let poll = if wait { wgpu::PollType::wait_indefinitely() } else { wgpu::PollType::Poll };
        let _ = device.poll(poll);
        let res = self.done.lock().unwrap().take()?;
        Some(res.and_then(|()| {
            let data = self
                .read
                .slice(..)
                .get_mapped_range()
                .map_err(|e| format!("river ground map range failed: {e}"))?;
            let v: Vec<f32> = bytemuck::cast_slice(&data).to_vec();
            drop(data);
            self.read.unmap();
            Ok(v)
        }))
    }
}

/// The finished ground's heights on a world grid, read once per world: how high the ground a
/// view looks at stands. (The world map's cells are 100 m wide and miss a crag by its height.)
pub(super) struct GroundHeights {
    step_m: f32,
    n: [usize; 2],
    /// Heights (m, relief scale in); empty until the read is back.
    y: Vec<f32>,
}

impl GroundHeights {
    /// Grid spacing (m); wider only where a world would need more points than one read holds.
    const STEP_M: f32 = 25.0;
    const MAX_POINTS: f32 = 4.0e6;
    /// How far the ground between grid points reaches past them (m): tors and ledges above,
    /// stream cuts below.
    const ABOVE_M: f32 = 20.0;
    const BELOW_M: f32 = 30.0;

    pub fn over(world_m: [f32; 2]) -> Self {
        let step_m = Self::STEP_M.max((world_m[0] * world_m[1] / Self::MAX_POINTS).sqrt());
        let n = world_m.map(|m| (m / step_m).ceil() as usize + 1);
        Self { step_m, n, y: Vec::new() }
    }

    pub fn points(&self) -> Vec<[f32; 2]> {
        let at = |i: usize| [(i % self.n[0]) as f32 * self.step_m, (i / self.n[0]) as f32 * self.step_m];
        (0..self.n[0] * self.n[1]).map(at).collect()
    }

    pub fn fill(&mut self, y: Vec<f32>) {
        if y.len() == self.n[0] * self.n[1] {
            self.y = y;
        }
    }

    /// The ground at a world point (m), once read.
    pub fn at(&self, p: glam::DVec2) -> Option<f64> {
        let g = p / f64::from(self.step_m);
        if g.x < 0.0 || g.y < 0.0 {
            return None;
        }
        let (i, j) = (g.x as usize, g.y as usize);
        if i + 1 >= self.n[0] || j + 1 >= self.n[1] {
            return None;
        }
        let y = |i: usize, j: usize| self.y.get(j * self.n[0] + i).map(|y| f64::from(*y));
        let (fx, fz) = (g.x - i as f64, g.y - j as f64);
        let near = y(i, j)? * (1.0 - fx) + y(i + 1, j)? * fx;
        let far = y(i, j + 1)? * (1.0 - fx) + y(i + 1, j + 1)? * fx;
        Some(near * (1.0 - fz) + far * fz)
    }

    /// The lowest and highest the ground may stand round a world point, once read.
    pub fn band(&self, x: f32, z: f32) -> Option<(f32, f32)> {
        if self.y.is_empty() {
            return None;
        }
        let cell = |v: f32, n: usize| ((v / self.step_m).max(0.0) as usize).min(n.saturating_sub(2));
        let (i, j) = (cell(x, self.n[0]), cell(z, self.n[1]));
        let k = j * self.n[0] + i;
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for q in [k, k + 1, k + self.n[0], k + self.n[0] + 1] {
            let y = self.y.get(q).copied()?;
            low = low.min(y);
            high = high.max(y);
        }
        Some((low - Self::BELOW_M, high + Self::ABOVE_M))
    }
}
