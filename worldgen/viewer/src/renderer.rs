//! The rendering engine: draws a world into its own low-resolution colour + depth target.
//! It knows nothing about egui; the UI only displays the resulting texture (ADR 0013).

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::wgpu;
use glam::{Mat4, Vec3};

use crate::camera::Camera;
use crate::world::{World, flags};

pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Visual settings shared by the GPU and the CPU (picking and overlays must agree on heights).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// World units per metre of elevation (relief exaggeration).
    pub units_per_metre: f32,
    /// Quantise land heights into steps of this many units (0 = smooth).
    pub terrace_step: f32,
    /// Height of the lowest land above the sea, in units.
    pub land_lift: f32,
    /// Strength of per-voxel colour variation (0 = off).
    pub grain: f32,
    /// Most voxels per cell edge (lowered automatically when zoomed far out).
    pub detail: u32,
    /// Fine random relief within cells, in units.
    pub roughness: f32,
    /// Strength of distance haze (0 = off).
    pub haze: f32,
    /// Pixel-art shading: banded light, reduced colours with ordered dithering.
    pub pixel_art: bool,
    /// Strength of depth outlines (0 = off).
    pub outline: f32,
    /// Height of tree sprites, in cells (0 = no trees).
    pub tree_size: f32,
    /// Sun azimuth in degrees (0 = from the north, clockwise).
    pub sun_azimuth_deg: f32,
    /// Sun elevation in degrees.
    pub sun_elevation_deg: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            units_per_metre: 1.0 / 450.0,
            terrace_step: 0.2,
            land_lift: 0.35,
            grain: 1.0,
            detail: 4,
            roughness: 0.5,
            haze: 0.35,
            pixel_art: true,
            outline: 1.0,
            tree_size: 0.9,
            sun_azimuth_deg: 315.0,
            sun_elevation_deg: 40.0,
        }
    }
}

/// Visible surface height in world units. Must match `surface()` in terrain.wgsl.
pub fn surface_units(world: &World, look: &Look, i: usize) -> f32 {
    let t = &world.terrain;
    let f = t.flags[i];
    if f & flags::IS_LAND == 0 {
        if t.material_id[i] == 3 || t.water_level_m[i] > 0.5 {
            return look.land_lift + t.water_level_m[i] * look.units_per_metre - 0.15;
        }
        return 0.0;
    }
    look.land_lift + t.elevation_m[i].max(0.0) * look.units_per_metre
}

/// Smooth surface at continuous cell coordinates, as the voxels see it (without their fine
/// noise). Must match `smooth_surface` in terrain.wgsl. Water cells stay flat.
pub fn surface_smooth(world: &World, look: &Look, x: f32, z: f32) -> f32 {
    let t = &world.terrain;
    let at = |cx: i64, cz: i64| -> f32 {
        let cz = cz.clamp(0, t.height as i64 - 1);
        let cx = if t.wrap_x { cx } else { cx.clamp(0, t.width as i64 - 1) };
        t.index(cx, cz).map(|i| surface_units(world, look, i)).unwrap_or(0.0)
    };
    let (cx, cz) = (x.floor() as i64, z.floor() as i64);
    if let Some(i) = t.index(cx, cz) {
        if !t.is_land(i) {
            return surface_units(world, look, i);
        }
    }
    let fx = x - 0.5;
    let fz = z - 0.5;
    let (ix, iz) = (fx.floor() as i64, fz.floor() as i64);
    let (tx, tz) = (fx - fx.floor(), fz - fz.floor());
    let h0 = at(ix, iz) * (1.0 - tx) + at(ix + 1, iz) * tx;
    let h1 = at(ix, iz + 1) * (1.0 - tx) + at(ix + 1, iz + 1) * tx;
    (h0 * (1.0 - tz) + h1 * tz).max(look.land_lift * 0.6)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    sun: [f32; 4],
    dims: [f32; 4],
    look: [f32; 4],
    target_px: [f32; 4],
    mode: [u32; 4],
    hover: [i32; 4],
    region: [i32; 4],
    detail: [u32; 4],
    pixel: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TreeInstance {
    pos: [f32; 3],
    kind: u32,
    seed: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuCell {
    elevation: f32,
    water: f32,
    temperature: f32,
    moisture: f32,
    p0: u32,
    p1: u32,
    basin: u32,
    flow: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct OverlayVertex {
    pos: [f32; 3],
    offset_px: [f32; 2],
    colour: [f32; 4],
}

/// What the strategic overlay shows.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayOptions {
    pub routes: [bool; 6],
    pub places: [bool; 6],
    pub canals: bool,
    pub starts: bool,
    pub xray: bool,
}

impl Default for OverlayOptions {
    fn default() -> Self {
        Self {
            routes: [true; 6],
            places: [true; 6],
            canals: true,
            starts: true,
            xray: true,
        }
    }
}

struct WorldGpu {
    cell_count: u32,
    bind_group: wgpu::BindGroup,
    _cells: wgpu::Buffer,
}

struct Target {
    size: [u32; 2],
    scene_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    color_view: wgpu::TextureView,
    post_bind_group: wgpu::BindGroup,
}

#[derive(Default)]
struct OverlayGpu {
    lines: Option<(wgpu::Buffer, u32)>,
    markers: Option<(wgpu::Buffer, u32)>,
    trees: Option<(wgpu::Buffer, u32)>,
    built_for: Option<(Look, OverlayOptions)>,
}

pub struct Renderer {
    globals: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    terrain_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    tree_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    post_layout: wgpu::BindGroupLayout,
    post_params: wgpu::Buffer,
    line_solid: wgpu::RenderPipeline,
    line_xray: wgpu::RenderPipeline,
    marker_solid: wgpu::RenderPipeline,
    marker_xray: wgpu::RenderPipeline,
    overlay_bind_group: wgpu::BindGroup,
    world: Option<WorldGpu>,
    target: Option<Target>,
    overlay: OverlayGpu,
}

/// Per-frame parameters.
pub struct FrameParams<'a> {
    pub camera: &'a Camera,
    pub look: &'a Look,
    pub mode: u32,
    pub time: f32,
    pub hover: Option<(i64, i64)>,
    pub overlay: &'a OverlayOptions,
    pub show_overlay: bool,
    /// Highest visible surface, in units (bounds what can be on screen).
    pub max_height: f32,
}

/// Most voxel columns drawn per frame; detail drops when more would be in view.
const VOXEL_BUDGET: u64 = 3_000_000;

impl Renderer {
    pub fn new(device: &wgpu::Device) -> Self {
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrain layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let overlay_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("overlay layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let overlay_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("overlay bind group"),
            layout: &overlay_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });

        let terrain_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("terrain.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("terrain.wgsl").into()),
        });
        let overlay_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("overlay.wgsl").into()),
        });

        let terrain_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("terrain pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let terrain_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terrain"),
            layout: Some(&terrain_layout),
            vertex: wgpu::VertexState {
                module: &terrain_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &terrain_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky"),
            layout: Some(&terrain_layout),
            vertex: wgpu::VertexState {
                module: &terrain_shader,
                entry_point: Some("vs_sky"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &terrain_shader,
                entry_point: Some("fs_sky"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let tree_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32, 2 => Uint32];
        let tree_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("trees"),
            layout: Some(&terrain_layout),
            vertex: wgpu::VertexState {
                module: &terrain_shader,
                entry_point: Some("vs_tree"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<TreeInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &tree_attrs,
                })],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &terrain_shader,
                entry_point: Some("fs_tree"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("post.wgsl").into()),
        });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let post_params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post params"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post pipeline layout"),
            bind_group_layouts: &[Some(&post_layout)],
            immediate_size: 0,
        });
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("post"),
            layout: Some(&post_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let overlay_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("overlay pipeline layout"),
            bind_group_layouts: &[Some(&overlay_layout)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4];
        let make_overlay = |label: &str, topology, xray: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&overlay_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &overlay_shader,
                    entry_point: Some(if xray { "vs_xray" } else { "vs_solid" }),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<OverlayVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attrs,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(if xray {
                        wgpu::CompareFunction::Always
                    } else {
                        wgpu::CompareFunction::LessEqual
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &overlay_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let line_solid = make_overlay("lines", wgpu::PrimitiveTopology::LineList, false);
        let line_xray = make_overlay("lines x-ray", wgpu::PrimitiveTopology::LineList, true);
        let marker_solid = make_overlay("markers", wgpu::PrimitiveTopology::TriangleList, false);
        let marker_xray = make_overlay("markers x-ray", wgpu::PrimitiveTopology::TriangleList, true);

        Self {
            globals,
            layout,
            terrain_pipeline,
            sky_pipeline,
            tree_pipeline,
            post_pipeline,
            post_layout,
            post_params,
            line_solid,
            line_xray,
            marker_solid,
            marker_xray,
            overlay_bind_group,
            world: None,
            target: None,
            overlay: OverlayGpu::default(),
        }
    }

    /// Upload a world's per-cell data once; dynamic changes never touch this buffer.
    pub fn set_world(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World) {
        let t = &world.terrain;
        let n = t.width * t.height;
        let mut cells = Vec::with_capacity(n);
        for i in 0..n {
            cells.push(GpuCell {
                elevation: t.elevation_m[i],
                water: t.water_level_m[i],
                temperature: t.temperature_c[i],
                moisture: t.moisture[i],
                p0: u32::from(t.material_id[i])
                    | u32::from(t.biome_id[i]) << 8
                    | u32::from(t.flags[i]) << 16
                    | u32::from(t.shade_seed[i]) << 24,
                p1: u32::from(t.resource_mask[i])
                    | u32::from(t.flow_dir[i]) << 8
                    | u32::from(t.plate_id[i]) << 16,
                basin: t.basin_id[i],
                flow: t.flow_accum[i],
            });
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cells"),
            size: (n * std::mem::size_of::<GpuCell>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&cells));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("terrain bind group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        self.world = Some(WorldGpu {
            cell_count: n as u32,
            bind_group,
            _cells: buffer,
        });
        self.overlay = OverlayGpu::default();
    }

    fn ensure_target(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return false;
        }
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let tex = |label: &str, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let scene_view = tex("world scene", COLOR_FORMAT).create_view(&Default::default());
        let depth_view = tex("world depth", DEPTH_FORMAT).create_view(&Default::default());
        let color_view = tex("world colour", COLOR_FORMAT).create_view(&Default::default());
        let post_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post bind group"),
            layout: &self.post_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&scene_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.post_params.as_entire_binding(),
                },
            ],
        });
        self.target = Some(Target {
            size,
            scene_view,
            depth_view,
            color_view,
            post_bind_group,
        });
        true
    }

    /// The colour target, for display by the UI.
    pub fn color_view(&self) -> Option<&wgpu::TextureView> {
        self.target.as_ref().map(|t| &t.color_view)
    }

    fn rebuild_overlay(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World, look: &Look, opts: &OverlayOptions) {
        let mut lines: Vec<OverlayVertex> = Vec::new();
        let mut markers: Vec<OverlayVertex> = Vec::new();
        let t = &world.terrain;
        let w = t.width as f32;
        let lift = 0.08;
        let height_at = |x: u16, y: u16| -> f32 {
            surface_smooth(world, look, x as f32 + 0.5, y as f32 + 0.5) + 0.1
        };
        let colour = |c: [u8; 3], a: f32| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, a];
        let mut add_path = |path: &[[u16; 2]], col: [f32; 4]| {
            let mut prev: Option<[f32; 3]> = None;
            for p in path {
                let mut x = p[0] as f32 + 0.5;
                let y = height_at(p[0], p[1]) + lift;
                let z = p[1] as f32 + 0.5;
                if let Some(q) = prev {
                    // Unwrap across the seam so the segment stays short.
                    if t.wrap_x {
                        while x - q[0] > w / 2.0 {
                            x -= w;
                        }
                        while q[0] - x > w / 2.0 {
                            x += w;
                        }
                    }
                    lines.push(OverlayVertex { pos: q, offset_px: [0.0, 0.0], colour: col });
                    lines.push(OverlayVertex { pos: [x, y, z], offset_px: [0.0, 0.0], colour: col });
                }
                prev = Some([x, y, z]);
            }
        };
        for r in &world.manifest.routes {
            let k = crate::world::RouteKind::ALL.iter().position(|&k| k == r.kind).unwrap_or(0);
            if opts.routes[k] {
                add_path(&r.path, colour(r.kind.color(), 0.9));
            }
        }
        if opts.canals {
            for c in &world.manifest.candidate_canals {
                add_path(&c.path, colour([255, 80, 255], 1.0));
            }
        }
        let mut add_marker = |x: u16, y: u16, col: [f32; 4], size: f32, diamond: bool| {
            let pos = [x as f32 + 0.5, height_at(x, y) + 0.3, y as f32 + 0.5];
            let outline = [0.05, 0.05, 0.08, col[3]];
            for (s, c) in [(size + 1.0, outline), (size, col)] {
                let corners: [[f32; 2]; 4] = if diamond {
                    [[0.0, -s], [s, 0.0], [0.0, s], [-s, 0.0]]
                } else {
                    [[-s, -s], [s, -s], [s, s], [-s, s]]
                };
                for idx in [0, 1, 2, 0, 2, 3] {
                    markers.push(OverlayVertex { pos, offset_px: corners[idx], colour: c });
                }
            }
        };
        for p in &world.manifest.places {
            let k = crate::world::PlaceKind::ALL.iter().position(|&k| k == p.kind).unwrap_or(0);
            if opts.places[k] {
                let size = 1.5 + (p.capacity as f32).sqrt().min(4.0) * 0.5;
                add_marker(p.x, p.y, colour(p.kind.color(), 1.0), size, false);
            }
        }
        if opts.starts {
            for s in &world.manifest.starts {
                add_marker(s.x, s.y, colour([255, 255, 255], 1.0), 4.0, true);
            }
        }
        // Tree sprites on forested ground: a few per cell, at stable random spots.
        let mut trees: Vec<TreeInstance> = Vec::new();
        if look.tree_size > 0.0 {
            for i in 0..t.width * t.height {
                if !t.is_land(i) || t.flags[i] & flags::IS_RIVER != 0 {
                    continue;
                }
                let (kind, count) = match t.material_id[i] {
                    16 => (0u32, 4u32),          // boreal forest: conifers
                    14 => (1, 4),                // temperate forest: broadleaf
                    15 => (2, 5),                // tropical rainforest
                    11 => (3, 1),                // savanna: scattered acacias
                    9 | 17 if t.moisture[i] > 0.55 => (if t.temperature_c[i] < 6.0 { 0 } else { 1 }, 1),
                    18 if t.temperature_c[i] > -2.0 && t.moisture[i] > 0.5 => (0, 1),
                    _ => continue,
                };
                let (cx, cz) = ((i % t.width) as f32, (i / t.width) as f32);
                for k in 0..count {
                    let h = hash(i as u32, k);
                    if kind == 3 && h % 3 != 0 {
                        continue;
                    }
                    let x = cx + ((h & 0xff) as f32 / 255.0) * 0.9 + 0.05;
                    let z = cz + (((h >> 8) & 0xff) as f32 / 255.0) * 0.9 + 0.05;
                    let y = surface_smooth(world, look, x, z);
                    trees.push(TreeInstance { pos: [x, y, z], kind, seed: h >> 16 });
                }
            }
        }
        // Draw back to front is not needed (opaque, depth-tested), but keep a stable order.
        self.overlay.trees = if trees.is_empty() {
            None
        } else {
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("trees"),
                size: std::mem::size_of_val(trees.as_slice()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, bytemuck::cast_slice(&trees));
            Some((buf, trees.len() as u32))
        };

        let make = |label: &str, v: &[OverlayVertex]| -> Option<(wgpu::Buffer, u32)> {
            if v.is_empty() {
                return None;
            }
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of_val(v) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, bytemuck::cast_slice(v));
            Some((buf, v.len() as u32))
        };
        self.overlay.lines = make("route lines", &lines);
        self.overlay.markers = make("place markers", &markers);
        self.overlay.built_for = Some((*look, opts.clone()));
    }

    /// Render one frame into the target. Returns true if the target texture was recreated.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        size: [u32; 2],
        p: &FrameParams<'_>,
    ) -> bool {
        let size = [size[0].clamp(1, 4096), size[1].clamp(1, 4096)];
        let recreated = self.ensure_target(device, size);
        if self.overlay.built_for.as_ref() != Some(&(*p.look, p.overlay.clone())) {
            self.rebuild_overlay(device, queue, world, p.look, p.overlay);
        }
        let t = &world.terrain;
        let aspect = size[0] as f32 / size[1] as f32;
        let mut view_proj: Mat4 = p.camera.view_proj(aspect);
        // Snap the world to the pixel grid so panning moves it in whole pixels (no shimmer).
        let o = view_proj * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
        let px = (o.x * 0.5 + 0.5) * size[0] as f32;
        let py = (o.y * 0.5 + 0.5) * size[1] as f32;
        let dx = (px.round() - px) * 2.0 / size[0] as f32;
        let dy = (py.round() - py) * 2.0 / size[1] as f32;
        view_proj = Mat4::from_translation(Vec3::new(dx, dy, 0.0)) * view_proj;
        let px_per_cell = size[1] as f32 / (2.0 * p.camera.zoom);
        let az = p.look.sun_azimuth_deg.to_radians();
        let el = p.look.sun_elevation_deg.to_radians();
        // x = east, z = south, y = up. Azimuth 0 = sun in the north (-z).
        let sun = Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos());
        let (wx, wz) = p.camera.facing_walls();
        // Voxels no larger than about a pixel, so terrain reads as pixel texture, not cubes.
        let max_detail = p.look.detail.min(px_per_cell.floor().max(1.0) as u32);
        let (region, detail) = visible_region(p.camera, aspect, p.max_height, world, max_detail);
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            sun: [sun.x, sun.y, sun.z, 0.0],
            dims: [t.width as f32, t.height as f32, p.look.units_per_metre, p.time],
            look: [p.look.terrace_step, p.look.land_lift, p.look.grain, p.look.roughness],
            target_px: [size[0] as f32, size[1] as f32, p.camera.zoom, p.look.haze],
            mode: [p.mode, u32::from(t.wrap_x), u32::from(wx), u32::from(wz)],
            hover: match p.hover {
                Some((x, y)) => [x as i32, y as i32, 1, 0],
                None => [0, 0, 0, 0],
            },
            region,
            detail: [detail, 0, 0, 0],
            pixel: [
                if p.look.pixel_art { 1.0 } else { 0.0 },
                p.look.outline,
                p.look.tree_size,
                px_per_cell,
            ],
        };
        // Outline threshold: bigger than the depth step between neighbouring pixels on
        // gently sloping ground, smaller than a cliff.
        let units_per_px = 2.0 * p.camera.zoom / size[1] as f32;
        let threshold = (units_per_px * 2.5 + 0.12) / 5999.0;
        queue.write_buffer(&self.post_params, 0, bytemuck::cast_slice(&[p.look.outline, threshold, 0.0, 0.0]));
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));

        let Some(target) = self.target.as_ref() else {
            return recreated;
        };
        let instances = if t.wrap_x { 3 } else { 1 };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("world frame"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("world pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.035,
                            g: 0.04,
                            b: 0.07,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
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
            if let Some(wg) = &self.world {
                pass.set_bind_group(0, &wg.bind_group, &[]);
                pass.set_pipeline(&self.sky_pipeline);
                pass.draw(0..3, 0..1);
                let columns = region[2] as u32 * region[3] as u32;
                if columns > 0 {
                    pass.set_pipeline(&self.terrain_pipeline);
                    pass.draw(0..columns * 18, 0..1);
                }
                if let Some((b, n)) = &self.overlay.trees {
                    pass.set_pipeline(&self.tree_pipeline);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..6, 0..*n);
                }
                let _ = wg.cell_count;
            }
            if p.show_overlay {
            pass.set_bind_group(0, &self.overlay_bind_group, &[]);
            let layers: [(&Option<(wgpu::Buffer, u32)>, &wgpu::RenderPipeline, &wgpu::RenderPipeline); 2] = [
                (&self.overlay.lines, &self.line_xray, &self.line_solid),
                (&self.overlay.markers, &self.marker_xray, &self.marker_solid),
            ];
            for (buf, xray, solid) in layers {
                if let Some((b, n)) = buf {
                    pass.set_vertex_buffer(0, b.slice(..));
                    if p.overlay.xray {
                        pass.set_pipeline(xray);
                        pass.draw(0..*n, 0..instances);
                    }
                    pass.set_pipeline(solid);
                    pass.draw(0..*n, 0..instances);
                }
            }
            }
        }
        {
            let mut post = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("outline pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color_view,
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
            post.set_pipeline(&self.post_pipeline);
            post.set_bind_group(0, &target.post_bind_group, &[]);
            post.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        recreated
    }
}

/// The block of voxel columns that can be on screen, and the detail level (voxels per cell
/// edge) that keeps it within the budget. Returns ([x0, z0, across, down], detail).
fn visible_region(cam: &Camera, aspect: f32, max_h: f32, world: &World, max_detail: u32) -> ([i32; 4], u32) {
    let t = &world.terrain;
    let mut min = [f32::MAX; 2];
    let mut max = [f32::MIN; 2];
    for ndc in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
        let (o, d) = cam.ray(aspect, ndc);
        if d.y.abs() < 1e-4 {
            continue;
        }
        for plane in [-0.5, max_h] {
            let tt = (plane - o.y) / d.y;
            let pt = o + d * tt;
            min[0] = min[0].min(pt.x);
            min[1] = min[1].min(pt.z);
            max[0] = max[0].max(pt.x);
            max[1] = max[1].max(pt.z);
        }
    }
    let w = t.width as f32;
    let h = t.height as f32;
    let (mut x0, mut x1) = (min[0].floor() - 2.0, max[0].ceil() + 2.0);
    if t.wrap_x {
        if x1 - x0 > w * 3.0 {
            let c = (x0 + x1) / 2.0;
            x0 = c - w * 1.5;
            x1 = c + w * 1.5;
        }
    } else {
        x0 = x0.max(0.0);
        x1 = x1.min(w);
    }
    let z0 = (min[1].floor() - 2.0).max(0.0);
    let z1 = (max[1].ceil() + 2.0).min(h);
    if x1 <= x0 || z1 <= z0 {
        return ([0, 0, 0, 0], 1);
    }
    let cells = ((x1 - x0) as u64) * ((z1 - z0) as u64);
    let mut s = max_detail.clamp(1, 8);
    while s > 1 && cells * u64::from(s * s) > VOXEL_BUDGET {
        s -= 1;
    }
    let si = s as i32;
    (
        [x0 as i32 * si, z0 as i32 * si, (x1 - x0) as i32 * si, (z1 - z0) as i32 * si],
        s,
    )
}

fn hash(i: u32, k: u32) -> u32 {
    let mut h = i.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h
}
