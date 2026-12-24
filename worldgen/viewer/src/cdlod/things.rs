//! The atlas that what stands on the ground (trees, houses, props...) is traced into, once per
//! dab, and the draw that puts it into the G-buffer (things.wgsl). It is kept for as long as the
//! view holds still, so whatever moves by itself is drawn straight into the G-buffer instead
//! (forest.rs `draw_movers`).

use super::gpu::*;

/// Dabs wider than this many pixels are traced pixel by pixel: a pixel looks through the square
/// of it many tiles. Play never gets so close (view.rs `MIN_HALF_W_M`).
const MOST_DAB_PX: u32 = 4;

/// Dabs along a side of a block (things.wgsl `BLOCK`).
const BLOCK: u32 = 5;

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
    /// The dabs' colours once lit (`Things::light`).
    lit: wgpu::Texture,
    lit_view: wgpu::TextureView,
    lit_bg: wgpu::BindGroup,
    key: ([u32; 2], u32),
    /// Albedo, normal and dab, as in the G-buffer (`gbuf_targets`).
    colour: [wgpu::Texture; 3],
    depth: wgpu::Texture,
    views: [wgpu::TextureView; 4],
    bg: wgpu::BindGroup,
    /// Which tiles have something in each block of the screen (things.wgsl `fs_blocks`).
    blocks: wgpu::Texture,
    blocks_view: wgpu::TextureView,
    blocks_bg: wgpu::BindGroup,
    draw_bg: wgpu::BindGroup,
}

pub(super) struct Things {
    pipeline: wgpu::RenderPipeline,
    draw_bgl: wgpu::BindGroupLayout,
    blocks_pipeline: wgpu::RenderPipeline,
    blocks_bgl: wgpu::BindGroupLayout,
    nearest: wgpu::Sampler,
    bgl: wgpu::BindGroupLayout,
    /// What the compose pass reads: the lit atlas, or `unlit` where there is none.
    lit_bgl: wgpu::BindGroupLayout,
    unlit: wgpu::BindGroup,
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
        let draw_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod things draw bgl"),
            entries: &[
                uniform_entry(0, fs),
                texture_entry(1, fs, nf),
                texture_entry(2, fs, nf),
                texture_entry(3, fs, nf),
                texture_entry(4, fs, wgpu::TextureSampleType::Depth),
                texture_entry(5, fs, wgpu::TextureSampleType::Uint),
            ],
        });
        let blocks_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod things blocks bgl"),
            entries: &[
                uniform_entry(0, fs),
                texture_entry(4, fs, wgpu::TextureSampleType::Depth),
                sampler_entry(6, fs, wgpu::SamplerBindingType::NonFiltering),
            ],
        });
        let nearest = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("cdlod things nearest"), ..Default::default() });
        let pipeline = |label, bgl: &wgpu::BindGroupLayout, entry, targets: &[Option<wgpu::ColorTargetState>], depth_stencil| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(bgl)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_things"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets,
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let blocks_target = Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::R16Uint,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        });
        let blocks_pipeline = pipeline("cdlod things blocks pipeline", &blocks_bgl, "fs_blocks", &[blocks_target], None);
        let pipeline = pipeline("cdlod things pipeline", &draw_bgl, "fs_things", &gbuf_targets(), Some(depth_state()));
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod things uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod things lit bgl"),
            entries: &[uniform_entry(0, fs), texture_entry(5, fs, nf)],
        });
        let (_, _, unlit) = lit_texture(device, &lit_bgl, &uniform, [1, 1]);
        Self { pipeline, draw_bgl, blocks_pipeline, blocks_bgl, nearest, bgl, lit_bgl, unlit, uniform, atlas: None }
    }

    /// The atlas's textures, as the pass that lights them binds them.
    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.bgl
    }

    pub fn lit_layout(&self) -> &wgpu::BindGroupLayout {
        &self.lit_bgl
    }

    pub fn lit(&self) -> &wgpu::BindGroup {
        self.atlas.as_ref().map_or(&self.unlit, |a| &a.lit_bg)
    }

    /// Whether things are in the atlas, for `light` to light.
    pub fn lights(&self) -> bool {
        self.atlas.as_ref().is_some_and(|a| a.key.1 > 1)
    }

    /// Lights the atlas's dabs against the finished G-buffer (cdlod_light.wgsl
    /// `fs_things_light`), so that the compose pass need not do it for each of their pixels.
    pub fn light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        light_bg: &wgpu::BindGroup,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let Some(atlas) = self.atlas.as_ref().filter(|_| self.lights()) else { return };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cdlod things light pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &atlas.lit_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, light_bg, &[]);
        pass.set_bind_group(1, &atlas.bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Whether the atlas holds what the last `begin` drew, for a picture of this size.
    pub fn holds(&self, out: [u32; 2], dab_px: u32) -> bool {
        self.atlas.as_ref().is_some_and(|a| a.key == (out, dab_px))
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
        if !self.holds(out, dab_px) {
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

    /// Marks where the things that the last `begin` drew are, for `draw`.
    pub fn mark(&self, encoder: &mut wgpu::CommandEncoder, timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>) {
        let Some(atlas) = &self.atlas else { return };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cdlod things blocks pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &atlas.blocks_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.blocks_pipeline);
        pass.set_bind_group(0, &atlas.blocks_bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Puts what the last `begin` drew into the G-buffer.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(atlas) = &self.atlas {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &atlas.draw_bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Freed at once, not when the browser's garbage collector runs (ground.rs `drop_store`).
    fn drop_atlas(&mut self) {
        if let Some(a) = self.atlas.take() {
            a.colour.iter().chain([&a.depth, &a.lit, &a.blocks]).for_each(wgpu::Texture::destroy);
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
            texture("cdlod things dab", wgpu::TextureFormat::Rgba16Float),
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
        let [across, down] = key.0.map(|n| n.div_ceil(key.1 * BLOCK));
        let blocks = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod things blocks"),
            size: wgpu::Extent3d { width: across, height: down, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R16Uint,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let blocks_view = blocks.create_view(&Default::default());
        let uniform = || wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() };
        let blocks_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod things blocks bg"),
            layout: &self.blocks_bgl,
            entries: &[uniform(), bound(3), wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&self.nearest) }],
        });
        let marked = wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&blocks_view) };
        let draw_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod things draw bg"),
            layout: &self.draw_bgl,
            entries: &[uniform(), bound(0), bound(1), bound(2), bound(3), marked],
        });
        let (lit, lit_view, lit_bg) = lit_texture(device, &self.lit_bgl, &self.uniform, [width, height]);
        Atlas { blocks, blocks_view, blocks_bg, draw_bg, lit, lit_view, lit_bg, key, colour, depth, views, bg }
    }
}

fn lit_texture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    [width, height]: [u32; 2],
) -> (wgpu::Texture, wgpu::TextureView, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cdlod things lit"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cdlod things lit bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&view) },
        ],
    });
    (texture, view, bg)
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
