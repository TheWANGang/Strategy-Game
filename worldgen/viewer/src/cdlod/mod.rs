//! Unified CDLOD + floating-origin + compute river-SDF + GPU-instanced forest renderer (ADR 0029).
//!
//! Runs alongside `close/` during migration via:
//! `worldgen-viewer --cdlod out.ppm [preset] [seed] [w] [h] [half_width_m] [yaw]`

pub mod config;
pub mod quadtree;
pub mod river_sdf;

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::wgpu::{self, util::DeviceExt};
use glam::{DVec3, Mat4, Vec3, Vec4};

use crate::world::{self, World};

use config::{FloatingOrigin, ScaleConfig};
use quadtree::{NodeInstance, select_nodes};
use river_sdf::{RiverSegment, extract_river_segments};

const NO_WATER: f32 = -1.0e5;
const TILE_RES: u32 = 1024;
const SHADOW_RES: u32 = 2048;
const MAX_RIVER_SEGMENTS: usize = 16_384;
/// Baseline scale placeholder (actual frame resolution is zoom-adaptive in `render_snapshot`).
#[allow(dead_code)]
const ART_SCALE: u32 = 3;
const TREE_CARDS: u32 = 12;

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
    sun_view_proj: [[f32; 4]; 4],
    origin: [f32; 4],
    tile_rect: [f32; 4],
    focus: [f32; 4],
    sun: [f32; 4],
    eye: [f32; 4],
    world: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PostParams {
    params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GridVertex {
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct TreeInst {
    local_xz_size: [f32; 3],
    seed: u32,
}

pub struct CdlodRenderer {
    scale: ScaleConfig,
    synth_pipeline: wgpu::ComputePipeline,
    synth_bgl: wgpu::BindGroupLayout,
    shadow_bgl: wgpu::BindGroupLayout,
    render_bgl: wgpu::BindGroupLayout,
    terrain_pipeline: wgpu::RenderPipeline,
    terrain_shadow_pipeline: wgpu::RenderPipeline,
    voxel_pipeline: wgpu::RenderPipeline,
    voxel_shadow_pipeline: wgpu::RenderPipeline,
    prop_pipeline: wgpu::RenderPipeline,
    tree_pipeline: wgpu::RenderPipeline,
    tree_shadow_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    post_bgl: wgpu::BindGroupLayout,
    grid_vb: wgpu::Buffer,
    grid_ib: wgpu::Buffer,
    grid_index_count: u32,
    tile_view: wgpu::TextureView,
    tile_samp: wgpu::Sampler,
    shadow_view: wgpu::TextureView,
    shadow_samp: wgpu::Sampler,
    frame_buf: wgpu::Buffer,
    synth_buf: wgpu::Buffer,
    post_buf: wgpu::Buffer,
    cached_tile_rect: [f32; 4],
    macro_view: Option<wgpu::TextureView>,
    river_buf: Option<wgpu::Buffer>,
    river_count: u32,
    world_w_cells: usize,
    world_h_cells: usize,
    wrap_x: bool,
    sea_level_m: f32,
    live_size: [u32; 2],
    live_color_view: Option<wgpu::TextureView>,
    live_norm_view: Option<wgpu::TextureView>,
    live_depth_view: Option<wgpu::TextureView>,
    live_post_view: Option<wgpu::TextureView>,
}

impl CdlodRenderer {
    pub fn new(device: &wgpu::Device, scale: ScaleConfig) -> Self {
        let (grid_vb, grid_ib, grid_index_count) = build_static_grid(device, scale.node_grid_res);

        let tile_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod tile"),
            size: wgpu::Extent3d { width: TILE_RES, height: TILE_RES, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let tile_view = tile_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let tile_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cdlod tile sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod shadow map"),
            size: wgpu::Extent3d { width: SHADOW_RES, height: SHADOW_RES, depth_or_array_layers: 1 },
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
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let synth_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod synth params"),
            size: std::mem::size_of::<SynthParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod frame uniform"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let post_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod post params"),
            size: std::mem::size_of::<PostParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Compute pipeline for unified river-SDF terrain synthesis.
        let synth_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod tile synth"),
            source: wgpu::ShaderSource::Wgsl(include_str!("tile_synth.wgsl").into()),
        });
        let synth_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod synth bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                texture_entry(1, wgpu::ShaderStages::COMPUTE, wgpu::TextureSampleType::Float { filterable: false }),
                storage_entry(2, wgpu::ShaderStages::COMPUTE),
                storage_tex_entry(3),
            ],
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

        // Shadow pass bind group layout (no shadow map bound while writing to it).
        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod shadow bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                texture_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::TextureSampleType::Float { filterable: false }),
                sampler_entry(2, wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::SamplerBindingType::NonFiltering),
            ],
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod shadow layout"),
            bind_group_layouts: &[Some(&shadow_bgl)],
            immediate_size: 0,
        });
        // Shared bind group layout for terrain & tree rendering + shadows.
        let render_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod render bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                texture_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::TextureSampleType::Float { filterable: false }),
                sampler_entry(2, wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::SamplerBindingType::NonFiltering),
                texture_entry(3, wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::TextureSampleType::Depth),
                sampler_entry(4, wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::SamplerBindingType::Comparison),
            ],
        });
        let render_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod render layout"),
            bind_group_layouts: &[Some(&render_bgl)],
            immediate_size: 0,
        });

        let terrain_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod render"),
            source: wgpu::ShaderSource::Wgsl(include_str!("cdlod.wgsl").into()),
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
            layout: Some(&render_layout),
            vertex: wgpu::VertexState {
                module: &terrain_shader,
                entry_point: Some("vs_cdlod"),
                buffers: &terrain_buffers,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &terrain_shader,
                entry_point: Some("fs_cdlod"),
                targets: &[gbuf_target(), gbuf_target()],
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
        let terrain_shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod terrain shadow pipeline"),
            layout: Some(&shadow_layout),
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

        let tree_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod trees"),
            source: wgpu::ShaderSource::Wgsl(include_str!("trees.wgsl").into()),
        });
        let tree_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TreeInst>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32],
        })];
        let tree_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod tree pipeline"),
            layout: Some(&render_layout),
            vertex: wgpu::VertexState {
                module: &tree_shader,
                entry_point: Some("vs_tree"),
                buffers: &tree_buffers,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &tree_shader,
                entry_point: Some("fs_tree"),
                targets: &[gbuf_target(), gbuf_target()],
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
        let tree_shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod tree shadow pipeline"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &tree_shader,
                entry_point: Some("vs_tree_shadow"),
                buffers: &tree_buffers,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &tree_shader,
                entry_point: Some("fs_tree_shadow"),
                targets: &[],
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

        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod post"),
            source: wgpu::ShaderSource::Wgsl(include_str!("cdlod_post.wgsl").into()),
        });
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod post bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1, wgpu::ShaderStages::FRAGMENT, wgpu::TextureSampleType::Float { filterable: false }),
                texture_entry(2, wgpu::ShaderStages::FRAGMENT, wgpu::TextureSampleType::Float { filterable: false }),
                texture_entry(3, wgpu::ShaderStages::FRAGMENT, wgpu::TextureSampleType::Depth),
            ],
        });
        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cdlod post layout"),
            bind_group_layouts: &[Some(&post_bgl)],
            immediate_size: 0,
        });
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod post pipeline"),
            layout: Some(&post_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_post"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_post"),
                targets: &[gbuf_target()],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let voxel_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod voxel"),
            source: wgpu::ShaderSource::Wgsl(include_str!("voxel.wgsl").into()),
        });
        let voxel_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod voxel pipeline"),
            layout: Some(&render_layout),
            vertex: wgpu::VertexState {
                module: &voxel_shader,
                entry_point: Some("vs_voxel"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &voxel_shader,
                entry_point: Some("fs_voxel"),
                targets: &[gbuf_target(), gbuf_target()],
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
        let voxel_shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod voxel shadow pipeline"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &voxel_shader,
                entry_point: Some("vs_voxel_shadow"),
                buffers: &[],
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

        let prop_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod props"),
            source: wgpu::ShaderSource::Wgsl(include_str!("props.wgsl").into()),
        });
        let prop_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cdlod prop pipeline"),
            layout: Some(&render_layout),
            vertex: wgpu::VertexState {
                module: &prop_shader,
                entry_point: Some("vs_prop"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &prop_shader,
                entry_point: Some("fs_prop"),
                targets: &[gbuf_target(), gbuf_target()],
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

        Self {
            scale,
            synth_pipeline,
            synth_bgl,
            shadow_bgl,
            render_bgl,
            terrain_pipeline,
            terrain_shadow_pipeline,
            voxel_pipeline,
            voxel_shadow_pipeline,
            prop_pipeline,
            tree_pipeline,
            tree_shadow_pipeline,
            post_pipeline,
            post_bgl,
            grid_vb,
            grid_ib,
            grid_index_count,
            tile_view,
            tile_samp,
            shadow_view,
            shadow_samp,
            frame_buf,
            synth_buf,
            post_buf,
            cached_tile_rect: [f32::NAN; 4],
            macro_view: None,
            river_buf: None,
            river_count: 0,
            world_w_cells: 0,
            world_h_cells: 0,
            wrap_x: false,
            sea_level_m: 0.0,
            live_size: [0, 0],
            live_color_view: None,
            live_norm_view: None,
            live_depth_view: None,
            live_post_view: None,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.macro_view.is_some()
    }

    pub fn reset(&mut self) {
        self.macro_view = None;
        self.river_buf = None;
        self.cached_tile_rect = [f32::NAN; 4];
    }

    pub fn world_size_m(&self) -> (f64, f64) {
        self.scale.world_size_m(self.world_w_cells, self.world_h_cells)
    }

    /// Upload immutable macro world fields and extracted river SDF segments once per world.
    pub fn load_world(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World) {
        let t = &world.terrain;
        let w = t.width;
        let h = t.height;
        let mut rgba = Vec::with_capacity(w * h * 4);
        for i in 0..w * h {
            let e = t.elevation_m[i];
            let wl = if t.bathymetry_m[i] > 0.0 || e < t.sea_level_m {
                t.water_level_m[i]
            } else {
                NO_WATER
            };
            rgba.push(e);
            rgba.push(wl);
            rgba.push(t.moisture[i]);
            rgba.push(t.temperature_c[i]);
        }

        let macro_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod macro world"),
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
            wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        );
        self.macro_view = Some(macro_tex.create_view(&wgpu::TextureViewDescriptor::default()));

        let mut segs = extract_river_segments(world, &self.scale, MAX_RIVER_SEGMENTS);
        self.river_count = segs.len() as u32;
        if segs.is_empty() {
            segs.push(RiverSegment::zeroed());
        }
        let river_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod river segments"),
            contents: bytemuck::cast_slice(&segs),
            usage: wgpu::BufferUsages::STORAGE,
        });
        self.river_buf = Some(river_buf);
        self.world_w_cells = w;
        self.world_h_cells = h;
        self.wrap_x = t.wrap_x;
        self.sea_level_m = t.sea_level_m;
        self.cached_tile_rect = [f32::NAN; 4];
    }

    /// Zero-readback live render for the interactive egui viewer (native & WebGPU).
    /// Returns `(post_view, art_size, recreated)`.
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
        use_voxel: bool,
    ) -> (&wgpu::TextureView, [u32; 2], bool) {
        let art_scale: u32 = if half_width_m <= 2_600.0 {
            3
        } else if half_width_m <= 6_500.0 {
            2
        } else {
            1
        };
        let art_w = (out_w / art_scale).max(64);
        let art_h = (out_h / art_scale).max(64);
        let mut recreated = false;
        if self.live_size != [art_w, art_h] || self.live_post_view.is_none() {
            let mk_col = |label| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: art_w, height: art_h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            };
            self.live_color_view = Some(mk_col("cdlod live g_color").create_view(&Default::default()));
            self.live_norm_view = Some(mk_col("cdlod live g_normal").create_view(&Default::default()));
            self.live_post_view = Some(mk_col("cdlod live post").create_view(&Default::default()));
            let dtex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("cdlod live depth"),
                size: wgpu::Extent3d { width: art_w, height: art_h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.live_depth_view = Some(dtex.create_view(&Default::default()));
            self.live_size = [art_w, art_h];
            recreated = true;
        }

        let (ww_m, wh_m) = self.scale.world_size_m(self.world_w_cells, self.world_h_cells);
        let origin = FloatingOrigin::snapped(target_world, 16.0);
        let aspect = out_w as f32 / out_h.max(1) as f32;
        let (view_proj, eye_dir, cam_right, cam_up) =
            origin.ortho_view_proj(target_world, yaw_deg, pitch_deg, half_width_m, aspect);
        let (sb, sh) = (215.0_f32.to_radians(), 36.0_f32.to_radians());
        let sun = Vec3::new(sh.cos() * sb.sin(), sh.sin(), -sh.cos() * sb.cos()).normalize();
        let focus_local = origin.to_local(target_world);
        let sun_vp = build_sun_vp(focus_local, sun, half_width_m * 1.45);

        let span = (half_width_m * 2.8).clamp(1_600.0, ww_m.max(wh_m) as f32);
        let min_x = ((target_world.x as f32) - span * 0.5).clamp(0.0, (ww_m as f32 - span).max(0.0));
        let min_z = ((target_world.z as f32) - span * 0.5).clamp(0.0, (wh_m as f32 - span).max(0.0));
        let tile_rect = [min_x, min_z, span, span];

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cdlod live frame"),
        });

        if self.cached_tile_rect != tile_rect {
            if let (Some(macro_view), Some(river_buf)) = (&self.macro_view, &self.river_buf) {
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
                    label: Some("cdlod live synth bg"),
                    layout: &self.synth_bgl,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: self.synth_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(macro_view) },
                        wgpu::BindGroupEntry { binding: 2, resource: river_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.tile_view) },
                    ],
                });
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("cdlod live synth pass"),
                    timestamp_writes: None,
                });
                cpass.set_pipeline(&self.synth_pipeline);
                cpass.set_bind_group(0, &synth_bg, &[]);
                let groups = TILE_RES.div_ceil(16);
                cpass.dispatch_workgroups(groups, groups, 1);
                drop(cpass);
                self.cached_tile_rect = tile_rect;
            }
        }

        let nodes = select_nodes(&self.scale, &origin, target_world, ww_m, wh_m, (half_width_m * 2.1) as f64);
        let inst_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod live instances"),
            contents: bytemuck::cast_slice(&nodes),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let trees = scatter_trees(&origin, tile_rect, half_width_m);
        let tree_count = trees.len() as u32;
        let dummy_tree = [TreeInst::zeroed()];
        let tree_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod live trees"),
            contents: bytemuck::cast_slice(if trees.is_empty() { &dummy_tree[..] } else { &trees }),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let voxel_side: u32 = 160;
        let col_m = (half_width_m * 2.4 / voxel_side as f32).clamp(2.5, 16.0);
        let vert_step_m = (col_m * 0.28).clamp(0.9, 4.0);
        let frame = FrameUniform {
            view_proj: view_proj.to_cols_array_2d(),
            sun_view_proj: sun_vp.to_cols_array_2d(),
            origin: [
                origin.origin_m.x as f32,
                0.0,
                origin.origin_m.z as f32,
                if use_voxel { col_m } else { self.scale.node_grid_res as f32 },
            ],
            tile_rect,
            focus: [focus_local.x, focus_local.y, focus_local.z, if use_voxel { vert_step_m } else { 0.0 }],
            sun: [sun.x, sun.y, sun.z, half_width_m],
            eye: [eye_dir.x, eye_dir.y, eye_dir.z, if use_voxel { voxel_side as f32 } else { self.scale.relief_scale }],
            world: [TILE_RES as f32, ww_m as f32, wh_m as f32, self.sea_level_m],
            cam_right: [cam_right.x, cam_right.y, cam_right.z, 1.0],
            cam_up: [cam_up.x, cam_up.y, cam_up.z, 1.0 / SHADOW_RES as f32],
        };
        queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame));

        let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod live shadow bg"),
            layout: &self.shadow_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.tile_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.tile_samp) },
            ],
        });
        let render_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod live render bg"),
            layout: &self.render_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.tile_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.tile_samp) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.shadow_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.shadow_samp) },
            ],
        });
        {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod live shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            spass.set_bind_group(0, &shadow_bg, &[]);
            if use_voxel {
                spass.set_pipeline(&self.voxel_shadow_pipeline);
                spass.draw(0..30, 0..(voxel_side * voxel_side));
            } else {
                spass.set_pipeline(&self.terrain_shadow_pipeline);
                spass.set_vertex_buffer(0, self.grid_vb.slice(..));
                spass.set_vertex_buffer(1, inst_buf.slice(..));
                spass.set_index_buffer(self.grid_ib.slice(..), wgpu::IndexFormat::Uint32);
                spass.draw_indexed(0..self.grid_index_count, 0, 0..nodes.len() as u32);
            }
            if tree_count > 0 {
                spass.set_pipeline(&self.tree_shadow_pipeline);
                spass.set_vertex_buffer(0, tree_buf.slice(..));
                spass.draw(0..TREE_CARDS * 6, 0..tree_count);
            }
        }

        let color_view = self.live_color_view.as_ref().unwrap();
        let norm_view = self.live_norm_view.as_ref().unwrap();
        let depth_view = self.live_depth_view.as_ref().unwrap();
        let post_view = self.live_post_view.as_ref().unwrap();
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod live gbuf pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.40, g: 0.56, b: 0.78, a: 1.0 }), store: wgpu::StoreOp::Store },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: norm_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.5, g: 1.0, b: 0.5, a: 0.0 }), store: wgpu::StoreOp::Store },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_bind_group(0, &render_bg, &[]);
            if use_voxel {
                rpass.set_pipeline(&self.voxel_pipeline);
                rpass.draw(0..30, 0..(voxel_side * voxel_side));
            } else {
                rpass.set_pipeline(&self.terrain_pipeline);
                rpass.set_vertex_buffer(0, self.grid_vb.slice(..));
                rpass.set_vertex_buffer(1, inst_buf.slice(..));
                rpass.set_index_buffer(self.grid_ib.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..self.grid_index_count, 0, 0..nodes.len() as u32);
            }
            if tree_count > 0 {
                rpass.set_pipeline(&self.tree_pipeline);
                rpass.set_vertex_buffer(0, tree_buf.slice(..));
                rpass.draw(0..TREE_CARDS * 6, 0..tree_count);
            }
            if half_width_m <= 2_400.0 {
                rpass.set_pipeline(&self.prop_pipeline);
                rpass.draw(0..6, 0..(128 * 128));
            }
        }

        let post_params = PostParams { params: [0.16, 0.0038, 0.35, 0.0] };
        queue.write_buffer(&self.post_buf, 0, bytemuck::bytes_of(&post_params));
        let post_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod live post bg"),
            layout: &self.post_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.post_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(color_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(norm_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(depth_view) },
            ],
        });
        {
            let mut ppass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod live post pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: post_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            ppass.set_pipeline(&self.post_pipeline);
            ppass.set_bind_group(0, &post_bg, &[]);
            ppass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        (post_view, [art_w, art_h], recreated)
    }

    /// Render one snapshot frame to an RGBA8 image via Vulkan/WebGPU readback.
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
        self.render_snapshot_inner(device, queue, target_world, half_width_m, yaw_deg, pitch_deg, out_w, out_h, false)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_voxel_snapshot(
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
        self.render_snapshot_inner(device, queue, target_world, half_width_m, yaw_deg, pitch_deg, out_w, out_h, true)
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
        use_voxel: bool,
    ) -> Result<Vec<u8>, String> {
        let (ww_m, wh_m) = self.scale.world_size_m(self.world_w_cells, self.world_h_cells);
        let origin = FloatingOrigin::snapped(target_world, 16.0);
        let aspect = out_w as f32 / out_h.max(1) as f32;
        let (view_proj, eye_dir, cam_right, cam_up) =
            origin.ortho_view_proj(target_world, yaw_deg, pitch_deg, half_width_m, aspect);

        // Front-left 3/4 warm key light.
        let (sb, sh) = (215.0_f32.to_radians(), 36.0_f32.to_radians());
        let sun = Vec3::new(sh.cos() * sb.sin(), sh.sin(), -sh.cos() * sb.cos()).normalize();
        let focus_local = origin.to_local(target_world);
        let sun_vp = build_sun_vp(focus_local, sun, half_width_m * 1.45);

        let span = (half_width_m * 2.8).clamp(1_600.0, ww_m.max(wh_m) as f32);
        let min_x = ((target_world.x as f32) - span * 0.5).clamp(0.0, (ww_m as f32 - span).max(0.0));
        let min_z = ((target_world.z as f32) - span * 0.5).clamp(0.0, (wh_m as f32 - span).max(0.0));
        let tile_rect = [min_x, min_z, span, span];

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cdlod frame"),
        });

        if self.cached_tile_rect != tile_rect {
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
            let macro_view = self.macro_view.as_ref().ok_or("world not loaded")?;
            let river_buf = self.river_buf.as_ref().ok_or("river buf missing")?;
            let synth_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cdlod synth bg"),
                layout: &self.synth_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.synth_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(macro_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: river_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.tile_view) },
                ],
            });
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cdlod synth pass"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.synth_pipeline);
            cpass.set_bind_group(0, &synth_bg, &[]);
            let groups = TILE_RES.div_ceil(16);
            cpass.dispatch_workgroups(groups, groups, 1);
            drop(cpass);
            self.cached_tile_rect = tile_rect;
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

        // Deterministic world-space tree scatter inside active view (auto-culled in trees.wgsl).
        let trees = scatter_trees(&origin, tile_rect, half_width_m);
        let tree_count = trees.len() as u32;
        let dummy_tree = [TreeInst::zeroed()];
        let tree_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod tree instances"),
            contents: bytemuck::cast_slice(if trees.is_empty() {
                &dummy_tree[..]
            } else {
                &trees
            }),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let voxel_side: u32 = 160;
        let col_m = (half_width_m * 2.4 / voxel_side as f32).clamp(2.5, 16.0);
        let vert_step_m = (col_m * 0.28).clamp(0.9, 4.0);
        let frame = FrameUniform {
            view_proj: view_proj.to_cols_array_2d(),
            sun_view_proj: sun_vp.to_cols_array_2d(),
            origin: [
                origin.origin_m.x as f32,
                0.0,
                origin.origin_m.z as f32,
                if use_voxel { col_m } else { self.scale.node_grid_res as f32 },
            ],
            tile_rect,
            focus: [
                focus_local.x,
                focus_local.y,
                focus_local.z,
                if use_voxel { vert_step_m } else { 0.0 },
            ],
            sun: [sun.x, sun.y, sun.z, half_width_m],
            eye: [
                eye_dir.x,
                eye_dir.y,
                eye_dir.z,
                if use_voxel { voxel_side as f32 } else { self.scale.relief_scale },
            ],
            world: [TILE_RES as f32, ww_m as f32, wh_m as f32, self.sea_level_m],
            cam_right: [cam_right.x, cam_right.y, cam_right.z, 1.0],
            cam_up: [cam_up.x, cam_up.y, cam_up.z, 1.0 / SHADOW_RES as f32],
        };
        queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame));

        let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod shadow bg"),
            layout: &self.shadow_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.tile_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.tile_samp) },
            ],
        });
        let render_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod render bg"),
            layout: &self.render_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.tile_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.tile_samp) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.shadow_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.shadow_samp) },
            ],
        });

        // Pass 1: Shadow map (terrain + GPU-instanced trees).
        {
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
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            spass.set_bind_group(0, &shadow_bg, &[]);
            if use_voxel {
                spass.set_pipeline(&self.voxel_shadow_pipeline);
                spass.draw(0..30, 0..(voxel_side * voxel_side));
            } else {
                spass.set_pipeline(&self.terrain_shadow_pipeline);
                spass.set_vertex_buffer(0, self.grid_vb.slice(..));
                spass.set_vertex_buffer(1, inst_buf.slice(..));
                spass.set_index_buffer(self.grid_ib.slice(..), wgpu::IndexFormat::Uint32);
                spass.draw_indexed(0..self.grid_index_count, 0, 0..nodes.len() as u32);
            }
            if tree_count > 0 {
                spass.set_pipeline(&self.tree_shadow_pipeline);
                spass.set_vertex_buffer(0, tree_buf.slice(..));
                spass.draw(0..TREE_CARDS * 6, 0..tree_count);
            }
        }

        let art_scale: u32 = if half_width_m <= 2_600.0 {
            3
        } else if half_width_m <= 6_500.0 {
            2
        } else {
            1
        };
        let art_w = (out_w / art_scale).max(64);
        let art_h = (out_h / art_scale).max(64);
        let mk_col = |label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: art_w, height: art_h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let color_tex = mk_col("cdlod g_color");
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let norm_tex = mk_col("cdlod g_normal");
        let norm_view = norm_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let post_tex = mk_col("cdlod post_out");
        let post_view = post_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod depth"),
            size: wgpu::Extent3d { width: art_w, height: art_h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

        // Pass 2: G-buffer (CDLOD terrain + GPU-instanced leaf-card forests).
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod render pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.45, g: 0.64, b: 0.84, a: 1.0 }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &norm_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.5, g: 1.0, b: 0.5, a: 0.0 }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_bind_group(0, &render_bg, &[]);
            if use_voxel {
                rpass.set_pipeline(&self.voxel_pipeline);
                rpass.draw(0..30, 0..(voxel_side * voxel_side));
            } else {
                rpass.set_pipeline(&self.terrain_pipeline);
                rpass.set_vertex_buffer(0, self.grid_vb.slice(..));
                rpass.set_vertex_buffer(1, inst_buf.slice(..));
                rpass.set_index_buffer(self.grid_ib.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..self.grid_index_count, 0, 0..nodes.len() as u32);
            }
            if tree_count > 0 {
                rpass.set_pipeline(&self.tree_pipeline);
                rpass.set_vertex_buffer(0, tree_buf.slice(..));
                rpass.draw(0..TREE_CARDS * 6, 0..tree_count);
            }
            if half_width_m <= 2_400.0 {
                rpass.set_pipeline(&self.prop_pipeline);
                rpass.draw(0..6, 0..(128 * 128));
            }
        }

        // Pass 3: Subtle depth separation + gentle sunlit ridge highlights (no heavy cartoon outlines).
        let post_params = PostParams {
            params: [0.16, 0.0038, 0.35, 0.0],
        };
        queue.write_buffer(&self.post_buf, 0, bytemuck::bytes_of(&post_params));
        let post_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod post bg"),
            layout: &self.post_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.post_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&color_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&norm_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&depth_view) },
            ],
        });
        {
            let mut ppass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod post pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &post_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            ppass.set_pipeline(&self.post_pipeline);
            ppass.set_bind_group(0, &post_bg, &[]);
            ppass.draw(0..3, 0..1);
        }

        let unpadded = art_w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod readback"),
            size: (padded * art_h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &post_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &read_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(art_h),
                },
            },
            wgpu::Extent3d { width: art_w, height: art_h, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);

        let slice = read_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("map failed: {e}"))?;

        let data = slice.get_mapped_range().map_err(|e| format!("map range failed: {e}"))?;
        let mut out = Vec::with_capacity((out_w * out_h * 4) as usize);
        if art_w == out_w && art_h == out_h {
            for row in 0..out_h as usize {
                let start = row * padded as usize;
                out.extend_from_slice(&data[start..start + unpadded as usize]);
            }
        } else {
            // Sharp-bilinear upscale matching close_present.wgsl: each art pixel stays solid
            // in the middle while blending over 1 screen pixel at edges for clean silhouettes.
            let scale_x = out_w as f32 / art_w as f32;
            let scale_y = out_h as f32 / art_h as f32;
            let sample_px = |x: i32, y: i32| -> [f32; 4] {
                let cx = x.clamp(0, art_w as i32 - 1) as usize;
                let cy = y.clamp(0, art_h as i32 - 1) as usize;
                let k = cy * padded as usize + cx * 4;
                [data[k] as f32, data[k + 1] as f32, data[k + 2] as f32, data[k + 3] as f32]
            };
            for oy in 0..out_h {
                let ty = (oy as f32 + 0.5) / scale_y - 0.5;
                let y0 = ty.floor() as i32;
                let fy = (ty - y0 as f32) - 0.5;
                let wy = (fy.abs() - (0.5 - 0.5 / scale_y)).max(0.0) * scale_y;
                let dy = if fy < 0.0 { -1 } else { 1 };
                for ox in 0..out_w {
                    let tx = (ox as f32 + 0.5) / scale_x - 0.5;
                    let x0 = tx.floor() as i32;
                    let fx = (tx - x0 as f32) - 0.5;
                    let wx = (fx.abs() - (0.5 - 0.5 / scale_x)).max(0.0) * scale_x;
                    let dx = if fx < 0.0 { -1 } else { 1 };
                    let c00 = sample_px(x0, y0);
                    let c10 = sample_px(x0 + dx, y0);
                    let c01 = sample_px(x0, y0 + dy);
                    let c11 = sample_px(x0 + dx, y0 + dy);
                    for ch in 0..4 {
                        let a = c00[ch] + (c10[ch] - c00[ch]) * wx;
                        let b = c01[ch] + (c11[ch] - c01[ch]) * wx;
                        out.push((a + (b - a) * wy).round().clamp(0.0, 255.0) as u8);
                    }
                }
            }
        }
        drop(data);
        read_buf.unmap();
        Ok(out)
    }
}

/// Scatter deterministic candidate tree sites inside `tile_rect` (scaled cleanly to zoom).
/// Actual placement/culling happens on the GPU from `tile_tex` in `trees.wgsl`.
fn scatter_trees(origin: &FloatingOrigin, tile_rect: [f32; 4], half_width_m: f32) -> Vec<TreeInst> {
    // Keep roughly constant screen coverage (~120x120 lattice cap = max ~14,400 instances).
    let span = tile_rect[2];
    let spacing = (half_width_m / 46.0).clamp(32.0, 260.0);
    let nx = ((span / spacing).ceil() as i32).clamp(1, 130);
    let mut out = Vec::with_capacity((nx * nx) as usize);
    let base_ix = (tile_rect[0] / spacing).floor() as i32;
    let base_iz = (tile_rect[1] / spacing).floor() as i32;

    for gz in base_iz..(base_iz + nx) {
        for gx in base_ix..(base_ix + nx) {
            let seed = hash2(gx, gz);
            let jx = ((seed & 0xFF) as f32) / 255.0 - 0.5;
            let jz = (((seed >> 8) & 0xFF) as f32) / 255.0 - 0.5;
            let js = (((seed >> 16) & 0xFF) as f32) / 255.0;
            let wx = (gx as f64 + 0.5 + jx as f64 * 0.85) * spacing as f64;
            let wz = (gz as f64 + 0.5 + jz as f64 * 0.85) * spacing as f64;
            let crown_m = (spacing * 1.15).clamp(24.0, 240.0) * (0.78 + js * 0.52);
            out.push(TreeInst {
                local_xz_size: [
                    (wx - origin.origin_m.x) as f32,
                    (wz - origin.origin_m.z) as f32,
                    crown_m,
                ],
                seed,
            });
        }
    }
    out
}

#[inline]
fn hash2(x: i32, z: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h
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

/// Headless snapshot CLI:
/// `worldgen-viewer --cdlod out.ppm [preset] [seed] [w] [h] [half_width_m] [yaw]`
pub fn run_snapshot(args: &[String]) -> Result<(), String> {
    run_snapshot_mode(args, false)
}

/// Headless stepped-column voxel close-tier snapshot CLI:
/// `worldgen-viewer --voxel out.ppm [preset] [seed] [w] [h] [half_width_m] [yaw]`
pub fn run_voxel_snapshot(args: &[String]) -> Result<(), String> {
    run_snapshot_mode(args, true)
}

fn run_snapshot_mode(args: &[String], use_voxel: bool) -> Result<(), String> {
    let out = args.first().cloned().unwrap_or_else(|| "cdlod.ppm".into());
    let preset = args.get(1).cloned().unwrap_or_else(|| "continents".into());
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(42);
    let w: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(720);
    let half_w: f32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(4500.0);
    let yaw: f32 = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(45.0);

    let t0 = std::time::Instant::now();
    let world = world::generate(&preset, seed, 6, 1, &world::Shape::default())
        .map_err(|e| e.to_string())?;
    let scale = ScaleConfig::default();
    let (ww_m, wh_m) = scale.world_size_m(world.terrain.width, world.terrain.height);
    println!("world {} ms ({:.1}x{:.1} km)", t0.elapsed().as_millis(), ww_m / 1000.0, wh_m / 1000.0);

    let target = if let Some(s) = world.manifest.starts.first() {
        DVec3::new((s.x as f64 + 0.5) * scale.cell_m, 0.0, (s.y as f64 + 0.5) * scale.cell_m)
    } else {
        DVec3::new(ww_m * 0.5, 0.0, wh_m * 0.5)
    };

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
        label: Some("cdlod snapshot"),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;

    let t1 = std::time::Instant::now();
    let mut renderer = CdlodRenderer::new(&device, scale);
    renderer.load_world(&device, &queue, &world);
    let pitch = 36.0_f32;
    let rgba = if use_voxel {
        renderer.render_voxel_snapshot(&device, &queue, target, half_w, yaw, pitch, w, h)?
    } else {
        renderer.render_snapshot(&device, &queue, target, half_w, yaw, pitch, w, h)?
    };
    println!("{} render {} ms (rivers: {})", if use_voxel { "voxel" } else { "cdlod" }, t1.elapsed().as_millis(), renderer.river_count);

    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in rgba.chunks_exact(4) {
        ppm.extend_from_slice(&px[..3]);
    }
    std::fs::write(&out, ppm).map_err(|e| e.to_string())?;
    println!("wrote {out} ({w}x{h})");
    Ok(())
}
