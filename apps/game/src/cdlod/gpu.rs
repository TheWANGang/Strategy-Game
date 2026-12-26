//! wgpu plumbing shared by the passes: bind group layout entries, G-buffer targets and the
//! per-pass GPU timers (`CDLOD_GPU_TIMES=1`).

use super::*;

/// The G-buffer's colour targets: albedo (material, tone), normal (+ surface class), and
/// the dab centre each pixel belongs to (local m).
pub(super) fn gbuf_targets() -> [Option<wgpu::ColorTargetState>; 3] {
    [
        gbuf_target(),
        gbuf_target(),
        Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::Rgba16Float,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        }),
    ]
}

pub(super) fn gbuf_target() -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState {
        format: wgpu::TextureFormat::Rgba8Unorm,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })
}

pub(super) fn depth_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth32Float,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: Default::default(),
        bias: Default::default(),
    }
}

pub(super) fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn storage_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn texture_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(super) fn storage_rw_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: false },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn sampler_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::SamplerBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(ty),
        count: None,
    }
}

/// The passes `GpuTimes` measures, in query order (begin, end per pass).
pub(super) const PROF_PASSES: [&str; 12] = [
    "ground look", "forest map", "tree parts", "shadow", "lattice expand", "gbuf", "ground light", "prop sites", "light", "things", "things light", "things blocks",
];

/// Timestamp queries round each pass, read back by the snapshot tool.
pub(super) struct GpuTimes {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period_ns: f32,
    /// The last read's stamps: a pass that did not run since still holds its old ones.
    seen: std::cell::RefCell<Vec<u64>>,
}

impl CdlodRenderer {
    /// Turns on per-pass GPU times when the device has timestamp queries.
    pub fn enable_gpu_times(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return false;
        }
        let n = 2 * PROF_PASSES.len() as u32;
        let size = 8 * n as u64;
        self.prof = Some(GpuTimes {
            set: device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("cdlod gpu times"), ty: wgpu::QueryType::Timestamp, count: n }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod gpu times resolve"),
                size,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod gpu times read"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            period_ns: queue.get_timestamp_period(),
            seen: Default::default(),
        });
        true
    }

    pub(super) fn prof_c(&self, i: usize) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        compute_times(&self.prof, i)
    }

    pub(super) fn prof_r(&self, i: usize) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        render_times(&self.prof, i)
    }

    /// GPU ms per pass of the last frame (passes that didn't run read as 0), and of the frame as
    /// a whole, first pass begun to last pass ended ("frame"). A pass counts from when those
    /// that ended before it were done: a tile GPU begins the next one's vertices early.
    pub fn gpu_times(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Vec<(&'static str, f64)>> {
        let p = self.prof.as_ref()?;
        // Metal can resolve the stamps before the last pass has written its own, so they are
        // fetched only once the frame is over.
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&p.set, 0..2 * PROF_PASSES.len() as u32, &p.resolve, 0);
        encoder.copy_buffer_to_buffer(&p.resolve, 0, &p.read, 0, p.resolve.size());
        queue.submit([encoder.finish()]);
        let slice = p.read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let out = {
            let d = slice.get_mapped_range().ok()?;
            let t: &[u64] = bytemuck::cast_slice(&d);
            let mut seen = p.seen.borrow_mut();
            let ms = |a: u64, b: u64| b.saturating_sub(a) as f64 * p.period_ns as f64 / 1e6;
            let ran = |i: usize| t[2 * i + 1] > t[2 * i] && seen.get(2 * i) != Some(&t[2 * i]);
            let mut out: Vec<_> = PROF_PASSES.iter().map(|n| (*n, 0.0)).collect();
            let mut order: Vec<usize> = (0..PROF_PASSES.len()).filter(|&i| ran(i)).collect();
            order.sort_by_key(|&i| t[2 * i + 1]);
            let begun = order.iter().map(|&i| t[2 * i]).min().unwrap_or(0);
            let mut done = begun;
            for i in order {
                out[i].1 = ms(t[2 * i].max(done), t[2 * i + 1]);
                done = t[2 * i + 1];
            }
            out.push(("frame", ms(begun, done)));
            *seen = t.to_vec();
            out
        };
        p.read.unmap();
        Some(out)
    }
}

/// Timestamp writes for render pass `i` of `PROF_PASSES`, when timing is on.
pub(super) fn render_times(prof: &Option<GpuTimes>, i: usize) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
    prof.as_ref().map(|p| wgpu::RenderPassTimestampWrites {
        query_set: &p.set,
        beginning_of_pass_write_index: Some(2 * i as u32),
        end_of_pass_write_index: Some(2 * i as u32 + 1),
    })
}

/// Timestamp writes for compute pass `i` of `PROF_PASSES`, when timing is on.
pub(super) fn compute_times(prof: &Option<GpuTimes>, i: usize) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
    prof.as_ref().map(|p| wgpu::ComputePassTimestampWrites {
        query_set: &p.set,
        beginning_of_pass_write_index: Some(2 * i as u32),
        end_of_pass_write_index: Some(2 * i as u32 + 1),
    })
}
