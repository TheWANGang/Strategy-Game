//! Region and parcel borders for the dab renderer.
//!
//! Borders are drawn by the light pass, once per dab, from game state: a texture of each
//! cell's parcel (uploaded once per world) and a small table of each parcel's owner and the
//! regions' colours (rewritten only when it changes: a local click, a peer's action arriving
//! over the network, or a new selection). Nothing here is renderer-only state: every player
//! with the same game state draws the same borders.
//!
//! A border does not follow the 100 m cell staircase. A point belongs to the parcel with the
//! largest weight among the 3x3 cells round it, weighted by a quadratic B-spline
//! (`smooth_parcel`): straight runs stay on the cell sides and corners round off. The shader
//! (cdlod_light.wgsl `parcel_at_m`) and the CPU (`smooth_parcel`, used for picking) run the
//! same rule, so a click lands in the parcel that is drawn under the pointer.

use eframe::egui_wgpu::wgpu::{self, util::DeviceExt};
use sim::{GameState, ParcelId, RegionId};

use crate::world::World;

/// Header words before the region colours (cdlod_light.wgsl `B_HEADER`).
pub const HEADER: usize = 8;
/// Region colour slots; slot 0 is "unowned" (cdlod_light.wgsl `B_REGIONS`).
pub const REGION_SLOTS: usize = 256;

/// What a click on the hovered parcel would do, for its outline colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverKind {
    None = 0,
    Add = 1,
    Remove = 2,
}

pub struct Borders {
    pub parcel_view: wgpu::TextureView,
    pub buf: wgpu::Buffer,
    /// What the GPU holds, to write only what changed.
    words: Vec<u32>,
}

impl Borders {
    /// Placeholders until a world is loaded (borders off).
    pub fn new(device: &wgpu::Device) -> Self {
        let words = vec![0u32; HEADER + REGION_SLOTS + 1];
        Self {
            parcel_view: parcel_texture(device, None, 1, 1, &[0]),
            buf: table_buffer(device, &words),
            words,
        }
    }

    /// Upload the world's parcel map; borders stay empty until `set_game`.
    pub fn load_world(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        cell_m: f32,
    ) {
        let t = &world.terrain;
        self.parcel_view = parcel_texture(
            device,
            Some(queue),
            t.width as u32,
            t.height as u32,
            &t.parcel_id,
        );
        let mut words = vec![0u32; HEADER + REGION_SLOTS + world.manifest.parcels.len()];
        words[2] = FLAG_ON;
        words[3] = t.width as u32;
        words[4] = t.height as u32;
        words[5] = cell_m.to_bits();
        for (i, p) in world.manifest.parcels.iter().enumerate() {
            words[HEADER + REGION_SLOTS + i] = if p.water { WATER } else { 0 };
        }
        self.buf = table_buffer(device, &words);
        self.words = words;
    }

    /// Owners and colours from the game; selection, hover and the all-parcels view from the
    /// player. Writes to the GPU only the words that changed (usually none).
    pub fn update(
        &mut self,
        queue: &wgpu::Queue,
        game: Option<&GameState>,
        selected: Option<RegionId>,
        hover: Option<(ParcelId, HoverKind)>,
        show_parcels: bool,
    ) {
        if self.words[2] & FLAG_ON == 0 {
            return;
        }
        let mut next = self.words.clone();
        next[0] = hover.map_or(0, |(p, _)| p.0 + 1);
        next[1] = hover.map_or(0, |(_, k)| k as u32);
        next[2] = FLAG_ON | if show_parcels { FLAG_PARCELS } else { 0 };
        for w in &mut next[HEADER..HEADER + REGION_SLOTS] {
            *w = 0;
        }
        let mut slot_of = std::collections::BTreeMap::new();
        if let Some(game) = game {
            for (k, (id, r)) in game.regions().take(REGION_SLOTS - 1).enumerate() {
                let slot = k + 1;
                slot_of.insert(id, slot as u32);
                let [cr, cg, cb] = r.colour.0;
                let sel = u32::from(selected == Some(id));
                next[HEADER + slot] =
                    u32::from(cr) | u32::from(cg) << 8 | u32::from(cb) << 16 | sel << 24;
            }
        }
        let owners = game.map(GameState::owners).unwrap_or(&[]);
        for (i, w) in next[HEADER + REGION_SLOTS..].iter_mut().enumerate() {
            let slot = owners
                .get(i)
                .copied()
                .flatten()
                .and_then(|r| slot_of.get(&r).copied())
                .unwrap_or(0);
            *w = (*w & WATER) | slot;
        }
        // Write the changed span only.
        let first = next.iter().zip(&self.words).position(|(a, b)| a != b);
        if let Some(first) = first {
            let last = next
                .iter()
                .zip(&self.words)
                .rposition(|(a, b)| a != b)
                .unwrap();
            queue.write_buffer(
                &self.buf,
                (first * 4) as u64,
                bytemuck::cast_slice(&next[first..=last]),
            );
            self.words = next;
        }
    }
}

const FLAG_ON: u32 = 1 << 1;
const FLAG_PARCELS: u32 = 1;
const WATER: u32 = 1 << 8;

fn parcel_texture(
    device: &wgpu::Device,
    queue: Option<&wgpu::Queue>,
    w: u32,
    h: u32,
    ids: &[u32],
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cdlod parcel map"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if let Some(queue) = queue {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(ids),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            size,
        );
    }
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

fn table_buffer(device: &wgpu::Device, words: &[u32]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("cdlod border table"),
        contents: bytemuck::cast_slice(words),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    })
}

/// The parcel drawn at a point (world metres): the largest quadratic B-spline weight over
/// the 3x3 cells round it. Same rule and order as cdlod_light.wgsl `parcel_at_m`.
pub fn smooth_parcel(world: &World, cell_m: f32, x_m: f32, z_m: f32) -> Option<ParcelId> {
    let t = &world.terrain;
    if t.width == 0 || t.height == 0 {
        return None;
    }
    let (cx, cz) = (x_m / cell_m - 0.5, z_m / cell_m - 0.5);
    let (ix, iz) = (cx.round(), cz.round());
    let (tx, tz) = (cx - ix, cz - iz);
    let wts = |t: f32| {
        [
            0.5 * (0.5 - t) * (0.5 - t),
            0.75 - t * t,
            0.5 * (0.5 + t) * (0.5 + t),
        ]
    };
    let (wx, wz) = (wts(tx), wts(tz));
    let mut ids = [0u32; 9];
    let mut ws = [0f32; 9];
    for k in 0..9 {
        let qx = (ix as i64 + (k % 3) as i64 - 1).clamp(0, t.width as i64 - 1) as usize;
        let qz = (iz as i64 + (k / 3) as i64 - 1).clamp(0, t.height as i64 - 1) as usize;
        ids[k] = t.parcel_id[qz * t.width + qx];
        ws[k] = wx[k % 3] * wz[k / 3];
    }
    let (mut best, mut best_w) = (ids[4], -1.0f32);
    for a in 0..9 {
        let s: f32 = (0..9).filter(|&b| ids[b] == ids[a]).map(|b| ws[b]).sum();
        if s > best_w + 1e-6 {
            best_w = s;
            best = ids[a];
        }
    }
    Some(ParcelId(best))
}
