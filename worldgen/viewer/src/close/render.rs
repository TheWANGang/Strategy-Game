//! Draws the close view at art-pixel resolution (ADR 0028). The picture is rendered one
//! texel per art pixel and scaled up by a whole number; the camera is snapped to the
//! art-pixel lattice and the image is shifted by the leftover fraction, so movement is
//! smooth and pixels don't crawl.
//!
//! Passes, all at art-pixel resolution:
//! 1. sun shadow map;
//! 2. geometry buffers: what each pixel is made of (albedo, normal, wetness, depth);
//! 3. lighting: sun, sky, bounce, ambient occlusion, cloud shadows, firelight, in linear
//!    high-dynamic-range colour;
//! 4. transparency: water and smoke, blended over the lit scene;
//! 5. composite: distance haze, a filmic curve, optional outlines.

use eframe::egui_wgpu::wgpu;
use glam::{Mat4, Vec3};

use super::geom::{
    self, Border, ObjectVertex, ParticleInstance, TerrainVertex, TreeInstance, WaterVertex,
};
use super::{CloseCamera, CloseScene, PIXEL_PX, Weather};
use crate::regions::Ribbon;

pub const SCENE_WGSL: &str = concat!(
    include_str!("common.wgsl"),
    include_str!("field.wgsl"),
    include_str!("close.wgsl")
);
pub const LIGHT_WGSL: &str = concat!(
    include_str!("common.wgsl"),
    include_str!("close_light.wgsl")
);
pub const POST_WGSL: &str = include_str!("close_post.wgsl");
pub const PRESENT_WGSL: &str = include_str!("close_present.wgsl");

/// The picture shown on screen.
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const GBUF_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SHADOW_SIZE: u32 = 2048;
/// Depth either side of the target the camera sees, metres, for a view `half_m` high.
fn view_depth(half_m: f32) -> f32 {
    (half_m * 8.0).max(2500.0)
}
/// Quads along each side of a tile of the world grid.
const TILE: u32 = 64;
const TERRAIN_STEP: usize = 2;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    sun_vp: [[f32; 4]; 4],
    sun: [f32; 4],
    sun_colour: [f32; 4],
    sky_colour: [f32; 4],
    wind: [f32; 4],
    chunk: [f32; 4],
    light: [f32; 4],
    fire: [f32; 4],
    eye: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    field: [f32; 4],
}

/// How to show the rendered picture: its size in texels, the whole-number scale, and
/// where its top-left corner goes, in physical pixels from the view's top-left.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // Snapshots read the rest.
pub struct Shown {
    pub scale: f32,
    pub offset_px: [f32; 2],
    pub size: [u32; 2],
    pub art_m: f32,
    /// Screen pixels per art pixel.
    pub art_scale: f32,
    pub recreated: bool,
}

/// How much taller than true the land is drawn, at every zoom. Must match common.wgsl.
pub const EXAGGERATION: f32 = 1.5;

/// Picture size and camera for a frame.
#[derive(Debug, Clone, Copy)]
pub struct Framing {
    pub size: [u32; 2],
    pub scale: f32,
    pub art_m: f32,
    pub view_proj: Mat4,
    pub offset_px: [f32; 2],
    pub right: Vec3,
    pub up: Vec3,
}

/// Work out the picture for a camera on a screen of `screen` physical pixels.
pub fn framing(cam: &CloseCamera, screen: [u32; 2], pixel_px: u32) -> Framing {
    let (w, h) = (screen[0].max(1) as f32, screen[1].max(1) as f32);
    // One art pixel size for everything in view (constant texel density), taken from a
    // fixed set of zoom levels; between levels the picture is briefly shown scaled.
    let px = pixel_px.clamp(1, 8) as f32;
    let art = cam.level_art(h, px);
    let shown = if cam.shown_art > 0.0 {
        cam.shown_art
    } else {
        art
    };
    let scale = px * art / shown;
    let tw = 2.0 * (w / scale / 2.0).ceil() + 2.0;
    let th = 2.0 * (h / scale / 2.0).ceil() + 2.0;
    let d = cam.eye_dir();
    let view = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, -d, Vec3::Y);
    // Heights are stretched by the exaggeration before the camera sees them.
    let stretch = Mat4::from_scale(Vec3::new(1.0, EXAGGERATION, 1.0));
    let view = view * stretch;
    let t = view.transform_point3(cam.target);
    let (gx, gy) = ((t.x / art).floor(), (t.y / art).floor());
    let (fx, fy) = (t.x / art - gx, t.y / art - gy);
    let (cx, cy) = (gx * art, gy * art);
    let proj = glam::camera::rh::proj::directx::orthographic(
        cx - tw * 0.5 * art,
        cx + tw * 0.5 * art,
        cy - th * 0.5 * art,
        cy + th * 0.5 * art,
        -t.z - view_depth(cam.half_m),
        -t.z + view_depth(cam.half_m),
    );
    let inv = view.inverse();
    Framing {
        size: [tw as u32, th as u32],
        scale,
        art_m: art,
        view_proj: proj * view,
        offset_px: [
            w * 0.5 - (tw * 0.5 + fx) * scale,
            h * 0.5 - (th * 0.5 - fy) * scale,
        ],
        right: inv.transform_vector3(Vec3::X).normalize(),
        up: inv.transform_vector3(Vec3::Y).normalize(),
    }
}

impl Framing {
    /// Move `p` across the view to the nearest art-pixel corner, so a thing that moves
    /// steps whole pixels and keeps its own pixel pattern.
    pub fn snap(&self, p: Vec3) -> Vec3 {
        let (x, y) = (p.dot(self.right), p.dot(self.up));
        let a = self.art_m;
        p + self.right * ((x / a).round() * a - x) + self.up * ((y / a).round() * a - y)
    }
}

/// Sunlight and skylight for the sun's height: warm and dim near the horizon.
fn light_colours(w: &Weather) -> ([f32; 3], [f32; 3]) {
    let h = w.sun_height;
    let s = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let warm = s(2.0, 40.0, h);
    let up = s(-3.0, 8.0, h);
    let sun = [
        2.7 * up,
        (0.56 + 0.36 * warm) * 2.7 * up,
        (0.32 + 0.5 * warm) * 2.7 * up,
    ];
    let day = 0.25 + 0.75 * s(-6.0, 25.0, h);
    // A low sun leaves a violet sky light in the shade; a high one, a clear blue.
    let sky = [
        (0.24 - 0.07 * warm) * day,
        (0.2 + 0.04 * warm) * day,
        0.38 * day,
    ];
    (sun, sky)
}

struct Target {
    size: [u32; 2],
    albedo_view: wgpu::TextureView,
    normal_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    hdr_view: wgpu::TextureView,
    out_view: wgpu::TextureView,
    light_bind: wgpu::BindGroup,
    post_bind: wgpu::BindGroup,
}

/// The picture at screen size, scaled up from the art pixels.
struct Screen {
    size: [u32; 2],
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // Read back for snapshots.
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    /// The bind group reads this generation of the art picture.
    bind: wgpu::BindGroup,
    art_generation: u64,
}

/// Growable vertex buffer rewritten each frame.
struct Dynamic {
    buf: Option<wgpu::Buffer>,
    cap: u64,
    count: u32,
    label: &'static str,
}

impl Dynamic {
    fn new(label: &'static str) -> Self {
        Self {
            buf: None,
            cap: 0,
            count: 0,
            label,
        }
    }

    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8], count: usize) {
        self.count = count as u32;
        if bytes.is_empty() {
            return;
        }
        if self.buf.is_none() || self.cap < bytes.len() as u64 {
            let need = (bytes.len() as u64).next_power_of_two().max(1024);
            self.buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: need,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.cap = need;
        }
        if let Some(b) = &self.buf {
            let whole = bytes.len() - bytes.len() % 4;
            queue.write_buffer(b, 0, &bytes[..whole]);
        }
    }

    fn get(&self) -> Option<(&wgpu::Buffer, u32)> {
        self.buf
            .as_ref()
            .filter(|_| self.count > 0)
            .map(|b| (b, self.count))
    }
}

/// The meshes and textures of one scene.
struct SceneGpu {
    /// River segments of the whole world, and how many.
    rivers: Option<wgpu::Buffer>,
    river_count: u32,
    #[allow(dead_code)] // the chunk-only terrain, kept until the world grid has settled
    terrain_vb: wgpu::Buffer,
    grid_ib: wgpu::Buffer,
    grid_count: u32,
    water_vb: wgpu::Buffer,
    scenery_vb: wgpu::Buffer,
    scenery_count: u32,
    main_bind: wgpu::BindGroup,
    shadow_bind: wgpu::BindGroup,
    seed: u64,
}

pub struct CloseRenderer {
    scene_layout: wgpu::BindGroupLayout,
    light_layout: wgpu::BindGroupLayout,
    post_layout: wgpu::BindGroupLayout,
    #[allow(dead_code)]
    terrain: wgpu::RenderPipeline,
    world: wgpu::RenderPipeline,
    world_shadow: wgpu::RenderPipeline,
    world_water: wgpu::RenderPipeline,
    rivers: wgpu::RenderPipeline,
    borders: wgpu::RenderPipeline,
    /// Zone borders, and the ribbons they were made from.
    border_buf: Dynamic,
    border_src: Vec<Ribbon>,
    tile_ib: wgpu::Buffer,
    tile_count: u32,
    tiles: Dynamic,
    water_tiles: Dynamic,
    objects: wgpu::RenderPipeline,
    trees: wgpu::RenderPipeline,
    trees_shadow: wgpu::RenderPipeline,
    forest: Dynamic,
    /// What the shadow map was last drawn for.
    shadow_key: Option<Vec<u32>>,
    /// Leaf cards drawn per tree this frame.
    tree_cards: u32,
    /// What the trees in `forest` were placed for (see `place_forest`).
    forest_key: Option<[i64; 6]>,
    water: wgpu::RenderPipeline,
    particles: wgpu::RenderPipeline,
    #[allow(dead_code)]
    terrain_shadow: wgpu::RenderPipeline,
    objects_shadow: wgpu::RenderPipeline,
    light: wgpu::RenderPipeline,
    post: wgpu::RenderPipeline,
    present_layout: wgpu::BindGroupLayout,
    present: wgpu::RenderPipeline,
    present_uniforms: wgpu::Buffer,
    present_sampler: wgpu::Sampler,
    screen: Option<Screen>,
    uniforms: wgpu::Buffer,
    shadow_uniforms: wgpu::Buffer,
    post_uniforms: wgpu::Buffer,
    shadow_view: wgpu::TextureView,
    dummy_shadow_view: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    target: Option<Target>,
    /// Counts new art pictures, so the screen pass knows to rebind.
    art_generation: u64,
    scene: Option<SceneGpu>,
    people: Dynamic,
    sparks: Dynamic,
}

fn vertex_layout<'a>(
    stride: usize,
    attrs: &'a [wgpu::VertexAttribute],
    step: wgpu::VertexStepMode,
) -> Option<wgpu::VertexBufferLayout<'a>> {
    Some(wgpu::VertexBufferLayout {
        array_stride: stride as u64,
        step_mode: step,
        attributes: attrs,
    })
}

fn tex_entry(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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

fn view_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

impl CloseRenderer {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = |label, src: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };
        let scene_shader = module("close scene", SCENE_WGSL);
        let light_shader = module("close light", LIGHT_WGSL);
        let post_shader = module("close post", POST_WGSL);

        let float = wgpu::TextureSampleType::Float { filterable: false };
        let shadow_entries = [
            uniform_entry(0),
            tex_entry(1, wgpu::TextureSampleType::Depth),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                count: None,
            },
        ];
        let layout = |label, extra: &[wgpu::BindGroupLayoutEntry]| {
            let mut entries = shadow_entries.to_vec();
            entries.extend_from_slice(extra);
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            })
        };
        let scene_layout = layout(
            "close scene layout",
            &[
                tex_entry(3, wgpu::TextureSampleType::Uint),
                tex_entry(4, float),
                tex_entry(5, wgpu::TextureSampleType::Uint),
                tex_entry(6, float),
                tex_entry(7, float),
            ],
        );
        let light_layout = layout(
            "close light layout",
            &[
                tex_entry(3, float),
                tex_entry(4, float),
                tex_entry(5, wgpu::TextureSampleType::Depth),
            ],
        );
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("close post layout"),
            entries: &[
                tex_entry(0, float),
                tex_entry(1, wgpu::TextureSampleType::Depth),
                uniform_entry(2),
            ],
        });
        let pipeline_layout = |l: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("close pipeline layout"),
                bind_group_layouts: &[Some(l)],
                immediate_size: 0,
            })
        };
        let scene_pl = pipeline_layout(&scene_layout);
        let light_pl = pipeline_layout(&light_layout);
        let post_pl = pipeline_layout(&post_layout);

        let terrain_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        let object_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2];
        let water_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2];
        let particle_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        let v = wgpu::VertexStepMode::Vertex;
        let terrain_l = [vertex_layout(size_of::<TerrainVertex>(), &terrain_attrs, v)];
        let object_l = [vertex_layout(size_of::<ObjectVertex>(), &object_attrs, v)];
        let water_l = [vertex_layout(size_of::<WaterVertex>(), &water_attrs, v)];
        let tree_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Uint32x4];
        let tree_l = [vertex_layout(
            size_of::<TreeInstance>(),
            &tree_attrs,
            wgpu::VertexStepMode::Instance,
        )];
        let tile_attrs = wgpu::vertex_attr_array![0 => Float32x4];
        let tile_l = [vertex_layout(
            16,
            &tile_attrs,
            wgpu::VertexStepMode::Instance,
        )];
        let particle_l = [vertex_layout(
            size_of::<ParticleInstance>(),
            &particle_attrs,
            wgpu::VertexStepMode::Instance,
        )];

        #[derive(Clone, Copy, PartialEq)]
        enum Kind {
            Gbuffer,
            Shadow,
            Transparent,
        }
        let gbuf_targets = [
            Some(wgpu::ColorTargetState {
                format: GBUF_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: GBUF_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
        ];
        let premultiplied = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let hdr_blend = [Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: Some(wgpu::BlendState {
                color: premultiplied,
                alpha: premultiplied,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let scene_pipeline = |label: &str,
                              vs: &str,
                              fs: Option<&str>,
                              buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                              kind: Kind| {
            let targets: &[Option<wgpu::ColorTargetState>] = match kind {
                Kind::Gbuffer => &gbuf_targets,
                Kind::Transparent => &hdr_blend,
                Kind::Shadow => &[],
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&scene_pl),
                vertex: wgpu::VertexState {
                    module: &scene_shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: fs.map(|fs| wgpu::FragmentState {
                    module: &scene_shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets,
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(kind != Kind::Transparent),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: if kind == Kind::Shadow {
                        wgpu::DepthBiasState {
                            constant: 2,
                            slope_scale: 2.0,
                            clamp: 0.0,
                        }
                    } else {
                        wgpu::DepthBiasState::default()
                    },
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let terrain = scene_pipeline(
            "close terrain",
            "vs_terrain",
            Some("fs_terrain"),
            &terrain_l,
            Kind::Gbuffer,
        );
        let objects = scene_pipeline(
            "close objects",
            "vs_object",
            Some("fs_object"),
            &object_l,
            Kind::Gbuffer,
        );
        let water = scene_pipeline(
            "close water",
            "vs_water",
            Some("fs_water"),
            &water_l,
            Kind::Transparent,
        );
        let particles = scene_pipeline(
            "close particles",
            "vs_particle",
            Some("fs_particle"),
            &particle_l,
            Kind::Transparent,
        );
        let world = scene_pipeline(
            "close world",
            "vs_world",
            Some("fs_terrain"),
            &tile_l,
            Kind::Gbuffer,
        );
        let world_shadow = scene_pipeline(
            "close world shadow",
            "vs_world_shadow",
            None,
            &tile_l,
            Kind::Shadow,
        );
        let river_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let river_l = [vertex_layout(
            48,
            &river_attrs,
            wgpu::VertexStepMode::Instance,
        )];
        let rivers = scene_pipeline(
            "close rivers",
            "vs_river",
            Some("fs_river"),
            &river_l,
            Kind::Transparent,
        );
        let border_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4];
        let border_l = [vertex_layout(
            size_of::<Border>(),
            &border_attrs,
            wgpu::VertexStepMode::Instance,
        )];
        let borders = scene_pipeline(
            "close borders",
            "vs_border",
            Some("fs_border"),
            &border_l,
            Kind::Transparent,
        );
        let world_water = scene_pipeline(
            "close world water",
            "vs_world_water",
            Some("fs_world_water"),
            &tile_l,
            Kind::Transparent,
        );
        let terrain_shadow = scene_pipeline(
            "close terrain shadow",
            "vs_terrain_shadow",
            None,
            &terrain_l,
            Kind::Shadow,
        );
        let trees = scene_pipeline(
            "close trees",
            "vs_card",
            Some("fs_card"),
            &tree_l,
            Kind::Gbuffer,
        );
        let trees_shadow = scene_pipeline(
            "close trees shadow",
            "vs_card_shadow",
            Some("fs_card_shadow"),
            &tree_l,
            Kind::Shadow,
        );
        let objects_shadow = scene_pipeline(
            "close objects shadow",
            "vs_object_shadow",
            None,
            &object_l,
            Kind::Shadow,
        );
        let fullscreen =
            |label, pl: &wgpu::PipelineLayout, m: &wgpu::ShaderModule, vs, fs, format| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(pl),
                    vertex: wgpu::VertexState {
                        module: m,
                        entry_point: Some(vs),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: m,
                        entry_point: Some(fs),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let light = fullscreen(
            "close light",
            &light_pl,
            &light_shader,
            "vs_full",
            "fs_light",
            HDR_FORMAT,
        );
        let post = fullscreen(
            "close post",
            &post_pl,
            &post_shader,
            "vs_post",
            "fs_post",
            COLOR_FORMAT,
        );
        let present_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("close present layout"),
            entries: &[
                tex_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                uniform_entry(2),
            ],
        });
        let present_pl = pipeline_layout(&present_layout);
        let present_shader = module("close present", PRESENT_WGSL);
        let present = fullscreen(
            "close present",
            &present_pl,
            &present_shader,
            "vs_present",
            "fs_present",
            COLOR_FORMAT,
        );

        let buffer = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let uniforms = buffer("close uniforms", size_of::<Uniforms>());
        let shadow_uniforms = buffer("close shadow uniforms", size_of::<Uniforms>());
        let post_uniforms = buffer("close post uniforms", 16);
        let present_uniforms = buffer("close present uniforms", 16);
        let tile_idx = geom::grid_indices(TILE as usize + 1);
        let tile_count = tile_idx.len() as u32;
        let tile_ib = {
            let bytes: &[u8] = bytemuck::cast_slice(&tile_idx);
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("close tile grid"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::INDEX,
                mapped_at_creation: true,
            });
            b.slice(..)
                .get_mapped_range_mut()
                .expect("mapped at creation")
                .copy_from_slice(bytes);
            b.unmap();
            b
        };
        let present_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("close present sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let depth_tex = |label, size| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size,
                        height: size,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: DEPTH_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let shadow_view = depth_tex("close shadow map", SHADOW_SIZE);
        let dummy_shadow_view = depth_tex("close dummy shadow", 1);
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("close shadow sampler"),
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            scene_layout,
            light_layout,
            post_layout,
            terrain,
            world,
            world_shadow,
            world_water,
            rivers,
            borders,
            border_buf: Dynamic::new("close borders"),
            border_src: Vec::new(),
            tile_ib,
            tile_count,
            tiles: Dynamic::new("close world tiles"),
            water_tiles: Dynamic::new("close water tiles"),
            objects,
            water,
            particles,
            terrain_shadow,
            objects_shadow,
            trees,
            trees_shadow,
            tree_cards: TREE_CARDS,
            shadow_key: None,
            forest: Dynamic::new("close forest"),
            forest_key: None,
            light,
            post,
            present_layout,
            present,
            present_uniforms,
            present_sampler,
            screen: None,
            art_generation: 0,
            uniforms,
            shadow_uniforms,
            post_uniforms,
            shadow_view,
            dummy_shadow_view,
            shadow_sampler,
            target: None,
            scene: None,
            people: Dynamic::new("close people"),
            sparks: Dynamic::new("close particles"),
        }
    }

    /// Forget the scene's meshes (a new world).
    pub fn reset(&mut self) {
        self.scene = None;
        self.shadow_key = None;
    }

    fn ensure_scene(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &CloseScene) {
        if self.scene.as_ref().is_some_and(|s| s.seed == scene.seed) {
            return;
        }
        let ch = &scene.chunk;
        let (tv, idx) = geom::terrain(ch, TERRAIN_STEP);
        let water = geom::still_water(ch, TERRAIN_STEP);
        let scenery = geom::scenery(scene);
        let up = |label, bytes: &[u8], usage| upload(device, queue, label, bytes, usage);
        let vtx = wgpu::BufferUsages::VERTEX;
        let idx_usage = wgpu::BufferUsages::INDEX;
        let terrain_vb = up("close terrain", bytemuck::cast_slice(&tv), vtx);
        let grid_ib = up("close grid", bytemuck::cast_slice(&idx), idx_usage);
        let water_vb = up("close water", bytemuck::cast_slice(&water), vtx);
        let scenery_vb = up("close scenery", bytemuck::cast_slice(&scenery), vtx);
        let size = ch.size as u32;
        let mats_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("close materials"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut mats_data = vec![0u8; ch.size * ch.size * 4];
        for (k, px) in mats_data.chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(&[ch.mat_a[k], ch.mat_b[k], ch.blend[k], ch.wet[k]]);
        }
        write_mats(queue, &mats_tex, size, &mats_data);
        let mats_view = mats_tex.create_view(&Default::default());
        // The world field: coarse values per cell, and the chunk's own ground.
        let fd = &scene.field;
        let texture = |label, w: usize, h: usize, format, bytes: &[u8], texel: u32| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: w as u32,
                    height: h as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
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
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w as u32 * texel),
                    rows_per_image: Some(h as u32),
                },
                wgpu::Extent3d {
                    width: w as u32,
                    height: h as u32,
                    depth_or_array_layers: 1,
                },
            );
            tex.create_view(&Default::default())
        };
        let coarse_view = texture(
            "close coarse field",
            fd.width,
            fd.height,
            wgpu::TextureFormat::Rgba32Float,
            bytemuck::cast_slice(&fd.coarse),
            16,
        );
        let coarse_mats_view = texture(
            "close coarse cover",
            fd.width,
            fd.height,
            wgpu::TextureFormat::Rgba8Uint,
            bytemuck::cast_slice(&fd.mats),
            4,
        );
        let coarse_albedo_view = texture(
            "close coarse colour",
            fd.width,
            fd.height,
            wgpu::TextureFormat::Rgba8Unorm,
            bytemuck::cast_slice(&fd.albedo),
            4,
        );
        let chunk_ground_view = texture(
            "close chunk ground",
            ch.size,
            ch.size,
            wgpu::TextureFormat::R32Float,
            bytemuck::cast_slice(&ch.ground_m),
            4,
        );
        let bind = |label, buf: &wgpu::Buffer, shadow: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.scene_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    },
                    view_entry(1, shadow),
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                    },
                    view_entry(3, &mats_view),
                    view_entry(4, &coarse_view),
                    view_entry(5, &coarse_mats_view),
                    view_entry(6, &chunk_ground_view),
                    view_entry(7, &coarse_albedo_view),
                ],
            })
        };
        let main_bind = bind("close bind", &self.uniforms, &self.shadow_view);
        let shadow_bind = bind(
            "close shadow bind",
            &self.shadow_uniforms,
            &self.dummy_shadow_view,
        );
        let river_count = scene.field.rivers.len() as u32;
        let rivers = (river_count > 0).then(|| {
            up(
                "close rivers",
                bytemuck::cast_slice(&scene.field.rivers),
                vtx,
            )
        });
        self.scene = Some(SceneGpu {
            rivers,
            river_count,
            terrain_vb,
            grid_ib,
            grid_count: idx.len() as u32,
            water_vb,
            scenery_vb,
            scenery_count: scenery.len() as u32,
            main_bind,
            shadow_bind,
            seed: scene.seed,
        });
    }

    fn ensure_target(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return false;
        }
        let tex = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let ra = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let view = |t: wgpu::Texture| t.create_view(&Default::default());
        let albedo_view = view(tex("close albedo", GBUF_FORMAT, ra));
        let normal_view = view(tex("close normal", GBUF_FORMAT, ra));
        let depth_view = view(tex("close depth", DEPTH_FORMAT, ra));
        let hdr_view = view(tex("close hdr", HDR_FORMAT, ra));
        let out_tex = tex("close out", COLOR_FORMAT, ra);
        let out_view = out_tex.create_view(&Default::default());
        let light_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("close light bind"),
            layout: &self.light_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                view_entry(1, &self.shadow_view),
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                },
                view_entry(3, &albedo_view),
                view_entry(4, &normal_view),
                view_entry(5, &depth_view),
            ],
        });
        let post_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("close post bind"),
            layout: &self.post_layout,
            entries: &[
                view_entry(0, &hdr_view),
                view_entry(1, &depth_view),
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.post_uniforms.as_entire_binding(),
                },
            ],
        });
        self.target = Some(Target {
            size,
            albedo_view,
            normal_view,
            depth_view,
            hdr_view,
            out_view,
            light_bind,
            post_bind,
        });
        self.art_generation += 1;
        true
    }

    /// Make sure the screen-size picture exists and reads the current art picture; true
    /// when its texture is new.
    fn ensure_screen(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        let fresh = !self.screen.as_ref().is_some_and(|s| s.size == size);
        if !fresh
            && self
                .screen
                .as_ref()
                .is_some_and(|s| s.art_generation == self.art_generation)
        {
            return false;
        }
        let Some(t) = &self.target else { return false };
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("close present bind"),
            layout: &self.present_layout,
            entries: &[
                view_entry(0, &t.out_view),
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.present_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.present_uniforms.as_entire_binding(),
                },
            ],
        });
        if fresh {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("close screen"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: COLOR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            self.screen = Some(Screen {
                size,
                tex,
                view,
                bind,
                art_generation: self.art_generation,
            });
        } else if let Some(s) = &mut self.screen {
            s.bind = bind;
            s.art_generation = self.art_generation;
        }
        fresh
    }

    /// The finished picture, for display.
    pub fn view(&self) -> Option<&wgpu::TextureView> {
        self.screen.as_ref().map(|s| &s.view)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<(u32, u32, Vec<u8>)> {
        let s = self.screen.as_ref()?;
        read_texture(device, queue, &s.tex, s.size)
    }

    /// Draw a frame for a screen of `screen` physical pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &CloseScene,
        cam: &CloseCamera,
        weather: &Weather,
        screen: [u32; 2],
    ) -> Shown {
        self.ensure_scene(device, queue, scene);
        let f = framing(cam, screen, PIXEL_PX);
        self.ensure_target(device, f.size);
        let screen = [screen[0].max(1), screen[1].max(1)];
        let recreated = self.ensure_screen(device, screen);
        queue.write_buffer(
            &self.present_uniforms,
            0,
            bytemuck::cast_slice(&[f.offset_px[0], f.offset_px[1], f.scale, 0.0]),
        );
        // The screen pass places the art picture itself: shown one to one.
        let shown = Shown {
            scale: 1.0,
            offset_px: [0.0, 0.0],
            size: screen,
            art_m: f.art_m,
            art_scale: f.scale,
            recreated,
        };

        // Sun shadow map around the view, snapped to its texels so it doesn't shimmer.
        let sun = weather.sun_dir();
        // Around the view, wide enough for what it shows (coarser when zoomed out).
        let reach = cam.half_m * 2.2 + 25.0;
        let up = if sun.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        let lview = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, -sun, up)
            * Mat4::from_scale(Vec3::new(1.0, EXAGGERATION, 1.0));
        let lt = lview.transform_point3(cam.target);
        let texel = 2.0 * reach / SHADOW_SIZE as f32;
        let (lx, ly) = (
            (lt.x / texel).floor() * texel,
            (lt.y / texel).floor() * texel,
        );
        let depth_m = (reach * 3.0).max(1200.0) + (scene.field.max_m - scene.field.min_m);
        let lproj = glam::camera::rh::proj::directx::orthographic(
            lx - reach,
            lx + reach,
            ly - reach,
            ly + reach,
            -lt.z - depth_m * 0.5,
            -lt.z + depth_m * 0.5,
        );
        let sun_vp = lproj * lview;
        // Detail level: the power of two at or below the pixel size, and how far towards
        // the next level up this zoom is (patterns cross-fade between the two).
        let level = f.art_m.log2();
        let lattice = 2f32.powf(level.floor());
        let level_blend = level - level.floor();
        let wind = weather.wind_at(scene.time);
        let (_, sky_colour) = light_colours(weather);
        let t = scene.time;
        let flicker = 1.6 + 0.35 * (t * 11.0).sin() + 0.25 * (t * 17.3 + 1.0).sin();
        let [fx, fz] = scene.hamlet.fire;
        let eye = cam.eye_dir();
        let u = Uniforms {
            view_proj: f.view_proj.to_cols_array_2d(),
            inv_view_proj: f.view_proj.inverse().to_cols_array_2d(),
            sun_vp: sun_vp.to_cols_array_2d(),
            sun: [sun.x, sun.y, sun.z, if weather.shadows { 1.0 } else { 0.0 }],
            sun_colour: [1.0, 0.97, 0.9, 0.0],
            sky_colour: [sky_colour[0], sky_colour[1], sky_colour[2], 0.0],
            wind: [wind[0], wind[1], scene.time, lattice],
            chunk: [0.0, 0.0, scene.chunk.size as f32, scene.chunk.texel_m],
            light: [
                0.0,
                1.0 / SHADOW_SIZE as f32,
                f.art_m,
                // Bias grows with the shadow map's texels, which grow with the view.
                (0.12_f32).max(texel * 2.5) / depth_m,
            ],
            fire: [fx, scene.ground(fx, fz), fz, flicker],
            eye: [eye.x, eye.y, eye.z, level_blend],
            cam_right: [f.right.x, f.right.y, f.right.z, tree_cards(f.art_m) as f32],
            cam_up: [f.up.x, f.up.y, f.up.z, ground_spacing(f.art_m) * 6.0],
            field: [
                scene.origin_m[0],
                scene.origin_m[1],
                scene.field.mpc,
                scene.chunk.size as f32 * scene.chunk.texel_m,
            ],
        };
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
        let su = Uniforms {
            view_proj: sun_vp.to_cols_array_2d(),
            ..u
        };
        queue.write_buffer(&self.shadow_uniforms, 0, bytemuck::bytes_of(&su));
        let outline = if weather.outlines { 0.6 } else { 0.0 };
        let step = 0.3_f32.max(f.art_m * 3.0) / (2.0 * view_depth(cam.half_m));
        let post = [
            outline,
            step,
            1.0 / (cam.half_m * 12.0).max(200.0),
            2.0 * view_depth(cam.half_m),
        ];
        queue.write_buffer(&self.post_uniforms, 0, bytemuck::cast_slice(&post));

        // The world's ground: a grid over what the view can see, about two art pixels a
        // vertex. Spacing is a power of two so vertices stay put while panning.
        let (lo, hi) = view_bounds(scene, cam, &f);
        let tiles = world_tiles(&f, lo, hi);
        self.place_forest(device, queue, scene, &f, lo, hi);
        self.tree_cards = tree_cards(f.art_m);
        self.tiles
            .write(device, queue, bytemuck::cast_slice(&tiles), tiles.len());
        // Water is drawn only on tiles that hold some.
        let [ox, oz] = scene.origin_m;
        let wet: Vec<[f32; 4]> = tiles
            .iter()
            .filter(|t| {
                let side = t[2] * TILE as f32;
                let lo = [t[0] + ox, t[1] + oz];
                scene.field.any_water(lo, [lo[0] + side, lo[1] + side])
            })
            .copied()
            .collect();
        self.water_tiles
            .write(device, queue, bytemuck::cast_slice(&wet), wet.len());

        // Moving things.
        let people = geom::people(scene, |p| f.snap(p));
        self.people
            .write(device, queue, bytemuck::cast_slice(&people), people.len());
        let parts = geom::particles(scene, |p| f.snap(p), f.art_m);
        self.sparks
            .write(device, queue, bytemuck::cast_slice(&parts), parts.len());

        // The shadow map only needs drawing again when what casts shadows, or the sun's
        // view of it, has changed (people are too small to cast any).
        let mut key: Vec<u32> = sun_vp.to_cols_array().iter().map(|v| v.to_bits()).collect();
        key.extend([
            cam.yaw_deg.to_bits(),
            f.art_m.to_bits(),
            self.tree_cards,
            u32::from(weather.shadows),
            scene.seed as u32,
        ]);
        key.extend(self.forest_key.iter().flatten().map(|&v| v as u32));
        let redraw_shadows = self.shadow_key.as_ref() != Some(&key);
        self.shadow_key = Some(key);
        let (Some(sg), Some(t)) = (&self.scene, &self.target) else {
            return shown;
        };
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("close frame"),
        });
        let clear_depth = |view| {
            Some(wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            })
        };
        let colour = |view, load| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        // 1. Shadows.
        if redraw_shadows {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("close shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: clear_depth(&self.shadow_view),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if weather.shadows {
                pass.set_bind_group(0, &sg.shadow_bind, &[]);
                if let Some((b, n)) = self.tiles.get() {
                    pass.set_pipeline(&self.world_shadow);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.set_index_buffer(self.tile_ib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..self.tile_count, 0, 0..n);
                }
                self.draw_forest(&mut pass, true);
                pass.set_pipeline(&self.objects_shadow);
                pass.set_vertex_buffer(0, sg.scenery_vb.slice(..));
                pass.draw(0..sg.scenery_count, 0..1);
            }
        }
        // 2. Geometry buffers.
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("close geometry pass"),
                color_attachments: &[colour(&t.albedo_view, clear), colour(&t.normal_view, clear)],
                depth_stencil_attachment: clear_depth(&t.depth_view),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &sg.main_bind, &[]);
            if let Some((b, n)) = self.tiles.get() {
                pass.set_pipeline(&self.world);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.set_index_buffer(self.tile_ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.tile_count, 0, 0..n);
            }
            self.draw_forest(&mut pass, false);
            pass.set_pipeline(&self.objects);
            pass.set_vertex_buffer(0, sg.scenery_vb.slice(..));
            pass.draw(0..sg.scenery_count, 0..1);
            if let Some((b, n)) = self.people.get() {
                pass.set_vertex_buffer(0, b.slice(..));
                pass.draw(0..n, 0..1);
            }
        }
        // 3. Lighting.
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("close light pass"),
                color_attachments: &[colour(&t.hdr_view, clear)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.light);
            pass.set_bind_group(0, &t.light_bind, &[]);
            pass.draw(0..3, 0..1);
        }
        // 4. Water and smoke over the lit scene.
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("close transparent pass"),
                color_attachments: &[colour(&t.hdr_view, wgpu::LoadOp::Load)],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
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
            pass.set_bind_group(0, &sg.main_bind, &[]);
            if let Some((b, n)) = self.water_tiles.get() {
                pass.set_pipeline(&self.world_water);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.set_index_buffer(self.tile_ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.tile_count, 0, 0..n);
            }
            if let Some(b) = &sg.rivers {
                pass.set_pipeline(&self.rivers);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.draw(0..RIVER_SEGMENTS * 6, 0..sg.river_count);
            }
            pass.set_pipeline(&self.water);
            pass.set_vertex_buffer(0, sg.water_vb.slice(..));
            pass.set_index_buffer(sg.grid_ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..sg.grid_count, 0, 0..1);
            if let Some((b, n)) = self.border_buf.get() {
                pass.set_pipeline(&self.borders);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.draw(0..BORDER_PIECES * 6 * 2, 0..n);
            }
            if let Some((b, n)) = self.sparks.get() {
                pass.set_pipeline(&self.particles);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.draw(0..6, 0..n);
            }
        }
        // 5. Composite.
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("close post pass"),
                color_attachments: &[colour(&t.out_view, clear)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.post);
            pass.set_bind_group(0, &t.post_bind, &[]);
            pass.draw(0..3, 0..1);
        }
        // 6. Up to the screen.
        if let Some(sc) = &self.screen {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("close present pass"),
                color_attachments: &[colour(&sc.view, clear)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.present);
            pass.set_bind_group(0, &sc.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([enc.finish()]);
        shown
    }
}

fn write_mats(queue: &wgpu::Queue, tex: &wgpu::Texture, size: u32, data: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size * 4),
            rows_per_image: Some(size),
        },
        wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
    );
}

/// A buffer filled through the queue (see `stylized::upload`).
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
    buf
}

/// The part of the world the view can see, in view metres (lowest and highest x, z).
fn view_bounds(scene: &CloseScene, cam: &CloseCamera, f: &Framing) -> (glam::Vec2, glam::Vec2) {
    let inv = f.view_proj.inverse();
    // Heights the view might show around its target.
    let span = (cam.half_m * 4.0).max(300.0);
    let lo = (cam.target.y - span).max(scene.field.min_m);
    let hi = (cam.target.y + span).min(scene.field.max_m);
    let (mut min, mut max) = (glam::Vec2::splat(f32::MAX), glam::Vec2::splat(f32::MIN));
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let a = inv.project_point3(Vec3::new(x, y, 0.0));
        let b = inv.project_point3(Vec3::new(x, y, 1.0));
        let d = b - a;
        for h in [lo, hi] {
            if d.y.abs() > 1e-6 {
                let p = a + d * ((h - a.y) / d.y);
                min = min.min(glam::Vec2::new(p.x, p.z));
                max = max.max(glam::Vec2::new(p.x, p.z));
            }
        }
    }
    // Keep to the world.
    let [w, h] = scene.field.size_m();
    let o = scene.origin_m;
    (
        min.max(glam::Vec2::new(-o[0], -o[1])),
        max.min(glam::Vec2::new(w - o[0], h - o[1])),
    )
}

/// Tiles of the world grid covering `lo..hi`: corner (view metres), vertex spacing (about
/// two art pixels, a power of two so vertices stay put while panning) and the shortest
/// relief worth drawing at it.
fn world_tiles(f: &Framing, lo: glam::Vec2, hi: glam::Vec2) -> Vec<[f32; 4]> {
    let spacing = ground_spacing(f.art_m);
    let side = TILE as f32 * spacing;
    let (i0, j0) = ((lo.x / side).floor() as i64, (lo.y / side).floor() as i64);
    let (i1, j1) = ((hi.x / side).ceil() as i64, (hi.y / side).ceil() as i64);
    let mut out = Vec::new();
    for j in j0..j1 {
        for i in i0..i1 {
            out.push([i as f32 * side, j as f32 * side, spacing, spacing * 6.0]);
            if out.len() >= 4096 {
                return out;
            }
        }
    }
    out
}

/// Vertex spacing of the ground grid for an art pixel (m): about two art pixels, a power of
/// two so vertices stay put while panning.
fn ground_spacing(art_m: f32) -> f32 {
    2f32.powf((art_m * 2.0).log2().round()).max(0.125)
}

/// Leaf cards per tree for an art pixel: all of them close up, a handful once trees are
/// only a few pixels across (they are drawn bigger, so the crown stays as full).
fn tree_cards(art_m: f32) -> u32 {
    // A typical tree's height on screen, in art pixels.
    let px = 12.0 * 2f32.powf(tree_level(art_m).max(0.0)) / art_m;
    ((px * 0.75).ceil() as u32).clamp(6, TREE_CARDS)
}

/// Spacing of the finest lattice of trees (m) and how many art pixels apart trees are
/// shown at least. Must match TREE_G0 and TREE_PX in close.wgsl.
const TREE_G0: f32 = 6.0;
const TREE_PX: f32 = 4.0;
/// The coarsest lattice: one tree per 6 m × 2^14, wider than any world.
const TREE_LEVELS: i32 = 14;
/// Leaf cards per tree, plus its trunk. Must match CARDS in close.wgsl.
const TREE_CARDS: u32 = 30;
/// Pieces each border edge is drawn in. Must match close.wgsl.
const BORDER_PIECES: u32 = 4;
/// Pieces each river segment is drawn in, so it follows the ground. Must match close.wgsl.
const RIVER_SEGMENTS: u32 = 8;

/// The tree level for an art pixel: below 0, every tree shows; at λ, lattices finer than
/// λ have gone and the rest are drawn 2^λ times bigger, so the forest covers the same
/// ground at every zoom (the shader does the fading and growing).
fn tree_level(art_m: f32) -> f32 {
    (TREE_PX * art_m / TREE_G0).log2()
}

/// The world's trees in `lo..hi` (view metres) from lattice `first` up. There is one
/// population of trees for every zoom: level L holds the points of a lattice 6 m × 2^L
/// apart that are not on the next coarser one, each jittered within its cell and kept
/// where the map says trees grow. The hamlet's chunk supplies its own finest trees.
fn forest(scene: &CloseScene, first: i32, lo: glam::Vec2, hi: glam::Vec2) -> Vec<TreeInstance> {
    use super::field::hash3;
    use worldgen::detail::{PlantKind, mat};
    let fd = &scene.field;
    let [ox, oz] = scene.origin_m;
    let mut out = Vec::new();
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    let pack = |c: [f32; 3]| unorm(c[0]) | unorm(c[1]) << 8 | unorm(c[2]) << 16 | 255 << 24;
    if first == 0 {
        for p in &scene.chunk.plants {
            let kind = match p.kind {
                PlantKind::Conifer => 0,
                PlantKind::Broadleaf => 1,
                PlantKind::Bush => 4,
                PlantKind::Rock => continue,
            };
            if p.x < lo.x || p.x > hi.x || p.z < lo.y || p.z > hi.y {
                continue;
            }
            let c = fd.coarse[fd.cell_at(p.x + ox, p.z + oz)];
            let (size, colour) = tree_look(kind, p.seed, c[2]);
            let _ = size;
            out.push(TreeInstance {
                pos_size: [p.x, 0.0, p.z, p.size * 1.1],
                info: [kind | u32::from(c[2] < -4.0) << 16, p.seed, pack(colour), 0],
            });
        }
    }
    for level in first.max(0)..=TREE_LEVELS {
        let g = TREE_G0 * (1u32 << level) as f32;
        let (i0, j0) = (
            ((lo.x + ox) / g).floor() as i64,
            ((lo.y + oz) / g).floor() as i64,
        );
        let (i1, j1) = (
            ((hi.x + ox) / g).ceil() as i64,
            ((hi.y + oz) / g).ceil() as i64,
        );
        for j in j0..=j1 {
            for i in i0..=i1 {
                // Points of the coarser lattice belong to the next level.
                if level < TREE_LEVELS && i % 2 == 0 && j % 2 == 0 {
                    continue;
                }
                let h = |salt| hash3(i as i32, j as i32, level, salt);
                let wx = (i as f32 + (h(1) - 0.5) * 0.7) * g;
                let wz = (j as f32 + (h(2) - 0.5) * 0.7) * g;
                let [sw, sh] = fd.size_m();
                if wx < 0.0 || wz < 0.0 || wx >= sw || wz >= sh {
                    continue;
                }
                let cell = fd.cell_at(wx, wz);
                let density = f32::from(fd.mats[cell][3]) / 255.0;
                // A few lone trees on open grass too.
                let lone = if matches!(fd.mats[cell][0], mat::GRASS | mat::MEADOW) {
                    0.02
                } else {
                    0.0
                };
                if h(3) >= density + lone {
                    continue;
                }
                let c = fd.coarse[cell];
                if c[1] > super::field::DRY * 0.5 || c[3] / fd.mpc > 0.8 {
                    continue;
                }
                let (x, z) = (wx - ox, wz - oz);
                // In the hamlet, its own trees stand in for the finest lattice, and coarser
                // trees only stand where it has woods.
                if let Some((ti, tj)) = scene.chunk.texel_at(x, z) {
                    let k = scene.chunk.index(ti, tj);
                    if level == 0 || scene.chunk.mat_a[k] != mat::FOREST_FLOOR {
                        continue;
                    }
                }
                // Not in or at the edge of water (the shader puts trees on the ground).
                if fd.water_share(wx, wz) > 0.35 {
                    continue;
                }
                let kind = u32::from(fd.albedo[cell][3] & 15);
                let seed = (h(4) * 16_777_216.0) as u32;
                let (size, colour) = tree_look(kind, seed, c[2]);
                out.push(TreeInstance {
                    pos_size: [x, 0.0, z, size],
                    info: [
                        kind | (level as u32) << 8 | u32::from(c[2] < -4.0) << 16,
                        seed,
                        pack(colour),
                        0,
                    ],
                });
                if out.len() >= 60_000 {
                    return out;
                }
            }
        }
    }
    out
}

/// A tree's natural height (m) and colour (sRGB), as the map colours them: each a little
/// different in tone, a few warm autumn trees among them.
fn tree_look(kind: u32, seed: u32, temp: f32) -> (f32, [f32; 3]) {
    use super::field::hash3;
    let r = |k| hash3(seed as i32, k, 0, 77);
    let v = r(3);
    let (size, colour) = match kind {
        0 => (13.0 + 8.0 * v, [48.0, 92.0, 72.0]),
        2 => (15.0 + 7.0 * v, [52.0, 120.0, 52.0]),
        3 => (8.0 + 3.0 * v, [124.0, 134.0, 64.0]),
        4 => (1.5 + 1.0 * v, [76.0, 112.0, 52.0]),
        _ => (10.0 + 6.0 * v, [80.0, 132.0, 58.0]),
    };
    let tone = (0.88 + r(4) * 0.24) / 255.0;
    let warm = r(5) - 0.5;
    let mut c = [
        colour[0] * tone * (1.0 + warm * 0.12),
        colour[1] * tone,
        colour[2] * tone * (1.0 - warm * 0.12),
    ];
    let accent = r(6);
    if (kind == 1 && temp < 14.0 && accent < 0.07) || (kind == 0 && temp > -6.0 && accent < 0.04) {
        c = if r(8) < 0.5 {
            [184.0 / 255.0, 112.0 / 255.0, 52.0 / 255.0]
        } else {
            [196.0 / 255.0, 150.0 / 255.0, 60.0 / 255.0]
        };
    }
    (size, c)
}

impl CloseRenderer {
    /// Zone borders to draw, as ribbons in cells of `mpc` metres. Cheap when unchanged.
    pub fn set_borders(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        ribbons: &[Ribbon],
        mpc: f32,
    ) {
        if self.border_src == ribbons {
            return;
        }
        self.border_src = ribbons.to_vec();
        let out: Vec<Border> = ribbons
            .iter()
            .map(|r| Border {
                ab: [r.a[0] * mpc, r.a[1] * mpc, r.b[0] * mpc, r.b[1] * mpc],
                inward: [
                    r.inward[0][0],
                    r.inward[0][1],
                    r.inward[1][0],
                    r.inward[1][1],
                ],
                style: [r.solid * mpc, r.width * mpc, 0.0, 0.0],
                colour: r.colour.map(|c| f32::from(c) / 255.0),
            })
            .collect();
        self.border_buf
            .write(device, queue, bytemuck::cast_slice(&out), out.len());
    }

    /// Place the trees for the view, when it has moved to new ground or a new level.
    fn place_forest(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &CloseScene,
        f: &Framing,
        lo: glam::Vec2,
        hi: glam::Vec2,
    ) {
        let first = tree_level(f.art_m).floor().max(0.0) as i32;
        // Place a margin beyond the view, so panning a little needs no new trees, and
        // wide enough that the crowns of trees just outside still show.
        let span = TREE_G0 * (1u32 << first) as f32 * 16.0;
        let key = [
            ((lo.x - span * 0.5) / span).floor() as i64,
            ((lo.y - span * 0.5) / span).floor() as i64,
            ((hi.x + span * 0.5) / span).ceil() as i64,
            ((hi.y + span * 0.5) / span).ceil() as i64,
            i64::from(first),
            scene.seed as i64,
        ];
        if self.forest_key == Some(key) {
            return;
        }
        self.forest_key = Some(key);
        let lo = glam::Vec2::new(key[0] as f32 * span, key[1] as f32 * span);
        let hi = glam::Vec2::new(key[2] as f32 * span, key[3] as f32 * span);
        let all = forest(scene, first, lo, hi);
        self.forest
            .write(device, queue, bytemuck::cast_slice(&all), all.len());
    }

    fn draw_forest<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, shadow: bool) {
        let Some((b, n)) = self.forest.get() else {
            return;
        };
        if n == 0 {
            return;
        }
        pass.set_pipeline(if shadow {
            &self.trees_shadow
        } else {
            &self.trees
        });
        pass.set_vertex_buffer(0, b.slice(..));
        pass.draw(0..(self.tree_cards + 1) * 6, 0..n);
    }
}

/// Read an RGBA8 texture back as tightly packed rows.
#[cfg(not(target_arch = "wasm32"))]
#[cfg(not(target_arch = "wasm32"))]
fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: &wgpu::Texture,
    size: [u32; 2],
) -> Option<(u32, u32, Vec<u8>)> {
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
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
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

/// The ground under screen pixel `at` (physical pixels from the view's top left), in view
/// metres, or None off the world.
pub fn pick(scene: &CloseScene, cam: &CloseCamera, screen: [u32; 2], at: [f32; 2]) -> Option<Vec3> {
    let f = framing(cam, screen, PIXEL_PX);
    // Back from screen pixels to the art picture, then to its clip space.
    let t = [
        (at[0] - f.offset_px[0]) / f.scale,
        (at[1] - f.offset_px[1]) / f.scale,
    ];
    let ndc = [
        t[0] / f.size[0] as f32 * 2.0 - 1.0,
        1.0 - t[1] / f.size[1] as f32 * 2.0,
    ];
    let inv = f.view_proj.inverse();
    let a = inv.project_point3(Vec3::new(ndc[0], ndc[1], 0.0));
    let b = inv.project_point3(Vec3::new(ndc[0], ndc[1], 1.0));
    let o = scene.origin_m;
    let [w, h] = scene.field.size_m();
    // Above the surface (ground, or water over it) is positive.
    let above = |p: Vec3| {
        let (wx, wz) = (p.x + o[0], p.z + o[1]);
        if wx < 0.0 || wz < 0.0 || wx >= w || wz >= h {
            return None;
        }
        let g = scene.ground(p.x, p.z);
        let s = scene.field.water(wx, wz).map_or(g, |l| l.max(g));
        Some(p.y - s)
    };
    // March from the eye side until below the surface, then narrow it down.
    const STEPS: usize = 400;
    let mut prev = a;
    for k in 1..=STEPS {
        let p = a.lerp(b, k as f32 / STEPS as f32);
        if above(p).is_some_and(|d| d <= 0.0) {
            let (mut lo, mut hi) = (prev, p);
            for _ in 0..20 {
                let m = lo.lerp(hi, 0.5);
                if above(m).is_some_and(|d| d <= 0.0) {
                    hi = m;
                } else {
                    lo = m;
                }
            }
            return Some(hi);
        }
        prev = p;
    }
    None
}
