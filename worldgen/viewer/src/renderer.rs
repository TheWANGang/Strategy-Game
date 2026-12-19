//! Settings and helpers shared by the rendering engine (`stylized.rs`), the UI and snapshots.

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::wgpu;

use crate::camera::Camera;
use crate::world::{World, flags};

pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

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
    /// Size of drawn trees, relative to the original look.
    pub tree_scale: f32,
    /// Strength of per-pixel material texture.
    pub grain: f32,
    /// Strength of distance haze (0 = off).
    pub haze: f32,
    /// Sun shadows.
    pub shadows: bool,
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
            tree_scale: 1.0,
            grain: 1.0,
            haze: 0.3,
            shadows: true,
            outline: 0.35,
            sun_azimuth_deg: 300.0,
            sun_elevation_deg: 35.0,
        }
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
        t.index(cx, cz)
            .map(|i| surface_units(world, look, i))
            .unwrap_or(0.0)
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
pub struct OverlayVertex {
    pub pos: [f32; 3],
    pub offset_px: [f32; 2],
    pub colour: [f32; 4],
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

/// A strip lying on the ground along one side of an edge, in world cell coordinates: used
/// for region borders and the hovered-cell outline. Solid for its first `solid` units from
/// the edge, then a faint glow fading out over the rest of `width`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ribbon {
    pub a: [f32; 2],
    pub b: [f32; 2],
    /// Unit vectors from the edge into the side the strip lies on, at `a` and at `b`
    /// (they differ where strips join round a bend).
    pub inward: [[f32; 2]; 2],
    pub solid: f32,
    pub width: f32,
    pub colour: [u8; 4],
}

/// The shape a prop is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropKind {
    /// A standing person: `size` is their height.
    Figure,
    /// A round hut with a conical roof: `size` is its height.
    Hut,
    /// A small fire: `size` is its height.
    Fire,
    /// A worked patch of ground lying on the surface: `size` is its side.
    Plot,
}

/// Something small standing on the ground, in world units (cells across, the same
/// units up), so it is never stretched by the relief exaggeration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prop {
    pub kind: PropKind,
    /// Position in cell coordinates.
    pub pos: [f32; 2],
    pub size: f32,
    /// Rotation about the vertical, radians.
    pub yaw: f32,
    pub colour: [u8; 3],
}

/// Per-frame parameters.
pub struct FrameParams<'a> {
    pub camera: &'a Camera,
    pub look: &'a Look,
    pub mode: u32,
    pub time: f32,
    pub overlay: &'a OverlayOptions,
    pub show_overlay: bool,
    /// Game-state outlines (region borders, hover), drawn whatever `show_overlay` says.
    pub ribbons: &'a [Ribbon],
    /// People, buildings and other small things standing on the ground.
    pub props: &'a [Prop],
}

/// Read an RGBA8 texture back as tightly packed rows.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_texture(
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
