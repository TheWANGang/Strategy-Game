//! The ground's stages on the CPU side: each frame places the lattice window over the view,
//! then the GPU expands new lattice points and their look (`cs_expand`, `cs_look`), lights
//! every dab after the shadow map (`cs_light_dab`), and draws the surface mesh into the
//! G-buffer and the shadow map (`vs_lattice`, `vs_lattice_shadow`). The WGSL lives in
//! ground_expand / ground_material / ground_light / ground_surface.wgsl.

use wgpu::util::DeviceExt;

use super::gpu::*;

/// The surface mesh puts a vertex every this many lattice points, in 8x8-quad tiles.
const MESH_STEP: i32 = 4;
/// Indices of one 8x8-quad tile.
const TILE_INDICES: u32 = 384;
/// The point store's side grows in steps of this many lattice points.
const STORE_STEP: u32 = 256;

pub(super) struct Ground {
    surface_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    expand_pipeline: wgpu::ComputePipeline,
    look_pipeline: wgpu::ComputePipeline,
    light_pipeline: wgpu::ComputePipeline,
    surface_bgl: wgpu::BindGroupLayout,
    store_bgl: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    tile_ib: wgpu::Buffer,
    /// The lattice point store (ground_expand.wgsl `LatPoint`, 64 bytes) and its side.
    store: Option<(wgpu::Buffer, i32)>,
    /// The last frame's window into it: first lattice index (x, z) and side.
    window: [i32; 3],
}

/// What the ground needs to know about the view.
pub(super) struct GroundView {
    pub art_px_m: f32,
    pub half_width_m: f32,
    pub out: [u32; 2],
    /// The eye direction's y (how much the ground is foreshortened).
    pub eye_up: f32,
    /// The focus in world metres (x, z).
    pub focus_world: [f32; 2],
    /// Extra XZ reach (m) needed when steep mountains/valleys round the focus sit far above or
    /// below the focus plane along the oblique camera ray.
    pub relief_margin_m: f32,
    /// Nothing but the clock changed since the last frame.
    pub still: bool,
}

/// One frame's bindings for the ground passes.
pub(super) struct GroundFrame {
    surface_bg: wgpu::BindGroup,
    store_bg: wgpu::BindGroup,
    instances: u32,
    groups: u32,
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
            size: 48,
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
            shadow_pipeline: lattice_shadow_pipeline,
            expand_pipeline,
            look_pipeline,
            light_pipeline: light_dab_pipeline,
            surface_bgl: lattice_bgl,
            store_bgl: expand_bgl,
            uniform: lattice_buf,
            tile_ib: lattice_ib,
            store: None,
            window: [0; 3],
        }
    }

    /// Drops every synthesised point, so the next frame synthesises the window afresh (a new
    /// world, or new river levels).
    pub fn forget(&mut self) {
        self.drop_store();
    }

    /// Frees the store at once. Dropping the handle is not enough in the browser, which frees a
    /// buffer only when its garbage collector runs: hundreds of MB each, they filled the GPU.
    fn drop_store(&mut self) {
        if let Some((buf, _)) = self.store.take() {
            buf.destroy();
        }
    }

    /// Places the lattice over the view (spacing and growth as `dab_at`; tiles covering the
    /// ground under the screen, foreshortened by the pitch, with a margin for relief) and
    /// makes the frame's bindings.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        v: &GroundView,
        shadow_view: &wgpu::TextureView,
        shadow_samp: &wgpu::Sampler,
        palette_view: &wgpu::TextureView,
    ) -> GroundFrame {
        let f = v.art_px_m.max(0.25).log2();
        let k = f.ceil();
        let fine = (k - 1.0).exp2();
        let grow = k - f;
        let hh = v.half_width_m * v.out[1] as f32 / v.out[0].max(1) as f32;
        let base_r = (v.half_width_m.powi(2) + (hh / v.eye_up.max(0.2)).powi(2)).sqrt() * 1.15 + 30.0;
        let tile_m = 8.0 * fine;
        // Cap the lattice side `n <= 2164` (~299 MB) so extreme close-ups on steep mountain ravines
        // cover the full oblique ray footprint without blowing up storage memory.
        let max_r = (135.0 * tile_m).max(base_r);
        let r = (base_r + v.relief_margin_m).min(max_r);
        // Never past what one storage binding holds (64 B a point, n = tiles * 8 + 4 a side).
        let n_max = ((device.limits().max_storage_buffer_binding_size as f64 / 64.0).sqrt() as i32 - 4) / 8;
        let r = r.min((n_max - 1) as f32 * tile_m * 0.5);
        let i0 = ((v.focus_world[0] - r) / tile_m).floor() as i32 * 8;
        let j0 = ((v.focus_world[1] - r) / tile_m).floor() as i32 * 8;
        let tiles = (2.0 * r / tile_m).ceil() as i32 + 1;
        // The window: the tiles plus a lattice point of neighbours each side. Its side changes
        // with every bit of zoom, so the store is apart from it: in steps of STORE_STEP, and it
        // only grows (a new side moves every slot, so everything is synthesised again).
        let n = tiles * 8 + 4;
        self.window = [i0 - 2, j0 - 2, n];
        if self.store.as_ref().is_none_or(|(_, side)| *side < n) {
            self.drop_store();
            let side = (n as u32).next_multiple_of(STORE_STEP) as i32;
            let side = side.min(n_max * 8 + 4).max(n);
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod lattice points"),
                size: (side as u64) * (side as u64) * 64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            self.store = Some((buf, side));
        }
        let (store, side) = self.store.as_ref().unwrap();
        let mesh_tiles = (tiles + MESH_STEP - 1) / MESH_STEP;
        let mut bytes = [0u8; 48];
        bytes[0..16].copy_from_slice(bytemuck::cast_slice(&[i0 - 2, j0 - 2, mesh_tiles, n]));
        bytes[16..32].copy_from_slice(bytemuck::cast_slice(&[fine, k, grow, MESH_STEP as f32]));
        bytes[32..48].copy_from_slice(bytemuck::cast_slice(&[v.out[0] as f32, v.out[1] as f32, *side as f32, if v.still { 1.0 } else { 0.0f32 }]));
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
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(shadow_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(shadow_samp) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(palette_view) },
            ],
        });
        GroundFrame {
            surface_bg,
            store_bg,
            instances: (mesh_tiles * mesh_tiles) as u32,
            groups: (n as u32).div_ceil(8),
            still: v.still,
        }
    }

    /// Stages 1-2: lattice points that newly entered the window (`cs_expand`), then the look
    /// of each dab that can show (`cs_look`).
    pub fn expand(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_bg: &wgpu::BindGroup,
        f: &GroundFrame,
        timestamps: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cdlod lattice expand"),
            timestamp_writes: timestamps,
        });
        cpass.set_bind_group(0, scene_bg, &[]);
        cpass.set_bind_group(1, &f.store_bg, &[]);
        // A still window has all its points already.
        if !f.still {
            cpass.set_pipeline(&self.expand_pipeline);
            cpass.dispatch_workgroups(f.groups, f.groups, 1);
        }
        cpass.set_pipeline(&self.look_pipeline);
        cpass.dispatch_workgroups(f.groups, f.groups, 1);
    }

    /// Stage 3: light each dab (after the shadow map).
    pub fn light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_bg: &wgpu::BindGroup,
        f: &GroundFrame,
        timestamps: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cdlod lattice light"),
            timestamp_writes: timestamps,
        });
        cpass.set_pipeline(&self.light_pipeline);
        cpass.set_bind_group(0, scene_bg, &[]);
        cpass.set_bind_group(1, &f.store_bg, &[]);
        cpass.dispatch_workgroups(f.groups, f.groups, 1);
    }

    /// Stage 4: the surface mesh into the G-buffer (scene group 0 already bound).
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, f: &GroundFrame) {
        pass.set_pipeline(&self.surface_pipeline);
        self.draw_mesh(pass, f);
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
    /// for sub-cell evaluation tools: its side n, and point c at slot c mod n. Zero overhead when unused.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn read_store(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Option<(i32, Vec<LatPointCpu>)>, String> {
        let Some((store_buf, side)) = &self.store else {
            return Ok(None);
        };
        let side = *side;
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
        let [x0, z0, n] = self.window;
        let slot = |x: i32, z: i32, m: i32| (z.rem_euclid(m) * m + x.rem_euclid(m)) as usize;
        let mut pts = vec![<LatPointCpu as bytemuck::Zeroable>::zeroed(); (n * n) as usize];
        for z in z0..z0 + n {
            for x in x0..x0 + n {
                pts[slot(x, z, n)] = all[slot(x, z, side)];
            }
        }
        drop(data);
        read_buf.unmap();
        Ok(Some((n, pts)))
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
