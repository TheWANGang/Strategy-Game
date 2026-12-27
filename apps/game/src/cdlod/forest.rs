//! Things standing on the ground, on the CPU side: trees, houses, props and chimney smoke.
//! Each frame `update` re-expands the trees round the view into parts when the view or the
//! settlements change (tree_parts.wgsl: site -> `tree_at` -> parts, nothing stored between)
//! and finds the prop sites; `draw` puts them into the G-buffer or the shadow map. The WGSL
//! lives in forest_map / tree_parts / forest / house_fields / prop_fields.wgsl.

use glam::{DVec3, Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::config::FloatingOrigin;
use super::gpu::*;
use super::things::Sheet;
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
    /// Trees, houses, props and railways into the atlas, and, once a view is too close for it
    /// (`draws_direct`), straight into the G-buffer.
    atlas: Standing,
    direct: Option<Standing>,
    /// What `direct` and `rare` are made with.
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    light_shader: wgpu::ShaderModule,
    light_layout: wgpu::PipelineLayout,
    tree_shadow_pipeline: wgpu::RenderPipeline,
    house_shadow_pipeline: wgpu::RenderPipeline,
    prop_shadow_pipeline: wgpu::RenderPipeline,
    prop_cs_bgl: wgpu::BindGroupLayout,
    prop_sites_pipeline: wgpu::ComputePipeline,
    prop_sites_buf: wgpu::Buffer,
    /// What each prop site reads from the ground (prop_fields.wgsl `PropGround`).
    prop_ground_buf: wgpu::Buffer,
    /// The ground changed under them (a new world, new river levels).
    prop_ground_stale: bool,
    smoke: MoverPipelines,
    hearth: MoverPipelines,
    rare: Rare,
    pub(super) part_args_buf: wgpu::Buffer,
    parts_buf: wgpu::Buffer,
    forest_buf: wgpu::Buffer,
    /// The same for each sheet of the atlas being drawn (things.rs), `SHEET_ROOM` bytes apart.
    sheets_buf: wgpu::Buffer,
    /// What `forest_buf` holds.
    uniform: ForestUniform,
    cached_parts_key: [f32; 19],
    cached_cell0: [i64; 2],
}

/// Room for a `ForestUniform` where a bind group may start.
const SHEET_ROOM: u64 = 512;

/// The pipelines of what stands still.
struct Standing {
    tree: wgpu::RenderPipeline,
    house: wgpu::RenderPipeline,
    prop: wgpu::RenderPipeline,
    /// Made once there are railways (`make_ready`).
    rail: Option<wgpu::RenderPipeline>,
}

/// Where a pass of standing things goes.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Onto {
    Atlas,
    Picture,
    Shadow,
}

/// How one kind of thing that moves by itself is drawn: into the G-buffer, lit there (`Stage`),
/// and into the shadow map if it throws a shadow.
struct MoverPipelines {
    picture: wgpu::RenderPipeline,
    light: wgpu::RenderPipeline,
    shadow: Option<wgpu::RenderPipeline>,
}

/// The pipelines of what a world may do without, made when it first shows (`make_ready`): each
/// costs loading time, most of all in the browser.
#[derive(Default)]
struct Rare {
    rail_shadow: Option<wgpu::RenderPipeline>,
    trains: Option<MoverPipelines>,
    puffs: Option<MoverPipelines>,
    ships: Option<MoverPipelines>,
    citizens: Option<MoverPipelines>,
    birds: Option<MoverPipelines>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Stage {
    Picture,
    Light,
    Shadow,
}

/// Everything that moves with the clock alone. The rest is drawn once and kept (things.rs).
pub(super) struct Movers<'a> {
    pub houses: (&'a wgpu::Buffer, u32),
    pub trains: (&'a wgpu::Buffer, std::ops::Range<u32>),
    pub puffs: (&'a wgpu::Buffer, u32),
    pub ships: (&'a wgpu::Buffer, u32),
    pub citizens: (&'a wgpu::Buffer, u32),
    pub birds: (&'a wgpu::Buffer, u32),
    /// How many of the people and birds throw shadows.
    pub shadowed: [u32; 2],
}

/// What `Forest::update` made ready.
pub(super) struct Ready {
    pub bg: wgpu::BindGroup,
    /// Trees stand elsewhere, or look different, than in the last frame.
    pub trees_changed: bool,
    /// They did, but only by what settlements have cleared.
    pub only_cleared: bool,
    /// The trees' parts were made anew.
    pub parts_changed: bool,
    /// Goes up whenever trees may stand elsewhere in the world.
    pub places_rev: i32,
    /// The view reaches past the trees' window: far out, or over steep ground.
    pub trees_cut: bool,
}

/// What the light pipelines of the movers are made with (cdlod_light.wgsl `fs_mover_light`).
pub(super) struct MoverLight<'a> {
    pub shader: &'a wgpu::ShaderModule,
    /// Its bind groups, after the forest's own two.
    pub groups: [&'a wgpu::BindGroupLayout; 2],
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
    pub reach: ground::GroundReach,
    pub hearth: [f32; 4],
    pub season: super::season::Season,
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

fn house_inst_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<HouseInst>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: const { &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Uint32x4] },
    }
}

fn rail_inst_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<railway::RailInst>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: const { &wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Uint32x4] },
    }
}

/// Draws solids as one screen box each, traced inside (forest.wgsl, house_fields.wgsl).
fn field_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    [vs, fs]: [&str; 2],
    buffers: &[Option<wgpu::VertexBufferLayout>],
    targets: &[Option<wgpu::ColorTargetState>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState { module, entry_point: Some(vs), buffers, compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState { module, entry_point: Some(fs), targets, compilation_options: Default::default() }),
        primitive: Default::default(),
        depth_stencil: Some(depth_state()),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl MoverPipelines {
    /// `forest` and `light`: a shader and its layout each. `whole`: it is drawn part by part, and
    /// lit as a whole.
    fn new(
        device: &wgpu::Device,
        [forest, light]: [(&wgpu::ShaderModule, &wgpu::PipelineLayout); 2],
        name: &str,
        whole: bool,
        casts: bool,
        buffers: &[Option<wgpu::VertexBufferLayout>],
    ) -> Self {
        let (vs, fs) = (format!("vs_{name}"), format!("fs_{name}"));
        let field = |label: &str, entries: [&str; 2], targets: &[Option<wgpu::ColorTargetState>]| {
            field_pipeline(device, forest.0, forest.1, label, entries, buffers, targets)
        };
        Self {
            picture: field(&format!("cdlod {name} pipeline"), [&vs, &fs], &gbuf_targets()),
            light: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(&format!("cdlod {name} light pipeline")),
                layout: Some(light.1),
                vertex: wgpu::VertexState {
                    module: forest.0,
                    entry_point: Some(&if whole { format!("{vs}_whole") } else { vs.clone() }),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: light.0,
                    entry_point: Some("fs_mover_light"),
                    targets: &[gbuf_target()],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            }),
            shadow: casts.then(|| {
                field(&format!("cdlod {name} shadow pipeline"), [&format!("{vs}_shadow"), &format!("{fs}_shadow")], &[])
            }),
        }
    }
}

impl Standing {
    fn new(device: &wgpu::Device, shader: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, atlas: bool) -> Self {
        let pipeline = |name, buffers: &[_]| Self::pipeline(device, shader, layout, atlas, name, buffers);
        Self {
            tree: pipeline("part", &[]),
            house: pipeline("house", &[Some(house_inst_layout())]),
            prop: pipeline("prop", &[]),
            rail: None,
        }
    }

    fn pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        atlas: bool,
        name: &str,
        buffers: &[Option<wgpu::VertexBufferLayout>],
    ) -> wgpu::RenderPipeline {
        let mut targets = gbuf_targets().to_vec();
        if atlas {
            targets.push(super::things::kept_depth_target());
        }
        let fs = format!("fs_{name}{}", if atlas { "_atlas" } else { "" });
        field_pipeline(device, shader, layout, &format!("cdlod {name} pipeline"), [&format!("vs_{name}"), &fs], buffers, &targets)
    }
}

impl Forest {
    pub fn new(device: &wgpu::Device, scene_bgl: &wgpu::BindGroupLayout, light: MoverLight<'_>) -> Self {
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
        let house_inst_layout = house_inst_layout();
        let shadow_pipeline = |label: &str, vs: &str, fs: &str, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            field_pipeline(device, &forest_shader, &forest_layout, label, [vs, fs], buffers, &[])
        };
        let light_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod mover light layout"),
            bind_group_layouts: &[Some(&scene_bgl), Some(&forest_bgl), Some(light.groups[0]), Some(light.groups[1])],
            immediate_size: 0,
        });
        let mover = |name: &str, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            MoverPipelines::new(device, [(&forest_shader, &forest_layout), (light.shader, &light_layout)], name, false, false, buffers)
        };
        let tree_shadow_pipeline =
            shadow_pipeline("cdlod tree shadow pipeline", "vs_part_shadow", "fs_part_shadow", &[]);
        let house_shadow_pipeline =
            shadow_pipeline("cdlod house shadow pipeline", "vs_house_shadow", "fs_house_shadow", &[Some(house_inst_layout.clone())]);
        // Ground props and chimney smoke: small solids hit per dab (prop_fields.wgsl).
        let prop_shadow_pipeline =
            shadow_pipeline("cdlod prop shadow pipeline", "vs_prop_shadow", "fs_prop_shadow", &[]);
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
        let smoke = mover("smoke", &[Some(house_inst_layout)]);
        let hearth = mover("prop", &[]);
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
        let uniform = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<ForestUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let forest_buf = uniform("cdlod forest uniform");
        let sheets_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod sheets uniform"),
            size: SHEET_ROOM * super::things::MOST_SHEETS as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let atlas = Standing::new(device, &forest_shader, &forest_layout, true);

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
            atlas,
            direct: None,
            shader: forest_shader,
            layout: forest_layout,
            light_shader: light.shader.clone(),
            light_layout,
            tree_shadow_pipeline,
            house_shadow_pipeline,
            prop_shadow_pipeline,
            prop_cs_bgl,
            prop_sites_pipeline,
            prop_sites_buf,
            prop_ground_buf,
            prop_ground_stale: false,
            smoke,
            hearth,
            rare: Rare::default(),
            part_args_buf,
            parts_buf,
            forest_buf,
            sheets_buf,
            uniform: ForestUniform::zeroed(),
            cached_parts_key: [f32::NAN; 19],
            cached_cell0: [0; 2],
        }
    }

    /// Forget the cached parts (a new world, or a reset).
    pub fn invalidate(&mut self) {
        self.cached_parts_key = [f32::NAN; 19];
        self.tree_places = None;
        self.prop_ground_stale = true;
    }

    /// The frame's compute work.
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
    ) -> Ready {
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
        let (cell0, side) = tree_window(target_world, half_width_m, v.out, v.pitch_deg);
        let seen = v.reach.corners(super::things::beyond_px(v.out, v.dab_px) as f32 * half_width_m * 2.0 / out_w as f32);
        let trees_cut = tree_share(art_px_m) > 0.0 && !window_holds(cell0, side, &seen);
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
            (target_world.y / snap_m).round() * snap_m,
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
            atlas: [0.0; 4],
            sheet: [0.0; 4],
            seen: [-1.0, -1.0, 1.0, 1.0],
        };
        queue.write_buffer(&self.forest_buf, 0, bytemuck::bytes_of(&forest));
        self.uniform = forest;
        let bg = self.bind(device, self.forest_buf.as_entire_binding());

        // Trees into parts: only when the view, the zoom, the turn or the settlements changed.
        let parts_key = [
            origin.origin_m.x as f32,
            origin.origin_m.z as f32,
            (snapped.x / snap_m) as f32,
            (snapped.z / snap_m) as f32,
            (snapped.y / snap_m) as f32,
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
            v.season.key(),
        ];
        let sites_changed = self.cached_parts_key[8..] != parts_key[8..]
            || self.cached_cell0 != cell0;
        // (`v.marks` alone.)
        let only_cleared = sites_changed
            && self.cached_cell0 == cell0
            && self.cached_parts_key[..8] == parts_key[..8]
            && self.cached_parts_key[8..12] == parts_key[8..12]
            && self.cached_parts_key[15..] == parts_key[15..];
        self.cached_cell0 = cell0;
        let parts_dirty = sites_changed || self.cached_parts_key[..8] != parts_key[..8];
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

        Ready { bg, trees_changed: sites_changed, only_cleared, parts_changed: parts_dirty, places_rev: self.tree_places_rev, trees_cut }
    }

    fn bind(&self, device: &wgpu::Device, uniform: wgpu::BindingResource<'_>) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod forest bg"),
            layout: &self.forest_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform },
                wgpu::BindGroupEntry { binding: 2, resource: self.parts_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: self.prop_sites_buf.as_entire_binding() },
            ],
        })
    }

    /// What the last `update` made ready, for drawing the `k`-th sheet of a frame.
    pub fn sheet(&self, device: &wgpu::Device, queue: &wgpu::Queue, k: usize, sheet: &Sheet) -> wgpu::BindGroup {
        let offset = SHEET_ROOM * k as u64;
        let [atlas, at, seen] = sheet.uniform();
        let uniform = ForestUniform { atlas, sheet: at, seen, ..self.uniform };
        queue.write_buffer(&self.sheets_buf, offset, bytemuck::bytes_of(&uniform));
        self.bind(
            device,
            wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &self.sheets_buf,
                offset,
                size: std::num::NonZeroU64::new(std::mem::size_of::<ForestUniform>() as u64),
            }),
        )
    }

    /// Makes the pipelines that draw things straight into the G-buffer, which few views need.
    pub fn draws_direct(&mut self, device: &wgpu::Device) {
        if self.direct.is_none() {
            let mut direct = Standing::new(device, &self.shader, &self.layout, false);
            if self.atlas.rail.is_some() {
                direct.rail = Some(Standing::pipeline(device, &self.shader, &self.layout, false, "rail", &[Some(rail_inst_layout())]));
            }
            self.direct = Some(direct);
        }
    }

    fn standing(&self, onto: Onto) -> &Standing {
        self.direct.as_ref().filter(|_| onto == Onto::Picture).unwrap_or(&self.atlas)
    }

    /// Makes the pipelines of the rarer things (`Rare`) that this frame draws, once each.
    pub fn make_ready(&mut self, device: &wgpu::Device, m: &Movers<'_>, rails: bool) {
        let rare = &mut self.rare;
        let mover = |name, whole, casts, stride: usize, attributes: &[wgpu::VertexAttribute]| {
            let shaders = [(&self.shader, &self.layout), (&self.light_shader, &self.light_layout)];
            let buffer = wgpu::VertexBufferLayout { array_stride: stride as u64, step_mode: wgpu::VertexStepMode::Instance, attributes };
            MoverPipelines::new(device, shaders, name, whole, casts, &[Some(buffer)])
        };
        if rails {
            for (standing, atlas) in [(Some(&mut self.atlas), true), (self.direct.as_mut(), false)] {
                let Some(standing) = standing else { continue };
                standing.rail.get_or_insert_with(|| {
                    Standing::pipeline(device, &self.shader, &self.layout, atlas, "rail", &[Some(rail_inst_layout())])
                });
            }
            rare.rail_shadow.get_or_insert_with(|| {
                let entries = ["vs_rail_shadow", "fs_rail_shadow"];
                field_pipeline(device, &self.shader, &self.layout, "cdlod rail shadow pipeline", entries, &[Some(rail_inst_layout())], &[])
            });
        }
        // Trains (rail_fields.wgsl), and their steam.
        if !m.trains.1.is_empty() {
            let rail = rail_inst_layout();
            rare.trains.get_or_insert_with(|| mover("rail", false, true, rail.array_stride as usize, rail.attributes));
        }
        if m.puffs.1 > 0 {
            let at = wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4];
            rare.puffs.get_or_insert_with(|| mover("puff", false, false, size_of::<railway::Puff>(), &at));
        }
        // Warships and their wakes (ship_fields.wgsl).
        if m.ships.1 > 0 {
            let at = wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Uint32x4];
            rare.ships.get_or_insert_with(|| mover("ship", false, true, size_of::<ships::ShipInst>(), &at));
        }
        // People, wherever they are (citizen_fields.wgsl).
        if m.citizens.1 > 0 {
            let at = wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4, 7 => Uint32x4];
            rare.citizens.get_or_insert_with(|| mover("citizen", true, true, size_of::<citizens::CitizenInst>(), &at));
        }
        // Birds and what drifts on the air (bird_fields.wgsl).
        if m.birds.1 > 0 {
            let at = wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4, 7 => Uint32x4];
            rare.birds.get_or_insert_with(|| mover("bird", true, true, size_of::<birds::BirdInst>(), &at));
        }
    }

    /// Railway solids `which` of `buf` into the bound pass.
    pub fn draw_rail(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        forest_bg: &wgpu::BindGroup,
        buf: &wgpu::Buffer,
        which: std::ops::Range<u32>,
        onto: Onto,
    ) {
        if which.is_empty() {
            return;
        }
        let pipeline = if onto == Onto::Shadow { &self.rare.rail_shadow } else { &self.standing(onto).rail };
        pass.set_bind_group(1, forest_bg, &[]);
        pass.set_pipeline(pipeline.as_ref().expect("rail pipelines are made ready"));
        pass.set_vertex_buffer(0, buf.slice(..));
        pass.draw(0..6, which);
    }

    /// Whatever moves by itself into the bound pass.
    pub fn draw_movers(&self, pass: &mut wgpu::RenderPass<'_>, bg: &wgpu::BindGroup, m: &Movers<'_>, half_width_m: f32, stage: Stage) {
        let shadow = stage == Stage::Shadow;
        let [people, birds] = if shadow { m.shadowed } else { [m.citizens.1, m.birds.1] };
        // People and birds are drawn part by part, but lit as a whole.
        let parts = |n: u32| if stage == Stage::Light { 6 } else { 6 * n };
        pass.set_bind_group(1, bg, &[]);
        for (pipelines, buf, vertices, which) in [
            (Some(&self.smoke), Some(m.houses.0), 6 * SMOKE_PUFFS, 0..m.houses.1),
            (Some(&self.hearth), None, 6, 0..prop_count(half_width_m).min(1)),
            (self.rare.trains.as_ref(), Some(m.trains.0), 6, m.trains.1.clone()),
            (self.rare.puffs.as_ref(), Some(m.puffs.0), 6, 0..m.puffs.1),
            (self.rare.ships.as_ref(), Some(m.ships.0), 6, 0..m.ships.1),
            (self.rare.citizens.as_ref(), Some(m.citizens.0), parts(citizens::BONES), 0..people),
            (self.rare.birds.as_ref(), Some(m.birds.0), parts(birds::PARTS), 0..birds),
        ] {
            if which.is_empty() {
                continue;
            }
            let pipelines = pipelines.expect("a mover's pipelines are made ready");
            let pipeline = match stage {
                Stage::Picture => Some(&pipelines.picture),
                Stage::Light => Some(&pipelines.light),
                Stage::Shadow => pipelines.shadow.as_ref(),
            };
            let Some(pipeline) = pipeline else { continue };
            pass.set_pipeline(pipeline);
            if let Some(buf) = buf {
                pass.set_vertex_buffer(0, buf.slice(..));
            }
            pass.draw(0..vertices, which);
        }
    }

    /// Trees, houses and props into the bound pass, the hearth only for its shadow (`draw_movers`).
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        forest_bg: &wgpu::BindGroup,
        house_buf: &wgpu::Buffer,
        house_count: u32,
        half_width_m: f32,
        onto: Onto,
    ) {
        let (shadow, standing) = (onto == Onto::Shadow, self.standing(onto));
        pass.set_bind_group(1, forest_bg, &[]);
        if std::env::var_os("CDLOD_NO_TREES").is_none() {
            pass.set_pipeline(if shadow { &self.tree_shadow_pipeline } else { &standing.tree });
            pass.draw_indirect(&self.part_args_buf, 0);
        }
        if house_count > 0 {
            pass.set_pipeline(if shadow { &self.house_shadow_pipeline } else { &standing.house });
            pass.set_vertex_buffer(0, house_buf.slice(..));
            pass.draw(0..6, 0..house_count);
        }
        let props = prop_count(half_width_m);
        if props > 0 {
            pass.set_pipeline(if shadow { &self.prop_shadow_pipeline } else { &standing.prop });
            pass.draw(0..6, u32::from(!shadow)..props);
        }
    }
}
