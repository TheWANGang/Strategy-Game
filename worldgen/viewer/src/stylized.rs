//! The stylised engine (style test): the world as a smooth mesh drawn at low resolution and
//! scaled up in whole pixels, lit in a few hue-shifted bands, with sun shadows, procedural
//! leaf-card trees, soft outlines and haze. Same interface as `renderer::Renderer`.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::wgpu;
use glam::{Mat4, Vec3, Vec4};

use crate::renderer::{
    COLOR_FORMAT, FrameParams, Look, OverlayOptions, OverlayVertex, Prop, PropKind, Ribbon,
};
use crate::world::{World, flags};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SHADOW_SIZE: u32 = 2048;
/// Cells per side of a culling chunk.
const CHUNK: usize = 32;
/// Must match CARDS in stylized.wgsl.
const TREE_CARDS: u32 = 30;
/// Below this many pixels per cell, trees are replaced by a canopy texture.
const TREE_MIN_PPC: f32 = 7.0;

pub fn shader_source() -> &'static str {
    include_str!("stylized.wgsl")
}
pub fn post_source() -> &'static str {
    include_str!("stylized_post.wgsl")
}
pub fn overlay_source() -> &'static str {
    include_str!("stylized_overlay.wgsl")
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    view_proj: [[f32; 4]; 4],
    sun_view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    sun: [f32; 4],
    eye: [f32; 4],
    focus: [f32; 4],
    params: [f32; 4],
    size: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TerrainVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    albedo: [u8; 4],
    extra: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WaterVertex {
    pos: [f32; 3],
    info: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TreeInstance {
    pos_size: [f32; 4],
    info: [u32; 4],
}

struct Chunk {
    terrain: Range<u32>,
    water: Range<u32>,
    trees: Range<u32>,
    min: Vec3,
    max: Vec3,
}

struct Mesh {
    terrain_vertices: Vec<TerrainVertex>,
    terrain_indices: Vec<u32>,
    water_vertices: Vec<WaterVertex>,
    water_indices: Vec<u32>,
    trees: Vec<TreeInstance>,
    chunks: Vec<Chunk>,
    height: Vec<f32>,
    vw: usize,
    vh: usize,
    s: usize,
}

type DrawBuffer = Option<(wgpu::Buffer, u32)>;

struct MeshGpu {
    key: [u32; 5],
    terrain_vb: wgpu::Buffer,
    terrain_ib: wgpu::Buffer,
    water_vb: Option<wgpu::Buffer>,
    water_ib: Option<wgpu::Buffer>,
    trees: Option<wgpu::Buffer>,
    chunks: Vec<Chunk>,
    height: Vec<f32>,
    vw: usize,
    vh: usize,
    s: usize,
    /// Per-vertex colours of the diagnostic layer they were built for.
    layer: Option<(u32, wgpu::Buffer)>,
    /// Overlay lines and markers, and the options they were built for.
    overlay: Option<(OverlayOptions, DrawBuffer, DrawBuffer)>,
    /// Game-state outlines and the ribbons they were built from.
    ribbons: (Vec<Ribbon>, DrawBuffer),
    /// People and buildings, and the props they were built from.
    props: (Vec<Prop>, Option<(wgpu::Buffer, u32)>),
}

impl MeshGpu {
    /// Mesh surface height at continuous cell coordinates.
    fn height_at(&self, x: f32, z: f32) -> f32 {
        let fx = (x * self.s as f32).clamp(0.0, (self.vw - 1) as f32);
        let fz = (z * self.s as f32).clamp(0.0, (self.vh - 1) as f32);
        let (i0, j0) = (fx.floor() as usize, fz.floor() as usize);
        let (i1, j1) = ((i0 + 1).min(self.vw - 1), (j0 + 1).min(self.vh - 1));
        let (tx, tz) = (fx - i0 as f32, fz - j0 as f32);
        let h = |i: usize, j: usize| self.height[j * self.vw + i];
        (h(i0, j0) * (1.0 - tx) + h(i1, j0) * tx) * (1.0 - tz)
            + (h(i0, j1) * (1.0 - tx) + h(i1, j1) * tx) * tz
    }
}

struct Target {
    size: [u32; 2],
    scene_view: wgpu::TextureView,
    normal_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    color_view: wgpu::TextureView,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // read back natively only
    color_tex: wgpu::Texture,
    post_bind_group: wgpu::BindGroup,
}

pub struct Stylized {
    frame: wgpu::Buffer,
    shadow_frame: wgpu::Buffer,
    main_bind_group: wgpu::BindGroup,
    shadow_bind_group: wgpu::BindGroup,
    post_layout: wgpu::BindGroupLayout,
    shadow_view: wgpu::TextureView,
    terrain_pipeline: wgpu::RenderPipeline,
    water_pipeline: wgpu::RenderPipeline,
    tree_pipeline: wgpu::RenderPipeline,
    terrain_shadow_pipeline: wgpu::RenderPipeline,
    tree_shadow_pipeline: wgpu::RenderPipeline,
    prop_pipeline: wgpu::RenderPipeline,
    prop_shadow_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    overlay_bind_group: wgpu::BindGroup,
    /// Lines and markers, each as (x-ray, solid).
    overlay_pipelines: [(wgpu::RenderPipeline, wgpu::RenderPipeline); 2],
    mesh: Option<MeshGpu>,
    target: Option<Target>,
}

fn mesh_key(look: &Look) -> [u32; 5] {
    [
        look.units_per_metre.to_bits(),
        look.land_lift.to_bits(),
        look.roughness.to_bits(),
        look.forest.to_bits(),
        look.tree_scale.to_bits(),
    ]
}

fn texture_entry(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl Stylized {
    pub fn new(device: &wgpu::Device) -> Self {
        let frame_buffer = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<Frame>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let frame = frame_buffer("stylised frame");
        let shadow_frame = frame_buffer("stylised shadow frame");

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow map"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&Default::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let main_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stylised layout"),
            entries: &[
                uniform_entry(0),
                texture_entry(1, wgpu::TextureSampleType::Depth),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stylised shadow layout"),
            entries: &[uniform_entry(0)],
        });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stylised post layout"),
            entries: &[
                uniform_entry(0),
                texture_entry(1, wgpu::TextureSampleType::Float { filterable: false }),
                texture_entry(2, wgpu::TextureSampleType::Float { filterable: false }),
                texture_entry(3, wgpu::TextureSampleType::Depth),
            ],
        });
        let main_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stylised bind group"),
            layout: &main_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stylised shadow bind group"),
            layout: &shadow_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_frame.as_entire_binding(),
            }],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stylized.wgsl"),
            source: wgpu::ShaderSource::Wgsl(shader_source().into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stylized_post.wgsl"),
            source: wgpu::ShaderSource::Wgsl(post_source().into()),
        });
        let layout_of = |bgl: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(bgl)],
                immediate_size: 0,
            })
        };
        let main_pl = layout_of(&main_layout);
        let shadow_pl = layout_of(&shadow_layout);
        let post_pl = layout_of(&post_layout);

        let terrain_attrs =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Unorm8x4, 3 => Unorm8x4];
        let water_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2];
        let tree_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Uint32x4];
        let terrain_buf = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TerrainVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &terrain_attrs,
        };
        let water_buf = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<WaterVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &water_attrs,
        };
        let tree_buf = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TreeInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &tree_attrs,
        };
        let gbuffer_targets = [
            Some(wgpu::ColorTargetState {
                format: COLOR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: NORMAL_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
        ];
        let depth = |bias: wgpu::DepthBiasState| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias,
        };
        let shadow_bias = wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 2.0,
            clamp: 0.0,
        };
        let pipeline = |label: &str,
                        layout: &wgpu::PipelineLayout,
                        vs: &str,
                        fs: Option<&str>,
                        buffers: &[Option<wgpu::VertexBufferLayout>],
                        shadow: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(depth(if shadow {
                    shadow_bias
                } else {
                    Default::default()
                })),
                multisample: Default::default(),
                fragment: fs.map(|entry| wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: if shadow { &[] } else { &gbuffer_targets },
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let layer_attrs = wgpu::vertex_attr_array![4 => Unorm8x4];
        let layer_buf = wgpu::VertexBufferLayout {
            array_stride: 4,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &layer_attrs,
        };
        let terrain_pipeline = pipeline(
            "terrain",
            &main_pl,
            "vs_terrain",
            Some("fs_terrain"),
            &[Some(terrain_buf.clone()), Some(layer_buf)],
            false,
        );
        let water_pipeline = pipeline(
            "water",
            &main_pl,
            "vs_water",
            Some("fs_water"),
            &[Some(water_buf)],
            false,
        );
        let tree_pipeline = pipeline(
            "trees",
            &main_pl,
            "vs_tree",
            Some("fs_tree"),
            &[Some(tree_buf.clone())],
            false,
        );
        let prop_pipeline = pipeline(
            "props",
            &main_pl,
            "vs_prop",
            Some("fs_prop"),
            &[Some(terrain_buf.clone())],
            false,
        );
        let prop_shadow_pipeline = pipeline(
            "prop shadow",
            &shadow_pl,
            "vs_terrain_shadow",
            None,
            &[Some(terrain_buf.clone())],
            true,
        );
        let terrain_shadow_pipeline = pipeline(
            "terrain shadow",
            &shadow_pl,
            "vs_terrain_shadow",
            None,
            &[Some(terrain_buf)],
            true,
        );
        let tree_shadow_pipeline = pipeline(
            "tree shadow",
            &shadow_pl,
            "vs_tree",
            Some("fs_tree_shadow"),
            &[Some(tree_buf)],
            true,
        );

        let overlay_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stylized_overlay.wgsl"),
            source: wgpu::ShaderSource::Wgsl(overlay_source().into()),
        });
        let overlay_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("overlay bind group"),
            layout: &shadow_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame.as_entire_binding(),
            }],
        });
        let overlay_attrs =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4];
        let overlay_pipeline = |topology, xray: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("overlay"),
                layout: Some(&shadow_pl),
                vertex: wgpu::VertexState {
                    module: &overlay_shader,
                    entry_point: Some(if xray { "vs_xray" } else { "vs_solid" }),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<OverlayVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &overlay_attrs,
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
                    entry_point: Some("fs_overlay"),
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
        let lines = wgpu::PrimitiveTopology::LineList;
        let tris = wgpu::PrimitiveTopology::TriangleList;
        let overlay_pipelines = [
            (
                overlay_pipeline(lines, true),
                overlay_pipeline(lines, false),
            ),
            (overlay_pipeline(tris, true), overlay_pipeline(tris, false)),
        ];
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("stylised post"),
            layout: Some(&post_pl),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_post"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_post"),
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

        Self {
            frame,
            shadow_frame,
            main_bind_group,
            shadow_bind_group,
            post_layout,
            shadow_view,
            terrain_pipeline,
            water_pipeline,
            tree_pipeline,
            terrain_shadow_pipeline,
            tree_shadow_pipeline,
            prop_pipeline,
            prop_shadow_pipeline,
            post_pipeline,
            overlay_bind_group,
            overlay_pipelines,
            mesh: None,
            target: None,
        }
    }

    /// Forget the previous world; its mesh is built on the next frame.
    pub fn set_world(&mut self) {
        self.mesh = None;
    }

    fn ensure_mesh(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        look: &Look,
    ) {
        let key = mesh_key(look);
        if self.mesh.as_ref().is_some_and(|m| m.key == key) {
            return;
        }
        let mesh = build_mesh(world, look);
        let buffer =
            |label: &str, bytes: &[u8], usage: wgpu::BufferUsages| -> Option<wgpu::Buffer> {
                if bytes.is_empty() {
                    return None;
                }
                Some(upload(device, queue, label, bytes, usage))
            };
        let v = wgpu::BufferUsages::VERTEX;
        let ix = wgpu::BufferUsages::INDEX;
        self.mesh = Some(MeshGpu {
            key,
            terrain_vb: buffer(
                "terrain vertices",
                bytemuck::cast_slice(&mesh.terrain_vertices),
                v,
            )
            .expect("terrain has vertices"),
            terrain_ib: buffer(
                "terrain indices",
                bytemuck::cast_slice(&mesh.terrain_indices),
                ix,
            )
            .expect("terrain has indices"),
            water_vb: buffer(
                "water vertices",
                bytemuck::cast_slice(&mesh.water_vertices),
                v,
            ),
            water_ib: buffer(
                "water indices",
                bytemuck::cast_slice(&mesh.water_indices),
                ix,
            ),
            trees: buffer("trees", bytemuck::cast_slice(&mesh.trees), v),
            chunks: mesh.chunks,
            height: mesh.height,
            vw: mesh.vw,
            vh: mesh.vh,
            s: mesh.s,
            layer: None,
            overlay: None,
            ribbons: (Vec::new(), None),
            props: (Vec::new(), None),
        });
    }

    /// Per-vertex layer colours for the current diagnostic layer, and overlay geometry.
    fn ensure_extras(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        p: &FrameParams<'_>,
    ) {
        let Some(mesh) = self.mesh.as_mut() else {
            return;
        };
        if mesh.layer.as_ref().map(|l| l.0) != Some(p.mode) {
            let t = &world.terrain;
            let mut colours = Vec::with_capacity(mesh.vw * mesh.vh * 4);
            for j in 0..mesh.vh {
                for i in 0..mesh.vw {
                    let cx = (i / mesh.s).min(t.width - 1);
                    let cz = (j / mesh.s).min(t.height - 1);
                    let c = if p.mode == 0 {
                        [0, 0, 0]
                    } else {
                        layer_colour(world, p.mode, cz * t.width + cx)
                    };
                    colours.extend_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
            let buf = upload(
                device,
                queue,
                "layer colours",
                &colours,
                wgpu::BufferUsages::VERTEX,
            );
            mesh.layer = Some((p.mode, buf));
        }
        if p.show_overlay && mesh.overlay.as_ref().map(|o| &o.0) != Some(p.overlay) {
            let (lines, markers) = overlay_geometry(world, mesh, p.overlay);
            let make = |label: &str, v: &[OverlayVertex]| -> DrawBuffer {
                (!v.is_empty()).then(|| {
                    let b = upload(
                        device,
                        queue,
                        label,
                        bytemuck::cast_slice(v),
                        wgpu::BufferUsages::VERTEX,
                    );
                    (b, v.len() as u32)
                })
            };
            mesh.overlay = Some((
                p.overlay.clone(),
                make("route lines", &lines),
                make("place markers", &markers),
            ));
        }
        if mesh.ribbons.0 != p.ribbons {
            let tris = ribbon_geometry(mesh, p.ribbons);
            let buf = (!tris.is_empty()).then(|| {
                let b = upload(
                    device,
                    queue,
                    "outlines",
                    bytemuck::cast_slice(&tris),
                    wgpu::BufferUsages::VERTEX,
                );
                (b, tris.len() as u32)
            });
            mesh.ribbons = (p.ribbons.to_vec(), buf);
        }
        if mesh.props.0 != p.props {
            let verts = prop_geometry(mesh, p.props);
            let buf = (!verts.is_empty()).then(|| {
                let b = upload(
                    device,
                    queue,
                    "props",
                    bytemuck::cast_slice(&verts),
                    wgpu::BufferUsages::VERTEX,
                );
                (b, verts.len() as u32)
            });
            mesh.props = (p.props.to_vec(), buf);
        }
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
        let tex = |label: &str, format, extra: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | extra,
                view_formats: &[],
            })
        };
        let none = wgpu::TextureUsages::empty();
        let scene_view = tex("stylised scene", COLOR_FORMAT, none).create_view(&Default::default());
        let normal_view =
            tex("stylised normals", NORMAL_FORMAT, none).create_view(&Default::default());
        let depth_view = tex("stylised depth", DEPTH_FORMAT, none).create_view(&Default::default());
        let color_tex = tex(
            "stylised colour",
            COLOR_FORMAT,
            wgpu::TextureUsages::COPY_SRC,
        );
        let color_view = color_tex.create_view(&Default::default());
        let post_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stylised post bind group"),
            layout: &self.post_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.frame.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&scene_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
            ],
        });
        self.target = Some(Target {
            size,
            scene_view,
            normal_view,
            depth_view,
            color_view,
            color_tex,
            post_bind_group,
        });
        true
    }

    /// The colour target, for display by the UI.
    pub fn color_view(&self) -> Option<&wgpu::TextureView> {
        self.target.as_ref().map(|t| &t.color_view)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_color(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<(u32, u32, Vec<u8>)> {
        let t = self.target.as_ref()?;
        crate::renderer::read_texture(device, queue, &t.color_tex, t.size)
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
        self.ensure_mesh(device, queue, world, p.look);
        self.ensure_extras(device, queue, world, p);
        let (Some(mesh), Some(target)) = (self.mesh.as_ref(), self.target.as_ref()) else {
            return recreated;
        };
        let cam = p.camera;
        let aspect = size[0] as f32 / size[1] as f32;
        let mut view_proj = cam.view_proj(aspect);
        // Snap the world to the pixel grid so panning moves it in whole pixels.
        view_proj = snap(view_proj, size[0] as f32, size[1] as f32);
        let eye = cam.eye_dir();
        let forward = -eye;
        let right = forward.cross(Vec3::Y).normalize();
        let up = right.cross(forward);

        let az = p.look.sun_azimuth_deg.to_radians();
        let el = p.look.sun_elevation_deg.to_radians();
        let sun = Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos());
        // Shadow map: fitted around the view, in a size that only changes in steps.
        let reach = (cam.zoom * aspect).max(cam.zoom / cam.pitch_deg.to_radians().sin().max(0.2))
            * 1.3
            + 3.0;
        let reach = 1.25_f32.powf(reach.ln().div_euclid(1.25_f32.ln()) + 1.0);
        let centre = Vec3::new(cam.target.x, 0.0, cam.target.z);
        let world_up = if sun.y.abs() > 0.999 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let sun_view = glam::camera::rh::view::look_at_mat4(centre + sun * 200.0, centre, world_up);
        let sun_proj =
            glam::camera::rh::proj::directx::orthographic(-reach, reach, -reach, reach, 1.0, 400.0);
        let sun_vp = snap(sun_proj * sun_view, SHADOW_SIZE as f32, SHADOW_SIZE as f32);
        let sun_right = (-sun).cross(world_up).normalize();
        let sun_up = sun_right.cross(-sun);

        let ppc = size[1] as f32 / (2.0 * cam.zoom);
        let layer_shown = p.mode != 0;
        let trees_shown = ppc >= TREE_MIN_PPC && mesh.trees.is_some() && !layer_shown;
        let units_per_px = 2.0 * cam.zoom / size[1] as f32;
        let frame = Frame {
            view_proj: view_proj.to_cols_array_2d(),
            sun_view_proj: sun_vp.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            cam_right: [right.x, right.y, right.z, units_per_px],
            cam_up: [up.x, up.y, up.z, p.time],
            sun: [sun.x, sun.y, sun.z, if p.look.shadows { 1.0 } else { 0.0 }],
            eye: [eye.x, eye.y, eye.z, cam.zoom],
            focus: [cam.target.x, cam.target.y, cam.target.z, p.look.haze],
            params: [
                if trees_shown { 1.0 } else { 0.0 },
                p.look.grain,
                p.look.outline,
                SHADOW_SIZE as f32,
            ],
            size: [
                size[0] as f32,
                size[1] as f32,
                if layer_shown { 1.0 } else { 0.0 },
                0.0,
            ],
        };
        let mut shadow_frame = frame;
        shadow_frame.view_proj = sun_vp.to_cols_array_2d();
        shadow_frame.cam_right = [sun_right.x, sun_right.y, sun_right.z, units_per_px];
        shadow_frame.cam_up = [sun_up.x, sun_up.y, sun_up.z, p.time];
        shadow_frame.eye = [sun.x, sun.y, sun.z, reach];
        queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        queue.write_buffer(&self.shadow_frame, 0, bytemuck::bytes_of(&shadow_frame));

        let in_view = visible_ranges(&mesh.chunks, &view_proj);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("stylised frame"),
        });
        {
            let in_sun = visible_ranges(&mesh.chunks, &sun_vp);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow pass"),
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
            if p.look.shadows {
                pass.set_bind_group(0, &self.shadow_bind_group, &[]);
                pass.set_pipeline(&self.terrain_shadow_pipeline);
                pass.set_vertex_buffer(0, mesh.terrain_vb.slice(..));
                pass.set_index_buffer(mesh.terrain_ib.slice(..), wgpu::IndexFormat::Uint32);
                for r in &in_sun.terrain {
                    pass.draw_indexed(r.clone(), 0, 0..1);
                }
                if let (true, Some(trees)) = (trees_shown, &mesh.trees) {
                    pass.set_pipeline(&self.tree_shadow_pipeline);
                    pass.set_vertex_buffer(0, trees.slice(..));
                    for r in &in_sun.trees {
                        pass.draw(0..TREE_CARDS * 6, r.clone());
                    }
                }
                if let Some((props, n)) = &mesh.props.1 {
                    pass.set_pipeline(&self.prop_shadow_pipeline);
                    pass.set_vertex_buffer(0, props.slice(..));
                    pass.draw(0..*n, 0..1);
                }
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stylised scene"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &target.scene_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &target.normal_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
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
            pass.set_bind_group(0, &self.main_bind_group, &[]);
            pass.set_pipeline(&self.terrain_pipeline);
            pass.set_vertex_buffer(0, mesh.terrain_vb.slice(..));
            if let Some((_, layer)) = &mesh.layer {
                pass.set_vertex_buffer(1, layer.slice(..));
            }
            pass.set_index_buffer(mesh.terrain_ib.slice(..), wgpu::IndexFormat::Uint32);
            for r in &in_view.terrain {
                pass.draw_indexed(r.clone(), 0, 0..1);
            }
            if let (false, Some(vb), Some(ib)) = (layer_shown, &mesh.water_vb, &mesh.water_ib) {
                pass.set_pipeline(&self.water_pipeline);
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                for r in &in_view.water {
                    pass.draw_indexed(r.clone(), 0, 0..1);
                }
            }
            if let (true, Some(trees)) = (trees_shown, &mesh.trees) {
                pass.set_pipeline(&self.tree_pipeline);
                pass.set_vertex_buffer(0, trees.slice(..));
                for r in &in_view.trees {
                    pass.draw(0..TREE_CARDS * 6, r.clone());
                }
            }
            if let Some((props, n)) = &mesh.props.1 {
                pass.set_pipeline(&self.prop_pipeline);
                pass.set_vertex_buffer(0, props.slice(..));
                pass.draw(0..*n, 0..1);
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stylised post"),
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
            pass.set_pipeline(&self.post_pipeline);
            pass.set_bind_group(0, &target.post_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        let overlay = mesh.overlay.as_ref().filter(|_| p.show_overlay);
        if overlay.is_some() || mesh.ribbons.1.is_some() {
            let none = None;
            let (lines, markers) = overlay.map_or((&none, &none), |(_, l, m)| (l, m));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.overlay_bind_group, &[]);
            let [line_pipes, tri_pipes] = &self.overlay_pipelines;
            // Outlines always show faintly through terrain and trees.
            let draws = [
                (lines, line_pipes, false),
                (markers, tri_pipes, false),
                (&mesh.ribbons.1, tri_pipes, true),
            ];
            for (buf, (xray, solid), always_xray) in draws {
                if let Some((b, n)) = buf {
                    pass.set_vertex_buffer(0, b.slice(..));
                    if p.overlay.xray || always_xray {
                        pass.set_pipeline(xray);
                        pass.draw(0..*n, 0..1);
                    }
                    pass.set_pipeline(solid);
                    pass.draw(0..*n, 0..1);
                }
            }
        }
        queue.submit([encoder.finish()]);
        recreated
    }
}

/// A buffer filled through the queue. Buffers mapped at creation can fail in the browser
/// once a page has made a few large ones (Chrome refuses the mapping), so avoid them.
fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    let size =
        (bytes.len() as u64).div_ceil(wgpu::COPY_BUFFER_ALIGNMENT) * wgpu::COPY_BUFFER_ALIGNMENT;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(wgpu::COPY_BUFFER_ALIGNMENT),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let whole = bytes.len() - bytes.len() % 4;
    queue.write_buffer(&buf, 0, &bytes[..whole]);
    if whole < bytes.len() {
        let mut tail = [0u8; 4];
        tail[..bytes.len() - whole].copy_from_slice(&bytes[whole..]);
        queue.write_buffer(&buf, whole as u64, &tail);
    }
    buf
}

/// Shift a projection so the world origin lands on a whole pixel.
fn snap(m: Mat4, w: f32, h: f32) -> Mat4 {
    let o = m * Vec4::new(0.0, 0.0, 0.0, 1.0);
    let px = (o.x * 0.5 + 0.5) * w;
    let py = (o.y * 0.5 + 0.5) * h;
    let dx = (px.round() - px) * 2.0 / w;
    let dy = (py.round() - py) * 2.0 / h;
    Mat4::from_translation(Vec3::new(dx, dy, 0.0)) * m
}

#[derive(Default)]
struct Ranges {
    terrain: Vec<Range<u32>>,
    water: Vec<Range<u32>>,
    trees: Vec<Range<u32>>,
}

fn push_range(list: &mut Vec<Range<u32>>, r: &Range<u32>) {
    if r.is_empty() {
        return;
    }
    if let Some(last) = list.last_mut() {
        if last.end == r.start {
            last.end = r.end;
            return;
        }
    }
    list.push(r.clone());
}

/// Index, water and tree ranges of the chunks inside a view, merged where contiguous.
fn visible_ranges(chunks: &[Chunk], vp: &Mat4) -> Ranges {
    let mut out = Ranges::default();
    for c in chunks {
        let mut outside = [true; 4];
        for k in 0..8 {
            let p = Vec3::new(
                if k & 1 == 0 { c.min.x } else { c.max.x },
                if k & 2 == 0 { c.min.y } else { c.max.y },
                if k & 4 == 0 { c.min.z } else { c.max.z },
            );
            let q = *vp * p.extend(1.0);
            outside[0] &= q.x < -q.w;
            outside[1] &= q.x > q.w;
            outside[2] &= q.y < -q.w;
            outside[3] &= q.y > q.w;
        }
        if outside.iter().any(|&o| o) {
            continue;
        }
        push_range(&mut out.terrain, &c.terrain);
        push_range(&mut out.water, &c.water);
        push_range(&mut out.trees, &c.trees);
    }
    out
}

// ---- mesh building -----------------------------------------------------------------------

/// D8 neighbour offsets in FORMAT.md order: E, SE, S, SW, W, NW, N, NE (z grows southwards).
const D8: [(i64, i64); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

fn hash(mut x: u32) -> u32 {
    x = x.wrapping_mul(747796405).wrapping_add(2891336453);
    x = ((x >> ((x >> 28) + 4)) ^ x).wrapping_mul(277803737);
    (x >> 22) ^ x
}
fn rnd(a: u32, b: u32, c: u32) -> f32 {
    (hash(a ^ hash(b ^ hash(c))) & 0xffffff) as f32 / 16777216.0
}
fn vnoise(x: f32, z: f32, s: u32) -> f32 {
    let (ix, iz) = (x.floor(), z.floor());
    let (fx, fz) = (x - ix, z - iz);
    let (wx, wz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let (ix, iz) = (ix as i32 as u32, iz as i32 as u32);
    let a = rnd(ix, iz, s);
    let b = rnd(ix.wrapping_add(1), iz, s);
    let c = rnd(ix, iz.wrapping_add(1), s);
    let d = rnd(ix.wrapping_add(1), iz.wrapping_add(1), s);
    let top = a + (b - a) * wx;
    let bottom = c + (d - c) * wx;
    top + (bottom - top) * wz
}
fn fbm(x: f32, z: f32, s: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut f = 1.0;
    for o in 0..4 {
        sum += vnoise(x * f, z * f, s + o) * amp;
        amp *= 0.5;
        f *= 2.03;
    }
    sum / 0.9375
}
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

/// Base colour of a material (the middle of its light ramp).
pub(crate) fn material_albedo(m: u8) -> [f32; 3] {
    match m {
        0..=2 | 5 => rgb(188, 176, 132),
        3 => rgb(150, 140, 110),
        4 | 7 => rgb(138, 148, 78),
        6 => rgb(226, 206, 152),
        8 => rgb(92, 116, 74),
        9 => rgb(118, 160, 70),
        10 => rgb(160, 164, 82),
        11 => rgb(196, 174, 98),
        12 => rgb(172, 162, 106),
        13 => rgb(222, 182, 122),
        14 => rgb(84, 118, 58),
        15 => rgb(70, 116, 54),
        16 => rgb(82, 104, 70),
        17 => rgb(148, 148, 122),
        18 => rgb(150, 136, 118),
        19 => rgb(140, 130, 122),
        _ => rgb(236, 240, 246),
    }
}

/// Tree density (0..1) and kind (0 conifer, 1 broadleaf, 2 rainforest, 3 acacia) of a cell.
pub(crate) fn trees_for(world: &World, i: usize) -> (f32, u32) {
    let t = &world.terrain;
    if t.flags[i] & flags::IS_LAND == 0 || t.flags[i] & flags::IS_RIVER != 0 {
        return (0.0, 0);
    }
    let (temp, moist) = (t.temperature_c[i], t.moisture[i]);
    match t.material_id[i] {
        16 => (0.85, 0),
        14 => (0.8, 1),
        15 => (0.95, 2),
        11 => (0.12, 3),
        8 => (0.25, 1),
        9 | 17 if moist > 0.55 => (0.12, if temp < 6.0 { 0 } else { 1 }),
        18 if temp > -2.0 && moist > 0.5 => (0.2, 0),
        _ => (0.0, 0),
    }
}

/// Resample a cell field to mesh vertices with a cubic B-spline (smooth, no overshoot).
fn resample(field: &[f32], w: usize, h: usize, s: usize) -> Vec<f32> {
    let taps = |n: usize, count: usize| -> Vec<([usize; 4], [f32; 4])> {
        (0..count)
            .map(|i| {
                let u = i as f32 / s as f32 - 0.5;
                let iu = u.floor();
                let t = u - iu;
                let t2 = t * t;
                let t3 = t2 * t;
                let wts = [
                    (1.0 - t).powi(3) / 6.0,
                    (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
                    (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
                    t3 / 6.0,
                ];
                let base = iu as i64 - 1;
                let idx = [0, 1, 2, 3].map(|k| (base + k).clamp(0, n as i64 - 1) as usize);
                (idx, wts)
            })
            .collect()
    };
    let vw = w * s + 1;
    let vh = h * s + 1;
    let tx = taps(w, vw);
    let tz = taps(h, vh);
    let mut rows = vec![0.0f32; h * vw];
    for z in 0..h {
        let src = &field[z * w..(z + 1) * w];
        for (i, (idx, wt)) in tx.iter().enumerate() {
            rows[z * vw + i] = src[idx[0]] * wt[0]
                + src[idx[1]] * wt[1]
                + src[idx[2]] * wt[2]
                + src[idx[3]] * wt[3];
        }
    }
    let mut out = vec![0.0f32; vw * vh];
    for (j, (idx, wt)) in tz.iter().enumerate() {
        for i in 0..vw {
            out[j * vw + i] = rows[idx[0] * vw + i] * wt[0]
                + rows[idx[1] * vw + i] * wt[1]
                + rows[idx[2] * vw + i] * wt[2]
                + rows[idx[3] * vw + i] * wt[3];
        }
    }
    out
}

fn build_mesh(world: &World, look: &Look) -> Mesh {
    let t = &world.terrain;
    let (w, h) = (t.width, t.height);
    let n = w * h;
    let s = if n <= 512 * 512 { 2 } else { 1 };
    let upm = look.units_per_metre;
    let lift = look.land_lift;

    let mut ground = vec![0.0f32; n];
    let mut water_sum = vec![0.0f32; n];
    let mut water_wt = vec![0.0f32; n];
    let mut albedo = [vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]];
    let mut snow = vec![0.0f32; n];
    let mut forest = vec![0.0f32; n];
    let mut farm = vec![0.0f32; n];
    for i in 0..n {
        let m = t.material_id[i];
        let f = t.flags[i];
        let land = f & flags::IS_LAND != 0;
        let lake = !land && (m == 3 || t.water_level_m[i] > 0.5);
        if land {
            let g = lift + t.elevation_m[i].max(0.0) * upm;
            // Rivers sit in a shallow valley; their water is drawn as ribbons (below).
            ground[i] = if f & flags::IS_RIVER != 0 {
                g - 0.05
            } else {
                g
            };
            let line = 9.5 + t.temperature_c[i] * 0.35;
            snow[i] = if m >= 20 {
                1.0
            } else {
                smoothstep(line, line + 1.0, g)
            };
        } else if lake {
            let level = lift + t.water_level_m[i] * upm - 0.15;
            ground[i] = level - 0.4;
            water_sum[i] = level;
            water_wt[i] = 1.0;
        } else {
            ground[i] = (t.elevation_m[i] * upm * 0.3).max(-3.0) - 0.12;
            water_sum[i] = t.sea_level_m * upm;
            water_wt[i] = 1.0;
        }
        let a = material_albedo(m);
        for k in 0..3 {
            albedo[k][i] = a[k];
        }
        forest[i] = trees_for(world, i).0 * look.forest.min(1.0);
        farm[i] = if m == 10 { 1.0 } else { 0.0 };
    }

    let vw = w * s + 1;
    let vh = h * s + 1;
    let ground_v = resample(&ground, w, h, s);
    let water_sum_v = resample(&water_sum, w, h, s);
    let water_wt_v = resample(&water_wt, w, h, s);
    let albedo_v = albedo.map(|a| resample(&a, w, h, s));
    let snow_v = resample(&snow, w, h, s);
    let forest_v = resample(&forest, w, h, s);
    let farm_v = resample(&farm, w, h, s);

    // Heights with fine relief: soft on lowland, ridged on mountains.
    let step = 1.0 / s as f32;
    let mut height = vec![0.0f32; vw * vh];
    for j in 0..vh {
        for i in 0..vw {
            let k = j * vw + i;
            let g = ground_v[k];
            let (x, z) = (i as f32 * step, j as f32 * step);
            let landness = smoothstep(0.05, 0.25, g);
            let mountain = smoothstep(1.0, 5.0, g);
            let soft = fbm(x * 0.9, z * 0.9, 101) - 0.5;
            // Ridges a few cells apart: coarse enough for the mesh to carry them as clear forms.
            let ridged = 0.5 - (fbm(x * 0.3, z * 0.3, 211) - 0.5).abs() * 2.0;
            let relief = soft * (1.0 - mountain) * 0.12 + ridged * mountain * 0.4;
            height[k] = g + relief * look.roughness * landness;
        }
    }

    let mut terrain_vertices = Vec::with_capacity(vw * vh);
    let mut water_vertices = Vec::with_capacity(vw * vh);
    let mut wet = vec![false; vw * vh];
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    for j in 0..vh {
        for i in 0..vw {
            let k = j * vw + i;
            let hx0 = height[j * vw + i.saturating_sub(1)];
            let hx1 = height[j * vw + (i + 1).min(vw - 1)];
            let hz0 = height[j.saturating_sub(1) * vw + i];
            let hz1 = height[(j + 1).min(vh - 1) * vw + i];
            let nrm =
                Vec3::new((hx0 - hx1) / (2.0 * step), 1.0, (hz0 - hz1) / (2.0 * step)).normalize();
            let pos = [i as f32 * step, height[k], j as f32 * step];
            terrain_vertices.push(TerrainVertex {
                pos,
                normal: nrm.to_array(),
                albedo: [
                    unorm(albedo_v[0][k]),
                    unorm(albedo_v[1][k]),
                    unorm(albedo_v[2][k]),
                    255,
                ],
                extra: [unorm(snow_v[k]), unorm(forest_v[k]), unorm(farm_v[k]), 0],
            });
            let has_water = water_wt_v[k] > 0.02;
            let level = if has_water {
                water_sum_v[k] / water_wt_v[k]
            } else {
                height[k] - 1.0
            };
            wet[k] = level > height[k];
            water_vertices.push(WaterVertex {
                pos: [pos[0], level, pos[2]],
                info: [height[k], 0.0],
            });
        }
    }

    // Trees, gathered per chunk.
    let cw = w.div_ceil(CHUNK);
    let ch = h.div_ceil(CHUNK);
    let mut chunk_trees: Vec<Vec<TreeInstance>> = (0..cw * ch).map(|_| Vec::new()).collect();
    let sample = |x: f32, z: f32| -> (f32, Vec3, bool) {
        let fx = (x * s as f32).clamp(0.0, (vw - 1) as f32);
        let fz = (z * s as f32).clamp(0.0, (vh - 1) as f32);
        let (i0, j0) = (fx.floor() as usize, fz.floor() as usize);
        let (i1, j1) = ((i0 + 1).min(vw - 1), (j0 + 1).min(vh - 1));
        let (tx, tz) = (fx - i0 as f32, fz - j0 as f32);
        let hh = |i: usize, j: usize| height[j * vw + i];
        let y = (hh(i0, j0) * (1.0 - tx) + hh(i1, j0) * tx) * (1.0 - tz)
            + (hh(i0, j1) * (1.0 - tx) + hh(i1, j1) * tx) * tz;
        let k = (fz.round() as usize) * vw + fx.round() as usize;
        (
            y,
            Vec3::from_array(terrain_vertices[k].normal),
            wet[k] || wet[j0 * vw + i0] || wet[j1 * vw + i1],
        )
    };
    let downstream = |i: usize| -> Option<usize> {
        let dir = t.flow_dir[i];
        if dir > 7 {
            return None;
        }
        let (dx, dz) = D8[dir as usize];
        let (x, z) = ((i % w) as i64 + dx, (i / w) as i64 + dz);
        (x >= 0 && z >= 0 && x < w as i64 && z < h as i64).then(|| z as usize * w + x as usize)
    };
    // Cell centres nudged a little, so rivers meander instead of following the grid.
    let river_point = |i: usize| -> glam::Vec2 {
        let (x, z) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        glam::Vec2::new(
            x + (rnd(i as u32, 31, 0) - 0.5) * 0.5,
            z + (rnd(i as u32, 37, 0) - 0.5) * 0.5,
        )
    };
    // Distance from a point to the nearest river course, looking at nearby cells.
    let near_river = |x: f32, z: f32, limit: f32| -> bool {
        let p = glam::Vec2::new(x, z);
        for dz in -1i64..=1 {
            for dx in -1i64..=1 {
                let (cx, cz) = (x.floor() as i64 + dx, z.floor() as i64 + dz);
                if cx < 0 || cz < 0 || cx >= w as i64 || cz >= h as i64 {
                    continue;
                }
                let i = cz as usize * w + cx as usize;
                if t.flags[i] & flags::IS_RIVER == 0 {
                    continue;
                }
                let Some(d) = downstream(i) else { continue };
                let (a, b) = (river_point(i), river_point(d));
                let ab = b - a;
                let u = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
                if (a + ab * u).distance(p) < limit {
                    return true;
                }
            }
        }
        false
    };
    if look.forest > 0.0 {
        for cz in 0..h {
            for cx in 0..w {
                let i = cz * w + cx;
                let (density, kind) = trees_for(world, i);
                if density <= 0.0 {
                    continue;
                }
                let expected = density * look.forest * 5.0;
                let mut count = expected.floor() as u32;
                if rnd(cx as u32, cz as u32, 7) < expected.fract() {
                    count += 1;
                }
                let temp = t.temperature_c[i];
                for k in 0..count {
                    let seed = hash((i as u32).wrapping_mul(16).wrapping_add(k));
                    let x = cx as f32 + rnd(seed, 1, 0);
                    let z = cz as f32 + rnd(seed, 2, 0);
                    let (y, nrm, is_wet) = sample(x, z);
                    if is_wet || nrm.y < 0.72 || near_river(x, z, 0.32) {
                        continue;
                    }
                    let v = rnd(seed, 3, 0);
                    let (size, colour) = match kind {
                        0 => (0.6 + 0.35 * v, rgb(48, 92, 72)),
                        2 => (0.7 + 0.3 * v, rgb(52, 120, 52)),
                        3 => (0.5 + 0.2 * v, rgb(124, 134, 64)),
                        _ => (0.55 + 0.3 * v, rgb(80, 132, 58)),
                    };
                    // Each tree a little different in tone; a few warm autumn trees for contrast.
                    let tone = 0.88 + rnd(seed, 4, 0) * 0.24;
                    let warm = rnd(seed, 5, 0) - 0.5;
                    let mut c = [
                        colour[0] * tone * (1.0 + warm * 0.12),
                        colour[1] * tone,
                        colour[2] * tone * (1.0 - warm * 0.12),
                    ];
                    let accent = rnd(seed, 6, 0);
                    if (kind == 1 && temp < 14.0 && accent < 0.07)
                        || (kind == 0 && temp > -6.0 && accent < 0.04)
                    {
                        c = if rnd(seed, 8, 0) < 0.5 {
                            rgb(184, 112, 52)
                        } else {
                            rgb(196, 150, 60)
                        };
                    }
                    let snowy = u32::from(temp < -4.0);
                    let packed = u32::from(unorm(c[0]))
                        | u32::from(unorm(c[1])) << 8
                        | u32::from(unorm(c[2])) << 16
                        | 255 << 24;
                    chunk_trees[(cz / CHUNK) * cw + cx / CHUNK].push(TreeInstance {
                        pos_size: [x, y - 0.02, z, size * look.tree_scale],
                        info: [kind, seed, packed, snowy],
                    });
                }
            }
        }
    }

    // Indices, chunk by chunk.
    let mut terrain_indices = Vec::with_capacity((vw - 1) * (vh - 1) * 6);
    let mut water_indices = Vec::new();
    let mut trees = Vec::new();
    let mut chunks = Vec::with_capacity(cw * ch);
    for b in 0..ch {
        for a in 0..cw {
            let (i0, i1) = (a * CHUNK * s, ((a + 1) * CHUNK).min(w) * s);
            let (j0, j1) = (b * CHUNK * s, ((b + 1) * CHUNK).min(h) * s);
            let t_start = terrain_indices.len() as u32;
            let w_start = water_indices.len() as u32;
            let mut lo = f32::MAX;
            let mut hi = f32::MIN;
            for j in j0..j1 {
                for i in i0..i1 {
                    let q = [
                        j * vw + i,
                        j * vw + i + 1,
                        (j + 1) * vw + i + 1,
                        (j + 1) * vw + i,
                    ];
                    let quad = [q[0], q[3], q[1], q[1], q[3], q[2]].map(|v| v as u32);
                    terrain_indices.extend_from_slice(&quad);
                    if q.iter().any(|&v| wet[v]) {
                        water_indices.extend_from_slice(&quad);
                    }
                    for &v in &q {
                        lo = lo.min(height[v]);
                        hi = hi.max(height[v]).max(water_vertices[v].pos[1]);
                    }
                }
            }
            // River ribbons: smooth curves through the (slightly jittered) centres of river
            // cells, from the midpoint of each cell's downstream step to the next one's.
            for cz in b * CHUNK..((b + 1) * CHUNK).min(h) {
                for cx in a * CHUNK..((a + 1) * CHUNK).min(w) {
                    let i = cz * w + cx;
                    let Some(d) = downstream(i) else { continue };
                    if t.flags[i] & flags::IS_RIVER == 0 {
                        continue;
                    }
                    // At the sea or a lake, a river runs only to the shore; the water mesh
                    // takes over there.
                    let mouth = !t.is_land(d);
                    let half =
                        ((t.flow_accum[i] as f32 + 1.0).ln() / 18.0).clamp(0.07, 0.4) * 0.5 + 0.05;
                    let (pc, pd) = (river_point(i), river_point(d));
                    let m1 = (pc + pd) * 0.5;
                    let m2 = match downstream(d) {
                        Some(e) if t.flags[d] & flags::IS_RIVER != 0 => (pd + river_point(e)) * 0.5,
                        // The last land cell before the coast is often not flagged as river:
                        // run on through it, so the river meets the shore.
                        Some(e) => river_point(e),
                        None => pd,
                    };
                    // A source (no river flowing in) also draws its first half step.
                    let source = !(0..8).any(|k| {
                        let (dx, dz) = D8[k];
                        let (ux, uz) = (cx as i64 - dx, cz as i64 - dz);
                        ux >= 0 && uz >= 0 && ux < w as i64 && uz < h as i64 && {
                            let j = uz as usize * w + ux as usize;
                            t.flags[j] & flags::IS_RIVER != 0 && downstream(j) == Some(i)
                        }
                    });
                    let mut curves = if mouth {
                        vec![(pc, (pc + m1) * 0.5, m1)]
                    } else {
                        vec![(m1, pd, m2)]
                    };
                    if source && !mouth {
                        curves.push((pc, (pc + m1) * 0.5, m1));
                    }
                    for (p0, ctrl, p2) in curves {
                        const STEPS: usize = 4;
                        let base = water_vertices.len() as u32;
                        for k in 0..=STEPS {
                            let u = k as f32 / STEPS as f32;
                            let c = p0 * (1.0 - u) * (1.0 - u)
                                + ctrl * 2.0 * u * (1.0 - u)
                                + p2 * u * u;
                            let tangent = ((ctrl - p0) * (1.0 - u) + (p2 - ctrl) * u)
                                .normalize_or(glam::Vec2::X);
                            let side = glam::Vec2::new(-tangent.y, tangent.x) * half;
                            let y = sample(c.x, c.y)
                                .0
                                .max(sample(c.x + side.x, c.y + side.y).0)
                                .max(sample(c.x - side.x, c.y - side.y).0)
                                + 0.03;
                            for e in [c + side, c - side] {
                                water_vertices.push(WaterVertex {
                                    pos: [e.x, y, e.y],
                                    info: [y - 0.2, 1.0],
                                });
                            }
                            hi = hi.max(y);
                        }
                        for k in 0..STEPS as u32 {
                            let q = base + k * 2;
                            water_indices.extend_from_slice(&[
                                q,
                                q + 1,
                                q + 2,
                                q + 1,
                                q + 3,
                                q + 2,
                            ]);
                        }
                    }
                }
            }
            let tr_start = trees.len() as u32;
            trees.extend_from_slice(&chunk_trees[b * cw + a]);
            chunks.push(Chunk {
                terrain: t_start..terrain_indices.len() as u32,
                water: w_start..water_indices.len() as u32,
                trees: tr_start..trees.len() as u32,
                min: Vec3::new(i0 as f32 * step, lo - 0.1, j0 as f32 * step),
                max: Vec3::new(i1 as f32 * step, hi + 1.2, j1 as f32 * step),
            });
        }
    }

    Mesh {
        terrain_vertices,
        terrain_indices,
        water_vertices,
        water_indices,
        trees,
        chunks,
        height,
        vw,
        vh,
        s,
    }
}

// ---- diagnostic layers and overlay ---------------------------------------------------------

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
fn ramp3(t: f32, a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        mix3(a, b, t * 2.0)
    } else {
        mix3(b, c, t * 2.0 - 1.0)
    }
}
fn hash_colour(v: u32) -> [f32; 3] {
    let h = hash(v.wrapping_mul(2654435761).wrapping_add(7));
    [0, 8, 16].map(|k| ((h >> k) & 0xff) as f32 / 255.0 * 0.75 + 0.2)
}
fn hypsometric(e: f32) -> [f32; 3] {
    if e <= 0.0 {
        return mix3(rgb(120, 180, 230), rgb(10, 20, 70), -e / 5000.0);
    }
    let t = (e / 4500.0).clamp(0.0, 1.0);
    if t < 0.35 {
        mix3(rgb(70, 140, 70), rgb(200, 200, 110), t / 0.35)
    } else if t < 0.7 {
        mix3(rgb(200, 200, 110), rgb(150, 100, 70), (t - 0.35) / 0.35)
    } else {
        mix3(rgb(150, 100, 70), rgb(250, 250, 250), (t - 0.7) / 0.3)
    }
}

/// Colour of a cell in a diagnostic layer (see `MODES` in app.rs).
fn layer_colour(world: &World, mode: u32, i: usize) -> [u8; 3] {
    let t = &world.terrain;
    let land = t.is_land(i);
    let sea = rgb(20, 30, 60);
    let c = match mode {
        1 => hypsometric(t.elevation_m[i]),
        2 => hash_colour(u32::from(t.plate_id[i]) + 11).map(|v| if land { v } else { v * 0.6 }),
        3 => {
            let c = ramp3(
                (t.temperature_c[i] + 25.0) / 60.0,
                rgb(60, 80, 220),
                rgb(240, 240, 200),
                rgb(220, 50, 30),
            );
            if land { c } else { mix3(c, sea, 0.45) }
        }
        4 => {
            let c = ramp3(
                t.moisture[i],
                rgb(200, 150, 80),
                rgb(120, 200, 110),
                rgb(30, 80, 200),
            );
            if land { c } else { mix3(c, sea, 0.6) }
        }
        5 => {
            if !land {
                hash_colour(t.basin_id[i].wrapping_mul(13).wrapping_add(5))
            } else {
                let r = ((t.flow_accum[i] as f32 + 1.0).ln() / 9.0).clamp(0.0, 1.0);
                mix3(rgb(70, 70, 70), rgb(110, 200, 255), r * r)
            }
        }
        6 => {
            let r = t.resource_mask[i];
            let mut c = if land {
                rgb(70, 70, 70)
            } else {
                rgb(30, 40, 70)
            };
            for (bit, col) in [
                (1, rgb(130, 190, 80)),
                (2, rgb(40, 110, 50)),
                (4, rgb(180, 180, 190)),
                (8, rgb(200, 90, 60)),
                (16, rgb(20, 20, 20)),
                (32, rgb(170, 60, 200)),
            ] {
                if r & bit != 0 {
                    c = col;
                }
            }
            c
        }
        _ => hash_colour(u32::from(t.biome_id[i]) * 31 + 2),
    };
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Triangles for ground ribbons, draped over the mesh surface (or the sea).
fn ribbon_geometry(mesh: &MeshGpu, ribbons: &[Ribbon]) -> Vec<OverlayVertex> {
    let mut out = Vec::new();
    let at = |x: f32, z: f32, c: [f32; 4]| OverlayVertex {
        pos: [x, mesh.height_at(x, z).max(0.0) + 0.06, z],
        offset_px: [0.0, 0.0],
        colour: c,
    };
    for r in ribbons {
        let col = r.colour.map(|v| v as f32 / 255.0);
        let clear = [col[0], col[1], col[2], 0.0];
        let faint = [col[0], col[1], col[2], col[3] * 0.35];
        let (dx, dz) = (r.b[0] - r.a[0], r.b[1] - r.a[1]);
        // Steps of half a cell, so the strip follows the mesh's vertices.
        let n = ((dx.abs() + dz.abs()) * 2.0).ceil().max(1.0) as usize;
        let bands = [(0.0, r.solid, col, col), (r.solid, r.width, faint, clear)];
        for k in 0..n {
            let (t0, t1) = (k as f32 / n as f32, (k + 1) as f32 / n as f32);
            let p0 = [r.a[0] + dx * t0, r.a[1] + dz * t0];
            let p1 = [r.a[0] + dx * t1, r.a[1] + dz * t1];
            for (w0, w1, c0, c1) in bands {
                if w1 <= w0 {
                    continue;
                }
                let inward = |t: f32| {
                    let [a, b] = r.inward;
                    let v = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                    let l = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-4);
                    [v[0] / l, v[1] / l]
                };
                let (n0, n1) = (inward(t0), inward(t1));
                let off = |p: [f32; 2], n: [f32; 2], w: f32| (p[0] + n[0] * w, p[1] + n[1] * w);
                let q = [
                    off(p0, n0, w0),
                    off(p1, n1, w0),
                    off(p1, n1, w1),
                    off(p0, n0, w1),
                ];
                let v = [
                    at(q[0].0, q[0].1, c0),
                    at(q[1].0, q[1].1, c0),
                    at(q[2].0, q[2].1, c1),
                    at(q[3].0, q[3].1, c1),
                ];
                for i in [0, 1, 2, 0, 2, 3] {
                    out.push(v[i]);
                }
            }
        }
    }
    out
}

/// Route lines and place markers, resting on the mesh surface.
fn overlay_geometry(
    world: &World,
    mesh: &MeshGpu,
    opts: &OverlayOptions,
) -> (Vec<OverlayVertex>, Vec<OverlayVertex>) {
    let mut lines = Vec::new();
    let mut markers = Vec::new();
    let height_at = |x: u16, y: u16| mesh.height_at(x as f32 + 0.5, y as f32 + 0.5).max(0.0) + 0.15;
    let colour = |c: [u8; 3], a: f32| {
        [
            c[0] as f32 / 255.0,
            c[1] as f32 / 255.0,
            c[2] as f32 / 255.0,
            a,
        ]
    };
    let mut add_path = |path: &[[u16; 2]], col: [f32; 4]| {
        for pair in path.windows(2) {
            for p in pair {
                let pos = [p[0] as f32 + 0.5, height_at(p[0], p[1]), p[1] as f32 + 0.5];
                lines.push(OverlayVertex {
                    pos,
                    offset_px: [0.0, 0.0],
                    colour: col,
                });
            }
        }
    };
    for r in &world.manifest.routes {
        let k = crate::world::RouteKind::ALL
            .iter()
            .position(|&k| k == r.kind)
            .unwrap_or(0);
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
        let pos = [x as f32 + 0.5, height_at(x, y) + 0.2, y as f32 + 0.5];
        let outline = [0.05, 0.05, 0.08, col[3]];
        for (sz, c) in [(size + 1.0, outline), (size, col)] {
            let corners: [[f32; 2]; 4] = if diamond {
                [[0.0, -sz], [sz, 0.0], [0.0, sz], [-sz, 0.0]]
            } else {
                [[-sz, -sz], [sz, -sz], [sz, sz], [-sz, sz]]
            };
            for idx in [0, 1, 2, 0, 2, 3] {
                markers.push(OverlayVertex {
                    pos,
                    offset_px: corners[idx],
                    colour: c,
                });
            }
        }
    };
    for p in &world.manifest.places {
        let k = crate::world::PlaceKind::ALL
            .iter()
            .position(|&k| k == p.kind)
            .unwrap_or(0);
        if opts.places[k] {
            let size = 1.5 + (p.capacity as f32).sqrt().min(4.0) * 0.5;
            add_marker(p.x, p.y, colour(p.kind.color(), 1.0), size, false);
        }
    }
    if opts.starts {
        for st in &world.manifest.starts {
            add_marker(st.x, st.y, colour([255, 255, 255], 1.0), 4.0, true);
        }
    }
    (lines, markers)
}

/// Flat-shaded triangles for people, huts and plots, standing on the mesh surface.
fn prop_geometry(mesh: &MeshGpu, props: &[Prop]) -> Vec<TerrainVertex> {
    let mut out = Vec::new();
    for p in props {
        let ground = mesh.height_at(p.pos[0], p.pos[1]).max(0.0);
        let base = Vec3::new(p.pos[0], ground, p.pos[1]);
        let (sy, cy) = p.yaw.sin_cos();
        let col = |c: [u8; 3]| [c[0], c[1], c[2], 255];
        // Local (x across, y up, z along) in units of `size`, rotated by yaw.
        let at = |v: Vec3| base + Vec3::new(v.x * cy - v.z * sy, v.y, v.x * sy + v.z * cy) * p.size;
        let mut tri = |a: Vec3, b: Vec3, c: Vec3, colour: [u8; 4]| {
            let (a, b, c) = (at(a), at(b), at(c));
            let mut n = (b - a).cross(c - a).normalize_or_zero();
            if n.y < -0.999 {
                n = -n;
            }
            for v in [a, b, c] {
                out.push(TerrainVertex {
                    pos: v.to_array(),
                    normal: n.to_array(),
                    albedo: colour,
                    extra: [0; 4],
                });
            }
        };
        // A ring of `sides` points at height `y` and radius `r`.
        let ring = |sides: usize, r: f32, y: f32, k: usize| {
            let a = k as f32 / sides as f32 * std::f32::consts::TAU;
            Vec3::new(a.cos() * r, y, a.sin() * r)
        };
        let prism = |sides: usize,
                     r0: f32,
                     r1: f32,
                     y0: f32,
                     y1: f32,
                     colour: [u8; 4],
                     tri: &mut dyn FnMut(Vec3, Vec3, Vec3, [u8; 4])| {
            for k in 0..sides {
                let (a0, b0) = (ring(sides, r0, y0, k), ring(sides, r0, y0, k + 1));
                let (a1, b1) = (ring(sides, r1, y1, k), ring(sides, r1, y1, k + 1));
                tri(a0, a1, b1, colour);
                tri(a0, b1, b0, colour);
                if r1 > 0.0 {
                    tri(Vec3::new(0.0, y1, 0.0), b1, a1, colour);
                }
            }
        };
        let c = col(p.colour);
        match p.kind {
            PropKind::Figure => {
                let skin = col([214, 168, 132]);
                // Legs and body as a tapered six-sided column, a narrower neck, a head.
                prism(6, 0.13, 0.17, -0.05, 0.42, col([92, 72, 56]), &mut tri);
                prism(6, 0.17, 0.12, 0.42, 0.78, c, &mut tri);
                prism(6, 0.09, 0.11, 0.8, 0.98, skin, &mut tri);
            }
            PropKind::Hut => {
                let wall = col([150, 118, 84]);
                prism(10, 0.42, 0.42, -0.1, 0.45, wall, &mut tri);
                prism(10, 0.55, 0.0, 0.4, 1.0, c, &mut tri);
            }
            PropKind::Fire => {
                prism(6, 0.5, 0.45, -0.1, 0.15, col([110, 104, 96]), &mut tri);
                prism(5, 0.3, 0.0, 0.1, 1.0, c, &mut tri);
            }
            PropKind::Plot => {
                // A slab draped on the ground: corners at their own heights.
                let h = 0.5;
                let corners = [(-h, -h), (h, -h), (h, h), (-h, h)].map(|(x, z)| {
                    let w = at(Vec3::new(x, 0.0, z));
                    Vec3::new(w.x, mesh.height_at(w.x, w.z).max(0.0) + 0.004, w.z)
                });
                let n0 = (corners[2] - corners[0])
                    .cross(corners[1] - corners[0])
                    .normalize_or_zero();
                let n0 = if n0.y < 0.0 { -n0 } else { n0 };
                for i in [0, 1, 2, 0, 2, 3] {
                    out.push(TerrainVertex {
                        pos: corners[i].to_array(),
                        normal: n0.to_array(),
                        albedo: c,
                        extra: [0; 4],
                    });
                }
            }
        }
    }
    out
}
