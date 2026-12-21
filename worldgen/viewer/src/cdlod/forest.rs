//! Things standing on the ground, on the CPU side: trees (forest map -> tree parts), houses,
//! props and chimney smoke. Each frame `update` refreshes the forest map when its window or
//! the settlements change, re-expands tree parts when the view changes, and finds the prop
//! sites; `draw` puts them into the G-buffer or the shadow map. The WGSL lives in
//! forest_map / tree_parts / forest / house_fields / prop_fields.wgsl.

use glam::{DVec3, Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::config::FloatingOrigin;
use super::gpu::*;
use super::*;

pub(super) struct Forest {
    forest_cs_out_bgl: wgpu::BindGroupLayout,
    forest_bgl: wgpu::BindGroupLayout,
    parts_cs_out_bgl: wgpu::BindGroupLayout,
    forest_map_pipeline: wgpu::ComputePipeline,
    tree_parts_pipeline: wgpu::ComputePipeline,
    tree_pipeline: wgpu::RenderPipeline,
    tree_shadow_pipeline: wgpu::RenderPipeline,
    house_pipeline: wgpu::RenderPipeline,
    house_shadow_pipeline: wgpu::RenderPipeline,
    prop_pipeline: wgpu::RenderPipeline,
    prop_shadow_pipeline: wgpu::RenderPipeline,
    prop_cs_bgl: wgpu::BindGroupLayout,
    prop_sites_pipeline: wgpu::ComputePipeline,
    prop_sites_buf: wgpu::Buffer,
    smoke_pipeline: wgpu::RenderPipeline,
    /// Indirect draw arguments for the tree boxes, and the cells holding a tree.
    pub(super) tree_args_buf: wgpu::Buffer,
    tree_cells_buf: wgpu::Buffer,
    pub(super) part_args_buf: wgpu::Buffer,
    parts_buf: wgpu::Buffer,
    forest_buf: wgpu::Buffer,
    forest_map_view: wgpu::TextureView,
    cached_parts_key: [f32; 8],
    cached_forest_key: [f32; 12],
}

/// What the forest needs to know about the frame.
pub(super) struct ForestView {
    pub target_world: DVec3,
    pub origin: FloatingOrigin,
    pub tile_rect: [f32; 4],
    pub sun_vp: Mat4,
    pub landmarks: [[f32; 4]; 8],
    pub landmark_count: usize,
    pub art_px_m: f32,
    pub half_width_m: f32,
    pub yaw_deg: f32,
    pub house_count: u32,
    pub out: [u32; 2],
    pub hearth: [f32; 4],
    pub deco_counts: [u32; 2],
    pub has_cover: bool,
    pub focus_local: Vec3,
    /// Top of the forest layer: the highest ground round the view plus the tallest tree.
    pub top_m: f32,
}

impl Forest {
    pub fn new(device: &wgpu::Device, scene_bgl: &wgpu::BindGroupLayout) -> Self {
        // Trees as fields (forest_map.wgsl, forest.wgsl): a compute pass fills the forest map,
        // one texel per lattice cell; a fullscreen pass traces it per art pixel.
        let forest_cs_out_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod forest map out bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                storage_tex_entry(2),
                storage_rw_entry(3),
                storage_rw_entry(4),
            ],
        });
        let forest_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod forest bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                texture_entry(
                    1,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                storage_entry(2, wgpu::ShaderStages::VERTEX),
                storage_entry(3, wgpu::ShaderStages::VERTEX),
            ],
        });
        let parts_cs_out_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod tree parts out bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                texture_entry(
                    1,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                storage_entry(2, wgpu::ShaderStages::COMPUTE),
                storage_entry(3, wgpu::ShaderStages::COMPUTE),
                storage_rw_entry(4),
                storage_rw_entry(5),
            ],
        });
        let forest_map_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod forest map"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(2)),
        });
        let forest_map_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod forest map layout"),
            bind_group_layouts: &[Some(&scene_bgl), Some(&forest_cs_out_bgl)],
            immediate_size: 0,
        });
        let forest_map_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("cdlod forest map pipeline"),
                layout: Some(&forest_map_layout),
                module: &forest_map_shader,
                entry_point: Some("cs_forest_map"),
                compilation_options: Default::default(),
                cache: None,
            });
        // Trees as part hierarchies: each visible tree refined into solids no finer than a
        // pixel (tree_parts.wgsl), drawn by the forest pipelines below.
        let tree_parts_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod tree parts"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(3)),
        });
        let tree_parts_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod tree parts layout"),
            bind_group_layouts: &[Some(&scene_bgl), Some(&parts_cs_out_bgl)],
            immediate_size: 0,
        });
        let tree_parts_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("cdlod tree parts pipeline"),
                layout: Some(&tree_parts_layout),
                module: &tree_parts_shader,
                entry_point: Some("cs_tree_parts"),
                compilation_options: Default::default(),
                cache: None,
            });
        let forest_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod forest"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(4)),
        });
        let forest_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod forest layout"),
            bind_group_layouts: &[Some(&scene_bgl), Some(&forest_bgl)],
            immediate_size: 0,
        });
        let house_inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<HouseInst>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Uint32x4],
        };
        // Trees and houses: one screen box each, traced inside (forest.wgsl, house_fields.wgsl).
        let field_pipeline = |label: &str,
                              vs: &str,
                              fs: &str,
                              buffers: &[Option<wgpu::VertexBufferLayout>],
                              shadow: bool| {
            let gbuf = gbuf_targets();
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&forest_layout),
                vertex: wgpu::VertexState {
                    module: &forest_shader,
                    entry_point: Some(vs),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &forest_shader,
                    entry_point: Some(fs),
                    targets: if shadow { &[] } else { &gbuf },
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
            })
        };
        let tree_pipeline = field_pipeline("cdlod tree pipeline", "vs_part", "fs_part", &[], false);
        let tree_shadow_pipeline = field_pipeline(
            "cdlod tree shadow pipeline",
            "vs_part_shadow",
            "fs_part_shadow",
            &[],
            true,
        );
        let house_pipeline = field_pipeline(
            "cdlod house pipeline",
            "vs_house",
            "fs_house",
            &[Some(house_inst_layout.clone())],
            false,
        );
        let house_shadow_pipeline = field_pipeline(
            "cdlod house shadow pipeline",
            "vs_house_shadow",
            "fs_house_shadow",
            &[Some(house_inst_layout.clone())],
            true,
        );
        // Ground props and chimney smoke: small solids hit per dab (prop_fields.wgsl).
        let prop_pipeline = field_pipeline("cdlod prop pipeline", "vs_prop", "fs_prop", &[], false);
        let prop_shadow_pipeline = field_pipeline(
            "cdlod prop shadow pipeline",
            "vs_prop_shadow",
            "fs_prop_shadow",
            &[],
            true,
        );
        // Prop sites, found once a frame (prop_fields.wgsl `cs_prop_sites`).
        let prop_cs_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod prop sites bgl"),
            entries: &[storage_rw_entry(4)],
        });
        let prop_sites_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cdlod prop sites pipeline"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cdlod prop sites layout"),
                bind_group_layouts: &[Some(&scene_bgl), Some(&prop_cs_bgl)],
                immediate_size: 0,
            })),
            module: &forest_shader,
            entry_point: Some("cs_prop_sites"),
            compilation_options: Default::default(),
            cache: None,
        });
        let prop_sites_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod prop sites"),
            size: (1 + PROP_SIDE * PROP_SIDE) as u64 * 32,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let smoke_pipeline = field_pipeline(
            "cdlod chimney smoke pipeline",
            "vs_smoke",
            "fs_smoke",
            &[Some(house_inst_layout.clone())],
            false,
        );
        let tree_args_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod tree draw args"),
            contents: bytemuck::cast_slice(&[6u32, 0, 0, 0]),
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
        });
        let tree_cells_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod tree cells"),
            size: (FOREST_MAP_SIDE * FOREST_MAP_SIDE * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let part_args_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod tree part draw args"),
            contents: bytemuck::cast_slice(&[6u32, 0, 0, 0]),
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
        });
        let parts_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod tree parts"),
            size: MAX_TREE_PARTS as u64 * 64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let forest_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod forest uniform"),
            size: std::mem::size_of::<ForestUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let forest_map_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("cdlod forest map"),
                size: wgpu::Extent3d {
                    width: FOREST_MAP_SIDE,
                    height: FOREST_MAP_SIDE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());

        Self {
            forest_cs_out_bgl,
            forest_bgl,
            parts_cs_out_bgl,
            forest_map_pipeline,
            tree_parts_pipeline,
            tree_pipeline,
            tree_shadow_pipeline,
            house_pipeline,
            house_shadow_pipeline,
            prop_pipeline,
            prop_shadow_pipeline,
            prop_cs_bgl,
            prop_sites_pipeline,
            prop_sites_buf,
            smoke_pipeline,
            tree_args_buf,
            tree_cells_buf,
            part_args_buf,
            parts_buf,
            forest_buf,
            forest_map_view,
            cached_parts_key: [f32::NAN; 8],
            cached_forest_key: [f32::NAN; 12],
        }
    }

    /// Forget the cached forest map and parts (a new world, or a reset).
    pub fn invalidate(&mut self) {
        self.cached_parts_key = [f32::NAN; 8];
        self.cached_forest_key = [f32::NAN; 12];
    }

    /// The frame's compute work; returns the draw bindings and whether the forest map changed.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene_bg: &wgpu::BindGroup,
        v: &ForestView,
        prof: &Option<GpuTimes>,
    ) -> (wgpu::BindGroup, bool) {
        let ForestView {
            target_world,
            origin,
            tile_rect,
            sun_vp,
            landmarks,
            landmark_count,
            art_px_m,
            half_width_m,
            yaw_deg,
            house_count,
            hearth,
            focus_local,
            ..
        } = *v;
        let [out_w, out_h] = v.out;
        // Forest map window: world-fixed lattice cells round the focus, recentred in steps.
        let cell0 = forest_map_cell0(target_world);
        let map_corner = origin.to_local(DVec3::new(
            cell0[0] as f64 * FOREST_SPACING_M,
            0.0,
            cell0[1] as f64 * FOREST_SPACING_M,
        ));
        let top_m = v.top_m;
        let forest = ForestUniform {
            inv_sun_vp: sun_vp.inverse().to_cols_array_2d(),
            map: [
                map_corner.x,
                map_corner.z,
                FOREST_SPACING_M as f32,
                FOREST_MAP_SIDE as f32,
            ],
            cell0: [cell0[0] as i32, cell0[1] as i32, landmark_count as i32, 0],
            view: [top_m, art_px_m, tree_share(art_px_m), house_count as f32],
            size: [
                out_w as f32,
                out_h as f32,
                SHADOW_RES as f32,
                SHADOW_RES as f32,
            ],
            landmarks,
        };
        queue.write_buffer(&self.forest_buf, 0, bytemuck::bytes_of(&forest));
        let forest_key = [
            cell0[0] as f32,
            cell0[1] as f32,
            0.0,
            0.0,
            tile_rect[2],
            hearth[0] + origin.origin_m.x as f32,
            hearth[2] + origin.origin_m.z as f32,
            hearth[3],
            v.deco_counts[0] as f32,
            v.deco_counts[1] as f32,
            landmark_count as f32,
            if v.has_cover { 1.0 } else { 0.0 },
        ];
        let forest_dirty = self.cached_forest_key != forest_key;
        if forest_dirty {
            let out_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod forest map out bg"),
                layout: &self.forest_cs_out_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.forest_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&self.forest_map_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.tree_args_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: self.tree_cells_buf.as_entire_binding(),
                    },
                ],
            });
            // The map pass appends every tree it places; start the list empty.
            queue.write_buffer(
                &self.tree_args_buf,
                0,
                bytemuck::cast_slice(&[6u32, 0, 0, 0]),
            );
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cdlod forest map pass"),
                timestamp_writes: compute_times(prof, 1),
            });
            cpass.set_pipeline(&self.forest_map_pipeline);
            cpass.set_bind_group(0, scene_bg, &[]);
            cpass.set_bind_group(1, &out_bg, &[]);
            let groups = FOREST_MAP_SIDE.div_ceil(8);
            cpass.dispatch_workgroups(groups, groups, 1);
            drop(cpass);
            self.cached_forest_key = forest_key;
        }
        let forest_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod forest bg"),
            layout: &self.forest_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.forest_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.forest_map_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.parts_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.prop_sites_buf.as_entire_binding(),
                },
            ],
        });

        // Trees into parts: only when the view, the zoom, the turn or the forest changed.
        let parts_key = [
            origin.origin_m.x as f32,
            origin.origin_m.z as f32,
            (focus_local.x * 2.0).round(),
            (focus_local.z * 2.0).round(),
            half_width_m.round(),
            yaw_deg,
            art_px_m,
            0.0,
        ];
        let parts_dirty = forest_dirty || self.cached_parts_key != parts_key;
        if parts_dirty {
            let out_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod tree parts out bg"),
                layout: &self.parts_cs_out_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.forest_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.forest_map_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.tree_cells_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.tree_args_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: self.part_args_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.parts_buf.as_entire_binding(),
                    },
                ],
            });
            queue.write_buffer(
                &self.part_args_buf,
                0,
                bytemuck::cast_slice(&[6u32, 0, 0, 0]),
            );
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cdlod tree parts pass"),
                timestamp_writes: compute_times(prof, 2),
            });
            cpass.set_pipeline(&self.tree_parts_pipeline);
            cpass.set_bind_group(0, scene_bg, &[]);
            cpass.set_bind_group(1, &out_bg, &[]);
            cpass.dispatch_workgroups((FOREST_MAP_SIDE * FOREST_MAP_SIDE).div_ceil(64), 1, 1);
            drop(cpass);
            self.cached_parts_key = parts_key;
        }

        if half_width_m <= 2_800.0 {
            let out_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod prop sites bg"),
                layout: &self.prop_cs_bgl,
                entries: &[wgpu::BindGroupEntry { binding: 4, resource: self.prop_sites_buf.as_entire_binding() }],
            });
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cdlod prop sites pass"),
                timestamp_writes: compute_times(prof, 7),
            });
            cpass.set_pipeline(&self.prop_sites_pipeline);
            cpass.set_bind_group(0, scene_bg, &[]);
            cpass.set_bind_group(1, &out_bg, &[]);
            cpass.dispatch_workgroups((1 + PROP_SIDE * PROP_SIDE).div_ceil(64), 1, 1);
        }

        (forest_bg, forest_dirty)
    }

    /// Trees, houses (and their smoke, not in the shadow map) and props into the bound pass.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        forest_bg: &wgpu::BindGroup,
        house_buf: &wgpu::Buffer,
        house_count: u32,
        half_width_m: f32,
        shadow: bool,
    ) {
        pass.set_bind_group(1, forest_bg, &[]);
        if std::env::var_os("CDLOD_NO_TREES").is_none() {
            pass.set_pipeline(if shadow { &self.tree_shadow_pipeline } else { &self.tree_pipeline });
            pass.draw_indirect(&self.part_args_buf, 0);
        }
        if house_count > 0 {
            pass.set_pipeline(if shadow { &self.house_shadow_pipeline } else { &self.house_pipeline });
            pass.set_vertex_buffer(0, house_buf.slice(..));
            pass.draw(0..6, 0..house_count);
            if !shadow {
                pass.set_pipeline(&self.smoke_pipeline);
                pass.draw(0..SMOKE_PUFFS * 6, 0..house_count);
            }
        }
        if half_width_m <= 2_800.0 {
            pass.set_pipeline(if shadow { &self.prop_shadow_pipeline } else { &self.prop_pipeline });
            pass.draw(0..6, 0..(1 + PROP_SIDE * PROP_SIDE));
        }
    }
}
