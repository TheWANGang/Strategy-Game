//! The atlas that what stands on the ground (trees, houses, props, people...) is traced into,
//! once per dab, and the draw that puts it into the G-buffer (things.wgsl).

use super::gpu::*;

/// Dabs wider than this many pixels are traced pixel by pixel: a pixel looks through the square
/// of it many tiles. Play never gets so close (view.rs `MIN_HALF_W_M`).
const MOST_DAB_PX: u32 = 4;

/// The sides of a tile that holds a dab for every pixel, wherever its grid lies.
fn tile_sides(out: [u32; 2], dab_px: u32) -> [u32; 2] {
    out.map(|n| n.div_ceil(dab_px) + 1)
}

/// `ForestUniform::atlas`: zero where things are drawn straight into the G-buffer.
pub(super) fn atlas_uniform(out: [u32; 2], dab_px: u32) -> [f32; 4] {
    if dab_px > MOST_DAB_PX {
        return [0.0; 4];
    }
    let [w, h] = tile_sides(out, dab_px);
    [w as f32, h as f32, 1.0, 0.0]
}

struct Atlas {
    key: ([u32; 2], u32),
    /// Albedo, normal and dab, as in the G-buffer (`gbuf_targets`).
    colour: [wgpu::Texture; 3],
    depth: wgpu::Texture,
    views: [wgpu::TextureView; 4],
    bg: wgpu::BindGroup,
}

pub(super) struct Things {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    atlas: Option<Atlas>,
}

impl Things {
    pub fn new(device: &wgpu::Device) -> Self {
        let nf = wgpu::TextureSampleType::Float { filterable: false };
        let fs = wgpu::ShaderStages::FRAGMENT;
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod things bgl"),
            entries: &[
                uniform_entry(0, fs),
                texture_entry(1, fs, nf),
                texture_entry(2, fs, nf),
                texture_entry(3, fs, nf),
                texture_entry(4, fs, wgpu::TextureSampleType::Depth),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod things"),
            source: wgpu::ShaderSource::Wgsl(super::shaders::source(4)),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod things layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod things pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_things"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_things"),
                targets: &gbuf_targets(),
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(depth_state()),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod things uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, bgl, uniform, atlas: None }
    }

    /// The pass that things are drawn into, or none where they go straight into the G-buffer.
    pub fn begin<'e>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &'e mut wgpu::CommandEncoder,
        out: [u32; 2],
        dab_px: u32,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> Option<wgpu::RenderPass<'e>> {
        if dab_px > MOST_DAB_PX {
            self.drop_atlas();
            return None;
        }
        if self.atlas.as_ref().is_none_or(|a| a.key != (out, dab_px)) {
            self.drop_atlas();
            let [w, h] = tile_sides(out, dab_px);
            queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&[w, h, dab_px, 0]));
            self.atlas = Some(self.make_atlas(device, (out, dab_px), [w * dab_px, h * dab_px]));
        }
        let [albedo, normal, dab, depth] = &self.atlas.as_ref()?.views;
        let cleared = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })
        };
        Some(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cdlod things pass"),
            color_attachments: &[cleared(albedo), cleared(normal), cleared(dab)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        }))
    }

    /// Puts what the last `begin` drew into the G-buffer.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(atlas) = &self.atlas {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &atlas.bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Freed at once, not when the browser's garbage collector runs (ground.rs `drop_store`).
    fn drop_atlas(&mut self) {
        if let Some(a) = self.atlas.take() {
            a.colour.iter().chain([&a.depth]).for_each(wgpu::Texture::destroy);
        }
    }

    fn make_atlas(&self, device: &wgpu::Device, key: ([u32; 2], u32), [width, height]: [u32; 2]) -> Atlas {
        let texture = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let colour = [
            texture("cdlod things albedo", wgpu::TextureFormat::Rgba8Unorm),
            texture("cdlod things normal", wgpu::TextureFormat::Rgba8Unorm),
            texture("cdlod things dab", wgpu::TextureFormat::Rgba32Float),
        ];
        let depth = texture("cdlod things depth", wgpu::TextureFormat::Depth32Float);
        let views = [&colour[0], &colour[1], &colour[2], &depth].map(|t| t.create_view(&Default::default()));
        let bound = |k: u32| wgpu::BindGroupEntry {
            binding: k + 1,
            resource: wgpu::BindingResource::TextureView(&views[k as usize]),
        };
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod things bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                bound(0),
                bound(1),
                bound(2),
                bound(3),
            ],
        });
        Atlas { key, colour, depth, views, bg }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every pixel finds the dab over it inside its tile, however the grid lies.
    #[test]
    fn a_tile_holds_every_dab_on_screen() {
        for n in 1..=MOST_DAB_PX {
            for side in [64, 65, 66, 67, 1080, 1919] {
                let [tile, _] = tile_sides([side; 2], n);
                for grid in 0..n {
                    let texel = |px: u32| (px + n - grid) / n;
                    assert!(texel(side - 1) < tile, "{side} px, dabs of {n}, grid {grid}");
                }
            }
        }
    }
}
