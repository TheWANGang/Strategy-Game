//! The atlas that what stands on the ground (trees, houses, props...) is traced into, once per
//! dab, and the draw that puts it into the G-buffer (things.wgsl). It is kept from frame to
//! frame, so whatever moves by itself is drawn straight into the G-buffer instead
//! (forest.rs `draw_movers`).
//!
//! A pan moves the picture by whole pixels, so it keeps the atlas too: its tiles are rings
//! (atlas.wgsl) in which a dab stays put, and only a strip is traced where new ground comes into
//! view. A strip is drawn on a sheet of its own and copied in, since a pass over the whole atlas
//! would have a tile GPU load and store all of it.

use super::gpu::*;

/// Dabs wider than this many pixels are traced pixel by pixel: a pixel looks through the square
/// of it many tiles. Play never gets so close on screens up to 5K (view.rs `MIN_HALF_W_M`).
const MOST_DAB_PX: u32 = 4;

/// Dabs along a side of a block (things.wgsl `BLOCK`).
const BLOCK: u32 = 5;

/// Most sheets drawn in a frame. A pan too fast for as many strips is traced whole.
pub(super) const MOST_SHEETS: usize = 3;

/// How far a pan may shift depths before the atlas is traced anew: kept much larger than they
/// are, they would round more coarsely than the ground's.
const MOST_LIFT: f64 = 0.25;

/// What the kept depths are cleared to (atlas.wgsl `NO_THING`).
const NOTHING: f64 = 4.0;

/// The depth of each dab, as a colour: `Tiles::lift` over the true one.
const KEPT_DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

pub(super) fn kept_depth_target() -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState { format: KEPT_DEPTH, blend: None, write_mask: wgpu::ColorWrites::ALL })
}

/// The dabs along a tile that hold one for every pixel of the picture, wherever its grid lies.
fn tile_sides(out: [u32; 2], dab_px: u32) -> [u32; 2] {
    out.map(|n| n.div_ceil(dab_px) + 1)
}

/// Dabs in a strip. As many can lie beyond the picture's edge once it is drawn, and trees are made
/// no further than 15% round the view (forest.rs `cull_vp`), of which the steps that window moves in
/// take up to 3.5% of the half width across, and half as much again up and down.
fn strip_dabs([w, h]: [u32; 2], dab_px: u32) -> u32 {
    let spare = (0.075 * h as f32 - 0.021 * w as f32).min(0.05 * w as f32);
    ((spare / dab_px as f32) as i32 - 2).clamp(1, 32) as u32
}

/// How far beyond the picture's edge things may be drawn (px).
pub(super) fn beyond_px(out: [u32; 2], dab_px: u32) -> u32 {
    if dab_px > MOST_DAB_PX { 0 } else { (strip_dabs(out, dab_px) + 1) * dab_px }
}

/// The sides of a tile's ring: room for a strip beyond the picture, in whole blocks.
fn ring_sides(out: [u32; 2], dab_px: u32) -> [u32; 2] {
    let strip = strip_dabs(out, dab_px);
    tile_sides(out, dab_px).map(|n| (n + 1 + strip).next_multiple_of(BLOCK))
}

/// Where the picture lies in the plane it is a window on: its first pixel, and the depth there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub px: [i64; 2],
    pub depth: f64,
}

/// What has become of the things in view since the last frame.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Since {
    Same,
    /// They are the same, but the view was panned.
    Panned,
    Changed,
}

/// The dabs a tile holds, per axis: from which, and up to which.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held([[i64; 2]; 2]);

impl Held {
    /// What a picture needs that starts at pixel `px`.
    fn view(px: [i64; 2], out: [u32; 2], dab_px: u32) -> Self {
        let n = i64::from(dab_px);
        Self([0, 1].map(|a| [px[a].div_euclid(n), (px[a] + i64::from(out[a]) - 1).div_euclid(n) + 2]))
    }

    /// Adds strips until all of `view` is held: the axis of each, and the dabs in it. None if it
    /// takes too many.
    fn follow(&mut self, view: Self, ring: [u32; 2], strip: u32) -> Option<Vec<(usize, Self)>> {
        let (mut strips, strip) = (Vec::new(), i64::from(strip));
        for (a, side) in ring.map(i64::from).into_iter().enumerate() {
            while view.0[a][0] < self.0[a][0] || view.0[a][1] > self.0[a][1] {
                if strips.len() == MOST_SHEETS {
                    return None;
                }
                let onward = view.0[a][1] > self.0[a][1];
                let mut added = *self;
                let [from, to] = self.0[a];
                if onward {
                    added.0[a] = [to, to + strip];
                    self.0[a] = [from.max(to + strip - side), to + strip];
                } else {
                    added.0[a] = [from - strip, from];
                    self.0[a] = [from - strip, to.min(from - strip + side)];
                }
                strips.push((a, added));
            }
        }
        Some(strips)
    }
}

/// Something to trace things onto: the whole atlas, or a strip of it.
#[derive(Clone, Debug)]
pub(super) struct Sheet {
    /// A strip's axis; none for the whole.
    axis: Option<usize>,
    /// The first dab of its tiles, and how many are drawn.
    first: [i64; 2],
    fill: [u32; 2],
    /// The sides of its tiles.
    tile: [u32; 2],
    /// Pixels from the screen's to the sheet's.
    shift: [i64; 2],
    lift: f32,
    /// The part of the picture it shows, and what lies next to it (clip space).
    seen: [f32; 4],
}

impl Sheet {
    /// `ForestUniform`'s `atlas`, `sheet` and `seen`.
    pub fn uniform(&self) -> [[f32; 4]; 3] {
        let kind = if self.axis.is_some() { 2.0 } else { 1.0 };
        [
            [self.tile[0] as f32, self.tile[1] as f32, kind, self.lift],
            [self.shift[0] as f32, self.shift[1] as f32, self.fill[0] as f32, self.fill[1] as f32],
            self.seen,
        ]
    }
}

/// The textures that things are traced into: albedo, normal and dab, as in the G-buffer
/// (`gbuf_targets`), and the depths to keep.
struct Traced {
    colour: [wgpu::Texture; 4],
    views: [wgpu::TextureView; 4],
    /// For the trace alone.
    depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
}

impl Traced {
    fn new(device: &wgpu::Device, [width, height]: [u32; 2], more: wgpu::TextureUsages) -> Self {
        let texture = |label, format, more| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | more,
                view_formats: &[],
            })
        };
        let colour = [
            texture("cdlod things albedo", wgpu::TextureFormat::Rgba8Unorm, more),
            texture("cdlod things normal", wgpu::TextureFormat::Rgba8Unorm, more),
            texture("cdlod things dab", wgpu::TextureFormat::Rgba16Float, more),
            texture("cdlod things kept depth", KEPT_DEPTH, more),
        ];
        let views = colour.each_ref().map(|t| t.create_view(&Default::default()));
        let depth = texture("cdlod things depth", wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::empty());
        let depth_view = depth.create_view(&Default::default());
        Self { colour, views, depth, depth_view }
    }

    fn destroy(&self) {
        self.colour.iter().chain([&self.depth]).for_each(wgpu::Texture::destroy);
    }
}

struct Atlas {
    /// The dabs' colours once lit (`Things::light`).
    lit: wgpu::Texture,
    lit_view: wgpu::TextureView,
    lit_bg: wgpu::BindGroup,
    key: ([u32; 2], u32),
    /// The sides of a tile.
    ring: [u32; 2],
    traced: Traced,
    /// What strips across and down are drawn on.
    strips: [Traced; 2],
    /// The place at which all of it was last traced, and what it holds, counted from there.
    base: Option<Place>,
    held: Held,
    bg: wgpu::BindGroup,
    /// Which tiles have something in each block (things.wgsl `fs_blocks`).
    blocks: wgpu::Texture,
    blocks_view: wgpu::TextureView,
    blocks_bg: wgpu::BindGroup,
    draw_bg: wgpu::BindGroup,
}

impl Atlas {
    fn strip_tile(&self, axis: usize) -> [u32; 2] {
        let mut tile = self.ring;
        tile[axis] = strip_dabs(self.key.0, self.key.1);
        tile
    }

    /// What must be traced for the picture at `at`.
    fn follow(&mut self, at: Place, since: Since) -> Vec<Sheet> {
        let (out, dab_px) = self.key;
        if let Some(base) = self.base.filter(|_| since != Since::Changed) {
            if since == Since::Same {
                return Vec::new();
            }
            let px = [at.px[0] - base.px[0], at.px[1] - base.px[1]];
            let strip = strip_dabs(out, dab_px);
            let mut held = self.held;
            let near = (at.depth - base.depth).abs() < MOST_LIFT;
            let strips = near.then(|| held.follow(Held::view(px, out, dab_px), self.ring, strip)).flatten();
            if let Some(strips) = strips {
                self.held = held;
                let lift = (at.depth - base.depth) as f32;
                return strips.into_iter().map(|(axis, dabs)| self.sheet(Some(axis), dabs, px, lift)).collect();
            }
        }
        self.base = Some(at);
        self.held = Held::view([0; 2], out, dab_px);
        vec![self.sheet(None, self.held, [0; 2], 0.0)]
    }

    /// The sheet for `dabs`, with the picture's first pixel at `px`.
    fn sheet(&self, axis: Option<usize>, Held(dabs): Held, px: [i64; 2], lift: f32) -> Sheet {
        let (out, dab_px) = self.key;
        let n = i64::from(dab_px);
        let first = dabs.map(|[from, _]| from);
        let fill = dabs.map(|[from, to]| (to - from) as u32);
        let shift = [0, 1].map(|a| px[a] - n * first[a]);
        // Clip space from the screen's pixels.
        let clip = |a: usize, at: i64| at as f32 / out[a] as f32 * 2.0 - 1.0;
        let [[x0, x1], [y0, y1]] = [0, 1].map(|a| [clip(a, -shift[a] - n), clip(a, i64::from(fill[a]) * n - shift[a])]);
        let seen = if axis.is_some() { [x0, -y1, x1, -y0] } else { [-1.0, -1.0, 1.0, 1.0] };
        let tile = axis.map_or(self.ring, |a| self.strip_tile(a));
        Sheet { axis, first, fill, tile, shift, lift, seen }
    }
}

/// Where dabs `from` and the `count` after it lie in a ring of `side`: the first texel of each run,
/// the first dab in it (counted from `from`), and how many.
fn runs(from: i64, count: u32, side: u32) -> impl Iterator<Item = [u32; 3]> {
    let at = from.rem_euclid(i64::from(side)) as u32;
    let head = count.min(side - at);
    [[at, 0, head], [0, head, count - head]].into_iter().filter(|r| r[2] > 0)
}
pub(super) struct Things {
    pipeline: wgpu::RenderPipeline,
    draw_bgl: wgpu::BindGroupLayout,
    blocks_pipeline: wgpu::RenderPipeline,
    blocks_bgl: wgpu::BindGroupLayout,
    nearest: wgpu::Sampler,
    bgl: wgpu::BindGroupLayout,
    /// What the compose pass reads: the lit atlas, or `unlit` where there is none.
    lit_bgl: wgpu::BindGroupLayout,
    unlit: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    atlas: Option<Atlas>,
}

impl Things {
    pub fn new(device: &wgpu::Device) -> Self {
        let nf = wgpu::TextureSampleType::Float { filterable: false };
        let fs = wgpu::ShaderStages::FRAGMENT;
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod things bgl"),
            entries: &[
                uniform_entry(0, fs),
                texture_entry(1, fs, nf),
                texture_entry(2, fs, nf),
                texture_entry(3, fs, nf),
                texture_entry(4, fs, nf),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod things"),
            source: wgpu::ShaderSource::Wgsl(super::shaders::source(4)),
        });
        let draw_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod things draw bgl"),
            entries: &[
                uniform_entry(0, fs),
                texture_entry(1, fs, nf),
                texture_entry(2, fs, nf),
                texture_entry(3, fs, nf),
                texture_entry(4, fs, nf),
                texture_entry(5, fs, wgpu::TextureSampleType::Uint),
            ],
        });
        let blocks_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod things blocks bgl"),
            entries: &[
                uniform_entry(0, fs),
                texture_entry(4, fs, nf),
                sampler_entry(6, fs, wgpu::SamplerBindingType::NonFiltering),
            ],
        });
        let nearest = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("cdlod things nearest"), ..Default::default() });
        let pipeline = |label, bgl: &wgpu::BindGroupLayout, entry, targets: &[Option<wgpu::ColorTargetState>], depth_stencil| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(bgl)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_things"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets,
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let blocks_target = Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::R16Uint,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        });
        let blocks_pipeline = pipeline("cdlod things blocks pipeline", &blocks_bgl, "fs_blocks", &[blocks_target], None);
        let pipeline = pipeline("cdlod things pipeline", &draw_bgl, "fs_things", &gbuf_targets(), Some(depth_state()));
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod things uniform"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod things lit bgl"),
            entries: &[uniform_entry(0, fs), texture_entry(5, fs, nf)],
        });
        let (_, _, unlit) = lit_texture(device, &lit_bgl, &uniform, [1, 1]);
        Self { pipeline, draw_bgl, blocks_pipeline, blocks_bgl, nearest, bgl, lit_bgl, unlit, uniform, atlas: None }
    }

    /// The atlas's textures, as the pass that lights them binds them.
    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.bgl
    }

    pub fn lit_layout(&self) -> &wgpu::BindGroupLayout {
        &self.lit_bgl
    }

    pub fn lit(&self) -> &wgpu::BindGroup {
        self.atlas.as_ref().map_or(&self.unlit, |a| &a.lit_bg)
    }

    /// Whether things are in the atlas, for `light` to light.
    pub fn lights(&self) -> bool {
        self.atlas.as_ref().is_some_and(|a| a.key.1 > 1)
    }

    /// Lights the atlas's dabs against the finished G-buffer (cdlod_light.wgsl
    /// `fs_things_light`), so that the compose pass need not do it for each of their pixels.
    pub fn light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        light_bg: &wgpu::BindGroup,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let Some(atlas) = self.atlas.as_ref().filter(|_| self.lights()) else { return };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cdlod things light pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &atlas.lit_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, light_bg, &[]);
        pass.set_bind_group(1, &atlas.bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Gets ready for a picture at `at`: what must be traced for it (nothing, the whole, or the
    /// strips that came into view), or none where things go straight into the G-buffer.
    pub fn follow(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        out: [u32; 2],
        dab_px: u32,
        at: Place,
        since: Since,
    ) -> Option<Vec<Sheet>> {
        if dab_px > MOST_DAB_PX {
            self.drop_atlas();
            return None;
        }
        if self.atlas.as_ref().is_none_or(|a| a.key != (out, dab_px)) {
            self.drop_atlas();
            self.atlas = Some(self.make_atlas(device, (out, dab_px)));
        }
        let atlas = self.atlas.as_mut()?;
        let sheets = atlas.follow(at, since);
        if since != Since::Same || !sheets.is_empty() {
            let base = atlas.base.unwrap_or(at);
            let ring = atlas.ring;
            let scroll = [0, 1].map(|a| (at.px[a] - base.px[a]).rem_euclid(i64::from(ring[a] * dab_px)) as u32);
            let lift = ((at.depth - base.depth) as f32).to_bits();
            queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&[ring[0], ring[1], dab_px, 0, scroll[0], scroll[1], lift, 0]));
        }
        Some(sheets)
    }

    /// The pass that `sheet` is drawn in.
    pub fn begin<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        sheet: &Sheet,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> Option<wgpu::RenderPass<'e>> {
        let atlas = self.atlas.as_ref()?;
        let onto = sheet.axis.map_or(&atlas.traced, |a| &atlas.strips[a]);
        let cleared = |view, to| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(to), store: wgpu::StoreOp::Store },
            })
        };
        let [albedo, normal, dab, kept] = &onto.views;
        let blank = wgpu::Color::TRANSPARENT;
        Some(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cdlod things pass"),
            color_attachments: &[
                cleared(albedo, blank),
                cleared(normal, blank),
                cleared(dab, blank),
                cleared(kept, wgpu::Color { r: NOTHING, ..blank }),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &onto.depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        }))
    }

    /// Puts a strip, once drawn, into its place in the atlas.
    pub fn paste(&self, encoder: &mut wgpu::CommandEncoder, sheet: &Sheet) {
        let Some((atlas, axis)) = self.atlas.as_ref().zip(sheet.axis) else { return };
        let (ring, n) = (atlas.ring, atlas.key.1);
        for (from, to) in atlas.strips[axis].colour.iter().zip(&atlas.traced.colour) {
            for grid in (0..n * n).map(|k| [k % n, k / n]) {
                for [y, dy, height] in runs(sheet.first[1], sheet.fill[1], ring[1]) {
                    for [x, dx, width] in runs(sheet.first[0], sheet.fill[0], ring[0]) {
                        let part = |texture, tile: [u32; 2], x, y| wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d { x: grid[0] * tile[0] + x, y: grid[1] * tile[1] + y, z: 0 },
                            aspect: wgpu::TextureAspect::All,
                        };
                        encoder.copy_texture_to_texture(
                            part(from, sheet.tile, dx, dy),
                            part(to, ring, x, y),
                            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                        );
                    }
                }
            }
        }
    }

    /// Marks where the things on `sheets` are, for `draw`.
    pub fn mark(&self, encoder: &mut wgpu::CommandEncoder, sheets: &[Sheet], timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>) {
        let Some(atlas) = self.atlas.as_ref().filter(|_| !sheets.is_empty()) else { return };
        let whole = sheets.iter().any(|s| s.axis.is_none());
        let load = if whole { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cdlod things blocks pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &atlas.blocks_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.blocks_pipeline);
        pass.set_bind_group(0, &atlas.blocks_bg, &[]);
        for sheet in sheets {
            let Some(a) = sheet.axis else {
                pass.draw(0..3, 0..1);
                continue;
            };
            for [at, _, count] in runs(sheet.first[a], sheet.fill[a], atlas.ring[a]) {
                let (mut from, mut size) = ([0; 2], atlas.ring.map(|n| n / BLOCK));
                // A block also looks at the first dabs of the next.
                from[a] = at.saturating_sub(1) / BLOCK;
                size[a] = (at + count - 1) / BLOCK + 1 - from[a];
                pass.set_scissor_rect(from[0], from[1], size[0], size[1]);
                pass.draw(0..3, 0..1);
            }
        }
    }

    /// Puts the things in view into the G-buffer.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(atlas) = &self.atlas {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &atlas.draw_bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Freed at once, not when the browser's garbage collector runs (ground.rs `drop_store`).
    fn drop_atlas(&mut self) {
        if let Some(a) = self.atlas.take() {
            a.traced.destroy();
            a.strips.iter().for_each(Traced::destroy);
            [&a.lit, &a.blocks].into_iter().for_each(wgpu::Texture::destroy);
        }
    }

    fn make_atlas(&self, device: &wgpu::Device, key: ([u32; 2], u32)) -> Atlas {
        let (out, dab_px) = key;
        let ring = ring_sides(out, dab_px);
        let strip = strip_dabs(out, dab_px);
        let size = |tile: [u32; 2]| tile.map(|n| n * dab_px);
        let traced = Traced::new(device, size(ring), wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let strips = [[strip, ring[1]], [ring[0], strip]].map(|tile| Traced::new(device, size(tile), wgpu::TextureUsages::COPY_SRC));
        let views = &traced.views;
        let bound = |k: u32| wgpu::BindGroupEntry {
            binding: k + 1,
            resource: wgpu::BindingResource::TextureView(&views[k as usize]),
        };
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod things bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                bound(0),
                bound(1),
                bound(2),
                bound(3),
            ],
        });
        let [across, down] = ring.map(|n| n / BLOCK);
        let blocks = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cdlod things blocks"),
            size: wgpu::Extent3d { width: across, height: down, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R16Uint,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let blocks_view = blocks.create_view(&Default::default());
        let uniform = || wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() };
        let blocks_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod things blocks bg"),
            layout: &self.blocks_bgl,
            entries: &[uniform(), bound(3), wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&self.nearest) }],
        });
        let marked = wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&blocks_view) };
        let draw_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod things draw bg"),
            layout: &self.draw_bgl,
            entries: &[uniform(), bound(0), bound(1), bound(2), bound(3), marked],
        });
        let (lit, lit_view, lit_bg) = lit_texture(device, &self.lit_bgl, &self.uniform, size(ring));
        let held = Held::view([0; 2], out, dab_px);
        Atlas { lit, lit_view, lit_bg, key, ring, traced, strips, base: None, held, bg, blocks, blocks_view, blocks_bg, draw_bg }
    }
}

fn lit_texture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    [width, height]: [u32; 2],
) -> (wgpu::Texture, wgpu::TextureView, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cdlod things lit"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cdlod things lit bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&view) },
        ],
    });
    (texture, view, bg)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The closest zoom still traces once per dab, of a size the ground's lattice has at 1/16 m.
    #[test]
    fn the_closest_zoom_keeps_to_whole_dabs() {
        for w in 320..=5120u32 {
            for k in 0..200 {
                let half = crate::view::MIN_HALF_W_M * (k as f32 / 40.0).exp2();
                let n = super::super::dab_px(half, w);
                assert!(n <= MOST_DAB_PX, "{w} px, {half} m: dabs of {n}");
                assert!(n as f32 * 2.0 * half / w as f32 > 1.0 / 32.0, "{w} px, {half} m");
            }
        }
    }

    /// Every pixel finds the dab over it inside its tile, however the grid lies.
    #[test]
    fn a_tile_holds_every_dab_on_screen() {
        for n in 1..=MOST_DAB_PX {
            for side in [64, 65, 66, 67, 1080, 1919] {
                let [tile, _] = tile_sides([side; 2], n);
                assert_eq!(Held::view([0; 2], [side; 2], n).0[0], [0, i64::from(tile)]);
                for grid in 0..n {
                    let texel = |px: u32| (px + n - grid) / n;
                    assert!(texel(side - 1) < tile, "{side} px, dabs of {n}, grid {grid}");
                }
            }
        }
    }

    /// Follows a wandering view, keeping in each texel of a ring which dab was last drawn there:
    /// every dab in view must be found, and nothing more than strips drawn for a slow pan.
    #[test]
    fn a_panned_view_finds_every_dab() {
        for (out, n) in [([2816, 1762], 3), ([640, 360], 3), ([500, 900], 4), ([64, 64], 2)] {
            let (ring, strip) = (ring_sides(out, n), strip_dabs(out, n));
            let mut held = Held::view([0; 2], out, n);
            let mut texels = [0, 1].map(|a| vec![i64::MIN; ring[a] as usize]);
            let put = |texels: &mut [Vec<i64>; 2], a: usize, [from, to]: [i64; 2]| {
                for [at, skip, count] in runs(from, (to - from) as u32, ring[a]) {
                    (0..count).for_each(|k| texels[a][(at + k) as usize] = from + i64::from(skip + k));
                }
            };
            (0..2).for_each(|a| put(&mut texels, a, held.0[a]));
            let mut px = [0i64; 2];
            for k in 0..4000i64 {
                let pace = i64::from(strip * n);
                px[0] += (k * 7919) % pace - if k % 900 < 450 { pace / 4 } else { 3 * pace / 4 };
                px[1] += (k * 104_729) % pace - if k % 700 < 350 { 3 * pace / 4 } else { pace / 4 };
                let view = Held::view(px, out, n);
                let strips = held.follow(view, ring, strip).expect("a slow pan needs few strips");
                for (a, added) in strips {
                    assert_eq!(added.0[a][1] - added.0[a][0], i64::from(strip));
                    put(&mut texels, a, added.0[a]);
                }
                for a in 0..2 {
                    for dab in view.0[a][0]..view.0[a][1] {
                        assert_eq!(texels[a][dab.rem_euclid(i64::from(ring[a])) as usize], dab, "{out:?} at {px:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_leap_is_traced_whole() {
        let (out, n) = ([1920, 1080], 3);
        let mut held = Held::view([0; 2], out, n);
        assert!(held.follow(Held::view([900, 0], out, n), ring_sides(out, n), strip_dabs(out, n)).is_none());
    }

    /// Strips reach no further beyond the picture than trees are made (forest.rs `cull_vp`).
    #[test]
    fn strips_stay_where_trees_are_made() {
        for out in [[2816u32, 1762], [1920, 1080], [3840, 2160], [2560, 1080], [1280, 720], [900, 1600]] {
            for n in 3..=MOST_DAB_PX {
                let [w, h] = out.map(|n| n as f32);
                let beyond = beyond_px(out, n) as f32;
                let step = 0.025 * 0.5 * w; // half a step of the window, along each axis (px)
                let sin = 36f32.to_radians().sin();
                assert!(beyond <= 0.075 * w - step * 2f32.sqrt(), "{out:?}");
                assert!(beyond <= 0.075 * h - step * (2f32.sqrt() * sin + (1.0 - sin * sin).sqrt()), "{out:?}");
            }
        }
    }
}
