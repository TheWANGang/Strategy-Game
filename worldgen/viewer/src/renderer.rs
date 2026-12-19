//! The rendering engine: draws a world into its own low-resolution colour + depth target.
//! It knows nothing about egui; the UI only displays the resulting texture (ADR 0024).
//!
//! Technique: a fine height field is baked on the GPU once per world (bake.wgsl), then every
//! screen pixel is traced through it (march.wgsl). There is no terrain geometry, so the
//! surface is continuous and each pixel gets its own material texture, light and shadow.

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::wgpu;
use glam::{Mat4, Vec3};

use crate::camera::Camera;
use crate::world::{World, flags};

pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Most baked height samples per world (bounds GPU memory); sets samples per cell edge.
const BAKE_BUDGET: f64 = 7_000_000.0;

/// Visual settings shared by the GPU and the CPU (picking and overlays must agree on heights).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// World units per metre of elevation (relief exaggeration).
    pub units_per_metre: f32,
    /// Height of the lowest land above the sea, in units.
    pub land_lift: f32,
    /// Fine relief within cells.
    pub roughness: f32,
    /// How much of the forested ground has trees (0 = none).
    pub forest: f32,
    /// Strength of per-pixel material texture.
    pub grain: f32,
    /// Strength of distance haze (0 = off).
    pub haze: f32,
    /// Sun shadows.
    pub shadows: bool,
    /// Reduce colours slightly with ordered dithering.
    pub pixel_art: bool,
    /// Strength of depth outlines (0 = off).
    pub outline: f32,
    /// Sun azimuth in degrees (0 = from the north, clockwise).
    pub sun_azimuth_deg: f32,
    /// Sun elevation in degrees.
    pub sun_elevation_deg: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            units_per_metre: 1.0 / 400.0,
            land_lift: 0.12,
            roughness: 0.6,
            forest: 1.0,
            grain: 1.0,
            haze: 0.3,
            shadows: true,
            pixel_art: true,
            outline: 0.35,
            sun_azimuth_deg: 300.0,
            sun_elevation_deg: 35.0,
        }
    }
}

impl Look {
    /// Settings that change the baked height field (others are per frame).
    fn bake_key(&self) -> [u32; 4] {
        [
            self.units_per_metre.to_bits(),
            self.land_lift.to_bits(),
            self.roughness.to_bits(),
            self.forest.to_bits(),
        ]
    }
}

/// Cell-level surface height in world units (land, lake surface, or sea level).
pub fn surface_units(world: &World, look: &Look, i: usize) -> f32 {
    let t = &world.terrain;
    if t.flags[i] & flags::IS_LAND == 0 {
        if t.material_id[i] == 3 || t.water_level_m[i] > 0.5 {
            return look.land_lift + t.water_level_m[i] * look.units_per_metre - 0.15;
        }
        return t.sea_level_m * look.units_per_metre;
    }
    look.land_lift + t.elevation_m[i].max(0.0) * look.units_per_metre
}

/// Smooth surface at continuous cell coordinates, close to the baked field (without its
/// fine relief and trees). Used for picking and placing overlays.
pub fn surface_smooth(world: &World, look: &Look, x: f32, z: f32) -> f32 {
    let t = &world.terrain;
    let at = |cx: i64, cz: i64| -> f32 {
        let cz = cz.clamp(0, t.height as i64 - 1);
        let cx = cx.clamp(0, t.width as i64 - 1);
        t.index(cx, cz).map(|i| surface_units(world, look, i)).unwrap_or(0.0)
    };
    let fx = x - 0.5;
    let fz = z - 0.5;
    let (ix, iz) = (fx.floor() as i64, fz.floor() as i64);
    let (tx, tz) = (fx - fx.floor(), fz - fz.floor());
    let h0 = at(ix, iz) * (1.0 - tx) + at(ix + 1, iz) * tx;
    let h1 = at(ix, iz + 1) * (1.0 - tx) + at(ix + 1, iz + 1) * tx;
    (h0 * (1.0 - tz) + h1 * tz).max(0.0)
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
    extra: [f32; 4],
    inv_view_proj: [[f32; 4]; 4],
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
    texels: u32,
    bake_bind_group: wgpu::BindGroup,
    march_bind_group: wgpu::BindGroup,
    baked_for: Option<[u32; 4]>,
    _buffers: [wgpu::Buffer; 3],
}

struct Target {
    size: [u32; 2],
    scene_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    color_view: wgpu::TextureView,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // read back natively only
    color_tex: wgpu::Texture,
    post_bind_group: wgpu::BindGroup,
}

#[derive(Default)]
struct OverlayGpu {
    lines: Option<(wgpu::Buffer, u32)>,
    markers: Option<(wgpu::Buffer, u32)>,
    built_for: Option<(Look, OverlayOptions)>,
}

pub struct Renderer {
    globals: wgpu::Buffer,
    bake_layout: wgpu::BindGroupLayout,
    march_layout: wgpu::BindGroupLayout,
    bake_pipeline: wgpu::ComputePipeline,
    march_pipeline: wgpu::RenderPipeline,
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

fn storage_entry(binding: u32, read_only: bool, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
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

/// Read an RGBA8 texture back as tightly packed rows.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture, size: [u32; 2]) -> Option<(u32, u32, Vec<u8>)> {
        let [w, h] = size;
        let row = (w * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(row * h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let data = slice.get_mapped_range().ok()?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let start = (y * row) as usize;
            out.extend_from_slice(&data[start..start + (w * 4) as usize]);
        }
        Some((w, h, out))
    }

/// The march and bake shaders share a header.
pub fn march_source() -> String {
    format!("{}\n{}", include_str!("common.wgsl"), include_str!("march.wgsl"))
}
pub fn bake_source() -> String {
    format!("{}\n{}", include_str!("common.wgsl"), include_str!("bake.wgsl"))
}

impl Renderer {
    pub fn new(device: &wgpu::Device) -> Self {
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cs = wgpu::ShaderStages::COMPUTE;
        let fs = wgpu::ShaderStages::FRAGMENT;
        let bake_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bake layout"),
            entries: &[
                uniform_entry(0, cs),
                storage_entry(1, true, cs),
                storage_entry(2, false, cs),
                storage_entry(3, false, cs),
            ],
        });
        let march_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("march layout"),
            entries: &[
                uniform_entry(0, fs),
                storage_entry(1, true, fs),
                storage_entry(2, true, fs),
                storage_entry(3, true, fs),
            ],
        });
        let overlay_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("overlay layout"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let overlay_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("overlay bind group"),
            layout: &overlay_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let overlay_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("overlay.wgsl").into()),
        });

        let bake_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bake.wgsl"),
            source: wgpu::ShaderSource::Wgsl(bake_source().into()),
        });
        let bake_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bake pipeline layout"),
            bind_group_layouts: &[Some(&bake_layout)],
            immediate_size: 0,
        });
        let bake_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("bake"),
            layout: Some(&bake_pipeline_layout),
            module: &bake_shader,
            entry_point: Some("bake"),
            compilation_options: Default::default(),
            cache: None,
        });

        let march_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("march.wgsl"),
            source: wgpu::ShaderSource::Wgsl(march_source().into()),
        });
        let march_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("march pipeline layout"),
            bind_group_layouts: &[Some(&march_layout)],
            immediate_size: 0,
        });
        let march_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("march"),
            layout: Some(&march_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &march_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &march_shader,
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
            bake_layout,
            march_layout,
            bake_pipeline,
            march_pipeline,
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

    /// Upload a world's per-cell data once and allocate its baked height field.
    pub fn set_world(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World) {
        let t = &world.terrain;
        let n = t.width * t.height;
        let cells: Vec<GpuCell> = (0..n)
            .map(|i| GpuCell {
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
            })
            .collect();
        let cell_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cells"),
            size: (n * std::mem::size_of::<GpuCell>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&cell_buf, 0, bytemuck::cast_slice(&cells));
        let texels = ((BAKE_BUDGET / n as f64).sqrt().floor() as u32).clamp(1, 8);
        let samples = n as u64 * u64::from(texels * texels);
        let field = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: samples * 4,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let heights = field("baked heights");
        let surface = field("baked surface");
        let group = |layout: &wgpu::BindGroupLayout, label: &str| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.globals.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: cell_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: heights.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: surface.as_entire_binding() },
                ],
            })
        };
        let bake_bind_group = group(&self.bake_layout, "bake bind group");
        let march_bind_group = group(&self.march_layout, "march bind group");
        self.world = Some(WorldGpu {
            texels,
            bake_bind_group,
            march_bind_group,
            baked_for: None,
            _buffers: [cell_buf, heights, surface],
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
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("world colour"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&Default::default());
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
            color_tex,
            post_bind_group,
        });
        true
    }

    /// Read the displayed colour target back as RGBA rows (for snapshots and tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_color(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<(u32, u32, Vec<u8>)> {
        let t = self.target.as_ref()?;
        read_texture(device, queue, &t.color_tex, t.size)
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
        let Some(wg) = self.world.as_ref() else {
            return recreated;
        };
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
        let az = p.look.sun_azimuth_deg.to_radians();
        let el = p.look.sun_elevation_deg.to_radians();
        // x = east, z = south, y = up. Azimuth 0 = sun in the north (-z).
        let sun = Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos());
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            sun: [sun.x, sun.y, sun.z, 0.0],
            dims: [t.width as f32, t.height as f32, p.look.units_per_metre, p.time],
            look: [p.look.land_lift, p.look.roughness, p.look.forest, p.look.grain],
            target_px: [size[0] as f32, size[1] as f32, p.camera.zoom, p.look.haze],
            mode: [p.mode, 0, wg.texels, u32::from(p.look.pixel_art)],
            hover: match p.hover {
                Some((x, y)) => [x as i32, y as i32, 1, 0],
                None => [0, 0, 0, 0],
            },
            extra: [p.max_height + 1.0, -3.5, if p.look.shadows { 1.0 } else { 0.0 }, 0.0],
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        // Outline threshold: bigger than the depth step between neighbouring pixels on
        // gently sloping ground, smaller than a cliff or a tree against the ground.
        let units_per_px = 2.0 * p.camera.zoom / size[1] as f32;
        let threshold = (units_per_px * 2.5 + 0.1) / 5999.0;
        queue.write_buffer(&self.post_params, 0, bytemuck::cast_slice(&[p.look.outline, threshold, 0.0, 0.0]));

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("world frame"),
        });
        let key = p.look.bake_key();
        let needs_bake = wg.baked_for != Some(key);
        if needs_bake {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bake"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.bake_pipeline);
            pass.set_bind_group(0, &wg.bake_bind_group, &[]);
            let tw = t.width as u32 * wg.texels;
            let th = t.height as u32 * wg.texels;
            pass.dispatch_workgroups(tw.div_ceil(8), th.div_ceil(8), 1);
        }
        let Some(target) = self.target.as_ref() else {
            return recreated;
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("world pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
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
            pass.set_pipeline(&self.march_pipeline);
            pass.set_bind_group(0, &wg.march_bind_group, &[]);
            pass.draw(0..3, 0..1);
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
                            pass.draw(0..*n, 0..1);
                        }
                        pass.set_pipeline(solid);
                        pass.draw(0..*n, 0..1);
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
        if needs_bake {
            if let Some(wg) = self.world.as_mut() {
                wg.baked_for = Some(key);
            }
        }
        recreated
    }
}
