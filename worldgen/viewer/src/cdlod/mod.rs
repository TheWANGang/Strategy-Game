//! Unified multi-scale CDLOD + 2.5D volume substrate + orthographic view-ray art-pixel surfacer
//! + demodulated 2.5D Radiance Cascade renderer (ADR 0029).
//!
//! Headless snapshot CLIs:
//! - `worldgen-viewer --cdlod out.ppm [preset] [seed] [w] [h] [half_width_m] [yaw] [start|ford|plateau]`

pub mod borders;
pub mod config;
pub mod palette;
pub mod quadtree;
pub mod river_sdf;
pub mod settlement;
pub mod shaders;

use bytemuck::{Pod, Zeroable};
use wgpu::{self, util::DeviceExt};
use glam::{DVec3, Mat4, Vec3, Vec4};

use crate::world::{self, World, flags};

use config::{FloatingOrigin, ScaleConfig};
use quadtree::{NodeInstance, select_nodes};
use river_sdf::{RiverMouthKind, RiverSegment, extract_river_network};

const NO_WATER: f32 = -1.0e5;
const TILE_RES: u32 = 1024;
/// Shadow map texels across the view's shadow window: about 0.85 m at 300 m half-width,
/// finer than an art pixel.
const SHADOW_CORE_RES: u32 = 1024;
/// The window moves in steps of this many texels, so a pan redraws the shadow map only every
/// step; the map holds half a step of margin on each side to keep the view covered.
const SHADOW_STEP: u32 = 64;
const SHADOW_RES: u32 = SHADOW_CORE_RES + SHADOW_STEP;
const MAX_RIVER_SEGMENTS: usize = 65_536;
/// Tree lattice spacing (m); keep in step with forest_map.wgsl and cover.wgsl.
const FOREST_SPACING_M: f64 = 24.0;
/// Forest map texels per side: 512 x 24 m covers about 12 km round the focus.
const FOREST_MAP_SIDE: u32 = 512;
/// Most tree parts drawn at once (tree_parts.wgsl `MAX_PARTS`): 64 bytes each.
const MAX_TREE_PARTS: u32 = 262_144;
/// The map recentres in steps of this many cells.
const FOREST_MAP_STEP: i64 = 32;
/// Top of the forest layer above the ground (forest_common.wgsl FOREST_TOP_M).
const FOREST_TOP_M: f32 = 60.0;
/// Prop lattice sites per side (prop_fields.wgsl PROP_SIDE).
const PROP_SIDE: u32 = 192;
/// Screen pixels per art pixel, the same at every zoom: the side of a dab. Everything is
/// rendered at screen pixels; a dab is a crisp art-pixel square that belongs to the world
/// (a ground lattice point or an object) and is placed at screen-pixel precision. Keep in
/// step with ART_PX in the shaders.
pub const ART_SCALE: u32 = 3;
/// True height of a mid-sized tree, before `SIZE_EXAGGERATION`.
const TREE_TRUE_SIZE_M: f32 = 18.0;

/// One size exaggeration shared by houses and trees, the same at every zoom (ADR 0026 §7):
/// nothing on the ground changes size while zooming.
const SIZE_EXAGGERATION: f32 = settlement::HOUSE_SCALE as f32;
/// Smoke puffs per chimney; keep in step with `SMOKE_PUFFS` in prop_fields.wgsl.
const SMOKE_PUFFS: u32 = 30;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SynthParams {
    tile_rect: [f32; 4],
    dims: [f32; 4],
    misc: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct FrameUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    sun_view_proj: [[f32; 4]; 4],
    origin: [f32; 4],
    tile_rect: [f32; 4],
    focus: [f32; 4],
    sun: [f32; 4],
    eye: [f32; 4],
    world: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    hearth: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GridVertex {
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct HouseInst {
    pos_yaw: [f32; 4],
    dims: [f32; 4],
    seed: [u32; 4],
}

const MAX_DECO_SEGS: usize = 256;
const MAX_DECO_PLOTS: usize = 64;
const MAX_DECO_GROUPS: usize = 32;
const MAX_HOUSES: usize = 256;

/// Settlement ground decoration for the terrain and tree shaders: path segments and plots
/// (yards, gardens, greens), in floating-origin local metres.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct DecoUniform {
    counts: [u32; 4], // x: segments, y: plots, z: groups
    // Plot entries carry the generalisation scale in [1].z; path widths use it too.
    segs: [[f32; 4]; MAX_DECO_SEGS],       // p0.xz, p1.xz
    plots: [[f32; 4]; MAX_DECO_PLOTS * 2], // [cx, cz, yaw, kind], [half x, half z, 0, 0]
    // One group per settlement, so a pixel only tests the settlements it lies in:
    // [min x, min z, max x, max z] (local m, with margin), [seg0, seg1, plot0, plot1].
    groups: [[f32; 4]; MAX_DECO_GROUPS * 2],
}

/// Keep in step with `Forest` in forest_common.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ForestUniform {
    inv_sun_vp: [[f32; 4]; 4],
    map: [f32; 4],   // xy: corner of texel (0, 0) (local m), z: spacing, w: side
    cell0: [i32; 4], // xy: global cell of texel (0, 0), z: landmark count
    view: [f32; 4],  // x: forest layer top (m), y: art pixel (m), z: tree share, w: houses
    size: [f32; 4],  // xy: G-buffer size, zw: shadow map size
    landmarks: [[f32; 4]; 8],
}

pub struct CdlodRenderer {
    scale: ScaleConfig,
    synth_pipeline: wgpu::ComputePipeline,
    synth_bgl: wgpu::BindGroupLayout,
    scene_bgl: wgpu::BindGroupLayout,
    light_bgl: wgpu::BindGroupLayout,
    light_cs_bgl: wgpu::BindGroupLayout,
    light_list_bgl: wgpu::BindGroupLayout,
    light_ground_pipeline: wgpu::ComputePipeline,
    borders: borders::Borders,
    terrain_pipeline: wgpu::RenderPipeline,
    /// The ground as its own dab lattice (cdlod.wgsl `vs_lattice`).
    lattice_pipeline: wgpu::RenderPipeline,
    lattice_bgl: wgpu::BindGroupLayout,
    lattice_buf: wgpu::Buffer,
    lattice_ib: wgpu::Buffer,
    /// GPU time per pass (CDLOD_GPU_TIMES, where the adapter has timestamps).
    prof: Option<GpuTimes>,
    expand_bgl: wgpu::BindGroupLayout,
    expand_pipeline: wgpu::ComputePipeline,
    look_pipeline: wgpu::ComputePipeline,
    light_dab_pipeline: wgpu::ComputePipeline,
    /// The lattice point store (cdlod.wgsl `LatPoint`) and its side.
    lat_store: Option<(wgpu::Buffer, i32)>,
    ground_bgl: wgpu::BindGroupLayout,
    ground_pipeline: wgpu::ComputePipeline,
    ground_list_pipeline: wgpu::ComputePipeline,
    ground_list_bgl: wgpu::BindGroupLayout,
    terrain_shadow_pipeline: wgpu::RenderPipeline,
    prop_pipeline: wgpu::RenderPipeline,
    prop_shadow_pipeline: wgpu::RenderPipeline,
    tree_pipeline: wgpu::RenderPipeline,
    tree_shadow_pipeline: wgpu::RenderPipeline,
    house_pipeline: wgpu::RenderPipeline,
    house_shadow_pipeline: wgpu::RenderPipeline,
    /// Indirect draw arguments for the tree boxes, and the cells holding a tree.
    tree_args_buf: wgpu::Buffer,
    tree_cells_buf: wgpu::Buffer,
    part_args_buf: wgpu::Buffer,
    parts_buf: wgpu::Buffer,
    tree_parts_pipeline: wgpu::ComputePipeline,
    parts_cs_out_bgl: wgpu::BindGroupLayout,
    cached_parts_key: [f32; 8],
    forest_map_pipeline: wgpu::ComputePipeline,
    forest_cs_bgl: wgpu::BindGroupLayout,
    forest_cs_out_bgl: wgpu::BindGroupLayout,
    forest_bgl: wgpu::BindGroupLayout,
    forest_buf: wgpu::Buffer,
    forest_map_view: wgpu::TextureView,
    cached_forest_key: [f32; 12],
    /// Ground elevation per world cell (m, before relief scale), for the forest layer's top.
    elev_cells: Vec<f32>,
    smoke_pipeline: wgpu::RenderPipeline,
    deco_buf: wgpu::Buffer,
    settlements: Vec<settlement::Settlement>,
    clock: web_time::Instant,
    time_override_s: Option<f32>,
    light_pipeline: wgpu::RenderPipeline,
    grid_vb: wgpu::Buffer,
    grid_ib: wgpu::Buffer,
    grid_index_count: u32,
    tile_view: wgpu::TextureView,
    river_tex_view: wgpu::TextureView,
    tile_samp: wgpu::Sampler,
    shadow_view: wgpu::TextureView,
    shadow_samp: wgpu::Sampler,
    frame_buf: wgpu::Buffer,
    synth_buf: wgpu::Buffer,
    cached_tile_rect: [f32; 4],
    cached_shadow_key: [f32; 6],
    macro_view: Option<wgpu::TextureView>,
    /// Bedrock per cell for the tile's fine relief (`rock_texture`).
    rock_view: Option<wgpu::TextureView>,
    palette_view: Option<wgpu::TextureView>,
    swatch_view: Option<wgpu::TextureView>,
    /// Land cover per world cell (`cover.wgsl`).
    cover_view: Option<wgpu::TextureView>,
    river_buf: Option<wgpu::Buffer>,
    /// River segment bins (synth.wgsl `river_bin`): offsets, then segment indices.
    river_bins_buf: Option<wgpu::Buffer>,
    river_count: u32,
    world_w_cells: usize,
    world_h_cells: usize,
    wrap_x: bool,
    sea_level_m: f32,
    starts_world: Vec<DVec3>,
    g_size: [u32; 2],
    out_size: [u32; 2],
    g_albedo_view: Option<wgpu::TextureView>,
    g_norm_view: Option<wgpu::TextureView>,
    g_depth_view: Option<wgpu::TextureView>,
    /// Each sample's dab centre (local m; w = 1 where a dab was drawn).
    g_dab_view: Option<wgpu::TextureView>,
    /// Ground shading per dab, written by `cs_ground` (rgba8: as g_albedo, g_normal).
    shade_albedo_view: Option<wgpu::TextureView>,
    shade_normal_view: Option<wgpu::TextureView>,
    /// Indirect dispatch args, count and packed pixels for the ground shading (`GroundWork`).
    ground_work: Option<wgpu::Buffer>,
    /// Lit colour of each ground dab, at its listed pixel (`cs_light_ground`).
    ground_lit_view: Option<wgpu::TextureView>,
    present_tex: Option<wgpu::Texture>,
    present_view: Option<wgpu::TextureView>,
}

impl CdlodRenderer {
    pub fn new(device: &wgpu::Device, scale: ScaleConfig) -> Self {
        let (grid_vb, grid_ib, grid_index_count) = build_static_grid(device, scale.node_grid_res);

        let tile_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod tile cache"),
            size: wgpu::Extent3d {
                width: TILE_RES,
                height: TILE_RES,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let tile_view = tile_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let river_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod river field"),
            size: wgpu::Extent3d {
                width: TILE_RES,
                height: TILE_RES,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let river_tex_view = river_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let tile_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cdlod tile sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod shadow map"),
            size: wgpu::Extent3d {
                width: SHADOW_RES,
                height: SHADOW_RES,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cdlod shadow sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let synth_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod synth bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                texture_entry(
                    1,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                storage_entry(2, wgpu::ShaderStages::COMPUTE),
                storage_tex_entry(3),
                texture_entry(
                    4,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                storage_tex_entry(5),
                storage_entry(6, wgpu::ShaderStages::COMPUTE),
            ],
        });
        let synth_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod tile_synth"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(2)),
        });
        let synth_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod synth layout"),
            bind_group_layouts: &[Some(&synth_bgl)],
            immediate_size: 0,
        });
        let synth_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cdlod synth pipeline"),
            layout: Some(&synth_layout),
            module: &synth_shader,
            entry_point: Some("cs_synth"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Unified demodulated scene layout (shared by shadow pass AND G-buffer pass — zero shadow fetches in G-buffer!).
        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod scene bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE),
                texture_entry(
                    1,
                    wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                sampler_entry(
                    2,
                    wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    wgpu::SamplerBindingType::NonFiltering,
                ),
                texture_entry(
                    3,
                    wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                // River field (flow vector, cut bank / point bar, whitewater / plume) from tile_synth.wgsl.
                texture_entry(
                    4,
                    wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // Land cover from worldgen (cover.wgsl).
                texture_entry(
                    7,
                    wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Uint,
                ),
                // The world for `synth_at` (synth.wgsl): params, macro fields, rock, river
                // segments and their bins.
                uniform_entry(8, wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE),
                texture_entry(
                    9,
                    wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                texture_entry(
                    10,
                    wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                storage_entry(11, wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE),
                storage_entry(12, wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE),
            ],
        });
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod scene layout"),
            bind_group_layouts: &[Some(&scene_bgl)],
            immediate_size: 0,
        });

        let terrain_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod render"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(0)),
        });
        let terrain_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<GridVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2],
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<NodeInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    1 => Float32x2,
                    2 => Float32,
                    3 => Float32,
                    4 => Float32,
                    5 => Float32,
                ],
            }),
        ];
        let terrain_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod terrain pipeline"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &terrain_shader,
                entry_point: Some("vs_cdlod"),
                buffers: &terrain_buffers,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &terrain_shader,
                entry_point: Some("fs_cdlod"),
                targets: &gbuf_targets(),
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(depth_state()),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let lattice_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod lattice bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE),
                storage_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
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
                bind_group_layouts: &[Some(&scene_bgl), Some(&expand_bgl)],
                immediate_size: 0,
            })),
            module: &terrain_shader,
            entry_point: Some("cs_expand"),
            compilation_options: Default::default(),
            cache: None,
        });
        let look_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cdlod lattice look"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cdlod lattice look layout"),
                bind_group_layouts: &[Some(&scene_bgl), Some(&expand_bgl)],
                immediate_size: 0,
            })),
            module: &terrain_shader,
            entry_point: Some("cs_look"),
            compilation_options: Default::default(),
            cache: None,
        });
        let light_dab_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cdlod lattice light"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cdlod lattice light layout"),
                bind_group_layouts: &[Some(&scene_bgl), Some(&expand_bgl)],
                immediate_size: 0,
            })),
            module: &terrain_shader,
            entry_point: Some("cs_light_dab"),
            compilation_options: Default::default(),
            cache: None,
        });
        let lattice_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod lattice layout"),
            bind_group_layouts: &[Some(&scene_bgl), Some(&lattice_bgl)],
            immediate_size: 0,
        });
        let lattice_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod lattice pipeline"),
            layout: Some(&lattice_layout),
            vertex: wgpu::VertexState {
                module: &terrain_shader,
                entry_point: Some("vs_lattice"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &terrain_shader,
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
        // Ground shading once per dab (cdlod.wgsl `cs_ground_list`, then `cs_ground`).
        let work_entry = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let dab_entry = texture_entry(
            0,
            wgpu::ShaderStages::COMPUTE,
            wgpu::TextureSampleType::Float { filterable: false },
        );
        let ground_list_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod ground list bgl"),
            entries: &[dab_entry, work_entry(3, false)],
        });
        let ground_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod ground shade bgl"),
            entries: &[dab_entry, shade_store_entry(1), shade_store_entry(2), work_entry(4, true)],
        });
        let ground_pipe = |label, bgl: &wgpu::BindGroupLayout, entry| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&scene_bgl), Some(bgl)],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                module: &terrain_shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let ground_list_pipeline = ground_pipe("cdlod ground list", &ground_list_bgl, "cs_ground_list");
        let ground_pipeline = ground_pipe("cdlod ground shade", &ground_bgl, "cs_ground");
        let terrain_shadow_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("cdlod terrain shadow pipeline"),
                layout: Some(&scene_layout),
                vertex: wgpu::VertexState {
                    module: &terrain_shader,
                    entry_point: Some("vs_cdlod_shadow"),
                    buffers: &terrain_buffers,
                    compilation_options: Default::default(),
                },
                fragment: None,
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(depth_state()),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });

        // Trees as fields (forest_map.wgsl, forest.wgsl): a compute pass fills the forest map,
        // one texel per lattice cell; a fullscreen pass traces it per art pixel.
        let forest_cs_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod forest map bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                texture_entry(
                    1,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                storage_entry(6, wgpu::ShaderStages::COMPUTE),
                texture_entry(
                    7,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Uint,
                ),
            ],
        });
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
            source: wgpu::ShaderSource::Wgsl(shaders::source(3)),
        });
        let forest_map_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod forest map layout"),
            bind_group_layouts: &[Some(&forest_cs_bgl), Some(&forest_cs_out_bgl)],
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
            source: wgpu::ShaderSource::Wgsl(shaders::source(4)),
        });
        let tree_parts_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod tree parts layout"),
            bind_group_layouts: &[Some(&forest_cs_bgl), Some(&parts_cs_out_bgl)],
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
            source: wgpu::ShaderSource::Wgsl(shaders::source(5)),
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

        let deco_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod settlement deco"),
            size: std::mem::size_of::<DecoUniform>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Demodulated Deferred Lighting + 2.5D Radiance Cascade pass.
        // Light pass bindings 0-11; the fragment pass adds the lit ground (12).
        let light_entries = |vis: wgpu::ShaderStages| -> Vec<wgpu::BindGroupLayoutEntry> {
            vec![
                uniform_entry(0, vis),
                texture_entry(
                    1,
                    vis,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                texture_entry(
                    2,
                    vis,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                texture_entry(
                    3,
                    vis,
                    wgpu::TextureSampleType::Depth,
                ),
                texture_entry(
                    4,
                    vis,
                    wgpu::TextureSampleType::Depth,
                ),
                sampler_entry(
                    5,
                    vis,
                    wgpu::SamplerBindingType::Comparison,
                ),
                texture_entry(
                    6,
                    vis,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                texture_entry(
                    7,
                    vis,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                texture_entry(
                    8,
                    vis,
                    wgpu::TextureSampleType::Uint,
                ),
                storage_entry(9, vis),
                texture_entry(
                    10,
                    vis,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
                texture_entry(
                    11,
                    vis,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
            ]
        };
        let mut light_frag_entries = light_entries(wgpu::ShaderStages::FRAGMENT);
        light_frag_entries.push(texture_entry(
            12,
            wgpu::ShaderStages::FRAGMENT,
            wgpu::TextureSampleType::Float { filterable: false },
        ));
        let light_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod light bgl"),
            entries: &light_frag_entries,
        });
        let light_cs_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod light compute bgl"),
            entries: &light_entries(wgpu::ShaderStages::COMPUTE),
        });
        let light_list_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod light list bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let light_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod light"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(1)),
        });
        let light_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod light layout"),
            bind_group_layouts: &[Some(&light_bgl)],
            immediate_size: 0,
        });
        let light_ground_pipeline = {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cdlod light ground layout"),
                bind_group_layouts: &[Some(&light_cs_bgl), Some(&light_list_bgl)],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("cdlod light ground pipeline"),
                layout: Some(&layout),
                module: &light_shader,
                entry_point: Some("cs_light_ground"),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let light_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod light pipeline"),
            layout: Some(&light_layout),
            vertex: wgpu::VertexState {
                module: &light_shader,
                entry_point: Some("vs_light"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &light_shader,
                entry_point: Some("fs_light"),
                targets: &[gbuf_target()],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod frame uniform"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let synth_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod synth uniform"),
            size: std::mem::size_of::<SynthParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            scale,
            synth_pipeline,
            synth_bgl,
            scene_bgl,
            light_bgl,
            light_cs_bgl,
            light_list_bgl,
            light_ground_pipeline,
            borders: borders::Borders::new(device),
            terrain_pipeline,
            lattice_pipeline,
            lattice_bgl,
            lattice_buf,
            lattice_ib,
            prof: None,
            expand_bgl,
            expand_pipeline,
            look_pipeline,
            light_dab_pipeline,
            lat_store: None,
            ground_bgl,
            ground_pipeline,
            ground_list_pipeline,
            ground_list_bgl,
            terrain_shadow_pipeline,
            prop_pipeline,
            prop_shadow_pipeline,
            tree_pipeline,
            tree_shadow_pipeline,
            house_pipeline,
            house_shadow_pipeline,
            tree_args_buf,
            tree_cells_buf,
            part_args_buf,
            parts_buf,
            tree_parts_pipeline,
            parts_cs_out_bgl,
            cached_parts_key: [f32::NAN; 8],
            forest_map_pipeline,
            forest_cs_bgl,
            forest_cs_out_bgl,
            forest_bgl,
            forest_buf,
            forest_map_view,
            cached_forest_key: [f32::NAN; 12],
            elev_cells: Vec::new(),
            smoke_pipeline,
            deco_buf,
            settlements: Vec::new(),
            clock: web_time::Instant::now(),
            time_override_s: None,
            light_pipeline,
            grid_vb,
            grid_ib,
            grid_index_count,
            tile_view,
            river_tex_view,
            tile_samp,
            shadow_view,
            shadow_samp,
            frame_buf,
            synth_buf,
            cached_tile_rect: [f32::NAN; 4],
            cached_shadow_key: [f32::NAN; 6],
            macro_view: None,
            rock_view: None,
            palette_view: None,
            swatch_view: None,
            cover_view: None,
            river_buf: None,
            river_bins_buf: None,
            river_count: 0,
            world_w_cells: 0,
            world_h_cells: 0,
            wrap_x: false,
            sea_level_m: 0.0,
            starts_world: Vec::new(),
            g_size: [0, 0],
            out_size: [0, 0],
            g_albedo_view: None,
            g_norm_view: None,
            g_depth_view: None,
            g_dab_view: None,
            shade_albedo_view: None,
            shade_normal_view: None,
            ground_work: None,
            ground_lit_view: None,
            present_tex: None,
            present_view: None,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.macro_view.is_some()
    }

    pub fn reset(&mut self) {
        self.macro_view = None;
        self.river_buf = None;
        self.river_bins_buf = None;
        self.starts_world.clear();
        self.cached_tile_rect = [f32::NAN; 4];
        self.cached_shadow_key = [f32::NAN; 6];
        self.cached_parts_key = [f32::NAN; 8];
        self.cached_forest_key = [f32::NAN; 12];
    }

    pub fn world_size_m(&self) -> (f64, f64) {
        self.scale
            .world_size_m(self.world_w_cells, self.world_h_cells)
    }

    /// Upload immutable macro world fields (including Beven & Kirkby Topographic Wetness Index
    /// and macro regolith concavity in `.a`) and extracted river SDF segments once per world.
    pub fn load_world(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World) {
        if self.palette_view.is_none() {
            self.palette_view = Some(palette::create_palette_texture(device, queue));
            self.swatch_view = Some(palette::create_swatch_texture(device, queue));
        }
        let t = &world.terrain;
        let w = t.width;
        let h = t.height;
        let cell_m = self.scale.cell_m as f32;
        let mut rgba = Vec::with_capacity(w * h * 4);

        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let e = t.elevation_m[i];
                let wl = if t.bathymetry_m[i] > 0.0 || e < t.sea_level_m {
                    t.water_level_m[i]
                } else {
                    NO_WATER
                };

                // Compute true dimensionless slope `tan(beta)` and Laplacian concavity directly
                // from canonical metre elevations (`cell_m = 100 m`).
                let ew = t
                    .index(x as i64 - 1, y as i64)
                    .map(|k| t.elevation_m[k])
                    .unwrap_or(e);
                let ee = t
                    .index(x as i64 + 1, y as i64)
                    .map(|k| t.elevation_m[k])
                    .unwrap_or(e);
                let en = t
                    .index(x as i64, y as i64 - 1)
                    .map(|k| t.elevation_m[k])
                    .unwrap_or(e);
                let es = t
                    .index(x as i64, y as i64 + 1)
                    .map(|k| t.elevation_m[k])
                    .unwrap_or(e);
                let dz_dx = (ee - ew) / (2.0 * cell_m);
                let dz_dy = (es - en) / (2.0 * cell_m);
                let tan_beta = (dz_dx * dz_dx + dz_dy * dz_dy).sqrt().max(0.005);

                // Beven & Kirkby (1979) Topographic Wetness Index: ln(a / (tan(beta) + eps)),
                // where `a` is specific catchment area per unit contour length (metres).
                let specific_a = (t.flow_accum[i].max(1) as f32 * cell_m).max(cell_m);
                let twi_raw = (specific_a / (tan_beta + 0.010)).ln();
                let twi_norm = ((twi_raw - 6.2) / 5.4).clamp(0.0, 1.0);

                // Macro 4-neighbour Laplacian concavity (`> 0` in soil-collecting basins/swales;
                // `< 0` on windswept rocky crags and plateau divides).
                let concav = ((ew + ee + en + es - 4.0 * e) / 85.0).clamp(-0.35, 0.35);
                let twi_regolith = (twi_norm * 0.68 + (0.5 + concav) * 0.32).clamp(0.0, 1.0);

                rgba.push(e);
                rgba.push(wl);
                rgba.push(t.moisture[i]);
                rgba.push(twi_regolith);
            }
        }

        let macro_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod macro world"),
            size: wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &macro_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&rgba),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((w * 16) as u32),
                rows_per_image: Some(h as u32),
            },
            wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
        );
        self.macro_view = Some(macro_tex.create_view(&wgpu::TextureViewDescriptor::default()));
        self.rock_view = Some(rock_texture(device, queue, world));
        self.cover_view = Some(create_cover_texture(device, queue, world));
        self.elev_cells = t.elevation_m.clone();

        let (mut segs, mouths) = extract_river_network(world, &self.scale, MAX_RIVER_SEGMENTS);
        self.river_count = segs.len() as u32;
        let deltas = mouths.iter().filter(|m| m.kind == RiverMouthKind::Delta).count();
        let estuaries = mouths.iter().filter(|m| m.kind == RiverMouthKind::Estuary).count();
        let barred = mouths.iter().filter(|m| m.kind == RiverMouthKind::Barred).count();
        log::info!(
            "cdlod rivers: {} segments, {} mouths ({deltas} delta, {estuaries} estuary, {barred} barred)",
            self.river_count,
            mouths.len()
        );
        if segs.is_empty() {
            segs.push(RiverSegment::zeroed());
        }
        let river_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod river segments"),
            contents: bytemuck::cast_slice(&segs),
            usage: wgpu::BufferUsages::STORAGE,
        });
        self.river_buf = Some(river_buf);
        // Bin the segments on a coarse grid by the reach of their cut (synth.wgsl), so a point
        // tests only the segments near it.
        {
            const BIN_M: f32 = 1024.0;
            let span_x = w as f32 * self.scale.cell_m as f32;
            let span_z = h as f32 * self.scale.cell_m as f32;
            let nx = (span_x / BIN_M).ceil().max(1.0) as usize;
            let nz = (span_z / BIN_M).ceil().max(1.0) as usize;
            let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nx * nz];
            for (i, sg) in segs.iter().enumerate().take(self.river_count as usize) {
                let hmax = sg.half_width_m[0].max(sg.half_width_m[1]);
                // Mouth reach (5.5 widths), valley (70 m), the river warp (19 m), a margin.
                let reach = hmax * 5.5 + 70.0 + 19.0 + 4.0;
                let lo = [sg.p0[0].min(sg.p1[0]) - reach, sg.p0[1].min(sg.p1[1]) - reach];
                let hi = [sg.p0[0].max(sg.p1[0]) + reach, sg.p0[1].max(sg.p1[1]) + reach];
                let bx0 = ((lo[0] / BIN_M).floor().max(0.0) as usize).min(nx - 1);
                let bx1 = ((hi[0] / BIN_M).floor().max(0.0) as usize).min(nx - 1);
                let bz0 = ((lo[1] / BIN_M).floor().max(0.0) as usize).min(nz - 1);
                let bz1 = ((hi[1] / BIN_M).floor().max(0.0) as usize).min(nz - 1);
                for bz in bz0..=bz1 {
                    for bx in bx0..=bx1 {
                        bins[bz * nx + bx].push(i as u32);
                    }
                }
            }
            let mut flat: Vec<u32> = Vec::with_capacity(nx * nz + 1);
            let mut at = (nx * nz + 1) as u32;
            for b in &bins {
                flat.push(at);
                at += b.len() as u32;
            }
            flat.push(at);
            for b in &bins {
                flat.extend_from_slice(b);
            }
            let max_bin = bins.iter().map(Vec::len).max().unwrap_or(0);
            log::info!("cdlod river bins: {nx}x{nz}, most segments in a bin {max_bin}");
            self.river_bins_buf = Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cdlod river bins"),
                contents: bytemuck::cast_slice(&flat),
                usage: wgpu::BufferUsages::STORAGE,
            }));
        }
        self.world_w_cells = w;
        self.world_h_cells = h;
        self.wrap_x = t.wrap_x;
        self.sea_level_m = t.sea_level_m;
        self.starts_world = world
            .manifest
            .starts
            .iter()
            .map(|s| snap_dry_hearth_site(world, &self.scale, s.x as i64, s.y as i64))
            .collect();
        self.settlements = self
            .starts_world
            .iter()
            .enumerate()
            .map(|(k, p)| {
                let seed =
                    (world.manifest.chosen_seed as u32) ^ (k as u32).wrapping_mul(0x9E37_79B9);
                settlement::layout(
                    world,
                    self.scale.cell_m,
                    glam::DVec2::new(p.x, p.z),
                    seed,
                    12,
                )
            })
            .collect();
        self.cached_tile_rect = [f32::NAN; 4];
        self.cached_shadow_key = [f32::NAN; 6];
        self.cached_parts_key = [f32::NAN; 8];
        self.cached_forest_key = [f32::NAN; 12];
        self.borders
            .load_world(device, queue, world, self.scale.cell_m as f32);
    }

    /// Region and parcel borders from game state (see borders.rs). Cheap to call every
    /// frame: the GPU table is rewritten only where it changed.
    pub fn set_borders(
        &mut self,
        queue: &wgpu::Queue,
        game: Option<&sim::GameState>,
        selected: Option<sim::RegionId>,
        hover: Option<(sim::ParcelId, borders::HoverKind)>,
        show_parcels: bool,
    ) {
        self.borders
            .update(queue, game, selected, hover, show_parcels);
    }

    /// Zero-readback GPU render (shared by interactive `app.rs` and headless snapshots).
    /// Returns `(present_view, [out_w, out_h], present_recreated)`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_live(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_world: DVec3,
        half_width_m: f32,
        yaw_deg: f32,
        pitch_deg: f32,
        out_w: u32,
        out_h: u32,
    ) -> (&wgpu::TextureView, [u32; 2], bool) {
        let out_w = out_w.max(64);
        let out_h = out_h.max(64);
        // Everything is rendered at screen pixels: a dab is ART_SCALE pixels wide.
        let (g_w, g_h) = (out_w, out_h);
        if self.g_size != [g_w, g_h] || self.g_albedo_view.is_none() {
            let mk_tex = |label, format| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: g_w,
                            height: g_h,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            self.g_albedo_view = Some(mk_tex("cdlod g_albedo", wgpu::TextureFormat::Rgba8Unorm));
            self.g_norm_view = Some(mk_tex("cdlod g_normal", wgpu::TextureFormat::Rgba8Unorm));
            self.g_dab_view = Some(mk_tex("cdlod g_dab", wgpu::TextureFormat::Rgba32Float));
            let mk_shade = |label| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: g_w,
                            height: g_h,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::STORAGE_BINDING
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            self.shade_albedo_view = Some(mk_shade("cdlod shade albedo"));
            self.shade_normal_view = Some(mk_shade("cdlod shade normal"));
            self.ground_lit_view = Some(
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("cdlod ground lit"),
                        size: wgpu::Extent3d {
                            width: g_w,
                            height: g_h,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba32Float,
                        usage: wgpu::TextureUsages::STORAGE_BINDING
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default()),
            );
            self.ground_work = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod ground work"),
                size: 16 + 4 * g_w as u64 * g_h as u64,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::INDIRECT
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.g_depth_view = Some(mk_tex("cdlod g_depth", wgpu::TextureFormat::Depth32Float));
            self.g_size = [g_w, g_h];
        }

        let mut recreated = false;
        if self.out_size != [out_w, out_h] || self.present_view.is_none() {
            let ptex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("cdlod frame"),
                size: wgpu::Extent3d {
                    width: out_w,
                    height: out_h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            self.present_view = Some(ptex.create_view(&Default::default()));
            self.present_tex = Some(ptex);
            self.out_size = [out_w, out_h];
            recreated = true;
        }

        let (ww_m, wh_m) = self
            .scale
            .world_size_m(self.world_w_cells, self.world_h_cells);
        // Snap the camera to whole screen pixels, so the world never slides under the pixel
        // grid while panning. Dabs keep their own place in the world at pixel precision.
        let target_world =
            snap_to_pixels(target_world, yaw_deg, pitch_deg, half_width_m, out_w, out_h);
        let origin = FloatingOrigin::snapped(target_world, 16.0);
        let aspect = out_w as f32 / out_h.max(1) as f32;
        let (view_proj, eye_dir, cam_right, cam_up) =
            origin.ortho_view_proj(target_world, yaw_deg, pitch_deg, half_width_m, aspect);
        let inv_view_proj = view_proj.inverse();

        let (sb, sh) = (215.0_f32.to_radians(), 30.0_f32.to_radians());
        let sun = Vec3::new(sh.cos() * sb.sin(), sh.sin(), -sh.cos() * sb.cos()).normalize();
        let focus_local = origin.to_local(target_world);
        // The shadow map moves only in whole shadow texels, in the sun's frame, so its texels
        // stay pinned to the world while panning (stable shadow maps): a window centred
        // exactly on the focus slid its texels under the ground and every shadow edge crawled.
        let shadow_core_half_m = half_width_m * 1.45;
        let shadow_half_m = shadow_core_half_m * SHADOW_RES as f32 / SHADOW_CORE_RES as f32;
        let (shadow_world, shadow_cell) = snap_to_shadow_texels(target_world, sun, shadow_core_half_m);
        let shadow_focus = origin.to_local(shadow_world);
        let sun_vp = build_sun_vp(shadow_focus, sun, shadow_half_m);

        // The terrain tile likewise moves in whole steps of 8 tile texels, so its texels stay
        // pinned to the world (heights, water depth and coastlines are read from them) and it
        // is rebuilt only when the view crosses a step, not every frame of a pan.
        let span = (half_width_m * 2.8).clamp(1_600.0, ww_m.max(wh_m) as f32);
        let tile_step = span / TILE_RES as f32 * 8.0;
        let tile_min = |c: f64, size_m: f64| {
            let lo = ((c as f32) - span * 0.5).clamp(0.0, (size_m as f32 - span).max(0.0));
            ((lo / tile_step).round() * tile_step).clamp(0.0, (size_m as f32 - span).max(0.0))
        };
        let min_x = tile_min(target_world.x, ww_m);
        let min_z = tile_min(target_world.z, wh_m);
        let tile_rect = [min_x, min_z, span, span];

        // Nearest settlement hearth campfire within view range.
        let mut hearth = [0.0_f32; 4];
        if let Some(best_start) = self.starts_world.iter().min_by(|a, b| {
            a.distance_squared(target_world)
                .total_cmp(&b.distance_squared(target_world))
        }) {
            if best_start.distance(target_world) < (span as f64) * 0.55 {
                let loc = origin.to_local(*best_start);
                hearth = [loc.x, 0.0, loc.z, 1.0];
            }
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cdlod frame"),
        });

        let mut tile_dirty = false;
        if self.cached_tile_rect != tile_rect {
            if let (Some(macro_view), Some(river_buf), Some(rock_view)) =
                (&self.macro_view, &self.river_buf, &self.rock_view)
            {
                let synth = SynthParams {
                    tile_rect,
                    dims: [
                        TILE_RES as f32,
                        self.world_w_cells as f32,
                        self.world_h_cells as f32,
                        self.scale.cell_m as f32,
                    ],
                    misc: [
                        self.scale.relief_scale,
                        self.river_count as f32,
                        if self.wrap_x { 1.0 } else { 0.0 },
                        self.sea_level_m,
                    ],
                };
                queue.write_buffer(&self.synth_buf, 0, bytemuck::bytes_of(&synth));
                let synth_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("cdlod synth bg"),
                    layout: &self.synth_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.synth_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(macro_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: river_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&self.tile_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::TextureView(rock_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wgpu::BindingResource::TextureView(&self.river_tex_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: self.river_bins_buf.as_ref().unwrap().as_entire_binding(),
                        },
                    ],
                });
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("cdlod synth pass"),
                    timestamp_writes: self.prof_c(0),
                });
                cpass.set_pipeline(&self.synth_pipeline);
                cpass.set_bind_group(0, &synth_bg, &[]);
                let groups = TILE_RES.div_ceil(16);
                cpass.dispatch_workgroups(groups, groups, 1);
                drop(cpass);
                self.cached_tile_rect = tile_rect;
                tile_dirty = true;
            }
        }

        let nodes = select_nodes(
            &self.scale,
            &origin,
            target_world,
            ww_m,
            wh_m,
            (half_width_m * 2.1) as f64,
        );
        let inst_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod instances"),
            contents: bytemuck::cast_slice(&nodes),
            usage: wgpu::BufferUsages::VERTEX,
        });

        // Settlements keep their true layout at every zoom (they used to spread about the
        // hearth as you zoomed out, so houses slid over the ground).
        let g_settle = 1.0_f32;
        // Planted landmark trees on settlement greens: the big oak, a little taller.
        let mut landmarks = [[0.0_f32; 4]; 8];
        let mut landmark_count = 0usize;
        // Clean angles square each house (and its yard) to the nearest 45 degrees.
        for st in &self.settlements {
            if let Some(t) = st.landmark_tree {
                if landmark_count < landmarks.len() {
                    let l = origin.to_local(DVec3::new(t.x, 0.0, t.y));
                    let h = TREE_TRUE_SIZE_M * 1.1 * 1.1 * SIZE_EXAGGERATION;
                    landmarks[landmark_count] = [l.x, 0.0, l.z, h];
                    landmark_count += 1;
                }
            }
        }

        // Settlements in view: ground decoration and house instances, in local metres.
        let mut deco = DecoUniform::zeroed();
        let mut houses: Vec<HouseInst> = Vec::new();
        let view_r = span as f64 * 0.75;
        // Margin round a group's box: widest path half width, worn-edge fray and contact shade.
        let deco_px_m = (half_width_m * 2.0) / out_w.max(1) as f32 * ART_SCALE as f32;
        let deco_margin = 6.0 * g_settle.max(1.0) + 3.0 * deco_px_m + 2.0;
        for st in &self.settlements {
            let hd = st
                .hearth
                .distance(glam::DVec2::new(target_world.x, target_world.z));
            if hd > view_r + st.radius() * 3.0 {
                continue;
            }
            // Generalisation (Töpfer, as for trees): zoomed out, the whole layout grows about
            // its hearth so the settlement stays a readable focal point instead of specks.
            let g = g_settle;
            let gd = g as f64;
            let loc = |p: glam::DVec2| {
                let p = st.hearth + (p - st.hearth) * gd;
                let l = origin.to_local(DVec3::new(p.x, 0.0, p.y));
                [l.x, l.z]
            };
            let (seg0, plot0) = (deco.counts[0], deco.counts[1]);
            let mut lo = [f32::MAX; 2];
            let mut hi = [f32::MIN; 2];
            let mut grow = |c: [f32; 2], r: f32| {
                lo = [lo[0].min(c[0] - r), lo[1].min(c[1] - r)];
                hi = [hi[0].max(c[0] + r), hi[1].max(c[1] + r)];
            };
            for path in &st.paths {
                for w in path.windows(2) {
                    let n = deco.counts[0] as usize;
                    if n < MAX_DECO_SEGS {
                        let (a, b) = (loc(w[0]), loc(w[1]));
                        deco.segs[n] = [a[0], a[1], b[0], b[1]];
                        deco.counts[0] += 1;
                        grow(a, 0.0);
                        grow(b, 0.0);
                    }
                }
            }
            for pl in &st.plots {
                let n = deco.counts[1] as usize;
                if n < MAX_DECO_PLOTS {
                    let c = loc(pl.pos);
                    deco.plots[n * 2] = [c[0], c[1], pl.yaw, pl.kind as u32 as f32];
                    // Yards and gardens shrink with their houses, in place.
                    let k = g * SIZE_EXAGGERATION / settlement::HOUSE_SCALE as f32;
                    deco.plots[n * 2 + 1] = [pl.half[0] * k, pl.half[1] * k, g, 0.0];
                    deco.counts[1] += 1;
                    // The green's trodden ring reaches 4 m x scale from its centre.
                    grow(c, (pl.half[0] * k).hypot(pl.half[1] * k).max(4.0 * g));
                }
            }
            let ng = deco.counts[2] as usize;
            if (deco.counts[0] > seg0 || deco.counts[1] > plot0) && ng < MAX_DECO_GROUPS {
                deco.groups[ng * 2] = [lo[0] - deco_margin, lo[1] - deco_margin, hi[0] + deco_margin, hi[1] + deco_margin];
                deco.groups[ng * 2 + 1] = [seg0 as f32, deco.counts[0] as f32, plot0 as f32, deco.counts[1] as f32];
                deco.counts[2] += 1;
            } else {
                // No group to find them by: drop this settlement's ground marks.
                deco.counts[0] = seg0;
                deco.counts[1] = plot0;
            }
            for h in &st.houses {
                if houses.len() < MAX_HOUSES {
                    let c = loc(h.pos);
                    // Laid out at HOUSE_SCALE; drawn at the shared exaggeration, in place.
                    let k = g * SIZE_EXAGGERATION / settlement::HOUSE_SCALE as f32;
                    houses.push(HouseInst {
                        pos_yaw: [c[0], c[1], h.yaw, h.length * k],
                        dims: [h.width * k, h.wall_m * k, h.roof_m * k, h.door_side],
                        seed: [h.seed, 0, 0, 0],
                    });
                }
            }
        }
        queue.write_buffer(&self.deco_buf, 0, bytemuck::bytes_of(&deco));
        let house_count = houses.len() as u32;
        let dummy_house = [HouseInst::zeroed()];
        let house_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod houses"),
            contents: bytemuck::cast_slice(if houses.is_empty() {
                &dummy_house[..]
            } else {
                &houses
            }),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
        });

        let art_px_m = (half_width_m * 2.0) / out_w.max(1) as f32 * ART_SCALE as f32;

        let frame = FrameUniform {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            sun_view_proj: sun_vp.to_cols_array_2d(),
            origin: [
                origin.origin_m.x as f32,
                0.0,
                origin.origin_m.z as f32,
                self.scale.node_grid_res as f32,
            ],
            tile_rect,
            focus: [
                focus_local.x,
                focus_local.y,
                focus_local.z,
                self.time_override_s
                    .unwrap_or_else(|| self.clock.elapsed().as_secs_f32()),
            ],
            sun: [sun.x, sun.y, sun.z, half_width_m],
            eye: [eye_dir.x, eye_dir.y, eye_dir.z, art_px_m],
            world: [TILE_RES as f32, ww_m as f32, wh_m as f32, self.sea_level_m],
            cam_right: [cam_right.x, cam_right.y, cam_right.z, 0.0],
            cam_up: [cam_up.x, cam_up.y, cam_up.z, 1.0 / SHADOW_RES as f32],
            hearth,
        };
        queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame));

        // The ground lattice over the view: spacing and growth as `dab_at`, tiles covering
        // the ground under the screen (foreshortened by the pitch) with a margin for relief.
        let lat_f = art_px_m.max(0.25).max(0.05).log2();
        let lat_k = lat_f.ceil();
        let lat_fine = (lat_k - 1.0).exp2();
        let lat_grow = lat_k - lat_f;
        let hh = half_width_m * out_h as f32 / out_w.max(1) as f32;
        let lat_r = (half_width_m.powi(2) + (hh / eye_dir.y.max(0.2)).powi(2)).sqrt() * 1.15 + 30.0;
        let tile_m = 8.0 * lat_fine;
        let fx = focus_local.x + origin.origin_m.x as f32;
        let fz = focus_local.z + origin.origin_m.z as f32;
        let lat_i0 = ((fx - lat_r) / tile_m).floor() as i32 * 8;
        let lat_j0 = ((fz - lat_r) / tile_m).floor() as i32 * 8;
        let lat_tiles = (2.0 * lat_r / tile_m).ceil() as i32 + 1;
        // The point store covers the window plus a lattice point of neighbours each side; it
        // only grows (a new side re-keys every slot, so everything is synthesised again).
        let lat_n = lat_tiles * 8 + 4;
        if self.lat_store.as_ref().is_none_or(|(_, n)| *n != lat_n) {
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod lattice points"),
                size: (lat_n as u64) * (lat_n as u64) * 64,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            self.lat_store = Some((buf, lat_n));
        }
        let lat_buf = &self.lat_store.as_ref().unwrap().0;
        let mut lat_bytes = [0u8; 48];
        // The surface mesh: a vertex every LAT_MESH_STEP lattice points, 8x8-quad tiles.
        const LAT_MESH_STEP: i32 = 4;
        let mesh_tiles = (lat_tiles + LAT_MESH_STEP - 1) / LAT_MESH_STEP;
        lat_bytes[0..16].copy_from_slice(bytemuck::cast_slice(&[lat_i0 - 2, lat_j0 - 2, mesh_tiles, lat_n]));
        lat_bytes[16..32].copy_from_slice(bytemuck::cast_slice(&[lat_fine, lat_k, lat_grow, LAT_MESH_STEP as f32]));
        lat_bytes[32..48].copy_from_slice(bytemuck::cast_slice(&[out_w as f32, out_h as f32, 0.0, 0.0f32]));
        queue.write_buffer(&self.lattice_buf, 0, &lat_bytes);
        let lattice_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod lattice bg"),
            layout: &self.lattice_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.lattice_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: lat_buf.as_entire_binding() },
            ],
        });
        let lat_instances = (mesh_tiles * mesh_tiles) as u32;


        let scene_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod scene bg"),
            layout: &self.scene_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.tile_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.tile_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        self.swatch_view
                            .as_ref()
                            .expect("load_world uploads the swatches"),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.river_tex_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.deco_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(
                        self.cover_view
                            .as_ref()
                            .expect("load_world uploads the land cover"),
                    ),
                },
                wgpu::BindGroupEntry { binding: 8, resource: self.synth_buf.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(self.macro_view.as_ref().unwrap()),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureView(self.rock_view.as_ref().unwrap()),
                },
                wgpu::BindGroupEntry { binding: 11, resource: self.river_buf.as_ref().unwrap().as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: self.river_bins_buf.as_ref().unwrap().as_entire_binding(),
                },
            ],
        });

        // Forest map window: world-fixed lattice cells round the focus, recentred in steps.
        let cell0 = forest_map_cell0(target_world);
        let map_corner = origin.to_local(DVec3::new(
            cell0[0] as f64 * FOREST_SPACING_M,
            0.0,
            cell0[1] as f64 * FOREST_SPACING_M,
        ));
        // Top of the forest layer: the highest ground in the tile plus the tallest tree.
        let top_m = self.max_ground_in(tile_rect) + FOREST_TOP_M + 40.0;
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
            tile_rect[0],
            tile_rect[1],
            tile_rect[2],
            hearth[0] + origin.origin_m.x as f32,
            hearth[2] + origin.origin_m.z as f32,
            hearth[3],
            deco.counts[0] as f32,
            deco.counts[1] as f32,
            landmark_count as f32,
            if self.cover_view.is_some() { 1.0 } else { 0.0 },
        ];
        let forest_dirty = tile_dirty || self.cached_forest_key != forest_key;
        if forest_dirty {
            let cs_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod forest map bg"),
                layout: &self.forest_cs_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.frame_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.tile_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: self.deco_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(
                            self.cover_view.as_ref().expect("land cover"),
                        ),
                    },
                ],
            });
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
                timestamp_writes: self.prof_c(1),
            });
            cpass.set_pipeline(&self.forest_map_pipeline);
            cpass.set_bind_group(0, &cs_bg, &[]);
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
            let cs_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod tree parts in bg"),
                layout: &self.forest_cs_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.frame_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.tile_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: self.deco_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(
                            self.cover_view.as_ref().expect("land cover"),
                        ),
                    },
                ],
            });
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
                timestamp_writes: self.prof_c(2),
            });
            cpass.set_pipeline(&self.tree_parts_pipeline);
            cpass.set_bind_group(0, &cs_bg, &[]);
            cpass.set_bind_group(1, &out_bg, &[]);
            cpass.dispatch_workgroups((FOREST_MAP_SIDE * FOREST_MAP_SIDE).div_ceil(64), 1, 1);
            drop(cpass);
            self.cached_parts_key = parts_key;
        }

        // Pass 1: Shadow map (cached across stationary camera frames!).
        // Keyed on the window's step, the zoom and the part refinement (yaw, art pixel): the
        // parts inside the sun's window don't change with the view, so a pan within one step
        // keeps the map.
        let shadow_key = [
            shadow_cell[0],
            shadow_cell[1],
            half_width_m.round(),
            yaw_deg,
            art_px_m,
            shadow_cell[2],
        ];
        if forest_dirty || self.cached_shadow_key != shadow_key {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.prof_r(3),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            spass.set_bind_group(0, &scene_bg, &[]);
            {
                spass.set_pipeline(&self.terrain_shadow_pipeline);
                spass.set_vertex_buffer(0, self.grid_vb.slice(..));
                spass.set_vertex_buffer(1, inst_buf.slice(..));
                spass.set_index_buffer(self.grid_ib.slice(..), wgpu::IndexFormat::Uint32);
                spass.draw_indexed(0..self.grid_index_count, 0, 0..nodes.len() as u32);
            }
            {
                spass.set_bind_group(1, &forest_bg, &[]);
                if std::env::var_os("CDLOD_NO_TREES").is_none() {
                    spass.set_pipeline(&self.tree_shadow_pipeline);
                    spass.draw_indirect(&self.part_args_buf, 0);
                }
                if house_count > 0 {
                    spass.set_pipeline(&self.house_shadow_pipeline);
                    spass.set_vertex_buffer(0, house_buf.slice(..));
                    spass.draw(0..6, 0..house_count);
                }
                if half_width_m <= 2_800.0 {
                    spass.set_pipeline(&self.prop_shadow_pipeline);
                    spass.draw(0..6, 0..(1 + PROP_SIDE * PROP_SIDE));
                }
            }
            self.cached_shadow_key = shadow_key;
        }

        // Ground lattice points that newly entered the window (cdlod.wgsl `cs_expand`).
        {
            let expand_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod lattice expand bg"),
                layout: &self.expand_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.lattice_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: self.lat_store.as_ref().unwrap().0.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.shadow_view) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.shadow_samp) },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(self.palette_view.as_ref().unwrap()),
                    },
                ],
            });
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cdlod lattice expand"),
                timestamp_writes: self.prof_c(4),
            });
            cpass.set_pipeline(&self.expand_pipeline);
            cpass.set_bind_group(0, &scene_bg, &[]);
            cpass.set_bind_group(1, &expand_bg, &[]);
            let g = (self.lat_store.as_ref().unwrap().1 as u32).div_ceil(8);
            cpass.dispatch_workgroups(g, g, 1);
            cpass.set_pipeline(&self.look_pipeline);
            cpass.dispatch_workgroups(g, g, 1);
            cpass.set_pipeline(&self.light_dab_pipeline);
            cpass.dispatch_workgroups(g, g, 1);
        }

        // Pass 2: G-buffer of dabs: material, tone, normal, depth, and each pixel's dab centre.
        let g_albedo_view = self.g_albedo_view.as_ref().unwrap();
        let g_norm_view = self.g_norm_view.as_ref().unwrap();
        let g_depth_view = self.g_depth_view.as_ref().unwrap();
        let g_dab_view = self.g_dab_view.as_ref().unwrap();
        let present_view = self.present_view.as_ref().unwrap();

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod gbuf pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: g_albedo_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: g_norm_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.5,
                                g: 1.0,
                                b: 0.5,
                                a: 0.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: g_dab_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: g_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.prof_r(5),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_bind_group(0, &scene_bg, &[]);
            {
                rpass.set_pipeline(&self.lattice_pipeline);
                rpass.set_bind_group(1, &lattice_bg, &[]);
                rpass.set_index_buffer(self.lattice_ib.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..384, 0, 0..lat_instances);
            }
            {
                rpass.set_bind_group(1, &forest_bg, &[]);
                if std::env::var_os("CDLOD_NO_TREES").is_none() {
                    rpass.set_pipeline(&self.tree_pipeline);
                    rpass.draw_indirect(&self.part_args_buf, 0);
                }
                if house_count > 0 {
                    rpass.set_pipeline(&self.house_pipeline);
                    rpass.set_vertex_buffer(0, house_buf.slice(..));
                    rpass.draw(0..6, 0..house_count);
                    rpass.set_pipeline(&self.smoke_pipeline);
                    rpass.draw(0..SMOKE_PUFFS * 6, 0..house_count);
                }
                if half_width_m <= 2_800.0 {
                    rpass.set_pipeline(&self.prop_pipeline);
                    rpass.draw(0..6, 0..(1 + PROP_SIDE * PROP_SIDE));
                }
            }
        }

        // Ground shading, once per dab.
        let shade_albedo_view = self.shade_albedo_view.as_ref().unwrap();
        let shade_normal_view = self.shade_normal_view.as_ref().unwrap();
        let ground_work = self.ground_work.as_ref().unwrap();
        // Empty list: no workgroups yet (y = z = 1), count 0.
        queue.write_buffer(ground_work, 0, bytemuck::cast_slice(&[0u32, 1, 1, 0]));
        {
            let dab_res = || wgpu::BindingResource::TextureView(g_dab_view);
            let list_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod ground list bg"),
                layout: &self.ground_list_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: dab_res() },
                    wgpu::BindGroupEntry { binding: 3, resource: ground_work.as_entire_binding() },
                ],
            });
            let ground_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod ground shade bg"),
                layout: &self.ground_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: dab_res() },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(shade_albedo_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(shade_normal_view),
                    },
                    wgpu::BindGroupEntry { binding: 4, resource: ground_work.as_entire_binding() },
                ],
            });
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cdlod ground shade pass"),
                timestamp_writes: self.prof_c(6),
            });
            cpass.set_bind_group(0, &scene_bg, &[]);
            cpass.set_bind_group(1, &list_bg, &[]);
            cpass.set_pipeline(&self.ground_list_pipeline);
            cpass.dispatch_workgroups(g_w.div_ceil(8), g_h.div_ceil(8), 1);
            cpass.set_bind_group(1, &ground_bg, &[]);
            cpass.set_pipeline(&self.ground_pipeline);
            cpass.dispatch_workgroups_indirect(ground_work, 0);
        }

        // Pass 3: Demodulated Deferred Lighting + 2-Interval 2.5D Radiance Cascade.
        let ground_lit_view = self.ground_lit_view.as_ref().unwrap();
        let light_entries = || -> Vec<wgpu::BindGroupEntry> {
            vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(g_albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(g_norm_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(g_depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.shadow_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(
                        self.palette_view
                            .as_ref()
                            .expect("load_world uploads the palette"),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(g_dab_view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(&self.borders.parcel_view),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: self.borders.buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureView(shade_albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(shade_normal_view),
                },
            ]
        };
        {
            let cs_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod light compute bg"),
                layout: &self.light_cs_bgl,
                entries: &light_entries(),
            });
            let list_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod light list bg"),
                layout: &self.light_list_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: ground_work.as_entire_binding() },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(ground_lit_view),
                    },
                ],
            });
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cdlod light ground pass"),
                timestamp_writes: self.prof_c(7),
            });
            cpass.set_pipeline(&self.light_ground_pipeline);
            cpass.set_bind_group(0, &cs_bg, &[]);
            cpass.set_bind_group(1, &list_bg, &[]);
            cpass.dispatch_workgroups_indirect(ground_work, 0);
        }
        let mut light_frag_entries = light_entries();
        light_frag_entries.push(wgpu::BindGroupEntry {
            binding: 12,
            resource: wgpu::BindingResource::TextureView(ground_lit_view),
        });
        let light_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod light bg"),
            layout: &self.light_bgl,
            entries: &light_frag_entries,
        });
        {
            let mut lpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod light pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: present_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: self.prof_r(8),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            lpass.set_pipeline(&self.light_pipeline);
            lpass.set_bind_group(0, &light_bg, &[]);
            lpass.draw(0..3, 0..1);
        }

        if let Some(p) = &self.prof {
            encoder.resolve_query_set(&p.set, 0..2 * PROF_PASSES.len() as u32, &p.resolve, 0);
            encoder.copy_buffer_to_buffer(&p.resolve, 0, &p.read, 0, p.resolve.size());
        }
        queue.submit([encoder.finish()]);
        (
            self.present_view.as_ref().unwrap(),
            [out_w, out_h],
            recreated,
        )
    }

    /// Render one snapshot frame to an RGBA8 image (GPU render + readback).
    #[allow(clippy::too_many_arguments)]
    pub fn render_snapshot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_world: DVec3,
        half_width_m: f32,
        yaw_deg: f32,
        pitch_deg: f32,
        out_w: u32,
        out_h: u32,
    ) -> Result<Vec<u8>, String> {
        self.render_snapshot_inner(
            device,
            queue,
            target_world,
            half_width_m,
            yaw_deg,
            pitch_deg,
            out_w,
            out_h,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_snapshot_inner(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_world: DVec3,
        half_width_m: f32,
        yaw_deg: f32,
        pitch_deg: f32,
        out_w: u32,
        out_h: u32,
    ) -> Result<Vec<u8>, String> {
        let (_view, [w, h], _) = self.render_live(
            device,
            queue,
            target_world,
            half_width_m,
            yaw_deg,
            pitch_deg,
            out_w,
            out_h,
        );
        let present_tex = self.present_tex.as_ref().ok_or("present texture missing")?;

        let unpadded = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod readback"),
            size: (padded * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cdlod readback copy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: present_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &read_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        // Tree and part counts, for the snapshot log (CDLOD_COUNTS=1).
        let counts_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod counts readback"),
            size: 32,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(&self.tree_args_buf, 0, &counts_buf, 0, 16);
        encoder.copy_buffer_to_buffer(&self.part_args_buf, 0, &counts_buf, 16, 16);
        queue.submit([encoder.finish()]);
        if std::env::var_os("CDLOD_COUNTS").is_some() {
            let cs = counts_buf.slice(..);
            cs.map_async(wgpu::MapMode::Read, |_| {});
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            if let Ok(d) = cs.get_mapped_range() {
                let v: &[u32] = bytemuck::cast_slice(&d);
                eprintln!("trees listed {}, tree parts {}", v[1], v[5]);
            }
        }

        let slice = read_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("map failed: {e}"))?;

        let data = slice
            .get_mapped_range()
            .map_err(|e| format!("map range failed: {e}"))?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h as usize {
            let start = row * padded as usize;
            out.extend_from_slice(&data[start..start + unpadded as usize]);
        }
        drop(data);
        read_buf.unmap();
        Ok(out)
    }
}

/// Global lattice cell of the forest map's texel (0, 0): the map is centred on the focus and
/// recentres in whole steps, so its texels stay world-fixed between steps.
fn forest_map_cell0(target_world: DVec3) -> [i64; 2] {
    let half = FOREST_MAP_SIDE as i64 / 2;
    let snap = |v: f64| {
        let c = (v / FOREST_SPACING_M).floor() as i64;
        c.div_euclid(FOREST_MAP_STEP) * FOREST_MAP_STEP - half
    };
    [snap(target_world.x), snap(target_world.z)]
}

/// Share of the forest drawn as single trees rather than as a canopy height field, by the
/// art pixel's size (forest.wgsl): every tree while the lattice spans 2 art pixels or more,
/// the canopy alone once it spans 1 or less, blended in between. The canopy's finest octave
/// is the same trees as domes, so the blend keeps them in place.
fn tree_share(art_px_m: f32) -> f32 {
    let x = (FOREST_SPACING_M as f32 / art_px_m.max(1e-3) - 1.0).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl CdlodRenderer {
    /// Highest ground (m, with relief) over the world cells under `tile_rect`, plus a margin
    /// for the synthesized crag relief.
    fn max_ground_in(&self, tile_rect: [f32; 4]) -> f32 {
        let cell = self.scale.cell_m as f32;
        let (w, h) = (self.world_w_cells, self.world_h_cells);
        if self.elev_cells.len() != w * h || w == 0 {
            return 9_000.0;
        }
        let x0 = ((tile_rect[0] / cell).floor().max(0.0) as usize).min(w - 1);
        let z0 = ((tile_rect[1] / cell).floor().max(0.0) as usize).min(h - 1);
        let x1 = (((tile_rect[0] + tile_rect[2]) / cell).ceil() as usize).clamp(x0 + 1, w);
        let z1 = (((tile_rect[1] + tile_rect[3]) / cell).ceil() as usize).clamp(z0 + 1, h);
        let mut top = f32::MIN;
        for z in z0..z1 {
            for e in &self.elev_cells[z * w + x0..z * w + x1] {
                top = top.max(*e);
            }
        }
        top.max(self.sea_level_m) * self.scale.relief_scale + 60.0
    }
}

/// `target` moved to the nearest whole shadow texel across the sun's view (its right and up
/// axes, as in `build_sun_vp`), in world metres so the lattice is world-fixed.
/// Snapped in steps of SHADOW_STEP texels on all three sun axes (along the sun too, so the
/// map's depths stay valid while it is kept); also returns the step indices.
fn snap_to_shadow_texels(target: DVec3, sun_dir: Vec3, core_half_m: f32) -> (DVec3, [f32; 3]) {
    let f = (-sun_dir).normalize();
    let right = f.cross(Vec3::Y).normalize_or(Vec3::X).as_dvec3();
    let up = right.cross(f.as_dvec3()).normalize_or(DVec3::Y);
    let step = 2.0 * core_half_m as f64 / SHADOW_CORE_RES as f64 * SHADOW_STEP as f64;
    let fd = f.as_dvec3();
    let (r, u, d) = (target.dot(right), target.dot(up), target.dot(fd));
    let snap = |v: f64| (v / step).round() * step;
    let cell = [(r / step).round() as f32, (u / step).round() as f32, (d / step).round() as f32];
    (target + right * (snap(r) - r) + up * (snap(u) - u) + fd * (snap(d) - d), cell)
}

fn build_sun_vp(focus_local: Vec3, sun_dir: Vec3, half_m: f32) -> Mat4 {
    let dist = half_m * 3.0 + 3_000.0;
    let eye = focus_local + sun_dir * dist;
    let f = (focus_local - eye).normalize();
    let right = f.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(f).normalize_or(Vec3::Y);
    let view = Mat4::from_cols(
        Vec4::new(right.x, up.x, -f.x, 0.0),
        Vec4::new(right.y, up.y, -f.y, 0.0),
        Vec4::new(right.z, up.z, -f.z, 0.0),
        Vec4::new(-right.dot(eye), -up.dot(eye), f.dot(eye), 1.0),
    );
    let near = 1.0;
    let far = dist * 2.5 + 8_000.0;
    let proj = Mat4::from_cols(
        Vec4::new(1.0 / half_m, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 1.0 / half_m, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -1.0 / (far - near), 0.0),
        Vec4::new(0.0, 0.0, -near / (far - near), 1.0),
    );
    proj * view
}

fn build_static_grid(device: &wgpu::Device, res: u32) -> (wgpu::Buffer, wgpu::Buffer, u32) {
    let side = res + 1;
    let mut verts = Vec::with_capacity((side * side) as usize);
    for z in 0..side {
        for x in 0..side {
            verts.push(GridVertex {
                uv: [x as f32 / res as f32, z as f32 / res as f32],
            });
        }
    }
    let mut indices = Vec::with_capacity((res * res * 6) as usize);
    for z in 0..res {
        for x in 0..res {
            let i0 = z * side + x;
            let i1 = i0 + 1;
            let i2 = i0 + side;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }
    let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("cdlod grid vb"),
        contents: bytemuck::cast_slice(&verts),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("cdlod grid ib"),
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    (vb, ib, indices.len() as u32)
}

/// The G-buffer's colour targets: albedo (material, tone), normal (+ surface class), and
/// the dab centre each pixel belongs to (local m).
fn gbuf_targets() -> [Option<wgpu::ColorTargetState>; 3] {
    [
        gbuf_target(),
        gbuf_target(),
        Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::Rgba32Float,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        }),
    ]
}

fn gbuf_target() -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState {
        format: wgpu::TextureFormat::Rgba8Unorm,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })
}

fn depth_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth32Float,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: Default::default(),
        bias: Default::default(),
    }
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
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

fn storage_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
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

fn shade_store_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: wgpu::TextureFormat::Rgba8Unorm,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

fn texture_entry(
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

fn storage_rw_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

fn storage_tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: wgpu::TextureFormat::Rgba32Float,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

fn sampler_entry(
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

/// Bedrock per cell, for the tile's fine relief (tile_synth.wgsl `sample_rock`):
/// r hardness 0..1, g soil depth (m), b bedded (0 massive .. 1 layered), a joint spacing (m).
/// What the rock *is* lives here; the relief it makes is the shader's rule.
fn rock_texture(device: &wgpu::Device, queue: &wgpu::Queue, world: &World) -> wgpu::TextureView {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let mut px: Vec<f32> = Vec::with_capacity(w * h * 4);
    for i in 0..w * h {
        // worldgen geology::Rock: granite, schist, basalt, sandstone, limestone, chalk, shale.
        let (hard, bedded, joint_m) = match t.rock[i] {
            0 => (0.80, 0.0, 9.0),
            1 => (0.55, 0.35, 4.0),
            2 => (0.78, 0.6, 6.0),
            3 => (0.62, 1.0, 8.0),
            4 => (0.68, 0.9, 7.0),
            5 => (0.12, 0.5, 4.0),
            _ => (0.0, 0.4, 3.0),
        };
        px.extend_from_slice(&[hard, t.soil_depth[i] as f32 / 10.0, bedded, joint_m]);
    }
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cdlod rock"),
        size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(&px),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some((w * 16) as u32),
            rows_per_image: Some(h as u32),
        },
        wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
    );
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

fn snap_dry_hearth_site(world: &World, scale: &ScaleConfig, sx: i64, sy: i64) -> DVec3 {
    let t = &world.terrain;
    let mut best = (sx, sy, -1.0e9_f32);
    for dy in -3..=3 {
        for dx in -3..=3 {
            let (x, y) = (sx + dx, sy + dy);
            let Some(i) = t.index(x, y) else { continue };
            if !t.is_land(i)
                || (t.flags[i] & flags::IS_RIVER) != 0
                || (t.flags[i] & flags::IS_COAST) != 0
            {
                continue;
            }
            let e = t.elevation_m[i];
            if e < 22.0 || e > 400.0 {
                continue;
            }
            let dist_pen = ((dx * dx + dy * dy) as f32).sqrt() * 0.15;
            let score = t.moisture[i] * 2.0 - dist_pen;
            if score > best.2 {
                best = (x, y, score);
            }
        }
    }
    DVec3::new(
        (best.0 as f64 + 0.5) * scale.cell_m,
        0.0,
        (best.1 as f64 + 0.5) * scale.cell_m,
    )
}

fn cell_tan_slope(t: &crate::world::Terrain, x: usize, y: usize, cell_m: f32) -> f32 {
    let e = t.elevation_m[y * t.width + x];
    let ew = t
        .index(x as i64 - 1, y as i64)
        .map(|k| t.elevation_m[k])
        .unwrap_or(e);
    let ee = t
        .index(x as i64 + 1, y as i64)
        .map(|k| t.elevation_m[k])
        .unwrap_or(e);
    let en = t
        .index(x as i64, y as i64 - 1)
        .map(|k| t.elevation_m[k])
        .unwrap_or(e);
    let es = t
        .index(x as i64, y as i64 + 1)
        .map(|k| t.elevation_m[k])
        .unwrap_or(e);
    let dx = (ee - ew) / (2.0 * cell_m);
    let dy = (es - en) / (2.0 * cell_m);
    (dx * dx + dy * dy).sqrt()
}

pub(crate) fn pick_focus_site(world: &World, scale: &ScaleConfig, focus_tag: &str) -> DVec3 {
    let t = &world.terrain;
    let w = t.width;
    let h = t.height;
    let cell_m = scale.cell_m as f32;
    let (ww_m, wh_m) = scale.world_size_m(w, h);

    if focus_tag == "ford" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 6..h.saturating_sub(6) {
            for x in 6..w.saturating_sub(6) {
                let i = y * w + x;
                if (t.flags[i] & flags::IS_RIVER) == 0 || (t.flags[i] & flags::IS_COAST) != 0 {
                    continue;
                }
                let e = t.elevation_m[i];
                let accum = t.flow_accum[i];
                let sl = cell_tan_slope(t, x, y, cell_m);
                if e > 30.0 && e < 450.0 && accum >= 14 && accum <= 320 && sl < 0.09 {
                    let score = t.moisture[i] * 2.2 + (accum as f32).ln() * 0.25 - sl * 8.0;
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, x, y));
                    }
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                0.0,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    } else if focus_tag == "plateau" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 8..h.saturating_sub(8) {
            for x in 8..w.saturating_sub(8) {
                let i = y * w + x;
                if !t.is_land(i) {
                    continue;
                }
                let e = t.elevation_m[i];
                let sl = cell_tan_slope(t, x, y, cell_m);
                if e > 300.0
                    && e < 1100.0
                    && sl < 0.11
                    && t.moisture[i] > 0.26
                    && t.moisture[i] < 0.72
                {
                    let score = (1.0 - sl * 6.0) + (t.flow_accum[i].min(50) as f32) * 0.04;
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, x, y));
                    }
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                0.0,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    } else if focus_tag == "peak" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 12..h.saturating_sub(12) {
            for x in 12..w.saturating_sub(12) {
                let i = y * w + x;
                if !t.is_land(i) {
                    continue;
                }
                let e = t.elevation_m[i];
                let sl = cell_tan_slope(t, x, y, cell_m);
                // Prefer tall, dramatic rocky peaks with steep flanking slopes (not flat plateaus).
                let score = e + sl * 900.0;
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, x, y));
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                0.0,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    } else if focus_tag == "source" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 12..h.saturating_sub(12) {
            for x in 12..w.saturating_sub(12) {
                let i = y * w + x;
                if !t.is_land(i) || (t.flags[i] & flags::IS_COAST) != 0 {
                    continue;
                }
                let accum = t.flow_accum[i];
                let e = t.elevation_m[i];
                let sl = cell_tan_slope(t, x, y, cell_m);
                if (6..=18).contains(&accum) && e > 420.0 && sl > 0.08 {
                    let score = e * 0.4 + sl * 1200.0 - (accum as f32 - 10.0).abs() * 15.0;
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, x, y));
                    }
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                0.0,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    } else if focus_tag == "mouth" {
        let mut best: Option<(f32, usize, usize)> = None;
        for y in 8..h.saturating_sub(8) {
            for x in 8..w.saturating_sub(8) {
                let i = y * w + x;
                if (t.flags[i] & flags::IS_RIVER) == 0 {
                    continue;
                }
                let e = t.elevation_m[i];
                let accum = t.flow_accum[i] as f32;
                let near_sea = (t.flags[i] & flags::IS_COAST) != 0 || e < 18.0;
                if near_sea && accum > 120.0 {
                    let score = accum - e * 4.0;
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, x, y));
                    }
                }
            }
        }
        if let Some((_, x, y)) = best {
            return DVec3::new(
                (x as f64 + 0.5) * scale.cell_m,
                0.0,
                (y as f64 + 0.5) * scale.cell_m,
            );
        }
    }

    if let Some(s) = world.manifest.starts.first() {
        snap_dry_hearth_site(world, scale, s.x as i64, s.y as i64)
    } else {
        DVec3::new(ww_m * 0.5, 0.0, wh_m * 0.5)
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// Headless snapshot CLI:
/// `worldgen-viewer --cdlod out.ppm [preset] [seed] [w] [h] [half_width_m] [yaw] [start|ford|plateau|peak|source|mouth]`
pub fn run_snapshot(args: &[String]) -> Result<(), String> {
    let out = args.first().cloned().unwrap_or_else(|| "cdlod.ppm".into());
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(42);
    let w: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(720);
    let half_w: f32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(4500.0);
    let yaw: f32 = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(45.0);
    let focus_tag = args.get(7).map(String::as_str).unwrap_or("start");

    let t0 = std::time::Instant::now();
    let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
        .map_err(|e| e.to_string())?;
    let scale = ScaleConfig::default();
    let (ww_m, wh_m) = scale.world_size_m(world.terrain.width, world.terrain.height);
    println!(
        "world {} ms ({:.1}x{:.1} km)",
        t0.elapsed().as_millis(),
        ww_m / 1000.0,
        wh_m / 1000.0
    );

    let target = pick_focus_site(&world, &scale, focus_tag);

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .map_err(|e| format!("no adapter: {e}"))?;
    let want_times = std::env::var_os("CDLOD_GPU_TIMES").is_some();
    let ts = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cdlod snapshot"),
        required_features: if want_times { ts } else { wgpu::Features::empty() },
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;
    println!("adapter: {}", adapter.get_info().name);

    let t1 = std::time::Instant::now();
    let mut renderer = CdlodRenderer::new(&device, scale);
    if want_times && !renderer.enable_gpu_times(&device, &queue) {
        println!("gpu times: adapter has no timestamp queries");
    }
    renderer.load_world(&device, &queue, &world);
    if std::env::var_os("CDLOD_REGIONS").is_some() {
        let (game, sel) = crate::regions::dummy_game(&world);
        renderer.set_borders(&queue, Some(&game), sel, None, std::env::var_os("SHOW_PARCELS").is_some());
    }
    let pitch = 36.0_f32;
    let rgba = renderer.render_snapshot(&device, &queue, target, half_w, yaw, pitch, w, h)?;
    println!(
        "cdlod ({focus_tag}) render {} ms (rivers: {})",
        t1.elapsed().as_millis(),
        renderer.river_count
    );
    // Steady-state frame time: the median of 8 frames panned 3 m apart, so the views that
    // depend on the camera (tree parts, shadows) redraw as they do while panning.
    {
        let mut ms = Vec::new();
        let mut gpu: Vec<Vec<(&str, f64)>> = Vec::new();
        for k in 1..=8 {
            let t = DVec3::new(target.x + 3.0 * k as f64, target.y, target.z);
            let tf = std::time::Instant::now();
            renderer.render_snapshot(&device, &queue, t, half_w, yaw, pitch, w, h)?;
            ms.push(tf.elapsed().as_secs_f64() * 1000.0);
            if let Some(g) = renderer.gpu_times(&device) {
                gpu.push(g);
            }
        }
        ms.sort_by(f64::total_cmp);
        println!("frame {:.0} ms (median of 8 panned frames)", ms[4]);
        if !gpu.is_empty() {
            // Median per pass over the panned frames.
            let mut line = String::from("gpu ms:");
            let mut total = 0.0;
            for (i, (name, _)) in gpu[0].iter().enumerate() {
                let mut v: Vec<f64> = gpu.iter().map(|g| g[i].1).collect();
                v.sort_by(f64::total_cmp);
                total += v[v.len() / 2];
                line += &format!(" {name} {:.2}", v[v.len() / 2]);
            }
            println!("{line} | sum {total:.2}");
        }
    }

    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in rgba.chunks_exact(4) {
        ppm.extend_from_slice(&px[..3]);
    }
    std::fs::write(&out, ppm).map_err(|e| e.to_string())?;
    println!("wrote {out} ({w}x{h})");
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
/// Headless animated sequence renderer on the hardware GPU (Vulkan HighPerformance):
/// `worldgen-viewer --cdlod-anim out_dir [preset] [seed] [w] [h] [half_width_m] [yaw] [start|ford|plateau|peak] [frames] [fps]`
pub fn run_anim(args: &[String]) -> Result<(), String> {
    let out_dir = args.first().cloned().unwrap_or_else(|| "anim_frames".into());
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(42);
    let w: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(960);
    let h: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(540);
    let half_w: f32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(450.0);
    let yaw: f32 = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(45.0);
    let focus_tag = args.get(7).map(String::as_str).unwrap_or("ford");
    let frames: u32 = args.get(8).and_then(|s| s.parse().ok()).unwrap_or(36);
    let fps: f32 = args.get(9).and_then(|s| s.parse().ok()).unwrap_or(15.0);

    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
        .map_err(|e| e.to_string())?;
    let scale = ScaleConfig::default();
    let target = pick_focus_site(&world, &scale, focus_tag);

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .map_err(|e| format!("no adapter: {e}"))?;
    let info = adapter.get_info();
    println!("adapter: {} ({:?}, {:?})", info.name, info.backend, info.device_type);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cdlod anim"),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;

    let mut renderer = CdlodRenderer::new(&device, scale);
    renderer.load_world(&device, &queue, &world);
    let pitch = 36.0_f32;
    let t0 = std::time::Instant::now();
    for f in 0..frames {
        renderer.time_override_s = Some(f as f32 / fps.max(1.0));
        let rgba = renderer.render_snapshot(&device, &queue, target, half_w, yaw, pitch, w, h)?;
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in rgba.chunks_exact(4) {
            ppm.extend_from_slice(&px[..3]);
        }
        let path = format!("{out_dir}/f_{f:04}.ppm");
        std::fs::write(&path, ppm).map_err(|e| e.to_string())?;
    }
    println!(
        "rendered {frames} frames ({w}x{h} @ {fps} fps) in {} ms to {out_dir}",
        t0.elapsed().as_millis()
    );
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
/// Headless camera sweep for the look audit (`scripts/look_audit.py`), one world, many frames:
/// `worldgen-viewer --cdlod-sweep shots.txt out_dir [preset] [seed] [w] [h] [start|ford|plateau]`.
/// Each non-empty line of `shots.txt` is `name half_width_m yaw pitch dx dz`: a frame centred
/// `dx, dz` metres from the focus site. Frames are written as `out_dir/name.ppm`, in order, so
/// a sweep exercises the same renderer state changes a player's camera does.
pub fn run_sweep(args: &[String]) -> Result<(), String> {
    let shots_path = args.first().ok_or("missing shots file")?;
    let out_dir = args.get(1).ok_or("missing out dir")?;
    let preset = args.get(2).cloned().unwrap_or_else(|| "continents".into());
    let seed: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(42);
    let w: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: u32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(720);
    let focus_tag = args.get(6).map(String::as_str).unwrap_or("start");
    let shots = std::fs::read_to_string(shots_path).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;

    let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
        .map_err(|e| e.to_string())?;
    let scale = ScaleConfig::default();
    let focus = pick_focus_site(&world, &scale, focus_tag);
    println!("focus {:.0} {:.0}", focus.x, focus.z);

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .map_err(|e| format!("no adapter: {e}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cdlod sweep"),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;
    let mut renderer = CdlodRenderer::new(&device, scale);
    renderer.load_world(&device, &queue, &world);

    for line in shots
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let f: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| f.get(i).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
        let name = f.first().ok_or("empty shot")?;
        let target = DVec3::new(focus.x + num(4), 0.0, focus.z + num(5));
        let rgba = renderer.render_snapshot(
            &device,
            &queue,
            target,
            num(1) as f32,
            num(2) as f32,
            num(3) as f32,
            w,
            h,
        )?;
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in rgba.chunks_exact(4) {
            ppm.extend_from_slice(&px[..3]);
        }
        std::fs::write(format!("{out_dir}/{name}.ppm"), ppm).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Moves `target` (ground plane, canonical metres) to the nearest position whose view puts
/// every world point at the same place within its screen pixel. Orthographic, so a
/// whole-pixel camera move is a whole-pixel image move: panning never resamples the world.
fn snap_to_pixels(
    target: DVec3,
    yaw_deg: f32,
    pitch_deg: f32,
    half_width_m: f32,
    out_w: u32,
    out_h: u32,
) -> DVec3 {
    let (sy, cy) = (yaw_deg as f64).to_radians().sin_cos();
    let sp = (pitch_deg as f64).to_radians().sin();
    let half_h = half_width_m as f64 * out_h as f64 / out_w.max(1) as f64;
    let ax = 2.0 * half_width_m as f64 / out_w.max(1) as f64; // metres per pixel across
    let ay = 2.0 * half_h / out_h.max(1) as f64 / sp.max(0.05); // ground metres per pixel up
    let right = DVec3::new(cy, 0.0, -sy);
    let fwd = DVec3::new(-sy, 0.0, -cy);
    let (r, f) = (target.dot(right), target.dot(fwd));
    let (rs, fs) = ((r / ax).round() * ax, (f / ay).round() * ay);
    target + right * (rs - r) + fwd * (fs - f)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// After snapping, a world point lands at the same place within its pixel whatever the
    /// target.
    #[test]
    fn pixel_snap_is_stable() {
        let (w, h) = (1280_u32, 720_u32);
        let (aw, ah) = (w, h);
        let half_w = 1_700.0_f32;
        let p = DVec3::new(20_123.4, 0.0, 15_876.5);
        let frac = |target: DVec3| {
            let t = snap_to_pixels(target, 45.0, 36.0, half_w, w, h);
            let o = FloatingOrigin::snapped(t, 16.0);
            let (vp, ..) = o.ortho_view_proj(t, 45.0, 36.0, half_w, w as f32 / h as f32);
            let c = vp * o.to_local(p).extend(1.0);
            let (x, y) = ((c.x + 1.0) * 0.5 * aw as f32, (1.0 - c.y) * 0.5 * ah as f32);
            (x - x.floor(), y - y.floor())
        };
        let a = frac(DVec3::new(20_000.0, 0.0, 16_000.0));
        for k in 1..20 {
            let b = frac(DVec3::new(
                20_000.0 + k as f64 * 3.37,
                0.0,
                16_000.0 - k as f64 * 2.11,
            ));
            let d = (
                (a.0 - b.0).abs().min(1.0 - (a.0 - b.0).abs()),
                (a.1 - b.1).abs().min(1.0 - (a.1 - b.1).abs()),
            );
            assert!(
                d.0 < 0.02 && d.1 < 0.02,
                "step {k}: within-pixel place moved {d:?}"
            );
        }
    }

    /// The forest map always reaches well past the view round the focus, and its texels
    /// stay on the same world cells while the camera moves within a step.
    #[test]
    fn forest_map_covers_the_view_and_stays_put() {
        let span = FOREST_MAP_SIDE as f64 * FOREST_SPACING_M;
        for k in 0..400 {
            let t = DVec3::new(30_000.0 + k as f64 * 37.3, 0.0, 51_000.0 - k as f64 * 21.7);
            let c = forest_map_cell0(t);
            for (v, c0) in [(t.x, c[0]), (t.z, c[1])] {
                let lo = c0 as f64 * FOREST_SPACING_M;
                assert!(
                    v - lo > 5_300.0 && lo + span - v > 5_300.0,
                    "view off the map at {v}"
                );
            }
        }
        let a = forest_map_cell0(DVec3::new(30_000.0, 0.0, 30_000.0));
        let b = forest_map_cell0(DVec3::new(30_010.0, 0.0, 29_990.0));
        assert_eq!(a, b);
        assert_eq!(tree_share(5.0), 1.0);
        assert_eq!(tree_share(40.0), 0.0);
    }
}

/// Uploads worldgen's land cover (one texel per cell) for `cover.wgsl`:
/// r = canopy | cover << 8, g = species_a | species_b << 8, b = species_mix | stand_age << 8.
fn create_cover_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &crate::world::World,
) -> wgpu::TextureView {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let mut texels: Vec<u16> = Vec::with_capacity(w * h * 4);
    for i in 0..w * h {
        texels.push(u16::from(t.canopy[i]) | u16::from(t.cover[i]) << 8);
        texels.push(u16::from(t.species_a[i]) | u16::from(t.species_b[i]) << 8);
        texels.push(u16::from(t.species_mix[i]) | u16::from(t.stand_age[i]) << 8);
        texels.push(0);
    }
    let size = wgpu::Extent3d {
        width: w as u32,
        height: h as u32,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cdlod land cover"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(&texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some((w * 8) as u32),
            rows_per_image: Some(h as u32),
        },
        size,
    );
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(not(target_arch = "wasm32"))]
/// Coastline evaluation on fresh worlds:
/// `worldgen-viewer --coast-eval out_dir [preset] [first_seed] [seed_count] [w] [h]`
/// For each seed, picks coastal sites by kind (beach, cliff, river mouth, random shore) spread
/// over the map, and renders each at close, middle and far zoom plus a steep near-plan view.
/// Writes `<seed>-<kind><n>-<zoom>.ppm` and `sites.tsv` (seed, kind, x, z, elevation, slope).
pub fn run_coast_eval(args: &[String]) -> Result<(), String> {
    let out_dir = args.first().ok_or("missing out dir")?;
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let first_seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1000);
    let count: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3);
    let w: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(960);
    let h: u32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(540);
    let per_kind: usize = std::env::var("COAST_PER_KIND").ok().and_then(|s| s.parse().ok()).unwrap_or(2);
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .map_err(|e| format!("no adapter: {e}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("coast eval"),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;

    let mut tsv = String::from("seed\tsite\tx_m\tz_m\telev_m\tslope\n");
    let mut stats_tsv = String::new();
    // (label, half width m, pitch deg)
    let zooms: [(&str, f32, f32); 4] =
        [("close", 350.0, 36.0), ("mid", 1400.0, 36.0), ("far", 5000.0, 36.0), ("plan", 2500.0, 80.0)];
    // COAST_ZOOMS=mid,plan renders only those zooms (quicker iterations).
    let only: Option<Vec<String>> =
        std::env::var("COAST_ZOOMS").ok().map(|s| s.split(',').map(|z| z.trim().to_string()).collect());
    for seed in first_seed..first_seed + count {
        let t0 = std::time::Instant::now();
        let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
            .map_err(|e| e.to_string())?;
        let scale = ScaleConfig::default();
        // COAST_SITES=<sites.tsv> re-renders the sites of an earlier run (before/after).
        let sites = match std::env::var("COAST_SITES") {
            Ok(path) => std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())?
                .lines()
                .skip(1)
                .filter_map(|l| {
                    let f: Vec<&str> = l.split('\t').collect();
                    (f.first()?.parse::<u64>().ok()? == seed).then(|| {
                        let x = (f[2].parse::<f64>().unwrap_or(0.0) / scale.cell_m) as usize;
                        let y = (f[3].parse::<f64>().unwrap_or(0.0) / scale.cell_m) as usize;
                        (f[1].to_string(), x, y)
                    })
                })
                .collect(),
            Err(_) => pick_coast_sites(&world, &scale, seed, per_kind),
        };
        if std::env::var_os("COAST_DUMP").is_some() {
            // Raw world layers per cell: hillshade (elevation) and rock id, for spotting
            // artefacts that come from generation rather than drawing.
            let t = &world.terrain;
            let (w, h) = (t.width, t.height);
            let mut shade = format!("P5\n{w} {h}\n255\n").into_bytes();
            let mut rock = format!("P6\n{w} {h}\n255\n").into_bytes();
            let pal: [[u8; 3]; 8] = [
                [200, 80, 80], [80, 200, 80], [80, 80, 200], [200, 200, 80],
                [200, 80, 200], [80, 200, 200], [240, 240, 240], [60, 60, 60],
            ];
            for y in 0..h {
                for x in 0..w {
                    let e = |dx: i64, dy: i64| t.index(x as i64 + dx, y as i64 + dy).map_or(t.elevation_m[y * w + x], |j| t.elevation_m[j]);
                    let gx = e(1, 0) - e(-1, 0);
                    let gy = e(0, 1) - e(0, -1);
                    let v = if t.elevation_m[y * w + x] < 0.0 { 40.0 } else { 150.0 + (gx * 0.7 + gy * 0.7) * 1.5 };
                    shade.push(v.clamp(0.0, 255.0) as u8);
                    rock.extend_from_slice(&pal[(t.rock[y * w + x] as usize) % 8]);
                }
            }
            std::fs::write(format!("{out_dir}/{seed}-shade.pgm"), shade).map_err(|e| e.to_string())?;
            std::fs::write(format!("{out_dir}/{seed}-rock.ppm"), rock).map_err(|e| e.to_string())?;
        }
        let stats = coast_stats(&world);
        println!("seed {seed}: {stats}");
        stats_tsv += &format!("{seed}\t{stats}\n");
        println!("seed {seed}: world {} ms, {} sites", t0.elapsed().as_millis(), sites.len());
        let mut renderer = CdlodRenderer::new(&device, scale);
        renderer.load_world(&device, &queue, &world);
        for (name, x, y) in sites {
            let t = &world.terrain;
            let i = y * t.width + x;
            let target = DVec3::new((x as f64 + 0.5) * scale.cell_m, 0.0, (y as f64 + 0.5) * scale.cell_m);
            tsv += &format!(
                "{seed}\t{name}\t{:.0}\t{:.0}\t{:.1}\t{:.3}\n",
                target.x,
                target.z,
                t.elevation_m[i],
                cell_tan_slope(t, x, y, scale.cell_m as f32)
            );
            for (zl, half_w, pitch) in zooms {
                if only.as_ref().is_some_and(|o| !o.iter().any(|z| z == zl)) {
                    continue;
                }
                let rgba = renderer.render_snapshot(&device, &queue, target, half_w, 45.0, pitch, w, h)?;
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                for px in rgba.chunks_exact(4) {
                    ppm.extend_from_slice(&px[..3]);
                }
                std::fs::write(format!("{out_dir}/{seed}-{name}-{zl}.ppm"), ppm)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    std::fs::write(format!("{out_dir}/sites.tsv"), tsv).map_err(|e| e.to_string())?;
    std::fs::write(format!("{out_dir}/stats.tsv"), stats_tsv).map_err(|e| e.to_string())?;
    Ok(())
}

/// Coastal sites of each kind, spread apart: `beach` (low gentle shore), `cliff` (high steep
/// shore), `mouth` (big river meeting the sea), `shore` (any shore cell). Deterministic per seed.
fn pick_coast_sites(world: &World, scale: &ScaleConfig, seed: u64, per_kind: usize) -> Vec<(String, usize, usize)> {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let cell_m = scale.cell_m as f32;
    let hash = |i: usize| {
        let mut z = (i as u64 ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    };
    let shore = |x: usize, y: usize| {
        let i = y * w + x;
        t.is_land(i)
            && [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dy)| {
                t.index(x as i64 + dx, y as i64 + dy)
                    .is_some_and(|j| !t.is_land(j) && t.elevation_m[j] < -0.1 && t.water_level_m[j].abs() < 0.5 && (t.flags[j] & flags::IS_RIVER) == 0)
            })
    };
    // Max elevation within r cells: how high the land rises behind the shore.
    let rise = |x: usize, y: usize, r: i64| {
        let mut m = f32::MIN;
        for dy in -r..=r {
            for dx in -r..=r {
                if let Some(j) = t.index(x as i64 + dx, y as i64 + dy) {
                    m = m.max(t.elevation_m[j]);
                }
            }
        }
        m
    };
    let mut cands: [Vec<(f32, usize, usize)>; 4] = Default::default();
    // Keep the far view (5 km half width) off the map edge.
    let m = ((5000.0 / cell_m) as usize).min(w / 4).min(h / 4);
    for y in m..h.saturating_sub(m) {
        for x in m..w.saturating_sub(m) {
            if !shore(x, y) {
                continue;
            }
            let i = y * w + x;
            let e = t.elevation_m[i];
            let r = rise(x, y, 3);
            let jitter = hash(i);
            if (t.flags[i] & flags::IS_RIVER) != 0 && t.flow_accum[i] > 60 {
                cands[2].push(((t.flow_accum[i] as f32).ln() + jitter, x, y));
            }
            if e < 6.0 && r < 20.0 {
                cands[0].push((jitter, x, y));
            }
            if r > 60.0 {
                cands[1].push((r / 100.0 + jitter, x, y));
            }
            cands[3].push((jitter, x, y));
        }
    }
    let names = ["beach", "cliff", "mouth", "shore"];
    let spacing = (6000.0 / cell_m).max(8.0);
    let mut out: Vec<(String, usize, usize)> = Vec::new();
    for (k, list) in cands.iter_mut().enumerate() {
        list.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut n = 0;
        for &(_, x, y) in list.iter() {
            if n >= per_kind {
                break;
            }
            let far = out.iter().all(|(_, ox, oy)| {
                let dx = *ox as f32 - x as f32;
                let dy = *oy as f32 - y as f32;
                dx * dx + dy * dy > spacing * spacing
            });
            if far {
                n += 1;
                out.push((format!("{}{}", names[k], n), x, y));
            }
        }
    }
    let _ = cell_m;
    out
}

/// Shore profile numbers for one world: how high the land stands at the sea and just behind
/// it, and how often the shore is steep. Sea = below 0 m (lakes are excluded).
fn coast_stats(world: &World) -> String {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let sea = |j: usize| t.elevation_m[j] < 0.0;
    let mut e0 = Vec::new();
    let mut e3 = Vec::new();
    for y in 3..h - 3 {
        for x in 3..w - 3 {
            let i = y * w + x;
            if sea(i) {
                continue;
            }
            let mut seadir = None;
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let j = ((y as i64 + dy) as usize) * w + (x as i64 + dx) as usize;
                if sea(j) {
                    seadir = Some((dx, dy));
                }
            }
            let Some((dx, dy)) = seadir else { continue };
            e0.push(t.elevation_m[i]);
            let j = ((y as i64 - 3 * dy) as usize) * w + (x as i64 - 3 * dx) as usize;
            e3.push(t.elevation_m[j]);
        }
    }
    let pct = |v: &mut Vec<f32>, p: f32| {
        v.sort_by(f32::total_cmp);
        if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f32 * p) as usize] }
    };
    let n = e0.len().max(1) as f32;
    let high = e0.iter().filter(|&&e| e > 10.0).count() as f32 / n;
    let low = e0.iter().filter(|&&e| e < 3.0).count() as f32 / n;
    format!(
        "shore_cells={} shore_elev_p10/50/90={:.1}/{:.1}/{:.1} inland300m_p50/90={:.0}/{:.0} shore>10m={:.0}% shore<3m={:.0}%",
        e0.len(),
        pct(&mut e0, 0.1),
        pct(&mut e0, 0.5),
        pct(&mut e0, 0.9),
        pct(&mut e3, 0.5),
        pct(&mut e3, 0.9),
        high * 100.0,
        low * 100.0
    )
}

/// The passes `GpuTimes` measures, in query order (begin, end per pass).
const PROF_PASSES: [&str; 9] =
    ["synth", "forest map", "tree parts", "shadow", "lattice expand", "gbuf", "ground shade", "ground light", "light"];

/// Timestamp queries round each pass, read back by the snapshot tool.
struct GpuTimes {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period_ns: f32,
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
        });
        true
    }

    fn prof_c(&self, i: usize) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        self.prof.as_ref().map(|p| wgpu::ComputePassTimestampWrites {
            query_set: &p.set,
            beginning_of_pass_write_index: Some(2 * i as u32),
            end_of_pass_write_index: Some(2 * i as u32 + 1),
        })
    }

    fn prof_r(&self, i: usize) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.prof.as_ref().map(|p| wgpu::RenderPassTimestampWrites {
            query_set: &p.set,
            beginning_of_pass_write_index: Some(2 * i as u32),
            end_of_pass_write_index: Some(2 * i as u32 + 1),
        })
    }

    /// GPU ms per pass of the last frame (passes that didn't run read as 0).
    pub fn gpu_times(&self, device: &wgpu::Device) -> Option<Vec<(&'static str, f64)>> {
        let p = self.prof.as_ref()?;
        let slice = p.read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let out = {
            let d = slice.get_mapped_range().ok()?;
            let t: &[u64] = bytemuck::cast_slice(&d);
            PROF_PASSES
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    let (a, b) = (t[2 * i], t[2 * i + 1]);
                    let ms = if b > a { (b - a) as f64 * p.period_ns as f64 / 1e6 } else { 0.0 };
                    (*n, ms)
                })
                .collect()
        };
        p.read.unmap();
        Some(out)
    }
}
