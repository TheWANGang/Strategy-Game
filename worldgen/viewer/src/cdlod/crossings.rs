//! Runs the shaders that work out and show what stands where roads meet canals and railways
//! (crossings.wgsl, ADR 0039). In goes the works' index, which holds nothing but the lines as
//! laid, and where the boats and trains are; nothing comes back.

use glam::DVec2;

use super::canal::CanalInst;
use super::config::FloatingOrigin;
use super::gpu::uniform_entry;
use super::works::Layer;

/// Keep in step with works_layout.wgsl.
pub const MOST: u32 = 1024;
const MOVERS: usize = 256;

/// A boat or a train, or a part of one: a line on the map, on canal or railway `id`.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Mover {
    line: [f32; 4],
    id: [u32; 4],
}

impl Mover {
    pub fn new(layer: Layer, id: usize, a: DVec2, b: DVec2) -> Self {
        Self { line: [a.x as f32, a.y as f32, b.x as f32, b.y as f32], id: [layer as u32, id as u32, 0, 0] }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ShowUniform {
    origin: [f32; 4],
    view: [f32; 4],
    movers: [u32; 4],
}

pub struct Crossings {
    layout: wgpu::BindGroupLayout,
    meet: wgpu::ComputePipeline,
    ramp: wgpu::ComputePipeline,
    show: wgpu::ComputePipeline,
    show_buf: wgpu::Buffer,
    movers_buf: wgpu::Buffer,
    /// `CanalInst`s in view: `MOST` that stand still, then as many that open.
    pub shown: wgpu::Buffer,
    pub draws: wgpu::Buffer,
    /// Whether there is anything that crosses.
    pub any: bool,
}

impl Crossings {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod crossings"),
            source: wgpu::ShaderSource::Wgsl(super::shaders::source(4)),
        });
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod crossings"),
            entries: &[
                storage(0, false),
                uniform_entry(1, wgpu::ShaderStages::COMPUTE),
                storage(2, true),
                storage(3, false),
                storage(4, false),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod crossings"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let buffer = |label, size: usize, usage| {
            let usage = usage | wgpu::BufferUsages::COPY_DST;
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size as u64, usage, mapped_at_creation: false })
        };
        use wgpu::BufferUsages as U;
        Self {
            meet: pipeline("cs_meet"),
            ramp: pipeline("cs_ramp"),
            show: pipeline("cs_show"),
            layout,
            show_buf: buffer("cdlod crossings view", std::mem::size_of::<ShowUniform>(), U::UNIFORM),
            movers_buf: buffer("cdlod movers", MOVERS * std::mem::size_of::<Mover>(), U::STORAGE),
            shown: buffer("cdlod crossings shown", 2 * MOST as usize * std::mem::size_of::<CanalInst>(), U::STORAGE | U::VERTEX),
            draws: buffer("cdlod crossings draws", 32, U::STORAGE | U::INDIRECT),
            any: false,
        }
    }

    fn bind(&self, device: &wgpu::Device, works: &wgpu::Buffer) -> wgpu::BindGroup {
        let buffers = [works, &self.show_buf, &self.movers_buf, &self.shown, &self.draws];
        let entries: Vec<wgpu::BindGroupEntry> =
            buffers.iter().enumerate().map(|(k, b)| wgpu::BindGroupEntry { binding: k as u32, resource: b.as_entire_binding() }).collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("cdlod crossings"), layout: &self.layout, entries: &entries })
    }

    /// Works out every crossing anew: after any line in `works` changed. `stretches`: of road
    /// and of river.
    pub fn work_out(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, works: &wgpu::Buffer, stretches: u32) {
        self.any = stretches > 0;
        if !self.any {
            return;
        }
        let bind = self.bind(device, works);
        let mut encoder = device.create_command_encoder(&Default::default());
        for pipeline in [&self.meet, &self.ramp] {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &bind, &[]);
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(stretches.div_ceil(64), 1, 1);
        }
        queue.submit([encoder.finish()]);
    }

    /// Picks what a view shows of them, open or shut as the `movers` are near.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        works: &wgpu::Buffer,
        (at, reach_m, px): (DVec2, f64, f32),
        movers: &[Mover],
        origin: &FloatingOrigin,
    ) {
        if !self.any {
            return;
        }
        let movers = &movers[..movers.len().min(MOVERS)];
        let o = origin.to_local(glam::DVec3::ZERO);
        let view = ShowUniform {
            origin: [-o.x, -o.y, -o.z, 0.0],
            view: [at.x as f32, at.y as f32, reach_m as f32, px],
            movers: [movers.len() as u32, 0, 0, 0],
        };
        queue.write_buffer(&self.show_buf, 0, bytemuck::bytes_of(&view));
        queue.write_buffer(&self.movers_buf, 0, bytemuck::cast_slice(movers));
        queue.write_buffer(&self.draws, 0, bytemuck::cast_slice(&[6u32, 0, 0, 0, 6, 0, 0, 0]));
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_bind_group(0, &self.bind(device, works), &[]);
        pass.set_pipeline(&self.show);
        pass.dispatch_workgroups(MOST.div_ceil(64), 1, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::super::shaders::{CROSSINGS, FOREST};

    #[test]
    fn the_shaders_agree_with_this_side() {
        for want in [format!("const CROSS_MOST: u32 = {}u;", super::MOST), format!("const CROSS_WORDS: u32 = {}u;", super::super::works::CROSS_WORDS)] {
            assert!(CROSSINGS.contains(&want) && FOREST.contains(&want), "works_layout.wgsl should have `{want}`");
        }
        // A crossing begins with a `CanalInst`.
        assert_eq!(std::mem::size_of::<super::CanalInst>(), 24 * 4);
        // Walkers wait as long as what they would cross may be open.
        for (kind, near) in super::super::road_lead::OPENS_M {
            assert!(CROSSINGS.contains(&format!("vec2<f32>({near:.1}, ")), "{kind} opens at another distance in crossings.wgsl");
        }
    }
}
