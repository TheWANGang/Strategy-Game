//! Things standing on the ground, on the CPU side: trees, houses, props and chimney smoke.
//! Each frame `update` re-expands the trees round the view into parts when the view or the
//! settlements change (tree_parts.wgsl: site -> `tree_at` -> parts, nothing stored between)
//! and finds the prop sites; `draw` puts them into the G-buffer or the shadow map. The WGSL
//! lives in forest_map / tree_parts / forest / house_fields / prop_fields.wgsl.

use glam::{DVec3, Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::config::FloatingOrigin;
use super::gpu::*;
use super::*;

pub(super) struct Forest {
    forest_bgl: wgpu::BindGroupLayout,
    parts_cs_out_bgl: wgpu::BindGroupLayout,
    tree_sites_pipeline: wgpu::ComputePipeline,
    tree_make_pipeline: wgpu::ComputePipeline,
    tree_parts_pipeline: wgpu::ComputePipeline,
    /// What stands on each cell of the tree lattice (tree_parts.wgsl `TreeSite`), and what it
    /// was worked out from: a change of that makes every cell's answer stale.
    tree_sites_buf: wgpu::Buffer,
    tree_places: Option<TreePlaces>,
    tree_places_rev: i32,
    /// The cells the tree passes hand on (tree_parts.wgsl `WorkList`), and its dispatch sizes.
    tree_work_buf: wgpu::Buffer,
    tree_work_args: wgpu::Buffer,
    tree_pipeline: wgpu::RenderPipeline,
    tree_shadow_pipeline: wgpu::RenderPipeline,
    house_pipeline: wgpu::RenderPipeline,
    house_shadow_pipeline: wgpu::RenderPipeline,
    prop_pipeline: wgpu::RenderPipeline,
    prop_shadow_pipeline: wgpu::RenderPipeline,
    prop_cs_bgl: wgpu::BindGroupLayout,
    prop_sites_pipeline: wgpu::ComputePipeline,
    prop_sites_buf: wgpu::Buffer,
    /// What each prop site reads from the ground (prop_fields.wgsl `PropGround`).
    prop_ground_buf: wgpu::Buffer,
    /// The ground changed under them (a new world, new river levels).
    prop_ground_stale: bool,
    smoke_pipeline: wgpu::RenderPipeline,
    rail_pipeline: wgpu::RenderPipeline,
    rail_shadow_pipeline: wgpu::RenderPipeline,
    puff_pipeline: wgpu::RenderPipeline,
    ship_pipeline: wgpu::RenderPipeline,
    ship_shadow_pipeline: wgpu::RenderPipeline,
    citizen_pipeline: wgpu::RenderPipeline,
    citizen_shadow_pipeline: wgpu::RenderPipeline,
    bird_pipeline: wgpu::RenderPipeline,
    bird_shadow_pipeline: wgpu::RenderPipeline,
    pub(super) part_args_buf: wgpu::Buffer,
    parts_buf: wgpu::Buffer,
    forest_buf: wgpu::Buffer,
    cached_parts_key: [f32; 18],
    cached_cell0: [i64; 2],
}

/// What a tree's place and kind depend on besides its cell: the zoom's detail steps (frame.wgsl
/// `ground_band_step`, synth.wgsl `river_zoom_step`), the settlements and the nearest hearth.
#[derive(PartialEq)]
struct TreePlaces {
    steps: [i32; 2],
    settlements: [u32; 3],
    /// Decimetres: a hearth's local place, brought back to the world, wavers in its last bits.
    hearth: [i64; 3],
    landmarks: usize,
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
    pub pitch_deg: f32,
    pub house_count: u32,
    pub citizen_count: u32,
    pub out: [u32; 2],
    /// Screen pixels per dab.
    pub dab_px: u32,
    pub hearth: [f32; 4],
    pub marks: [u32; 3],
    pub has_cover: bool,
    pub focus_local: Vec3,
    /// Top of the forest layer: the highest ground round the view plus the tallest tree.
    pub top_m: f32,
    /// Nothing but the clock changed since the last frame.
    pub still: bool,
}

/// What `cs_prop_sites` finds: two vec4 for each person there may be, each house, the hearth and each prop site.
fn prop_sites_size(house_slots: u32) -> u64 {
    u64::from(citizens::MAX_CITIZENS as u32 + house_slots + 1 + PROP_SIDE * PROP_SIDE) * 32
}

/// Sites to go through for a view this wide: the hearth and its seats, then the props, which are
/// all gone from 560 m on (prop_fields.wgsl `cs_prop_sites`, HEARTH_SEATS).
fn prop_count(half_width_m: f32) -> u32 {
    match half_width_m {
        w if w < 560.0 => 1 + PROP_SIDE * PROP_SIDE,
        w if w <= 2_800.0 => 1 + 3,
        _ => 0,
    }
}

fn prop_sites(device: &wgpu::Device, house_slots: u32) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cdlod prop sites"),
        size: prop_sites_size(house_slots),
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

impl Forest {
    pub fn new(device: &wgpu::Device, scene_bgl: &wgpu::BindGroupLayout) -> Self {
        let forest_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod forest bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                storage_entry(2, wgpu::ShaderStages::VERTEX),
                storage_entry(3, wgpu::ShaderStages::VERTEX),
            ],
        });
        let parts_cs_out_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod tree parts out bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                storage_rw_entry(4),
                storage_rw_entry(5),
                storage_rw_entry(6),
                storage_rw_entry(7),
            ],
        });
        // Trees as part hierarchies: each visible tree refined into solids no finer than a
        // pixel (tree_parts.wgsl), drawn by the forest pipelines below.
        let tree_parts_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod tree parts"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(2)),
        });
        let tree_parts_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod tree parts layout"),
            bind_group_layouts: &[Some(&scene_bgl), Some(&parts_cs_out_bgl)],
            immediate_size: 0,
        });
        let tree_pass = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&tree_parts_layout),
                module: &tree_parts_shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let tree_sites_pipeline = tree_pass("cs_tree_sites");
        let tree_make_pipeline = tree_pass("cs_tree_make");
        let tree_parts_pipeline = tree_pass("cs_tree_parts");
        let cells = TREE_WINDOW_MAX as u64 * TREE_WINDOW_MAX as u64;
        let tree_sites_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod tree sites"),
            size: cells * 32,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let tree_work_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod tree work"),
            size: 32 + 2 * cells * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let tree_work_args = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod tree work args"),
            size: 32,
            usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let forest_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod forest"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(3)),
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
        // House floors and prop sites, found once a frame (prop_fields.wgsl `cs_prop_sites`).
        let prop_cs_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod prop sites bgl"),
            entries: &[storage_rw_entry(4), storage_entry(5, wgpu::ShaderStages::COMPUTE), storage_rw_entry(6), storage_entry(7, wgpu::ShaderStages::COMPUTE)],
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
        let prop_ground_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod prop ground"),
            size: (PROP_SIDE * PROP_SIDE) as u64 * 48,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let prop_sites_buf = prop_sites(device, 4096);
        let smoke_pipeline = field_pipeline(
            "cdlod chimney smoke pipeline",
            "vs_smoke",
            "fs_smoke",
            &[Some(house_inst_layout.clone())],
            false,
        );
        // Railways: track, structures and trains (rail_fields.wgsl), and their steam.
        let rail_inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<railway::RailInst>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Uint32x4],
        };
        let rail_pipeline =
            field_pipeline("cdlod rail pipeline", "vs_rail", "fs_rail", &[Some(rail_inst_layout.clone())], false);
        let rail_shadow_pipeline = field_pipeline(
            "cdlod rail shadow pipeline",
            "vs_rail_shadow",
            "fs_rail_shadow",
            &[Some(rail_inst_layout.clone())],
            true,
        );
        let puff_inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<railway::Puff>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4],
        };
        let puff_pipeline =
            field_pipeline("cdlod steam pipeline", "vs_puff", "fs_puff", &[Some(puff_inst_layout.clone())], false);
        // Warships and their wakes (ship_fields.wgsl).
        let ship_inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ships::ShipInst>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Uint32x4],
        };
        let ship_pipeline =
            field_pipeline("cdlod ship pipeline", "vs_ship", "fs_ship", &[Some(ship_inst_layout.clone())], false);
        let ship_shadow_pipeline =
            field_pipeline("cdlod ship shadow pipeline", "vs_ship_shadow", "fs_ship_shadow", &[Some(ship_inst_layout.clone())], true);
        // People, wherever they are (citizen_fields.wgsl).
        let citizen_inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<citizens::CitizenInst>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4, 7 => Uint32x4],
        };
        let citizen_pipeline =
            field_pipeline("cdlod citizen pipeline", "vs_citizen", "fs_citizen", &[Some(citizen_inst_layout.clone())], false);
        let citizen_shadow_pipeline = field_pipeline(
            "cdlod citizen shadow pipeline",
            "vs_citizen_shadow",
            "fs_citizen_shadow",
            &[Some(citizen_inst_layout.clone())],
            true,
        );
        // Birds and what drifts on the air (bird_fields.wgsl).
        let bird_inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<birds::BirdInst>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4, 7 => Uint32x4],
        };
        let bird_pipeline = field_pipeline("cdlod bird pipeline", "vs_bird", "fs_bird", &[Some(bird_inst_layout.clone())], false);
        let bird_shadow_pipeline =
            field_pipeline("cdlod bird shadow pipeline", "vs_bird_shadow", "fs_bird_shadow", &[Some(bird_inst_layout.clone())], true);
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

        Self {
            forest_bgl,
            parts_cs_out_bgl,
            tree_sites_pipeline,
            tree_make_pipeline,
            tree_parts_pipeline,
            tree_sites_buf,
            tree_places: None,
            tree_places_rev: 0,
            tree_work_buf,
            tree_work_args,
            tree_pipeline,
            tree_shadow_pipeline,
            house_pipeline,
            house_shadow_pipeline,
            prop_pipeline,
            prop_shadow_pipeline,
            prop_cs_bgl,
            prop_sites_pipeline,
            prop_sites_buf,
            prop_ground_buf,
            prop_ground_stale: false,
            smoke_pipeline,
            rail_pipeline,
            rail_shadow_pipeline,
            puff_pipeline,
            ship_pipeline,
            ship_shadow_pipeline,
            citizen_pipeline,
            citizen_shadow_pipeline,
            bird_pipeline,
            bird_shadow_pipeline,
            part_args_buf,
            parts_buf,
            forest_buf,
            cached_parts_key: [f32::NAN; 18],
            cached_cell0: [0; 2],
        }
    }

    /// Forget the cached parts (a new world, or a reset).
    pub fn invalidate(&mut self) {
        self.cached_parts_key = [f32::NAN; 18];
        self.tree_places = None;
        self.prop_ground_stale = true;
    }

    /// The frame's compute work; returns the draw bindings and whether the trees changed.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene_bg: &wgpu::BindGroup,
        house_buf: &wgpu::Buffer,
        citizen_buf: &wgpu::Buffer,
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
            ..
        } = *v;
        let [out_w, out_h] = v.out;
        // A slot for every house, then the props'. (More houses are never a still view.)
        let house_slots = house_count.max(1);
        if self.prop_sites_buf.size() < prop_sites_size(house_slots) {
            self.prop_sites_buf = prop_sites(device, house_slots.next_power_of_two());
        }
        // The tree sites to consider: world-fixed lattice cells round the view.
        let aspect = out_w as f32 / out_h.max(1) as f32;
        let (cell0, side) = tree_window(target_world, half_width_m, aspect, v.pitch_deg);
        let map_corner = origin.to_local(DVec3::new(
            cell0[0] as f64 * FOREST_SPACING_M,
            0.0,
            cell0[1] as f64 * FOREST_SPACING_M,
        ));
        let top_m = v.top_m;
        // Trees are expanded for a view a margin wider than the screen, centred on the focus
        // snapped to a twentieth of the view: a pan re-expands them only every such step.
        let snap_m = (half_width_m as f64 * 0.05).max(1.0);
        let snapped = DVec3::new(
            (target_world.x / snap_m).round() * snap_m,
            target_world.y,
            (target_world.z / snap_m).round() * snap_m,
        );
        let (cull_vp, ..) = origin.ortho_view_proj(snapped, yaw_deg, v.pitch_deg, half_width_m * 1.15, aspect);
        let quarter = |v: f32| (v.log2() * 4.0).round() as i32;
        let places = TreePlaces {
            steps: [quarter((tile_rect[2] / TILE_RES as f32).max(0.01)), quarter(art_px_m.max(0.25))],
            settlements: v.marks,
            hearth: [
                ((hearth[0] as f64 + origin.origin_m.x) * 10.0).round() as i64,
                ((hearth[2] as f64 + origin.origin_m.z) * 10.0).round() as i64,
                hearth[3] as i64,
            ],
            landmarks: landmark_count,
        };
        if self.tree_places.as_ref() != Some(&places) {
            self.tree_places = Some(places);
            self.tree_places_rev += 1; // from 1: 0 marks an empty slot
        }
        let forest = ForestUniform {
            inv_sun_vp: sun_vp.inverse().to_cols_array_2d(),
            cull_vp: cull_vp.to_cols_array_2d(),
            map: [
                map_corner.x,
                map_corner.z,
                FOREST_SPACING_M as f32,
                side as f32,
            ],
            cell0: [cell0[0] as i32, cell0[1] as i32, landmark_count as i32, self.tree_places_rev],
            view: [top_m, art_px_m, tree_share(art_px_m), house_count as f32],
            size: [
                out_w as f32,
                out_h as f32,
                SHADOW_RES as f32,
                SHADOW_RES as f32,
            ],
            landmarks,
            atlas: super::things::atlas_uniform(v.out, v.dab_px),
        };
        queue.write_buffer(&self.forest_buf, 0, bytemuck::bytes_of(&forest));
        let forest_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod forest bg"),
            layout: &self.forest_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.forest_buf.as_entire_binding(),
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

        // Trees into parts: only when the view, the zoom, the turn or the settlements changed.
        let parts_key = [
            origin.origin_m.x as f32,
            origin.origin_m.z as f32,
            (snapped.x / snap_m) as f32,
            (snapped.z / snap_m) as f32,
            half_width_m.round(),
            yaw_deg,
            art_px_m,
            tile_rect[2],
            hearth[0] + origin.origin_m.x as f32,
            hearth[2] + origin.origin_m.z as f32,
            hearth[3],
            v.marks[0] as f32,
            v.marks[1] as f32,
            v.marks[2] as f32,
            landmark_count as f32,
            if v.has_cover { 1.0 } else { 0.0 },
            side as f32,
            season() as f32,
        ];
        let sites_changed = self.cached_parts_key[7..] != parts_key[7..]
            || self.cached_cell0 != cell0;
        self.cached_cell0 = cell0;
        let parts_dirty = sites_changed || self.cached_parts_key[..7] != parts_key[..7];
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
                        binding: 4,
                        resource: self.part_args_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.parts_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry { binding: 6, resource: self.tree_sites_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 7, resource: self.tree_work_buf.as_entire_binding() },
                ],
            });
            queue.write_buffer(&self.tree_work_buf, 0, bytemuck::cast_slice(&[0u32, 1, 1, 0, 0, 1, 1, 0]));
            queue.write_buffer(
                &self.part_args_buf,
                0,
                bytemuck::cast_slice(&[6u32, 0, 0, 0]),
            );
            // No single trees at this zoom (the canopy shows the forest): leave the list empty.
            if tree_share(art_px_m) > 0.0 {
                // Each pass takes the cells the one before it handed on; the timer spans all.
                let passes = [&self.tree_sites_pipeline, &self.tree_make_pipeline, &self.tree_parts_pipeline];
                for (k, pipeline) in passes.into_iter().enumerate() {
                    if k > 0 {
                        encoder.copy_buffer_to_buffer(&self.tree_work_buf, 0, &self.tree_work_args, 0, 32);
                    }
                    let timestamp_writes = compute_times(prof, 2).map(|mut t| {
                        t.beginning_of_pass_write_index = t.beginning_of_pass_write_index.filter(|_| k == 0);
                        t.end_of_pass_write_index = t.end_of_pass_write_index.filter(|_| k == 2);
                        t
                    });
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("cdlod tree pass"),
                        timestamp_writes: timestamp_writes.filter(|_| k != 1),
                    });
                    cpass.set_pipeline(pipeline);
                    cpass.set_bind_group(0, scene_bg, &[]);
                    cpass.set_bind_group(1, &out_bg, &[]);
                    if k == 0 {
                        cpass.dispatch_workgroups((side * side).div_ceil(64), 1, 1);
                    } else {
                        cpass.dispatch_workgroups_indirect(&self.tree_work_args, 16 * (k as u64 - 1));
                    }
                }
            }
            self.cached_parts_key = parts_key;
        }

        // Slots: where every person stands, every house's floor, then the props, which only
        // show close up.
        if std::mem::take(&mut self.prop_ground_stale) {
            encoder.clear_buffer(&self.prop_ground_buf, 0, None);
        }
        let props = prop_count(half_width_m);
        // Only people move with time, so a still view keeps the rest.
        let slots = if !v.still && (props > 0 || house_count > 0) {
            citizens::MAX_CITIZENS as u32 + house_slots + props
        } else {
            v.citizen_count
        };
        if slots > 0 {
            let out_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod prop sites bg"),
                layout: &self.prop_cs_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 4, resource: self.prop_sites_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: house_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: self.prop_ground_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 7, resource: citizen_buf.as_entire_binding() },
                ],
            });
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cdlod prop sites pass"),
                timestamp_writes: compute_times(prof, 7),
            });
            cpass.set_pipeline(&self.prop_sites_pipeline);
            cpass.set_bind_group(0, scene_bg, &[]);
            cpass.set_bind_group(1, &out_bg, &[]);
            cpass.dispatch_workgroups(slots.div_ceil(64), 1, 1);
        }

        (forest_bg, sites_changed)
    }

    /// Railway solids `which` of `buf` into the bound pass.
    pub fn draw_rail(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        forest_bg: &wgpu::BindGroup,
        buf: &wgpu::Buffer,
        which: std::ops::Range<u32>,
        shadow: bool,
    ) {
        if which.is_empty() {
            return;
        }
        pass.set_bind_group(1, forest_bg, &[]);
        pass.set_pipeline(if shadow { &self.rail_shadow_pipeline } else { &self.rail_pipeline });
        pass.set_vertex_buffer(0, buf.slice(..));
        pass.draw(0..6, which);
    }

    /// Ships' parts into the bound pass.
    pub fn draw_ships(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        forest_bg: &wgpu::BindGroup,
        buf: &wgpu::Buffer,
        count: u32,
        shadow: bool,
    ) {
        if count > 0 {
            pass.set_bind_group(1, forest_bg, &[]);
            pass.set_pipeline(if shadow { &self.ship_shadow_pipeline } else { &self.ship_pipeline });
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..6, 0..count);
        }
    }

    /// People into the bound pass.
    pub fn draw_citizens(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        forest_bg: &wgpu::BindGroup,
        buf: &wgpu::Buffer,
        count: u32,
        shadow: bool,
    ) {
        if count > 0 {
            pass.set_bind_group(1, forest_bg, &[]);
            pass.set_pipeline(if shadow { &self.citizen_shadow_pipeline } else { &self.citizen_pipeline });
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..6 * citizens::BONES, 0..count);
        }
    }

    /// Birds into the bound pass.
    pub fn draw_birds(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        forest_bg: &wgpu::BindGroup,
        buf: &wgpu::Buffer,
        count: u32,
        shadow: bool,
    ) {
        if count > 0 {
            pass.set_bind_group(1, forest_bg, &[]);
            pass.set_pipeline(if shadow { &self.bird_shadow_pipeline } else { &self.bird_pipeline });
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..6 * birds::PARTS, 0..count);
        }
    }

    /// Engines' steam into the G-buffer.
    pub fn draw_puffs(&self, pass: &mut wgpu::RenderPass<'_>, forest_bg: &wgpu::BindGroup, buf: &wgpu::Buffer, count: u32) {
        if count > 0 {
            pass.set_bind_group(1, forest_bg, &[]);
            pass.set_pipeline(&self.puff_pipeline);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..6, 0..count);
        }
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
        let props = prop_count(half_width_m);
        if props > 0 {
            pass.set_pipeline(if shadow { &self.prop_shadow_pipeline } else { &self.prop_pipeline });
            pass.draw(0..6, 0..props);
        }
    }
}
