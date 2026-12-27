//! The world renderer: an orthographic, fixed-pitch view drawn as dabs (art pixels fixed to
//! world spots). Each frame:
//!   1. ground (ground.rs): expand new lattice points with `synth_at`, decide their look;
//!   2. forest (forest.rs): forest map, tree parts, prop sites;
//!   3. shadow map: ground mesh, trees, houses, props seen from the sun;
//!   4. ground light: every dab lit once against the stored world and the shadow map;
//!   5. G-buffer: trees, houses, props are traced once per dab into an atlas (things.rs), kept
//!      while the view holds still or pans, and laid down first; the ground mesh round them reads its lit
//!      dabs, and people, smoke and all else that moves is drawn over both;
//!   6. compose (cdlod_light.wgsl): borders, weather, sky, and the light on what moves.
//! Headless tools (snapshots, sweeps, coast evaluation) are in tools.rs.

pub mod borders;
pub mod config;
pub mod palette;
pub mod railway;
mod birds;
mod citizens;
mod citizens_flock;
mod citizens_railway;
mod citizens_roads;
mod citizens_carts;
mod citizens_traders;
mod citizens_village;
#[cfg_attr(not(feature = "ui"), allow(unused_imports))]
pub use citizens_village::{Folk, Trade};
mod citizens_wolves;
pub mod river_sdf;
pub mod grounds;
mod neighbour;
mod lie;
#[cfg_attr(not(feature = "ui"), allow(unused_imports))]
pub use neighbour::{LEAST_FIELDS, LEAST_PLOTS, Lies, NoRoom};
mod roads;
pub use roads::RoadPlan;
pub mod settlement;
pub mod shaders;
mod boats;
mod overseas;
pub mod cargo_boats;
mod ships;
mod things;
mod unknown;
pub mod season;
pub mod weather;
mod gpu;
mod forest;
mod ground;
mod tools;
pub mod view_dump;
#[cfg(not(target_arch = "wasm32"))]
mod anim_ab;
mod river_level;
#[cfg(not(target_arch = "wasm32"))]
mod perf;
#[cfg(not(target_arch = "wasm32"))]
mod visual_eval;
#[cfg(not(target_arch = "wasm32"))]
mod world_eval;

#[cfg_attr(not(feature = "ui"), allow(unused_imports))]
pub use citizens_traders::{Caravan, Consignment, Freight};
#[cfg_attr(not(feature = "ui"), allow(unused_imports))]
pub use citizens::{Act, Citizen, Dress, Footing, Load};
use forest::{Movers, Onto, Stage};
use gpu::*;
#[allow(unused_imports)]
pub use tools::pick_focus_site;
#[cfg(not(target_arch = "wasm32"))]
#[allow(unused_imports)]
pub use ground::LatPointCpu;
#[cfg(not(target_arch = "wasm32"))]
pub use anim_ab::run_anim_ab;
#[cfg(not(target_arch = "wasm32"))]
pub use tools::{run_anim, run_coast_eval, run_snapshot, run_sweep};
#[cfg(not(target_arch = "wasm32"))]
pub use perf::run_perf;
#[cfg(not(target_arch = "wasm32"))]
pub use visual_eval::run_visual_eval;
#[cfg(not(target_arch = "wasm32"))]
pub use world_eval::run_world_eval;

use bytemuck::{Pod, Zeroable};
use wgpu::{self, util::DeviceExt};
use glam::{DVec3, Mat4, Vec2, Vec3, Vec3Swizzles, Vec4};

use crate::waterways::{self, Waterways};
use crate::world::{World, flags};

use config::{FloatingOrigin, ScaleConfig};
use river_sdf::{RiverMouthKind, RiverSegment, extract_river_network};

const NO_WATER: f32 = -1.0e5;
/// Where the sun stands: compass bearing (degrees clockwise from north) and height above the
/// horizon.
const SUN_BEARING_DEG: f32 = 215.0;
const SUN_HEIGHT_DEG: f32 = 30.0;

/// The sun's bearing and height for this frame (degrees). `CDLOD_SUN="bearing,height"`
/// overrides the fixed sun, to judge a view at other times of day.
fn sun_angles_deg() -> (f32, f32) {
    let asked = std::env::var("CDLOD_SUN").ok().and_then(|v| {
        let (b, h) = v.split_once(',')?;
        Some((b.trim().parse().ok()?, h.trim().parse().ok()?))
    });
    asked.unwrap_or((SUN_BEARING_DEG, SUN_HEIGHT_DEG))
}
const TILE_RES: u32 = 1024;
/// Shadow map texels across the view's shadow window: about 0.85 m at 300 m half-width,
/// finer than an art pixel.
const SHADOW_CORE_RES: u32 = 1024;
/// The window moves in steps of this many texels, so a pan redraws the shadow map only every
/// step; the map holds half a step of margin on each side to keep the view covered.
const SHADOW_STEP: u32 = 64;
const SHADOW_RES: u32 = SHADOW_CORE_RES + SHADOW_STEP;
const MAX_RIVER_SEGMENTS: usize = 65_536;
/// Tree lattice spacing (m); keep in step with cover.wgsl.
const FOREST_SPACING_M: f64 = 24.0;
/// Most tree sites considered per side (tree_window): 512 x 24 m, about 12 km.
const TREE_WINDOW_MAX: u32 = 512;
/// Most tree parts drawn at once (tree_parts.wgsl `MAX_PARTS`): 64 bytes each.
const MAX_TREE_PARTS: u32 = 524_288;
/// The tree window moves in steps of this many cells, so a pan keeps the same sites (and the
/// shadow map its trees) between steps.
const TREE_WINDOW_STEP: i64 = 8;
/// Top of the forest layer above the ground (forest_common.wgsl FOREST_TOP_M).
const FOREST_TOP_M: f32 = 60.0;
/// Prop lattice sites per side (prop_fields.wgsl PROP_SIDE).
const PROP_SIDE: u32 = 288;
/// Screen pixels per art pixel: the side of a dab, until that is under `DAB_MIN_M` (`dab_px`). Everything is
/// rendered at screen pixels; a dab is a crisp art-pixel square that belongs to the world
/// (a ground lattice point or an object) and is placed at screen-pixel precision. Keep in
/// step with `dab_px` in frame.wgsl.
pub const ART_SCALE: u32 = 3;
/// The smallest dab (m). Closer in, dabs grow on screen instead of showing finer detail, so the
/// ground, walls, people and fire all flatten out at one resolution. A person is 3.5 m tall.
/// Keep in step with GROUND_PX_MIN_M in frame.wgsl. Whole pixels never make a dab of 1/32 m or less
/// of it, where the ground's lattice takes four times as many points.
const DAB_MIN_M: f32 = 0.0365;

/// Screen pixels per art pixel in this view: whole pixels, so every dab is the same square.
fn dab_px(half_width_m: f32, out_w: u32) -> u32 {
    let px_m = half_width_m * 2.0 / out_w.max(1) as f32;
    ((DAB_MIN_M / px_m.max(1e-6)).round() as u32).clamp(ART_SCALE, 64)
}
/// True height of a mid-sized tree, before `SIZE_EXAGGERATION`.
const TREE_TRUE_SIZE_M: f32 = 18.0;

/// How often, at most, people learn their ways anew while a settlement is worked on (s).
const NEW_WAYS_S: f32 = 2.0;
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
    weather: [[f32; 4]; 2],
    screen: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct HouseInst {
    pos_yaw: [f32; 4],
    dims: [f32; 4],
    seed: [u32; 4],
}

/// What things standing on the ground are drawn from, besides the place looked at: while it stays the
/// same, a pan only moves them.
#[derive(Clone, Copy, PartialEq)]
struct ThingsKey {
    view: [f32; 4],
    drawn_rev: u32,
    places_rev: i32,
    roads: (bool, usize),
}

/// Settlement ground marks for the terrain and tree shaders, in floating-origin local metres:
/// path segments and plots (yards, gardens, greens). There is room for however many are in
/// view: the buffer grows (deco.wgsl reads it).
#[derive(Debug, Clone, PartialEq, Default)]
struct Deco {
    segs: Vec<[f32; 4]>,       // p0.xz, p1.xz
    plots: Vec<[[f32; 4]; 2]>, // [cx, cz, yaw, kind], [half x, half z, amount, 0]
    // One group per street, row of plots or field, and one town per settlement, so a pixel only
    // tests what it may lie in: [min x, min z, max x, max z] (with margin), then the group's
    // [seg0, seg1, plot0, plot1] or the town's [group0, group1, group2]: marks up to group1,
    // then roofs, whose groups hold [roof0, roof1, 0, 0].
    groups: Vec<[[f32; 4]; 2]>,
    towns: Vec<[[f32; 4]; 2]>,
    // Buildings too far off to trace: [cx, cz, yaw, half length], [half width, wall, roof, look].
    roofs: Vec<[[f32; 4]; 2]>,
}

impl Deco {
    /// As the shader reads it: the counts, then the segments, plots, groups, towns and roofs.
    fn rows(&self) -> Vec<[u32; 4]> {
        let mut out = vec![self.counts()];
        let pairs = self.plots.iter().chain(&self.groups).chain(&self.towns).chain(&self.roofs).flatten();
        out.extend(self.segs.iter().chain(pairs).map(|r| r.map(f32::to_bits)));
        out
    }

    fn counts(&self) -> [u32; 4] {
        [self.segs.len(), self.plots.len(), self.groups.len(), self.towns.len()].map(|n| n as u32)
    }

    /// Files roofs, a few neighbours to a group. `lean`: how far a pixel may lie from what
    /// it shows, per metre of height; `grown`: the least half size a roof is drawn at.
    fn add_roofs(&mut self, roofs: &[[[f32; 4]; 2]], lean: f32, grown: f32) {
        for near in roofs.chunks(6) {
            let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for [p, d] in near {
                let r = p[3].max(grown).hypot(d[0].max(grown)) + (d[1] + d[2]) * lean;
                b = [b[0].min(p[0] - r), b[1].min(p[1] - r), b[2].max(p[0] + r), b[3].max(p[1] + r)];
            }
            let first = self.roofs.len();
            self.roofs.extend(near);
            self.groups.push([b, [first as f32, self.roofs.len() as f32, 0.0, 0.0]]);
        }
    }

    /// Says what the paths of the town filed last are made of.
    fn made(&mut self, of: roads::Made) {
        if let Some([_, row]) = self.towns.last_mut() {
            row[3] = of as u32 as f32;
        }
    }

    /// Puts the groups from `group0` on under one box; roofs start at `group1`.
    fn close_town(&mut self, group0: usize, group1: usize) {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for [g, _] in &self.groups[group0..] {
            b = [b[0].min(g[0]), b[1].min(g[1]), b[2].max(g[2]), b[3].max(g[3])];
        }
        if group0 < self.groups.len() {
            self.towns.push([b, [group0 as f32, group1 as f32, self.groups.len() as f32, 0.0]]);
        }
    }
}

/// Ground marks being added to a `Deco` under one box.
struct DecoGroup {
    seg0: usize,
    plot0: usize,
    lo: [f32; 2],
    hi: [f32; 2],
}

impl DecoGroup {
    fn new(deco: &Deco) -> Self {
        Self { seg0: deco.segs.len(), plot0: deco.plots.len(), lo: [f32::MAX; 2], hi: [f32::MIN; 2] }
    }

    fn grow(&mut self, c: [f32; 2], r: f32) {
        for a in 0..2 {
            self.lo[a] = self.lo[a].min(c[a] - r);
            self.hi[a] = self.hi[a].max(c[a] + r);
        }
    }

    fn seg(&mut self, deco: &mut Deco, a: [f32; 2], b: [f32; 2]) {
        deco.segs.push([a[0], a[1], b[0], b[1]]);
        self.grow(a, 0.0);
        self.grow(b, 0.0);
    }

    fn plot(&mut self, deco: &mut Deco, c: [f32; 2], half: [f32; 2], p: &settlement::Plot) {
        deco.plots.push([[c[0], c[1], p.yaw, p.kind as u32 as f32], [half[0], half[1], p.amount, p.look as f32]]);
        // A farm's outline (`farm_inside` in deco.wgsl).
        for s in p.sides.chunks(3) {
            let side = |j: usize| s.get(j).copied().unwrap_or([0.0, 1e4]);
            let ([a0, d0], [a1, d1], [a2, d2]) = (side(0), side(1), side(2));
            deco.plots.push([[a0, d0, a1, 9.0], [d1, a2, d2, 0.0]]);
        }
        self.grow(c, half[0].hypot(half[1]));
    }

    /// Files the group.
    fn close(self, deco: &mut Deco, margin: f32) {
        let (segs, plots) = (deco.segs.len(), deco.plots.len());
        if segs > self.seg0 || plots > self.plot0 {
            deco.groups.push([
                [self.lo[0] - margin, self.lo[1] - margin, self.hi[0] + margin, self.hi[1] + margin],
                [self.seg0 as f32, segs as f32, self.plot0 as f32, plots as f32],
            ]);
        }
    }
}

/// Keep in step with `Forest` in forest_common.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ForestUniform {
    inv_sun_vp: [[f32; 4]; 4],
    cull_vp: [[f32; 4]; 4],
    map: [f32; 4],   // xy: corner of texel (0, 0) (local m), z: spacing, w: side
    cell0: [i32; 4], // xy: global cell of texel (0, 0), z: landmark count, w: trees' places as of
    view: [f32; 4],  // x: forest layer top (m), y: art pixel (m), z: tree share, w: houses
    size: [f32; 4],  // xy: G-buffer size, zw: shadow map size
    landmarks: [[f32; 4]; 8],
    // things.rs `Sheet`:
    atlas: [f32; 4],
    sheet: [f32; 4],
    seen: [f32; 4],
}

/// How far the search for places in a parcel has come.
#[cfg_attr(not(feature = "ui"), allow(dead_code))]
pub enum Looked {
    More,
    /// A place; there may be more in the parcel.
    Found(VillagePlace),
    /// There is no other.
    Done,
}

/// A place where the player could found a village.
#[cfg_attr(not(feature = "ui"), allow(dead_code))]
pub struct VillagePlace {
    pub hearth: glam::DVec2,
    pub parcel: Option<u32>,
    pub plan: settlement::Plan,
    /// How long the road to it would be (m), once that is known.
    pub road_m: Option<f64>,
    /// Or how settlers would sail there.
    pub passage: Option<Passage>,
    /// It lies by a stream.
    pub by_stream: bool,
}

/// The way by sea from a dock to a shore where there could be a village.
#[cfg_attr(not(feature = "ui"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passage {
    pub metres: f64,
    /// Where they land: the first place there for a dock, and which way it goes from the shore.
    pub at: glam::DVec2,
    pub yaw: f64,
}

/// How people would get to a village.
#[cfg_attr(not(feature = "ui"), allow(dead_code))]
pub enum WayThere {
    /// By road, so long (m).
    Road(f64),
    Boat(Passage),
}

/// A village that the player is trying out.
#[cfg_attr(not(feature = "ui"), allow(dead_code))]
enum Trial {
    Laid(Box<settlement::Settlement>),
    Ready(Box<neighbour::Offer>),
}

/// How far from a landing stage the water is that boats go out by (m).
const DOCK_WATER_M: f64 = 200.0;
/// Cargo boats need so much water to either side (m), to turn off a dock. Smaller ones fish on less.
const TURNS_M: f32 = 20.0;

/// A village of the game, ready to be built up.
#[cfg_attr(not(feature = "ui"), allow(dead_code))]
pub struct PlayedVillage {
    /// Its number, for `set_parcel` and `set_folk`.
    pub settlement: usize,
    pub hearth: glam::DVec2,
    /// The map parcel it lies in.
    pub parcel: Option<u32>,
    /// What can be built on, the nearest first.
    pub sites: Vec<settlement::Site>,
    /// Where boats from its docks could fish, the nearest first.
    pub grounds: Vec<grounds::Fishing>,
    /// The ways by water from its nearest dock to those of the settlements there were before.
    pub lanes: Vec<(usize, Vec<glam::DVec2>)>,
}

pub struct CdlodRenderer {
    scale: ScaleConfig,
    scene_bgl: wgpu::BindGroupLayout,
    light_bgl: wgpu::BindGroupLayout,
    borders: borders::Borders,
    unknown: unknown::Unknown,
    /// The ground's stages (ground.rs).
    ground: ground::Ground,
    river_ground: river_level::RiverGround,
    /// The network's level graph and its ground read, until the read is back and applied.
    river_pending: Option<(river_sdf::RiverLevels, river_level::Pending)>,
    /// The finished ground's heights, for how far a view reaches (`ground_reach`), and their
    /// read until it is back.
    heights: river_level::GroundHeights,
    heights_pending: Option<river_level::Pending>,
    /// The river segments as uploaded (CPU copy, for the level pass).
    river_segs: Vec<RiverSegment>,
    /// Trees, houses, props and smoke (forest.rs).
    forest: forest::Forest,
    things: things::Things,
    things_light_pipeline: wgpu::RenderPipeline,
    /// GPU time per pass (CDLOD_GPU_TIMES, where the adapter has timestamps).
    prof: Option<GpuTimes>,
    /// Ground elevation per world cell (m, before relief scale), for the forest layer's top.
    elev_cells: Vec<f32>,
    deco_buf: wgpu::Buffer,
    settlements: Vec<settlement::Settlement>,
    /// How far settlements have grown by themselves, 0 to 1, until the game says otherwise.
    village_density: f32,
    /// Railways are shown: stands in for the game's industrial age (`set_railways`).
    railways_on: bool,
    /// The railway builder owns the lines: auto planning stays off.
    rail_built: bool,
    /// Stations and overrides waiting for the built lines to be levelled.
    rail_finish: Option<(Vec<Vec<railway::StationOnLine>>, Vec<Vec<railway::StretchOverride>>)>,
    /// People are shown, and the roads between the villages that they travel.
    pub citizens_on: bool,
    /// The clock people and beasts go by (s), where it is not the picture's: the game's stands
    /// still when it is paused.
    pub people_s: Option<f64>,
    /// Who lives in each settlement and where they go, and the `settlements_rev` it is for.
    life: Vec<citizens_village::Life>,
    life_rev: Option<u32>,
    /// The roads between the settlements, and who is on them.
    roads: Vec<roads::Road>,
    traffic: citizens_roads::Traffic,
    /// Goods on their way between the game's villages, for the people who carry them.
    pub goods: Vec<Consignment>,
    pub merchants: Vec<Caravan>,
    /// People who are not of any village: the band a game may start with (band.rs).
    pub walkers: Vec<Citizen>,
    traders: citizens_traders::Traders,
    /// The ways that `traders` knows.
    trade_ways: Vec<Vec<usize>>,
    /// How many of the roads are cart roads, as the traders know them.
    cart_roads: usize,
    /// Which of the roads join the villages of the game, while it is played.
    played_roads: Vec<usize>,
    /// The streets that each of those joins.
    played_streets: Vec<[usize; 2]>,
    /// Villages that could be founded now (`village_place`).
    offers: Vec<neighbour::Offer>,
    /// The one the player is trying out: laid out, and then with its road (`try_village`).
    trial: Option<Trial>,
    /// The parcels where a village can be tried: those next door that are free, then those on
    /// shores that boats get to (`shores_across`).
    free_parcels: Vec<u32>,
    /// How many of them are next door.
    next_door: usize,
    /// Where settlers are bound for by sea, so that nobody else goes there meanwhile (hearths, m).
    pub claims: Vec<glam::DVec2>,
    /// The search for one more, and the rivers round there.
    look: Option<neighbour::Look>,
    offer_rivers: Vec<RiverSegment>,
    railways: railway::Railways,
    /// Lines planned, waiting for the streams to settle, then for the ground along them.
    rail_survey: Option<railway::Survey>,
    /// Warships are shown: stands in for the game's modern age.
    pub warships_on: bool,
    /// Some fields are pasture with these on it, seen with People on. Not used in the app yet.
    stock: Vec<settlement::Stock>,
    /// Packs of wolves about the villages, with or without People. Not used in the app yet.
    wolves_on: bool,
    packs: Vec<citizens_wolves::Pack>,
    /// For the headless tools: all roads are cart roads, and carts with goods of every kind are on them.
    carts_on: bool,
    ships: ships::Ships,
    /// For the rivers there are now (`waters`).
    waters: std::cell::OnceCell<std::rc::Rc<Waterways>>,
    /// Fishing boats off the villages of the game (`set_boats`).
    boats: boats::Boats,
    /// And those that carry goods (`set_ferries`).
    ferries: cargo_boats::CargoBoats,
    /// Birds are shown, and what else is in the air (leaves, butterflies).
    pub birds_on: bool,
    birds: birds::Birds,
    rail_pending: Option<(railway::Survey, river_level::Pending)>,
    /// The lines' earthworks for `synth_at` (rail_ground.wgsl).
    rail_ground_buf: wgpu::Buffer,
    /// The stations' buildings, drawn with the houses.
    stations: Vec<settlement::House>,
    /// The shadow map holds trains, so it is made up again next frame.
    movers_shadowed: bool,
    /// Where the shadows of people and boats lay in the last frame, and whether anything bigger moved.
    small_shadows: Vec<[f32; 3]>,
    others_moved: bool,
    /// Trees have come into view since the shadow map was drawn.
    shadow_lacks_trees: bool,
    /// Goes up whenever a settlement changes, drawn or not.
    settlements_rev: u32,
    /// For what is kept from frame to frame: they go up when something in view changes, when marks on the
    /// ground (which trees make way for) are among it, and when all may have.
    drawn_rev: u32,
    cleared_rev: u32,
    anew_rev: u32,
    /// Where roads have changed since the last frame, and how many roads and settlements it had.
    road_changes: Vec<settlement::Change>,
    roads_shown: (bool, usize, usize),
    /// Which settlements are still being eased.
    at_work: Vec<bool>,
    /// The second up to which the settlements have been eased.
    eased_to_s: f32,
    clock: web_time::Instant,
    time_override_s: Option<f32>,
    pub weather: weather::Weather,
    /// The time of year: what the game's calendar says, or summer.
    pub season: season::Season,
    compose: Compose,
    shadow_tex: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    /// The shadow map without what moves by itself: it is kept while the view stands, and
    /// trains are drawn over a copy of it.
    still_shadow_tex: wgpu::Texture,
    still_shadow_view: wgpu::TextureView,
    shadow_samp: wgpu::Sampler,
    frame_buf: wgpu::Buffer,
    synth_buf: wgpu::Buffer,
    cached_tile_rect: [f32; 4],
    cached_shadow_key: [f32; 7],
    kept_shadow: Option<KeptShadow>,
    /// What the last frame was drawn from, its clock aside.
    last_inputs: Option<(FrameUniform, Deco, Vec<HouseInst>)>,
    /// What the things of the last frame were, where the picture lay, and whether trees may be
    /// missing (forest.rs `Ready::trees_cut`).
    last_things: Option<(ThingsKey, things::Place, bool)>,
    /// The railways' standing solids as the last frame drew them.
    last_tracks: Vec<u8>,
    /// The last frame's `look_key` (`GroundView::same_look`).
    last_look: Option<[f32; 17]>,
    macro_view: Option<wgpu::TextureView>,
    /// Bedrock per cell for the tile's fine relief (`rock_texture`).
    rock_view: Option<wgpu::TextureView>,
    drain_view: Option<wgpu::TextureView>,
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
    present_tex: Option<wgpu::Texture>,
    present_view: Option<wgpu::TextureView>,
    /// What the last frame was drawn from, for view dumps (view_dump.rs).
    dump: view_dump::DumpState,
}

impl CdlodRenderer {
    /// Spreads the ground's work over frames while the view moves. Tools that draw single
    /// pictures leave it off, so that each is exact.
    pub fn spread_ground_work(&mut self) {
        self.ground.spread = ground::GroundSpread::PLAY;
    }

    pub fn new(device: &wgpu::Device, scale: ScaleConfig) -> Self {

        let shadow_desc = wgpu::TextureDescriptor {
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        };
        let shadow_tex = device.create_texture(&shadow_desc);
        let shadow_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let still_shadow_tex = device.create_texture(&shadow_desc);
        let still_shadow_view = still_shadow_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let rail_ground_buf = rail_ground_buffer(device, &[0, 0, 4, 0]);
        let shadow_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cdlod shadow sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        // Unified demodulated scene layout (shared by shadow pass AND G-buffer pass — zero shadow fetches in G-buffer!).
        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod scene bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE),
                texture_entry(
                    3,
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
                // Railway earthworks (rail_ground.wgsl).
                storage_entry(14, wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE),
                // Cells that carry a stream.
                texture_entry(
                    13,
                    wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                ),
            ],
        });
        let terrain_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod render"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(0)),
        });
        let ground = ground::Ground::new(device, &scene_bgl, &terrain_shader);
        let river_ground = river_level::RiverGround::new(device, &scene_bgl, &terrain_shader);


        let deco_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cdlod settlement deco"),
            size: 1 << 16, // grows as needed
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Compose: the G-buffer -> the picture (cdlod_light.wgsl). Ground pixels arrive lit;
        // things standing on it are lit here; borders and the sky are drawn over.
        let nf = wgpu::TextureSampleType::Float { filterable: false };
        let light_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cdlod light bgl"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1, wgpu::ShaderStages::FRAGMENT, nf),
                texture_entry(2, wgpu::ShaderStages::FRAGMENT, nf),
                texture_entry(3, wgpu::ShaderStages::FRAGMENT, wgpu::TextureSampleType::Depth),
                texture_entry(4, wgpu::ShaderStages::FRAGMENT, wgpu::TextureSampleType::Depth),
                sampler_entry(5, wgpu::ShaderStages::FRAGMENT, wgpu::SamplerBindingType::Comparison),
                texture_entry(6, wgpu::ShaderStages::FRAGMENT, nf),
                texture_entry(7, wgpu::ShaderStages::FRAGMENT, nf),
                texture_entry(8, wgpu::ShaderStages::FRAGMENT, wgpu::TextureSampleType::Uint),
                storage_entry(9, wgpu::ShaderStages::FRAGMENT),
                texture_entry(10, wgpu::ShaderStages::FRAGMENT, wgpu::TextureSampleType::Uint),
            ],
        });
        let light_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod light"),
            source: wgpu::ShaderSource::Wgsl(shaders::source(1)),
        });
        let things = things::Things::new(device);
        let mover_light_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cdlod mover light"),
            source: wgpu::ShaderSource::Wgsl(shaders::light_after_forest().into()),
        });
        let forest = forest::Forest::new(
            device,
            &scene_bgl,
            forest::MoverLight { shader: &mover_light_shader, groups: [&light_bgl, things.lit_layout()] },
        );
        let things_light_pipeline = light_pipeline(
            device,
            &light_shader,
            [&light_bgl, things.layout()],
            "cdlod things light pipeline",
            "fs_things_light",
            &[],
        );
        let compose = Compose {
            lean: Compose::pipeline(device, &light_shader, [&light_bgl, things.lit_layout()], false, false),
            fire: Compose::pipeline(device, &light_shader, [&light_bgl, things.lit_layout()], true, false),
            all: None,
            shader: light_shader,
        };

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
            scene_bgl,
            light_bgl,
            borders: borders::Borders::new(device),
            unknown: unknown::Unknown::new(),
            ground,
            river_ground,
            river_pending: None,
            heights: river_level::GroundHeights::over([0.0; 2]),
            heights_pending: None,
            river_segs: Vec::new(),
            forest,
            things,
            things_light_pipeline,
            prof: None,
            elev_cells: Vec::new(),
            deco_buf,
            settlements: Vec::new(),
            railways_on: std::env::var("RAILWAYS").is_ok_and(|v| v != "0"),
            rail_built: false,
            rail_finish: None,
            citizens_on: std::env::var("CITIZENS").is_ok_and(|v| v != "0"),
            people_s: None,
            life: Vec::new(),
            life_rev: None,
            roads: Vec::new(),
            traffic: citizens_roads::Traffic::new(&[], &[]),
            railways: railway::Railways::default(),
            rail_survey: None,
            warships_on: std::env::var("WARSHIPS").is_ok_and(|v| v != "0"),
            stock: [("SHEEP", settlement::Stock::Sheep), ("CATTLE", settlement::Stock::Cattle)]
                .into_iter()
                .filter(|(name, _)| std::env::var(name).is_ok_and(|v| v != "0"))
                .map(|(_, kind)| kind)
                .collect(),
            wolves_on: std::env::var("WOLVES").is_ok_and(|v| v != "0"),
            packs: Vec::new(),
            carts_on: std::env::var("CARTS").is_ok_and(|v| v != "0"),
            ships: ships::Ships::default(),
            waters: std::cell::OnceCell::new(),
            boats: boats::Boats::default(),
            ferries: cargo_boats::CargoBoats::default(),
            birds_on: std::env::var("BIRDS").is_ok_and(|v| v != "0"),
            birds: birds::Birds::default(),
            rail_pending: None,
            rail_ground_buf,
            stations: Vec::new(),
            movers_shadowed: false,
            small_shadows: Vec::new(),
            others_moved: false,
            shadow_lacks_trees: false,
            village_density: std::env::var("VILLAGE_DENSITY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(settlement::DEFAULT_DENSITY),
            clock: web_time::Instant::now(),
            time_override_s: None,
            weather: weather::Weather::from_env(),
            season: season::Season::from_env(),
            compose,
            shadow_tex,
            shadow_view,
            still_shadow_tex,
            still_shadow_view,
            shadow_samp,
            frame_buf,
            synth_buf,
            cached_tile_rect: [f32::NAN; 4],
            cached_shadow_key: [f32::NAN; 7],
            kept_shadow: None,
            last_inputs: None,
            last_tracks: Vec::new(),
            last_look: None,
            last_things: None,
            settlements_rev: 0,
            drawn_rev: 0,
            cleared_rev: 0,
            anew_rev: 0,
            road_changes: Vec::new(),
            roads_shown: (false, 0, 0),
            at_work: Vec::new(),
            eased_to_s: 0.0,
            macro_view: None,
            rock_view: None,
            drain_view: None,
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
            goods: Vec::new(),
            merchants: Vec::new(),
            walkers: Vec::new(),
            traders: citizens_traders::Traders::new(&[], &[], &[]),
            trade_ways: Vec::new(),
            cart_roads: 0,
            played_roads: Vec::new(),
            played_streets: Vec::new(),
            offers: Vec::new(),
            trial: None,
            free_parcels: Vec::new(),
            next_door: 0,
            claims: Vec::new(),
            look: None,
            offer_rivers: Vec::new(),
            g_size: [0, 0],
            out_size: [0, 0],
            g_albedo_view: None,
            g_norm_view: None,
            g_depth_view: None,
            g_dab_view: None,
            present_tex: None,
            present_view: None,
            dump: Default::default(),
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.macro_view.is_some()
    }

    /// The ground is read back and the streams lie at their levels: the picture is the lasting one.
    #[cfg(target_arch = "wasm32")]
    pub fn is_settled(&self) -> bool {
        self.is_loaded() && self.river_pending.is_none() && self.heights_pending.is_none()
    }

    pub fn reset(&mut self) {
        self.macro_view = None;
        self.river_buf = None;
        self.river_bins_buf = None;
        self.starts_world.clear();
        self.cached_tile_rect = [f32::NAN; 4];
        self.cached_shadow_key = [f32::NAN; 7];
        self.forest.invalidate();
    }

    /// The settlements the railways and people use.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn settlements(&self) -> &[settlement::Settlement] {
        &self.settlements
    }

    pub fn world_size_m(&self) -> (f64, f64) {
        self.scale
            .world_size_m(self.world_w_cells, self.world_h_cells)
    }

    /// Sets every settlement's parcels as if it had grown by itself to `density`, 0 to 1.
    pub fn grow_villages(&mut self, density: f32) {
        self.village_density = density;
        self.villages_anew();
        for s in &mut self.settlements {
            s.grow(density);
        }
    }

    /// Shows every settlement as its parcels are now, instead of easing to it.
    pub fn settle_villages(&mut self) {
        self.villages_anew();
        for s in &mut self.settlements {
            s.settle();
        }
    }

    /// Gets the first settlement ready to be built up by the player (`Settlement::clear_for_game`).
    /// `load_world` puts back what was there.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn first_village(&mut self, world: &World) -> Option<PlayedVillage> {
        // Only the game's own roads lead out of it.
        self.settlements.first_mut()?.close_streets();
        self.play(world, 0)
    }

    /// The map parcel at a place.
    pub fn parcel_at(&self, world: &World, at: glam::DVec2) -> Option<u32> {
        neighbour::parcel_at(world, self.scale.cell_m, at)
    }

    /// The settlement that lies in a parcel, and those in the parcels that border on it.
    pub fn settlements_by(&self, world: &World, parcel: u32) -> (Option<usize>, Vec<usize>) {
        neighbour::settlements_by(world, self.scale.cell_m, &self.settlements, parcel)
    }

    /// Gives every village all the docks it can have, once, and their boats: for the headless tools.
    #[cfg(not(target_arch = "wasm32"))]
    fn build_fisheries(&mut self, world: &World) {
        let mut out = Vec::new();
        for k in 0..self.settlements.len() {
            if self.settlements[k].parcels().iter().any(|p| p.drawn_as() == settlement::Purpose::Fishery) {
                continue;
            }
            let Some(v) = self.play(world, k) else { continue };
            let plots: Vec<usize> = v.sites.iter().filter(|s| s.kind == settlement::SiteKind::Shore).map(|s| s.parcel).collect();
            out.extend(v.grounds.first().map(|g| (k, plots.len() * 2, g.at)));
            let folk = (0..plots.len() as u32 * 2).map(|id| citizens_village::Folk { id: id + 7, trade: citizens_village::Trade::Fisher, home: None });
            self.set_folk(k, folk.collect());
            for p in plots {
                self.set_parcel(k, p, settlement::ParcelState::sound(settlement::Purpose::Fishery, 100));
            }
        }
        self.settle_villages();
        if out.is_empty() {
            return; // they are all there
        }
        self.set_boats(world, &out);
        println!("boats, by village: {out:?}");
        let docks = self.settlements.iter().enumerate().flat_map(|(k, s)| s.parcels().iter().filter(|p| p.drawn_as() == settlement::Purpose::Fishery).filter_map(move |p| Some((k, s, p.dock?.0))));
        for (n, (village, s, at)) in docks.enumerate() {
            let bank = s.streams().iter().map(|(p, hw)| p.distance(at) - hw).fold(f64::INFINITY, f64::min);
            println!("dock{n}: village {village}, {}", if bank < 4.0 { "by a stream" } else { "on open water" });
        }
    }

    /// All water that carries boats, found out when it is first asked for.
    fn waters(&self, world: &World) -> std::rc::Rc<Waterways> {
        self.waters.get_or_init(|| std::rc::Rc::new(waterways::of_world(world, self.scale.cell_m, self.drawn_rivers()))).clone()
    }

    /// Takes every village and road off the land, for a game that starts before there are any.
    /// `load_world` puts them back.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn clear_land(&mut self) {
        self.settlements.clear();
        self.starts_world.clear();
        self.roads.clear();
        self.played_roads.clear();
        self.played_streets.clear();
        self.life.clear();
        self.packs.clear();
        self.traffic = citizens_roads::Traffic::new(&[], &[]);
        self.offers.clear();
        self.look = None;
        self.trial = None;
        self.villages_anew();
    }

    /// Any of the settlements may be another: nothing that shows them is kept.
    fn villages_anew(&mut self) {
        self.settlements_rev += 1;
        self.drawn_rev += 1;
        self.cleared_rev += 1;
        self.anew_rev += 1;
    }

    /// As `try_village`, for the first village of all: it can be in any parcel, and needs no road.
    /// Also how a village would lie in the rest of that parcel.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    #[allow(clippy::type_complexity)]
    pub fn try_settling(&mut self, world: &World, at: glam::DVec2) -> (Option<VillagePlace>, Option<neighbour::NoRoom>, Vec<(glam::DVec2, neighbour::Lies)>) {
        let parcel: Vec<(u32, glam::DVec2)> = neighbour::parcel_at(world, self.scale.cell_m, at).map(|p| (p, at / self.scale.cell_m)).into_iter().collect();
        self.free_parcels = parcel.iter().map(|p| p.0).collect();
        self.next_door = self.free_parcels.len();
        self.offer_rivers = neighbour::rivers_near(&self.river_segs[..self.river_count as usize], self.scale.cell_m, at, &parcel);
        let (place, why) = self.try_village(world, at);
        (place, why, self.ratings(world, &parcel))
    }

    /// Whether a village would have room at a place if there were no others.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn has_room(&self, world: &World, at: glam::DVec2) -> bool {
        let Some(parcel) = neighbour::parcel_at(world, self.scale.cell_m, at) else { return false };
        let rivers = neighbour::rivers_near(&self.river_segs[..self.river_count as usize], self.scale.cell_m, at, &[(parcel, at / self.scale.cell_m)]);
        let on = neighbour::Ground { world, scale: &self.scale, rivers: &rivers, kept: &[], found: &[] };
        neighbour::lay_at(&on, &[], &[parcel], at).1.is_none()
    }

    /// Founds the village just tried by `try_settling`, at the end of a road from the nearest of
    /// `from` that one can go to, if any. Also that settlement and the road.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    #[allow(clippy::type_complexity)]
    pub fn settle_tried(&mut self, world: &World, from: &[usize]) -> Option<(PlayedVillage, Option<(usize, Vec<glam::DVec2>)>)> {
        let Some(Trial::Laid(mut st)) = self.trial.take() else { return None };
        let away = |k: usize| self.settlements[k].hearth.distance(st.hearth);
        let mut near: Vec<usize> = from.iter().copied().filter(|k| *k < self.settlements.len() && away(*k) < neighbour::MOST_ROAD_M).collect();
        near.sort_by(|a, b| away(*a).total_cmp(&away(*b)));
        for k in near {
            let on = neighbour::Ground { world, scale: &self.scale, rivers: &self.offer_rivers, kept: &[], found: &[] };
            match neighbour::with_road(&on, &mut self.settlements, k, *st) {
                Ok(offer) => return self.found_offer(world, offer).map(|(village, road)| (village, Some((k, road)))),
                Err(back) => st = back,
            }
        }
        self.starts_world.push(DVec3::new(st.hearth.x, 0.0, st.hearth.y));
        self.settlements.push(*st);
        self.life.clear();
        Some((self.play(world, self.settlements.len() - 1)?, None))
    }

    /// Clears a settlement for the game.
    fn play(&mut self, world: &World, settlement: usize) -> Option<PlayedVillage> {
        self.villages_anew();
        let ways = self.waters(world);
        let st = self.settlements.get_mut(settlement)?;
        let mut sites = st.clear_for_game();
        sites.extend(st.lay_small_plots(world, self.scale.cell_m));
        let docks = st.lay_docks(world, self.scale.cell_m, &ways.waters);
        let stages: Vec<glam::DVec2> = docks.iter().filter_map(|s| Some(st.parcels()[s.parcel].dock?.0)).collect();
        sites.extend(docks);
        st.settle();
        let hearth = st.hearth;
        let others = self.settlements.iter().enumerate().filter(|(k, _)| *k != settlement);
        let lanes = others.filter_map(|(k, o)| {
            let there = o.parcels().iter().find_map(|p| p.dock)?.0;
            let lane = ways.waters.lane([*stages.first()?, there], DOCK_WATER_M, TURNS_M)?;
            Some((k, crate::waters::Waters::course(&lane.line, 0.0, 0, |p, room_m| ways.waters.floats(p, room_m))))
        });
        let lanes = lanes.collect();
        Some(PlayedVillage {
            settlement,
            hearth,
            lanes,
            parcel: neighbour::parcel_at(world, self.scale.cell_m, hearth),
            grounds: grounds::within_reach(world, &ways.waters, self.scale.cell_m, &stages),
            sites,
        })
    }

    /// The parcels next to a village's where another could be founded, to be given one by one to
    /// `village_place`. Forgets the places found before.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn parcels_next_door(
        &mut self,
        world: &World,
        settlement: usize,
    ) -> Vec<(u32, glam::DVec2)> {
        self.offers.clear();
        self.look = None;
        self.trial = None;
        let cell_m = self.scale.cell_m;
        let mut parcels = neighbour::next_door(world, cell_m, &self.settlements, settlement);
        parcels.retain(|p| !self.is_claimed(world, p.0));
        self.free_parcels = parcels.iter().map(|p| p.0).collect();
        self.next_door = parcels.len();
        let all = &self.river_segs[..self.river_count as usize];
        let home = self.settlements.get(settlement).map_or(glam::DVec2::ZERO, |s| s.hearth);
        self.offer_rivers = neighbour::rivers_near(all, cell_m, home, &parcels);
        parcels
    }

    /// Goes on looking for places in one of those parcels where a village could be founded from
    /// the one in `settlement`: a little at a time, to be asked again next frame till it is done.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn village_place(&mut self, world: &World, settlement: usize, parcel: (u32, glam::DVec2)) -> Looked {
        let kept: Vec<&roads::Road> = self.played_roads.iter().filter_map(|k| self.roads.get(*k)).collect();
        let found: Vec<glam::DVec2> = self.offers.iter().map(|o| o.settlement.hearth).collect();
        let on = neighbour::Ground { world, scale: &self.scale, rivers: &self.offer_rivers, kept: &kept, found: &found };
        let mut look = self.look.take().filter(|l| l.parcel() == parcel.0).unwrap_or_else(|| neighbour::Look::new(parcel));
        match look.step(&on, &mut self.settlements, settlement) {
            neighbour::Step::More => {
                self.look = Some(look);
                Looked::More
            }
            neighbour::Step::Done => Looked::Done,
            // Settlers at sea are bound for a place right beside it.
            neighbour::Step::Found(o) if !self.is_clear(o.settlement.hearth) => {
                self.look = Some(look);
                Looked::More
            }
            neighbour::Step::Found(o) => {
                let place = VillagePlace { road_m: Some(o.road.length()), ..self.place_of(world, &o.settlement) };
                self.offers.push(*o);
                self.look = Some(look);
                Looked::Found(place)
            }
        }
    }

    fn place_of(&self, world: &World, st: &settlement::Settlement) -> VillagePlace {
        let plan = st.plan(world, self.scale.cell_m, &self.waters(world).waters);
        VillagePlace {
            hearth: st.hearth,
            parcel: neighbour::parcel_at(world, self.scale.cell_m, st.hearth),
            road_m: None,
            passage: None,
            by_stream: neighbour::by_stream(&self.offer_rivers, st.hearth),
            plan,
        }
    }

    /// How a village would lie at each cell of the parcels that `parcels_next_door` gave.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn ratings(&self, world: &World, parcels: &[(u32, glam::DVec2)]) -> Vec<(glam::DVec2, neighbour::Lies)> {
        neighbour::ratings(world, self.scale.cell_m, &self.settlements, parcels)
    }

    fn is_claimed(&self, world: &World, parcel: u32) -> bool {
        self.claims.iter().any(|at| neighbour::parcel_at(world, self.scale.cell_m, *at) == Some(parcel))
    }

    /// Whether a place is well away from where settlers at sea are bound for.
    fn is_clear(&self, at: glam::DVec2) -> bool {
        self.claims.iter().all(|c| c.distance(at) >= neighbour::CLEAR_M)
    }

    /// The shores that boats get to from a dock (a settlement, and the parcel of its dock), further
    /// off than the parcels next door. After `parcels_next_door`, to which they are added.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn shores_across(&mut self, world: &World, dock: (usize, usize)) -> overseas::Shores {
        let Some((at, _)) = self.stage(dock) else { return Default::default() };
        let ways = self.waters(world);
        let on = neighbour::Ground { world, scale: &self.scale, rivers: &[], kept: &[], found: &[] };
        let claimed: Vec<u32> = self.claims.iter().filter_map(|c| neighbour::parcel_at(world, self.scale.cell_m, *c)).collect();
        let not = [&self.free_parcels[..], &claimed].concat();
        let shores = overseas::shores(&on, &self.settlements, &ways.waters, at, &not);
        self.free_parcels.extend(&shores.parcels);
        shores
    }

    /// The middle of a landing stage and which way it goes, built or not.
    fn stage(&self, (settlement, parcel): (usize, usize)) -> Option<(glam::DVec2, f64)> {
        self.settlements.get(settlement)?.parcels().get(parcel)?.dock
    }

    /// The village there would be at a place in one of those parcels, as far as there would be one,
    /// and why it cannot be founded, if it cannot. Its road takes longer (`try_road`).
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn try_village(&mut self, world: &World, at: glam::DVec2) -> (Option<VillagePlace>, Option<neighbour::NoRoom>) {
        let (st, why) = self.lay_at(world, at);
        let place = st.as_ref().map(|st| self.place_of(world, st));
        self.trial = st.filter(|_| why.is_none()).map(Trial::Laid);
        (place, why)
    }

    /// Where the village there would have its hearth and how far it is by boat from `dock` (m), if
    /// it can be founded that way. What was tried last stays as it is.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn sails_to(&self, world: &World, dock: (usize, usize), at: glam::DVec2) -> Option<(glam::DVec2, f64)> {
        let (Some(st), None) = self.lay_at(world, at) else { return None };
        let (from, _) = self.stage(dock)?;
        let way = overseas::passage(world, self.scale.cell_m, &self.waters(world).waters, from, &st)?;
        Some((st.hearth, way.metres))
    }

    fn lay_at(&self, world: &World, at: glam::DVec2) -> (Option<Box<settlement::Settlement>>, Option<neighbour::NoRoom>) {
        let kept: Vec<&roads::Road> = self.played_roads.iter().filter_map(|k| self.roads.get(*k)).collect();
        // Of those across the water only what is near by was not gone through before.
        let far = neighbour::parcel_at(world, self.scale.cell_m, at).is_some_and(|p| self.free_parcels.iter().skip(self.next_door).any(|f| *f == p));
        let rivers = if far { neighbour::rivers_near(&self.river_segs[..self.river_count as usize], self.scale.cell_m, at, &[]) } else { Vec::new() };
        let on = neighbour::Ground { world, scale: &self.scale, rivers: if far { &rivers } else { &self.offer_rivers }, kept: &kept, found: &[] };
        let (st, why) = neighbour::lay_at(&on, &self.settlements, &self.free_parcels, at);
        let why = why.or_else(|| st.as_ref().filter(|s| !self.is_clear(s.hearth)).map(|_| neighbour::NoRoom::Near));
        (st, why)
    }

    /// Finds how people would get from a village to the one just tried: by road if it is next door
    /// and there can be one, or else by boat from `dock` (as for `shores_across`). One that
    /// takes a road can then be founded by `found_tried`.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn try_way(&mut self, world: &World, settlement: usize, dock: Option<(usize, usize)>) -> Option<WayThere> {
        let Some(Trial::Laid(st)) = &self.trial else { return None };
        let parcel = neighbour::parcel_at(world, self.scale.cell_m, st.hearth)?;
        let next_door = self.free_parcels.iter().take(self.next_door).any(|p| *p == parcel);
        let passage = || {
            let (from, _) = self.stage(dock?)?;
            overseas::passage(world, self.scale.cell_m, &self.waters(world).waters, from, st)
        };
        // A road is dearer to look for, but better to have.
        let by_sea = passage();
        if let Some(metres) = next_door.then(|| self.try_road(world, settlement)).flatten() {
            return Some(WayThere::Road(metres));
        }
        by_sea.map(WayThere::Boat)
    }

    /// Finds the road from a village to the one just tried: how long it is (m), if there can be one.
    fn try_road(&mut self, world: &World, settlement: usize) -> Option<f64> {
        let Some(Trial::Laid(st)) = self.trial.take() else { return None };
        let on = neighbour::Ground { world, scale: &self.scale, rivers: &self.offer_rivers, kept: &[], found: &[] };
        let offer = neighbour::with_road(&on, &mut self.settlements, settlement, *st).ok()?;
        let length = offer.road.length();
        self.trial = Some(Trial::Ready(Box::new(offer)));
        Some(length)
    }

    /// Founds the village just tried, as `found_village` does.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn found_tried(&mut self, world: &World) -> Option<(PlayedVillage, Vec<glam::DVec2>)> {
        let Some(Trial::Ready(offer)) = self.trial.take() else { return None };
        self.found_offer(world, *offer)
    }

    /// Lays out a village next door to the settlement `from`, the nearest with `plots` plots by its
    /// streets, or else the one with the most, and the road there, as `found_village` does. It
    /// takes up to a second or two, so it is for when the game starts.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn neighbour_village(&mut self, world: &World, from: usize, plots: usize) -> Option<(PlayedVillage, Vec<glam::DVec2>)> {
        let home = self.settlements.get(from)?.hearth;
        let cell_m = self.scale.cell_m;
        let away = |p: &(u32, glam::DVec2)| (p.1 * cell_m).distance(home);
        let mut parcels = self.parcels_next_door(world, from);
        parcels.sort_by(|a, b| away(a).total_cmp(&away(b)));
        let room = |o: &neighbour::Offer| o.settlement.room().0;
        'look: for parcel in parcels {
            loop {
                match self.village_place(world, from, parcel) {
                    Looked::More => {}
                    Looked::Found(_) if self.offers.last().is_some_and(|o| room(o) >= plots) => break 'look,
                    Looked::Found(_) => {}
                    Looked::Done => break,
                }
            }
        }
        self.look = None;
        let best = (0..self.offers.len()).max_by_key(|k| (room(&self.offers[*k]).min(plots), std::cmp::Reverse(*k)))?;
        self.found_village(world, best)
    }

    /// Lays out a village across the water from the settlement `from`, with a dock and without a road, if
    /// there is land for it. `plots` as for `neighbour_village`; it takes about as long.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn overseas_village(&mut self, world: &World, from: usize, plots: usize) -> Option<PlayedVillage> {
        let ways = self.waters(world);
        let on = neighbour::Ground { world, scale: &self.scale, rivers: self.drawn_rivers(), kept: &[], found: &[] };
        let st = overseas::village(&on, &self.settlements, from, &ways.waters, plots)?;
        self.found_overseas(world, st)
    }

    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    fn found_overseas(&mut self, world: &World, st: settlement::Settlement) -> Option<PlayedVillage> {
        self.starts_world.push(DVec3::new(st.hearth.x, 0.0, st.hearth.y));
        self.settlements.push(st);
        self.life.clear();
        self.play(world, self.settlements.len() - 1)
    }

    /// Lays out the village at the `place`th of the places found, ready to be built up,
    /// and the road to it, whose points are returned from the old village to the new.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn found_village(&mut self, world: &World, place: usize) -> Option<(PlayedVillage, Vec<glam::DVec2>)> {
        if place >= self.offers.len() {
            return None;
        }
        let offer = self.offers.swap_remove(place);
        self.found_offer(world, offer)
    }

    fn found_offer(&mut self, world: &World, offer: neighbour::Offer) -> Option<(PlayedVillage, Vec<glam::DVec2>)> {
        let neighbour::Offer {
            settlement,
            road,
            streets,
        } = offer;
        self.offers.clear();
        self.trial = None;
        self.starts_world
            .push(DVec3::new(settlement.hearth.x, 0.0, settlement.hearth.y));
        self.settlements.push(settlement);
        for (town, street) in road.towns.into_iter().zip(streets) {
            self.settlements[town].open_street(street);
        }
        let points = road.points.clone();
        // Who lives there may now go out by the new road.
        self.life.clear();
        self.played_roads.push(self.roads.len());
        self.played_streets.push(streets);
        self.roads.push(road);
        let village = self.play(world, self.settlements.len() - 1)?;
        Some((village, points))
    }

    /// How the road to a settlement of the game was laid, for `village_again`.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn road_plan(&self, settlement: usize) -> Option<RoadPlan> {
        let mut played = self.played_roads.iter().zip(&self.played_streets).filter_map(|(k, s)| Some((self.roads.get(*k)?, *s)));
        played.find(|(r, _)| r.towns[1] == settlement).map(|(r, streets)| r.plan(streets))
    }

    /// Lays out a village of a saved game again, and the road to it from a settlement. The first of
    /// all is where the world has one, unless the land was cleared (`clear_land`). None if nobody
    /// can live there: worlds change with the rules they are made by.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn village_again(&mut self, world: &World, first: bool, hearth: glam::DVec2, from: Option<(usize, &RoadPlan)>) -> Option<(PlayedVillage, Vec<glam::DVec2>)> {
        let Some((from, plan)) = from else {
            // Across the water from the first.
            if !first {
                let st = self.lay_again(world, hearth)?;
                return Some((self.found_overseas(world, st)?, Vec::new()));
            }
            if self.settlements.first().is_some_and(|s| s.hearth.distance(hearth) < 1.0) {
                return Some((self.first_village(world)?, Vec::new()));
            }
            let st = self.lay_again(world, hearth)?;
            if self.settlements.is_empty() {
                self.starts_world.push(DVec3::new(hearth.x, 0.0, hearth.y));
                self.settlements.push(st);
            } else {
                self.settlements[0] = st;
            }
            self.life.clear();
            return Some((self.play(world, 0)?, Vec::new()));
        };
        let st = self.lay_again(world, hearth)?;
        let to = self.settlements.len();
        let offer = if plan.joins([self.settlements.get(from)?, &st]) {
            neighbour::Offer { settlement: st, road: roads::Road::again(plan, [from, to]), streets: plan.streets() }
        } else {
            let rivers = &self.river_segs[..self.river_count as usize];
            let on = neighbour::Ground { world, scale: &self.scale, rivers, kept: &[], found: &[] };
            neighbour::with_road(&on, &mut self.settlements, from, st).ok()?
        };
        self.found_offer(world, offer)
    }

    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    fn lay_again(&mut self, world: &World, hearth: glam::DVec2) -> Option<settlement::Settlement> {
        let cell = (hearth / self.scale.cell_m).floor();
        world.terrain.index(cell.x as i64, cell.y as i64).filter(|i| !settlement::open_water(&world.terrain, *i))?;
        let rivers = &self.river_segs[..self.river_count as usize];
        let st = settlement::layout(world, self.scale.cell_m, rivers, hearth, settlement::hash_at(hearth));
        (st.room().0 > 0).then_some(st)
    }

    /// Sets one parcel of a settlement: the game's way in (town.rs), and the tools'.
    #[cfg_attr(all(target_arch = "wasm32", not(feature = "ui")), allow(dead_code))]
    pub fn set_parcel(&mut self, settlement: usize, parcel: usize, state: settlement::ParcelState) {
        if let Some(s) = self.settlements.get_mut(settlement) {
            s.set_parcel(parcel, state);
            self.settlements_rev += 1;
        }
    }

    /// Where boats have goods aboard now, and what.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn goods_at_sea(&self) -> Vec<(glam::DVec2, String)> {
        self.ferries.goods()
    }

    /// The courses that boats with goods are on (`CargoBoats::courses`).
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn boat_courses(&self) -> Vec<(std::rc::Rc<[glam::DVec2]>, usize)> {
        self.ferries.courses()
    }

    /// Says what boats carry goods, and between which docks.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn set_ferries(&mut self, world: &World, all: &[cargo_boats::Ferry]) {
        // The shore as it is drawn decides where a boat can go, so the ground has to have been read.
        if self.heights.band(0.0, 0.0).is_none() {
            return;
        }
        let ways = (!all.is_empty()).then(|| self.waters(world));
        let settlements = &self.settlements;
        let (t, heights) = (&world.terrain, &self.heights);
        let (cell_m, relief) = (self.scale.cell_m, self.scale.relief_scale as f64);
        // Over water the heights are those of its surface. Grassy spits lie a hand above it.
        let floats = |p: glam::DVec2, room_m: f64| {
            let c = (p / cell_m).floor();
            let round = (-1..=1).flat_map(|y| (-1..=1).map(move |x| (c.x as i64 + x, c.y as i64 + y)));
            let is_level = |y: f64| round.filter_map(|(x, y)| t.index(x, y)).any(|i| !t.is_land(i) && (y - f64::from(t.water_level_m[i]) * relief).abs() < 0.05);
            heights.at(p).is_some_and(is_level) || ways.as_ref().is_some_and(|w| w.waters.in_river(p, room_m))
        };
        let floats = &floats;
        self.ferries.set(all, |docks| {
            let stage = |s| match s {
                cargo_boats::Mooring::Dock(s, p) => settlements.get(s)?.parcels().get(p)?.dock,
                cargo_boats::Mooring::Shore(at, yaw) => Some((at, yaw)),
            };
            let [a, b] = docks.map(stage);
            let (a, b) = (a?, b?);
            let long = settlement::DOCK_LONG_M;
            let heads = [a, b].map(|d| cargo_boats::Berth::head((d.0, d.1, long)));
            // From dock to dock, by the lane.
            let by = ways.as_ref()?.waters.lane([a.0, b.0], DOCK_WATER_M, TURNS_M)?.line;
            let lane = crate::waters::Waters::round_land(&[&heads[..1], &by, &heads[1..]].concat(), floats);
            let back: Vec<glam::DVec2> = lane.iter().rev().copied().collect();
            let berths = [cargo_boats::Berth::by((a.0, a.1, long), &lane, floats)?, cargo_boats::Berth::by((b.0, b.1, long), &back, floats)?];
            Some(cargo_boats::ways(berths, &lane, floats))
        });
    }

    /// How many fishing boats are out off each settlement; the rest have none.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn set_boats(&mut self, world: &World, out: &[(usize, usize, glam::DVec2)]) {
        self.boats.set(world, self.scale.cell_m, self.scale.relief_scale as f64, &self.heights, out);
    }

    /// Says who lives in a settlement (`Folk`), in place of the few to every home there are otherwise.
    /// The travellers between the villages are then left out, and all roads but the game's own.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn set_folk(&mut self, settlement: usize, folk: Vec<Folk>) {
        if let Some(s) = self.settlements.get_mut(settlement) {
            s.folk = Some(folk);
            self.life_rev = None;
        }
    }

    /// Whether all the roads and who travels them are shown: with people, but not in the game,
    /// which has only its own road.
    fn roads_on(&self) -> bool {
        self.citizens_on && self.settlements.iter().all(|s| s.folk.is_none())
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

        let (segs, mouths, levels) = extract_river_network(world, &self.scale, MAX_RIVER_SEGMENTS);
        self.drain_view = Some(drain_texture(device, queue, world, &levels, self.scale.cell_m as f32));
        self.river_count = segs.len() as u32;
        let deltas = mouths.iter().filter(|m| m.kind == RiverMouthKind::Delta).count();
        let estuaries = mouths.iter().filter(|m| m.kind == RiverMouthKind::Estuary).count();
        let barred = mouths.iter().filter(|m| m.kind == RiverMouthKind::Barred).count();
        log::info!(
            "cdlod rivers: {} segments, {} mouths ({deltas} delta, {estuaries} estuary, {barred} barred)",
            self.river_count,
            mouths.len()
        );
        self.world_w_cells = w;
        self.world_h_cells = h;
        self.wrap_x = t.wrap_x;
        self.sea_level_m = t.sea_level_m;
        self.starts_world = world
            .manifest
            .starts
            .iter()
            .map(|s| snap_dry_hearth_site(world, &self.scale, &segs, s.x as i64, s.y as i64))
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
                    &segs,
                    glam::DVec2::new(p.x, p.z),
                    seed,
                )
            })
            .collect();
        self.goods.clear();
        self.merchants.clear();
        self.walkers.clear();
        self.boats = boats::Boats::default();
        self.ferries = cargo_boats::CargoBoats::default();
        self.trade_ways.clear();
        self.played_roads.clear();
        self.played_streets.clear();
        self.offers.clear();
        self.trial = None;
        self.roads = roads::plan(world, self.scale.cell_m, &segs, &mut self.settlements);
        log::info!("cdlod roads: {}", roads::summary(&self.roads));
        for st in &mut self.settlements {
            st.show_ways_out(self.citizens_on);
            st.lay_to_grass(&self.stock);
        }
        self.packs = if self.wolves_on { citizens_wolves::packs(world, self.scale.cell_m, &segs, &self.settlements) } else { Vec::new() };
        if self.carts_on {
            // How much of each is a great road, from 0 to 1.
            let great = std::env::var("GREAT_ROADS").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            for r in &mut self.roads {
                r.make_cart_road(1.0);
                r.make_great_road(great);
            }
            let both = self.roads.iter().flat_map(|r| [r.towns, [r.towns[1], r.towns[0]]]);
            self.goods = both.flat_map(|t| Freight::ALL.map(|freight| Consignment { towns: t.to_vec(), share: 1.0, freight })).collect();
        }
        self.grow_villages(self.village_density);
        self.settle_villages();
        self.upload_rivers(device, segs);
        self.cached_tile_rect = [f32::NAN; 4];
        self.cached_shadow_key = [f32::NAN; 7];
        self.forest.invalidate();
        self.borders
            .load_world(device, queue, world, self.scale.cell_m as f32);

        // The streams' levels from the ground drawn along them (river_level.rs).
        self.ground.forget();
        self.river_pending = None;
        self.write_synth_params(queue, [0.0; 4]);
        let scene_bg = self.scene_bind_group(device);
        let (ww, wh) = self.world_size_m();
        self.heights = river_level::GroundHeights::over([ww as f32, wh as f32]);
        self.heights_pending = Some(self.river_ground.start(device, queue, &scene_bg, &self.heights.points(), false));
        #[cfg(not(target_arch = "wasm32"))]
        self.take_heights(device, true);
        if self.river_count > 0 {
            let pending = self.river_ground.start(device, queue, &scene_bg, &levels.probe_points(), true);
            self.river_pending = Some((levels, pending));
            // Natively the read is back at once, so the first frame already has it.
            #[cfg(not(target_arch = "wasm32"))]
            self.settle_river_levels(device, true);
        }
        self.dump.world = view_dump::WorldPrint::of(world, self.river_count);
        self.lay_railways(device, queue, world);
        let home = self.starts_world.first().copied().unwrap_or(DVec3::new(ww * 0.5, 0.0, wh * 0.5));
        self.ships = ships::Ships::new(world, self.scale.cell_m, self.scale.relief_scale as f64, home);
        let villages: Vec<glam::DVec2> = self.settlements.iter().map(|st| st.hearth).collect();
        self.birds = birds::Birds::new(world, self.scale.cell_m, self.scale.relief_scale as f64, &villages);
        log::info!("cdlod birds: {}", self.birds.summary());
        self.dump.last = None;
        self.dump.frames = 0;
    }

    /// How far the work on the roads has come that are made into cart roads: the settlements each
    /// joins, and what share of it is done.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn set_cart_roads(&mut self, made: &[([usize; 2], f64)]) {
        for (towns, share) in made {
            let joins = |r: &&mut roads::Road| r.towns == *towns || r.towns == [towns[1], towns[0]];
            if let Some(r) = self.roads.iter_mut().find(joins) {
                self.road_changes.extend(r.make_cart_road(*share));
            }
        }
    }

    /// The same for great roads. One of the game that is not among them is none, or no longer.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn set_great_roads(&mut self, made: &[([usize; 2], f64)]) {
        for k in &self.played_roads {
            let Some(r) = self.roads.get_mut(*k) else { continue };
            let share = made.iter().find(|(towns, _)| r.towns == *towns || r.towns == [towns[1], towns[0]]);
            self.road_changes.extend(r.make_great_road(share.map_or(0.0, |s| s.1)));
        }
    }

    /// Shows or takes up the railways (`world`: the one loaded).
    pub fn set_railways(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World, on: bool) {
        if self.rail_built {
            return;
        }
        if self.railways_on != on {
            self.railways_on = on;
            self.lay_railways(device, queue, world);
        }
    }

    /// Draws the player's lines. Auto planning stays off until `clear_built_railways`.
    /// Stations (`pads`) go on at once; track still waits for the ground read.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn set_built_railways(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _world: &World,
        paths: Vec<Vec<glam::DVec2>>,
        stations: Vec<Vec<railway::StationOnLine>>,
        overrides: Vec<Vec<railway::StretchOverride>>,
        pads: Vec<railway::StationPad>,
    ) {
        self.rail_built = true;
        self.railways_on = false;
        self.rail_pending = None;
        self.rail_survey = None;
        let preview = self.railways.preview;
        let ghost = self.railways.ghost.clone();
        if paths.iter().all(|p| p.len() < 2) {
            self.rail_finish = None;
            self.adopt_railways(device, railway::Railways { lines: Vec::new(), pads, preview, ghost });
            return;
        }
        self.railways.pads = pads;
        self.railways.snap_pad_heights();
        self.rail_ground_buf = rail_ground_buffer(device, &self.railways.ground_words(self.world_size_m()));
        self.stations = self.railways.stations();
        self.cached_tile_rect = [f32::NAN; 4];
        self.cached_shadow_key = [f32::NAN; 7];
        self.forest.invalidate();
        self.ground.forget();
        self.rail_finish = Some((stations, overrides));
        self.rail_survey = Some(railway::Survey::from_centrelines(paths));
        self.step_railways(device, queue, cfg!(not(target_arch = "wasm32")));
    }

    /// Ghost station and track under the pointer. Track ghosts also mark the ground.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn set_rail_preview(
        &mut self,
        device: &wgpu::Device,
        preview: Option<railway::StationPad>,
        ghost: Option<railway::GhostTrack>,
    ) {
        let same_ghost = match (&self.railways.ghost, &ghost) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.illegal == b.illegal && a.line.points == b.line.points && a.line.level == b.line.level && a.line.way == b.line.way
            }
            _ => false,
        };
        if self.railways.preview == preview && same_ghost {
            return;
        }
        let earth = !same_ghost;
        self.railways.preview = preview;
        self.railways.ghost = ghost;
        self.stations = self.railways.stations();
        self.cached_shadow_key = [f32::NAN; 7];
        if earth {
            self.rail_ground_buf = rail_ground_buffer(device, &self.railways.ground_words(self.world_size_m()));
            self.cached_tile_rect = [f32::NAN; 4];
            self.forest.invalidate();
            self.ground.forget();
        }
    }

    /// The builder is closed: auto railways may plan again on the next load.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn leave_builder(&mut self) {
        self.rail_built = false;
        self.rail_finish = None;
        self.rail_survey = None;
        self.rail_pending = None;
        self.railways.preview = None;
        self.railways.ghost = None;
        self.railways.pads.clear();
    }

    /// Plans the lines and asks for the ground along them; none if railways are off.
    fn lay_railways(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World) {
        self.rail_pending = None;
        self.rail_survey = None;
        self.rail_finish = None;
        self.adopt_railways(device, railway::Railways::default());
        if self.rail_built || !self.railways_on {
            return;
        }
        self.rail_survey = Some(railway::Survey::new(world, self.scale.cell_m, &self.settlements));
        // Natively the read is back at once, so the first frame already has the lines.
        self.step_railways(device, queue, cfg!(not(target_arch = "wasm32")));
    }

    /// Carries planned lines on: once the streams lie at their levels the ground along the
    /// lines is read, and once that is back they are levelled.
    fn step_railways(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, wait: bool) {
        if self.river_pending.is_none() {
            if let Some(survey) = self.rail_survey.take() {
                let probes = survey.probes();
                if !probes.is_empty() {
                    // The ground at its finest band, whatever view was drawn last.
                    let mut frame = FrameUniform::zeroed();
                    let (w_m, h_m) = self.world_size_m();
                    frame.world = [TILE_RES as f32, w_m as f32, h_m as f32, self.sea_level_m];
                    queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame));
                    self.write_synth_params(queue, [0.0; 4]);
                    self.cached_tile_rect = [f32::NAN; 4];
                    let scene_bg = self.scene_bind_group(device);
                    let pending = self.river_ground.start_rail(device, queue, &scene_bg, &probes);
                    self.rail_pending = Some((survey, pending));
                }
            }
        }
        self.settle_railways(device, wait);
    }

    /// Levels the planned lines once the ground read along them is back.
    fn settle_railways(&mut self, device: &wgpu::Device, wait: bool) {
        let Some(res) = self.rail_pending.as_ref().and_then(|(_, p)| p.take(device, wait)) else { return };
        let Some((survey, _)) = self.rail_pending.take() else { return };
        match res {
            Ok(ground) => {
                let mut railways = survey.level(bytemuck::cast_slice(&ground));
                if let Some((stations, overrides)) = self.rail_finish.take() {
                    railways = railway::finish_built(railways, &stations, &overrides);
                    railways.pads = self.railways.pads.clone();
                    railways.preview = self.railways.preview;
                    railways.ghost = self.railways.ghost.clone();
                    railways.snap_pad_heights();
                }
                log::info!("cdlod railways: {}", railways.summary());
                self.adopt_railways(device, railways);
            }
            Err(e) => log::warn!("cdlod railways: the ground read failed ({e}); none are laid"),
        }
    }

    /// Everything synthesised before is dropped: the earthworks change the ground.
    fn adopt_railways(&mut self, device: &wgpu::Device, railways: railway::Railways) {
        if railways.lines.is_empty()
            && self.railways.lines.is_empty()
            && railways.pads.is_empty()
            && self.railways.pads.is_empty()
            && railways.preview.is_none()
            && self.railways.preview.is_none()
            && railways.ghost.is_none()
            && self.railways.ghost.is_none()
        {
            return;
        }
        self.rail_ground_buf = rail_ground_buffer(device, &railways.ground_words(self.world_size_m()));
        self.stations = railways.stations();
        self.railways = railways;
        self.cached_tile_rect = [f32::NAN; 4];
        self.cached_shadow_key = [f32::NAN; 7];
        self.forest.invalidate();
        self.ground.forget();
    }

    /// Where a view of a railway (railway.rs `site`), of the `ship`, of birds (`bird-kite`), of the n-th flock or herd
    /// (`flock3`) of a pack of wolves (`pack0`), or of a cart (`cart0`, with `CARTS=1`), of a boat (`boat0`) or landing stage (`dock0`) of the game should look, for the headless tools.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn railway_site(&self, tag: &str) -> Option<DVec3> {
        let time_s = self.time_override_s.unwrap_or(0.0) as f64;
        if let Some(n) = tag.strip_prefix("flock") {
            let mut all = self.settlements.iter().flat_map(citizens_flock::flocks);
            return all.nth(n.parse().unwrap_or(0)).map(|f| f.site(time_s));
        }
        if let Some(n) = tag.strip_prefix("pack") {
            return self.packs.get(n.parse().unwrap_or(0)).map(|p| {
                let at = p.site(time_s);
                // They den in the hills, where a view aimed at sea level looks past them.
                let y = self.heights.band(at.x as f32, at.z as f32).map_or(0.0, |(lo, hi)| f64::from(lo + hi) * 0.5 + 6.0);
                DVec3::new(at.x, y, at.z)
            });
        }
        if let Some(n) = tag.strip_prefix("ferry") {
            let at = self.ferries.site(n.parse().unwrap_or(0))?;
            return Some(DVec3::new(at.x, self.heights.at(at).unwrap_or(0.0), at.y));
        }
        if let Some(n) = tag.strip_prefix("boat") {
            return self.boats.site(n.parse().unwrap_or(0), self.people_s.unwrap_or(time_s));
        }
        if let Some(n) = tag.strip_prefix("dock") {
            let mut all = self.settlements.iter().flat_map(|s| s.parcels()).filter(|p| p.drawn_as() == settlement::Purpose::Fishery).filter_map(|p| p.dock);
            return all.nth(n.parse().unwrap_or(0)).map(|(p, _)| DVec3::new(p.x, self.heights.at(p).unwrap_or(0.0), p.y));
        }
        if let Some(n) = tag.strip_prefix("cart") {
            let at = citizens_carts::site(&self.roads, n.parse().unwrap_or(0), time_s)?;
            let y = self.heights.band(at.x as f32, at.y as f32).map_or(0.0, |(lo, hi)| f64::from(lo + hi) * 0.5 + 2.0);
            return Some(DVec3::new(at.x, y, at.y));
        }
        if let Some(kind) = tag.strip_prefix("bird-") {
            let home = self.starts_world.first().copied().unwrap_or_default();
            return self.birds.site(kind, home, time_s);
        }
        if tag == "ship" { self.ships.site(time_s) } else { self.railways.site(tag, time_s) }
    }

    /// The nearest farm to the middle of the first village that has one of the kind (settlement.rs `Farm`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn farm_site(&self, kind: u32) -> Option<DVec3> {
        self.settlements.iter().find_map(|st| st.farm_site(kind)).map(|p| DVec3::new(p.x, 0.0, p.y))
    }

    /// The height of the ground as drawn (m), once it is known: the world map's (`view::ground_m`)
    /// can lie metres off it.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn drawn_ground_m(&self, p: glam::DVec2) -> Option<f64> {
        self.heights.at(p)
    }

    /// The river segments as drawn (levels from the ground, once settled).
    #[cfg(any(feature = "ui", not(target_arch = "wasm32")))]
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn drawn_rivers(&self) -> &[RiverSegment] {
        &self.river_segs[..self.river_count as usize]
    }

    /// Uploads the river segments and bins them on a coarse grid (synth.wgsl `river_bin`).
    fn upload_rivers(&mut self, device: &wgpu::Device, mut segs: Vec<RiverSegment>) {
        self.waters.take();
        self.river_count = segs.len() as u32;
        let (w, h) = (self.world_w_cells, self.world_h_cells);
        if segs.is_empty() {
            segs.push(RiverSegment::zeroed());
        }
        let river_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod river segments"),
            contents: bytemuck::cast_slice(&segs),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        self.river_buf = Some(river_buf);
        // Bin the segments on a coarse grid by the reach of their cut (synth.wgsl), so a point
        // tests only the segments near it.
        {
            const BIN_M: f32 = 256.0;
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
        self.river_segs = segs;
    }

    /// The world's synthesis parameters (`synth_at` reads them in every stage).
    fn write_synth_params(&self, queue: &wgpu::Queue, tile_rect: [f32; 4]) {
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
    }

    /// Keeps the ground heights once their read is back.
    fn take_heights(&mut self, device: &wgpu::Device, wait: bool) {
        let Some(res) = self.heights_pending.as_ref().and_then(|p| p.take(device, wait)) else {
            return;
        };
        match res {
            Ok(y) => self.heights.fill(y),
            Err(e) => log::warn!("cdlod ground heights: the read failed ({e}); views reach by the world map's heights"),
        }
        self.heights_pending = None;
    }

    /// Applies the streams' ground read once it is back: water levels on the drawn bed,
    /// falling downstream (river_sdf.rs `RiverLevels`). Everything synthesised before is
    /// dropped, as it was cut to the old levels.
    fn settle_river_levels(&mut self, device: &wgpu::Device, wait: bool) {
        let Some((levels, pending)) = &self.river_pending else {
            return;
        };
        let Some(res) = pending.take(device, wait) else {
            return;
        };
        match res {
            Ok(ground) => {
                let y = levels.settle(&ground);
                let segs = levels.segments(Some(&y), MAX_RIVER_SEGMENTS);
                log::info!(
                    "cdlod river levels from the drawn ground: {} points along the streams, {} segments (was {})",
                    levels.nodes.len(),
                    segs.len(),
                    self.river_count
                );
                self.upload_rivers(device, segs);
                self.dump.world.river_segments = self.river_count;
            }
            Err(e) => log::warn!("cdlod river levels: the ground read failed ({e}); streams keep their cell levels"),
        }
        self.river_pending = None;
        self.cached_tile_rect = [f32::NAN; 4];
        self.cached_shadow_key = [f32::NAN; 7];
        self.forest.invalidate();
        self.ground.forget();
    }

    /// The scene bindings (group 0 of every terrain stage): the frame, the world's fields and
    /// its rivers.
    fn scene_bind_group(&self, device: &wgpu::Device) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod scene bg"),
            layout: &self.scene_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.frame_buf.as_entire_binding(),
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
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: wgpu::BindingResource::TextureView(self.drain_view.as_ref().unwrap()),
                },
                wgpu::BindGroupEntry { binding: 14, resource: self.rail_ground_buf.as_entire_binding() },
            ],
        })
    }

    /// Which cells of the world have been seen, row by row, or none if all land is known. Cheap to
    /// call every frame (see unknown.rs).
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn set_seen(&mut self, seen: Option<(&[bool], [u32; 2])>) {
        self.unknown.set(seen, self.scale.cell_m as f32);
    }

    /// Half the way from corner to corner of the land that has been seen (m), if not all is known.
    pub fn seen_half_m(&self) -> Option<f32> {
        self.unknown.seen_half_m()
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
        self.note_borders(game, selected, hover, show_parcels);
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
        // Everything is rendered at screen pixels: a dab is `dab_px` pixels wide.
        let (g_w, g_h) = (out_w, out_h);
        // The streams' levels, once their ground read is back (browser: a frame or two in).
        if self.river_pending.is_some() {
            self.settle_river_levels(device, false);
        }
        if self.rail_survey.is_some() || self.rail_pending.is_some() {
            self.step_railways(device, queue, false);
        }
        self.take_heights(device, false);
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
            self.g_dab_view = Some(mk_tex("cdlod g_dab", wgpu::TextureFormat::Rgba16Float));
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
        let (target_world, place) = snap_to_pixels(target_world, yaw_deg, pitch_deg, half_width_m, out_w, out_h);
        let origin = FloatingOrigin::snapped(target_world, 16.0);
        let aspect = out_w as f32 / out_h.max(1) as f32;
        let (view_proj, eye_dir, cam_right, cam_up) =
            origin.ortho_view_proj(target_world, yaw_deg, pitch_deg, half_width_m, aspect);
        let inv_view_proj = view_proj.inverse();

        let asked_target = target_world;
        let (sb, sh) = sun_angles_deg();
        let (sb, sh) = (sb.to_radians(), sh.to_radians());
        let sun = Vec3::new(sh.cos() * sb.sin(), sh.sin(), -sh.cos() * sb.cos()).normalize();
        let focus_local = origin.to_local(target_world);
        // The shadow map moves only in whole shadow texels, in the sun's frame, so its texels
        // stay pinned to the world while panning (stable shadow maps): a window centred
        // exactly on the focus slid its texels under the ground and every shadow edge crawled.
        let shadow_wants_m = half_width_m * shadow_reach(sun, cam_right, eye_dir, aspect);
        // A zoom in play keeps the map for a few frames, in the window it was drawn in.
        let zooming = self.ground.spread.look > 1
            && self.last_look.is_some_and(|l| l[0] == yaw_deg && l[2] != half_width_m);
        let kept = self.kept_shadow.filter(|k| {
            zooming
                && !self.cached_shadow_key[0].is_nan()
                && k.serves(target_world, half_width_m, shadow_wants_m, yaw_deg, self.drawn_rev)
        });
        let shadow_core_half_m = kept.map_or(shadow_wants_m * if zooming { ZOOM_SHADOW_ROOM } else { 1.0 }, |k| k.core_half_m);
        let shadow_half_m = shadow_core_half_m * SHADOW_RES as f32 / SHADOW_CORE_RES as f32;
        let shadow_target = kept.map_or(target_world, |k| k.target);
        let (shadow_world, shadow_cell) = snap_to_shadow_texels(shadow_target, sun, shadow_core_half_m);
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

        let tile_rebuilt = self.cached_tile_rect != tile_rect;
        let ground_anew = self.cached_tile_rect[0].is_nan();
        if tile_rebuilt {
            if self.macro_view.is_some() {
                self.write_synth_params(queue, tile_rect);
                self.cached_tile_rect = tile_rect;
            }
        }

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

        // What has changed in the settlements is worked on as time goes by.
        let time_s = self
            .time_override_s
            .unwrap_or_else(|| self.clock.elapsed().as_secs_f32());
        let dt = (time_s - self.eased_to_s).clamp(0.0, 0.25);
        self.eased_to_s = time_s;
        self.at_work.clear();
        let roads_on = self.roads_on();
        let view_r = span as f64 * 0.75;
        let here = glam::DVec2::new(target_world.x, target_world.z);
        let mut changes = std::mem::take(&mut self.road_changes);
        let roads_shown = (roads_on, self.played_roads.len(), self.settlements.len());
        let mut anew = std::mem::replace(&mut self.roads_shown, roads_shown) != roads_shown;
        for st in &mut self.settlements {
            st.show_ways_out(roads_on || (st.played));
            let moved = st.ease(dt);
            self.at_work.push(moved);
            self.settlements_rev += u32::from(moved);
            let changed = st.take_changes();
            if st.missed || !changed.is_empty() {
                let near = st.hearth.distance(here) <= view_r + st.radius();
                anew |= near && st.missed;
                st.missed = !near;
                changes.extend(changed.into_iter().filter(|_| near));
            }
        }
        if anew {
            self.villages_anew();
        }
        self.drawn_rev += u32::from(!changes.is_empty());
        self.cleared_rev += u32::from(changes.iter().any(|c| c.marks));

        // Settlements in view: ground decoration and house instances, in local metres.
        let mut deco = Deco::default();
        let mut houses: Vec<HouseInst> = Vec::new();
        // Margin round a group's box: widest path half width, worn-edge fray and contact shade.
        let deco_px_m = (half_width_m * 2.0) / out_w.max(1) as f32 * dab_px(half_width_m, out_w) as f32;
        // No less than plants keep away (`clearing` in deco.wgsl).
        let deco_margin = 10.0 + 3.0 * deco_px_m;
        // The roads are there for the people on them.
        let shown = |k: usize| roads_on || self.played_roads.contains(&k);
        for (_, road) in self.roads.iter().enumerate().filter(|(k, _)| shown(*k)) {
            let loc = |p: glam::DVec2| {
                let l = origin.to_local(DVec3::new(p.x, 0.0, p.y));
                [l.x, l.z]
            };
            let mut group0 = deco.groups.len();
            for made in roads::Made::ALL {
                // Longer pieces as the view widens: a bend shorter than a few art pixels is not seen.
                for stretch in road.worn(here, view_r, (deco_px_m / 3.0) as usize, made) {
                    let mut group = DecoGroup::new(&deco);
                    for (a, b) in stretch {
                        group.seg(&mut deco, loc(a), loc(b));
                    }
                    group.close(&mut deco, deco_margin);
                }
                if made != roads::Made::Track && group0 < deco.groups.len() {
                    deco.close_town(group0, deco.groups.len());
                    deco.made(made);
                    group0 = deco.groups.len();
                }
            }
            let k = SIZE_EXAGGERATION / settlement::HOUSE_SCALE as f32;
            for (h, pl) in road.bridges.iter().zip(road.shades()).filter(|(h, _)| h.pos.distance(here) < view_r) {
                let mut group = DecoGroup::new(&deco);
                group.plot(&mut deco, loc(pl.pos), [pl.half[0] * k, pl.half[1] * k], &pl);
                group.close(&mut deco, deco_margin);
                let c = loc(h.pos);
                houses.push(HouseInst {
                    pos_yaw: [c[0], c[1], h.yaw, h.length * k],
                    dims: [h.width * k, h.wall_m * k, h.roof_m * k, h.door_side],
                    seed: [h.seed & 0xffff, h.trim.packed(), h.style(), 0],
                });
            }
            deco.close_town(group0, deco.groups.len());
        }
        // A roof shows on the ground behind it, and shades the ground turned from the sun.
        let slant = |d: Vec3| (d.xz().length() / d.y.max(0.25)).min(4.0);
        let roof_lean = slant(eye_dir).max(slant(sun));
        for st in &self.settlements {
            let hd = st
                .hearth
                .distance(glam::DVec2::new(target_world.x, target_world.z));
            if hd > view_r + st.radius() {
                continue;
            }
            let loc = |p: glam::DVec2| {
                let l = origin.to_local(DVec3::new(p.x, 0.0, p.y));
                [l.x, l.z]
            };
            // Laid out at HOUSE_SCALE; drawn at the shared exaggeration, in place.
            let k = SIZE_EXAGGERATION / settlement::HOUSE_SCALE as f32;
            let group0 = deco.groups.len();
            for street in st.worn() {
                let mut group = DecoGroup::new(&deco);
                for (a, b) in street {
                    group.seg(&mut deco, loc(a), loc(b));
                }
                group.close(&mut deco, deco_margin);
            }
            for cluster in st.plots() {
                let mut group = DecoGroup::new(&deco);
                for pl in cluster {
                    group.plot(&mut deco, loc(pl.pos), [pl.half[0] * k, pl.half[1] * k], &pl);
                }
                group.close(&mut deco, deco_margin);
            }
            let group1 = deco.groups.len();
            let mut roofs = Vec::new();
            for h in st.houses() {
                let c = loc(h.pos);
                let far = h.far_px() * k <= deco_px_m;
                if far && matches!(h.kind, settlement::Kind::Building | settlement::Kind::Arcade) {
                    roofs.push([
                        [c[0], c[1], h.yaw, h.length * k * 0.5],
                        [h.width * k * 0.5, h.wall_m * k, h.roof_m * k, h.far_style()],
                    ]);
                    continue;
                }
                // Stalls and wells are too small to show from there, and the ground draws crops.
                if far && matches!(h.kind, settlement::Kind::Stall | settlement::Kind::Well | settlement::Kind::Grown) {
                    continue;
                }
                houses.push(HouseInst {
                    pos_yaw: [c[0], c[1], h.yaw, h.length * k],
                    dims: [h.width * k, h.wall_m * k, h.roof_m * k, h.door_side],
                    seed: [h.seed & 0xffff, h.trim.packed(), h.style(), 0],
                });
            }
            deco.add_roofs(&roofs, roof_lean, deco_px_m);
            deco.close_town(group0, group1);
        }
        for h in &self.stations {
            if h.pos.distance(glam::DVec2::new(target_world.x, target_world.z)) < view_r {
                let l = origin.to_local(DVec3::new(h.pos.x, 0.0, h.pos.y));
                houses.push(HouseInst {
                    pos_yaw: [l.x, l.z, h.yaw, h.length],
                    dims: [h.width, h.wall_m, h.roof_m, h.door_side],
                    seed: [h.seed & 0xffff, h.trim.packed(), h.style(), 0],
                });
            }
        }
        let rows = deco.rows();
        let bytes: &[u8] = bytemuck::cast_slice(&rows);
        if self.deco_buf.size() < bytes.len() as u64 {
            self.deco_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod settlement deco"),
                size: (bytes.len() as u64).next_power_of_two(),
                usage: self.deco_buf.usage(),
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.deco_buf, 0, bytes);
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

        let art_px_m = (half_width_m * 2.0) / out_w.max(1) as f32 * dab_px(half_width_m, out_w) as f32;
        // Railways in view: what stands, then the trains, then their steam.
        let mut rail = self.railways.draw(target_world, view_r, art_px_m, time_s as f64, &origin);
        let vertex_buf = |label, bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: if bytes.is_empty() { &[0; 64] } else { bytes },
                usage: wgpu::BufferUsages::VERTEX,
            })
        };
        let rail_buf = vertex_buf("cdlod rail solids", bytemuck::cast_slice(&rail.solids));
        let (rail_still, rail_all) = (rail.still as u32, rail.solids.len() as u32);
        let (mut ships, steam) = if self.warships_on {
            self.ships.draw(target_world, view_r, art_px_m, time_s as f64, &origin)
        } else {
            Default::default()
        };
        rail.puffs.extend(steam);
        let warships = ships.len();
        self.boats.draw(target_world, view_r, art_px_m, self.people_s.unwrap_or(f64::from(time_s)), &origin, &mut ships);
        self.ferries.draw(&self.heights, target_world, view_r, art_px_m, self.people_s.unwrap_or(f64::from(time_s)), &origin, &mut ships);
        let puff_buf = vertex_buf("cdlod steam", bytemuck::cast_slice(&rail.puffs));
        let ship_buf = vertex_buf("cdlod ships", bytemuck::cast_slice(&ships));
        let ship_count = ships.len() as u32;

        // People in view. Each place moves its own; all are drawn alike.
        let mut crowd = citizens::Crowd::new(target_world, half_width_m, art_px_m, self.people_s.unwrap_or(f64::from(time_s)), origin);
        if self.citizens_on && crowd.is_seen() {
            let mut changed = false;
            if self.life_rev != Some(self.settlements_rev) {
                self.life_rev = Some(self.settlements_rev);
                self.life.truncate(self.settlements.len());
                for (k, st) in self.settlements.iter().enumerate() {
                    // While work goes on people keep to the ways they know a little longer.
                    let known = self.life.get(k);
                    let lately = |l: &citizens_village::Life| (0.0..NEW_WAYS_S).contains(&(time_s - l.made_s));
                    if known.is_some_and(|l| self.at_work[k] && lately(l)) {
                        self.life_rev = None; // look again
                        continue;
                    }
                    if known.is_some_and(|l| l.key == st.ways_key()) {
                        continue;
                    }
                    let gates = citizens_roads::gates(&self.roads, k);
                    let mut life = citizens_village::Life::new(st, &gates);
                    life.made_s = time_s;
                    match self.life.get_mut(k) {
                        Some(old) => *old = life,
                        None => self.life.push(life),
                    }
                    changed = true;
                }
                if changed {
                    self.traffic = citizens_roads::Traffic::new(&self.roads, &self.life);
                    log::info!("cdlod roads: {} people on the way", self.traffic.count());
                }
            }
            let mut ways: Vec<Vec<usize>> = self.goods.iter().map(|g| &g.towns).chain(self.merchants.iter().map(|m| &m.towns)).cloned().collect();
            ways.sort_unstable();
            ways.dedup();
            let cart_roads = self.roads.iter().filter(|r| r.is_cart_road()).count();
            if changed || ways != self.trade_ways || cart_roads != self.cart_roads {
                self.traders = citizens_traders::Traders::new(&self.roads, &self.life, &ways);
                self.trade_ways = ways;
                self.cart_roads = cart_roads;
            }
            for life in &self.life {
                life.people(&mut crowd);
            }
            self.traders.people(&self.goods, &mut crowd);
            self.traders.merchants(&self.merchants, &mut crowd);
            self.walkers.iter().for_each(|c| crowd.add(c));
            if roads_on && !self.carts_on {
                self.traffic.people(&mut crowd);
            }
            citizens_railway::people(&self.railways, &mut crowd);
        }
        // What is in the air over the view.
        let mut air = birds::Air::new(target_world, eye_dir, half_width_m, out_w as f32 / out_h.max(1) as f32, art_px_m, time_s as f64, origin);
        if self.birds_on {
            self.birds.draw(&mut air, &self.heights, self.season.of, &self.weather);
        }
        let bird_buf = vertex_buf("cdlod birds", bytemuck::cast_slice(&air.birds));
        let bird_count = air.birds.len() as u32;
        let shadowed_birds = if air.throws_shadows() { bird_count } else { 0 };
        if crowd.is_seen() {
            self.packs.iter().for_each(|p| p.wolves(&mut crowd));
            self.boats.people(&mut crowd);
            self.ferries.people(&self.heights, &mut crowd);
        }
        // Who has fed the fire in view, and when, sets how it burns.
        let mut fire_heat = 1.0;
        if self.citizens_on && hearth[3] > 0.5 {
            let at = glam::DVec2::new(origin.origin_m.x + f64::from(hearth[0]), origin.origin_m.z + f64::from(hearth[2]));
            if let Some(life) = self.life.iter().find(|l| l.middle.distance(at) < 1.0) {
                fire_heat = life.fire_heat(crowd.time_s) as f32;
            }
        }
        let citizen_count = crowd.people.len() as u32;
        let citizen_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cdlod citizens"),
            contents: if crowd.people.is_empty() {
                &[0; std::mem::size_of::<citizens::CitizenInst>()]
            } else {
                bytemuck::cast_slice(&crowd.people)
            },
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
        });

        let (season, time_of_year) = self.season.uniform();
        let frame = FrameUniform {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            sun_view_proj: sun_vp.to_cols_array_2d(),
            origin: [
                origin.origin_m.x as f32,
                0.0,
                origin.origin_m.z as f32,
                season,
            ],
            tile_rect,
            focus: [
                focus_local.x,
                focus_local.y,
                focus_local.z,
                time_s,
            ],
            sun: [sun.x, sun.y, sun.z, half_width_m],
            eye: [eye_dir.x, eye_dir.y, eye_dir.z, art_px_m],
            world: [TILE_RES as f32, ww_m as f32, wh_m as f32, self.sea_level_m],
            cam_right: [cam_right.x, cam_right.y, cam_right.z, dab_px(half_width_m, out_w) as f32],
            cam_up: [cam_up.x, cam_up.y, cam_up.z, 1.0 / SHADOW_RES as f32],
            hearth,
            weather: {
                let mut w = self.weather.uniform();
                w[1][3] = fire_heat * (1.0 - 0.45 * self.weather.rain);
                w
            },
            screen: [out_w as f32, out_h as f32, time_of_year[0], time_of_year[1]],
        };
        queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame));

        // A still view: everything drawn from is as it was in the last frame but the clock, so
        // only what moves by itself (water, smoke) is worked out again. A new world or new
        // river levels clear `cached_tile_rect`, which rebuilds the tile.
        let mut timeless = frame;
        timeless.focus[3] = 0.0;
        timeless.weather[1][3] = 0.0; // the fire flares without the ground being lit again
        let dry = |f: &FrameUniform| FrameUniform { weather: [[0.0; 4]; 2], ..*f };
        // As still, whatever the weather does: it changes nothing of what stands on the ground.
        let still_things = !tile_rebuilt
            && self.last_inputs.as_ref().is_some_and(|(f, d, h)| {
                bytemuck::bytes_of(&dry(f)) == bytemuck::bytes_of(&dry(&timeless))
                    && *d == deco
                    && bytemuck::cast_slice::<_, u8>(h) == bytemuck::cast_slice::<_, u8>(&houses)
            });
        let same_view = !tile_rebuilt && self.last_inputs.as_ref().is_some_and(|(f, ..)| bytemuck::bytes_of(f) == bytemuck::bytes_of(&timeless));
        let still = still_things && self.last_inputs.as_ref().is_some_and(|(f, ..)| f.weather == timeless.weather);
        let deco_counts = deco.counts();
        if !still {
            self.last_inputs = Some((timeless, deco, houses));
        }

        // Whatever moves by itself and throws a shadow.
        let shadowed_people = if crowd.throws_shadows() { citizen_count } else { 0 };
        let others_move = rail_all > rail_still || warships > 0 || shadowed_birds > 0;
        let movers = others_move || ship_count > 0 || shadowed_people > 0;

        let moving = Movers {
            houses: (&house_buf, house_count),
            trains: (&rail_buf, rail_still..rail_all),
            puffs: (&puff_buf, rail.puffs.len() as u32),
            ships: (&ship_buf, ship_count),
            citizens: (&citizen_buf, citizen_count),
            birds: (&bird_buf, bird_count),
            shadowed: [shadowed_people, shadowed_birds],
        };
        self.forest.make_ready(device, &moving, rail_still > 0);

        // What the look and light of the ground depend on besides the place and the shadow map
        // (a new world, or new river levels, make the ground's store anew).
        let look_key = [
            yaw_deg,
            pitch_deg,
            half_width_m,
            out_w as f32,
            out_h as f32,
            self.anew_rev as f32,
            self.season.key(),
            hearth[0] + frame.origin[0],
            hearth[2] + frame.origin[2],
            hearth[3],
            // Weather wets, whitens and shades the ground.
            frame.weather[0][0],
            frame.weather[0][1],
            frame.weather[0][2],
            frame.weather[0][3],
            frame.weather[1][0],
            frame.weather[1][1],
            frame.weather[1][2],
        ];
        let was = self.last_look == Some(look_key);
        self.last_look = Some(look_key);

        // The ground's lattice window over the view (ground.rs).
        let reach = self.ground_reach(target_world, eye_dir, cam_right, cam_up, half_width_m, out_w, out_h);
        let (changed_looks, mut relit) = changed_ground(&changes, sun, deco_margin, roof_lean, deco_px_m);
        let gf = self.ground.prepare(
            device,
            queue,
            &ground::GroundView {
                art_px_m,
                out: [out_w, out_h],
                reach,
                still: same_view,
                same_look: was,
                changed: &changed_looks,
            },
            &self.shadow_view,
            &self.shadow_samp,
            self.palette_view.as_ref().unwrap(),
        );


        let scene_bg = self.scene_bind_group(device);

        // Trees, houses and props: tree parts round the view and prop sites (forest.rs).
        let forest_top_m = self.max_ground_in(tile_rect) + FOREST_TOP_M + 40.0;
        let forest::Ready { bg: forest_bg, trees_changed, only_cleared, parts_changed, places_rev, trees_cut } = self.forest.update(
            device,
            queue,
            &mut encoder,
            &scene_bg,
            &house_buf,
            &citizen_buf,
            &forest::ForestView {
                target_world,
                origin,
                tile_rect,
                sun_vp,
                landmarks,
                landmark_count,
                art_px_m,
                half_width_m,
                yaw_deg,
                pitch_deg,
                house_count,
                citizen_count,
                out: [out_w, out_h],
                dab_px: dab_px(half_width_m, out_w),
                reach,
                hearth,
                season: self.season,
                marks: [deco_counts[0], deco_counts[1], self.cleared_rev],
                has_cover: self.cover_view.is_some(),
                focus_local,
                top_m: forest_top_m,
                still,
            },
            &self.prof,
        );

        // Ground stages 1-2: lattice points that newly entered the window (`cs_expand`), then
        // the look of each dab that can show (`cs_look`). Before the shadow pass, which draws
        // the ground from the same store.
        self.ground.expand(&mut encoder, &scene_bg, &gf, self.prof_c(4), self.prof_c(0));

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
            shadow_core_half_m,
        ];
        let same_window = self.cached_shadow_key == shadow_key && !self.ground.settles();
        let shadow_redrawn = kept.is_none() && (trees_changed || !same_window || !changes.is_empty());
        // The map is another only where settlements have changed, unless a pan has brought trees into it.
        self.shadow_lacks_trees |= parts_changed && !only_cleared;
        let redrawn_in_places = same_window && !self.shadow_lacks_trees && !changes.is_empty() && !anew;
        self.shadow_lacks_trees &= !shadow_redrawn;
        debug_assert!(!(still && shadow_redrawn && changes.is_empty() && !self.ground.settles()), "the kept light was made with another shadow map");
        // The ground is lit anew where the shadows of people and boats lie or lay in the last frame, where
        // settlements change, and all of it where anything bigger moves. A zoom's blocks are lit as their looks are renewed.
        let texel_m = 2.0 * shadow_core_half_m / SHADOW_CORE_RES as f32;
        let mut small_shadows = boats::shadow_circles(&ships[warships..], &origin, sun, texel_m, art_px_m);
        if shadowed_people > 0 {
            small_shadows.extend(crowd.shadow_circles(sun, texel_m));
        }
        let shadows_now = small_shadows.len();
        small_shadows.append(&mut self.small_shadows);
        if (!shadow_redrawn || redrawn_in_places) && (was || kept.is_some()) && !others_move && !self.others_moved {
            relit.extend(small_shadows.iter().map(|&[x, z, r]| [[x - r, z - r], [x + r, z + r]]));
            self.ground.keep_light(queue, &relit);
        }
        small_shadows.truncate(shadows_now);
        self.small_shadows = small_shadows;
        self.others_moved = others_move;
        if shadow_redrawn {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.still_shadow_view,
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
            self.ground.draw_shadow(&mut spass, &gf);
            self.forest.draw(&mut spass, &forest_bg, &house_buf, house_count, half_width_m, Onto::Shadow);
            self.forest.draw_rail(&mut spass, &forest_bg, &rail_buf, 0..rail_still, Onto::Shadow);
            self.cached_shadow_key = shadow_key;
            self.kept_shadow = Some(KeptShadow {
                target: target_world,
                half_width_m,
                core_half_m: shadow_core_half_m,
                yaw_deg,
                drawn_rev: self.drawn_rev,
            });
        }
        // What moves is drawn over a copy of the kept map.
        if shadow_redrawn || movers || self.movers_shadowed {
            encoder.copy_texture_to_texture(
                self.still_shadow_tex.as_image_copy(),
                self.shadow_tex.as_image_copy(),
                self.shadow_tex.size(),
            );
        }
        if movers {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cdlod mover shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            spass.set_bind_group(0, &scene_bg, &[]);
            self.forest.draw_movers(&mut spass, &forest_bg, &moving, half_width_m, Stage::Shadow);
        }
        self.movers_shadowed = movers;

        // Ground stage 3: light each dab (after the shadow map).
        self.ground.light(&mut encoder, &scene_bg, &gf, self.prof_c(6));

        // What stands on the ground, traced once per dab (things.rs), and kept while nothing it is
        // drawn from changes. A pan keeps it too, but for what comes into view.
        let tracks: &[u8] = bytemuck::cast_slice(&rail.solids[..rail.still]);
        let same_tracks = self.last_tracks == tracks;
        if !same_tracks {
            self.last_tracks = tracks.to_vec();
        }
        let things_key = ThingsKey {
            view: [yaw_deg, pitch_deg, half_width_m, self.season.key()],
            drawn_rev: self.drawn_rev,
            places_rev,
            roads: (roads_on, self.played_roads.len()),
        };
        // Trees that were missing when their strip was drawn show once the window has moved on.
        let cut = trees_cut || self.last_things.as_ref().is_some_and(|(.., cut)| *cut);
        let panned = !ground_anew
            && !(cut && trees_changed)
            && self.last_things.as_ref().is_some_and(|(k, p, _)| *k == things_key && p.px != place.px);
        let since = if still_things && same_tracks && !parts_changed {
            things::Since::Same
        } else if panned {
            things::Since::Panned
        } else {
            things::Since::Changed
        };
        self.last_things = Some((things_key, place, if since == things::Since::Changed { trees_cut } else { cut }));
        let sheets = self.things.follow(device, queue, [out_w, out_h], dab_px(half_width_m, out_w), place, since);
        if sheets.is_none() {
            self.forest.draws_direct(device);
        }
        let draw_things = |pass: &mut wgpu::RenderPass<'_>, bg: &wgpu::BindGroup, onto: Onto| {
            pass.set_bind_group(0, &scene_bg, &[]);
            self.forest.draw(pass, bg, &house_buf, house_count, half_width_m, onto);
            self.forest.draw_rail(pass, bg, &rail_buf, 0..rail_still, onto);
        };
        let traced = sheets.as_deref().unwrap_or_default();
        for (k, sheet) in traced.iter().enumerate() {
            let bg = self.forest.sheet(device, queue, k, sheet);
            // The timer spans all of them.
            let times = render_times(&self.prof, 9).map(|mut t| {
                t.beginning_of_pass_write_index = t.beginning_of_pass_write_index.filter(|_| k == 0);
                t.end_of_pass_write_index = t.end_of_pass_write_index.filter(|_| k + 1 == traced.len());
                t
            });
            let times = times.filter(|_| k == 0 || k + 1 == traced.len());
            if let Some(mut pass) = self.things.begin(&mut encoder, sheet, times) {
                draw_things(&mut pass, &bg, Onto::Atlas);
            }
            self.things.paste(&mut encoder, sheet);
        }
        self.things.mark(&mut encoder, traced, self.prof_r(11));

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
            // Things first: the ground they hide is then never shaded.
            if sheets.is_some() {
                self.things.draw(&mut rpass);
                rpass.set_bind_group(0, &scene_bg, &[]);
            }
            self.ground.draw(&mut rpass, &gf);
            self.ground.draw_plants(&mut rpass, &gf);
            if sheets.is_none() {
                draw_things(&mut rpass, &forest_bg, Onto::Picture);
            }
            self.forest.draw_movers(&mut rpass, &forest_bg, &moving, half_width_m, Stage::Picture);
        }

        // Pass 3: compose the picture from the G-buffer.
        let light_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cdlod light bg"),
            layout: &self.light_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(g_albedo_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(g_norm_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(g_depth_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&self.shadow_view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&self.shadow_samp) },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(self.palette_view.as_ref().expect("load_world uploads the palette")),
                },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(g_dab_view) },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&self.borders.parcel_view) },
                wgpu::BindGroupEntry { binding: 9, resource: self.borders.buf.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureView(self.cover_view.as_ref().expect("load_world uploads the land cover")),
                },
            ],
        });
        self.things.light(&mut encoder, &self.things_light_pipeline, &light_bg, self.prof_r(10));
        {
            let all = self.weather.in_view(half_width_m) || !self.things.lights();
            if all && self.compose.all.is_none() {
                let groups = [&self.light_bgl, self.things.lit_layout()];
                self.compose.all = Some(Compose::pipeline(device, &self.compose.shader, groups, true, true));
            }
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
            lpass.set_pipeline(if let Some(all) = self.compose.all.as_ref().filter(|_| all) {
                all
            } else if hearth[3] >= 0.5 && art_px_m <= 1.0 {
                &self.compose.fire
            } else {
                &self.compose.lean
            });
            lpass.set_bind_group(0, &light_bg, &[]);
            lpass.set_bind_group(1, self.things.lit(), &[]);
            lpass.draw(0..3, 0..1);
            if !all {
                lpass.set_bind_group(0, &scene_bg, &[]);
                lpass.set_bind_group(2, &light_bg, &[]);
                lpass.set_bind_group(3, self.things.lit(), &[]);
                self.forest.draw_movers(&mut lpass, &forest_bg, &moving, half_width_m, Stage::Light);
            }
        }

        let px_m = f64::from(half_width_m) * 2.0 / f64::from(out_w);
        let frame = unknown::Frame {
            uniform: &self.frame_buf,
            depth: g_depth_view,
            dab: g_dab_view,
            palette: self.palette_view.as_ref().expect("load_world uploads the palette"),
            time_s,
            art: dab_px(half_width_m, out_w),
            world_px: [
                f64::from(out_w) * 0.5 - target_world.dot(cam_right.as_dvec3()) / px_m,
                f64::from(out_h) * 0.5 + target_world.dot(cam_up.as_dvec3()) / px_m,
            ],
        };
        self.unknown.draw(device, queue, &mut encoder, &frame, present_view);

        queue.submit([encoder.finish()]);
        view_dump::record_frame(
            self,
            view_dump::CameraRecord {
                target_m: asked_target.to_array(),
                half_width_m,
                yaw_deg,
                pitch_deg,
                out_px: [out_w, out_h],
                time_s,
            },
            target_world,
            origin,
            view_proj,
            eye_dir,
            cam_right,
            cam_up,
            sun,
            (shadow_core_half_m, shadow_half_m, shadow_world, shadow_cell),
            sun_vp,
            (tile_rect, tile_step),
            art_px_m,
            hearth,
            landmark_count,
            house_count,
            [deco_counts[0], deco_counts[1], deco_counts[2]],
            reach.along,
            forest_top_m,
            self.time_override_s.is_some(),
            (tile_rebuilt, shadow_redrawn, trees_changed),
        );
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
        // Tree and part counts, for the snapshot log (CDLOD_COUNTS=1).
        if std::env::var_os("CDLOD_COUNTS").is_some() {
            let counts_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cdlod counts readback"),
                size: 32,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cdlod counts copy"),
            });
            encoder.copy_buffer_to_buffer(&self.forest.part_args_buf, 0, &counts_buf, 16, 16);
            queue.submit([encoder.finish()]);
            let cs = counts_buf.slice(..);
            cs.map_async(wgpu::MapMode::Read, |_| {});
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            if let Ok(d) = cs.get_mapped_range() {
                let v: &[u32] = bytemuck::cast_slice(&d);
                eprintln!("tree parts {}", v[5]);
            }
        }
        let (out, _) = self.read_present(device, queue)?;
        #[cfg(not(target_arch = "wasm32"))]
        self.auto_dump(&out, [w, h]);
        Ok(out)
    }

    /// The last rendered frame's pixels (RGBA8, rows unpadded) and size. Blocks on the GPU,
    /// so native only in practice (the app's view dump, snapshots).
    pub fn read_present(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<(Vec<u8>, [u32; 2]), String> {
        let present_tex = self.present_tex.as_ref().ok_or("present texture missing")?;
        let [w, h] = self.out_size;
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
        Ok((out, [w, h]))
    }

    /// Reads back the ground lattice point store written by the last render.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_ground_lattice(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Option<Vec<ground::LatPointCpu>>, String> {
        self.ground.read_store(device, queue)
    }
}

fn rail_ground_buffer(device: &wgpu::Device, words: &[u32]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("cdlod railway earthworks"),
        contents: bytemuck::cast_slice(words),
        usage: wgpu::BufferUsages::STORAGE,
    })
}

/// The tree sites round the view: the first lattice cell and the side in cells. A square
/// that holds the view's ground footprint at any turn, plus room for trees standing just
/// outside it whose crowns or shadows reach in; it moves in whole steps.
fn tree_window(target_world: DVec3, half_width_m: f32, [out_w, out_h]: [u32; 2], pitch_deg: f32) -> ([i64; 2], u32) {
    // Things are also drawn a little beyond the picture (things.rs).
    let beyond = things::beyond_px([out_w, out_h], dab_px(half_width_m, out_w)) as f64;
    let m = half_width_m as f64 * 2.0 / out_w.max(1) as f64;
    let hw = half_width_m as f64 + beyond * m;
    let hd = (out_h as f64 * 0.5 + beyond) * m / (pitch_deg as f64).to_radians().sin().max(0.2);
    let r = (hw * hw + hd * hd).sqrt() + 150.0;
    let step = TREE_WINDOW_STEP as f64 * FOREST_SPACING_M;
    let side_cells = ((2.0 * r + step) / FOREST_SPACING_M).ceil() as i64;
    let side = (side_cells.div_euclid(TREE_WINDOW_STEP) + 1) * TREE_WINDOW_STEP;
    let side = side.min(TREE_WINDOW_MAX as i64);
    let snap = |v: f64| {
        let c = (v / FOREST_SPACING_M).floor() as i64;
        c.div_euclid(TREE_WINDOW_STEP) * TREE_WINDOW_STEP - side / 2
    };
    ([snap(target_world.x), snap(target_world.z)], side as u32)
}

/// Whether every tree that shows over the ground at `corners` (world m) stands in the window.
fn window_holds(cell0: [i64; 2], side: u32, corners: &[[f32; 2]; 4]) -> bool {
    const ROOM_M: f64 = 60.0; // a tree shows a way off its foot
    corners.iter().all(|c| {
        (0..2).all(|a| {
            let (at, lo) = (f64::from(c[a]), cell0[a] as f64 * FOREST_SPACING_M);
            at - ROOM_M >= lo && at + ROOM_M <= lo + f64::from(side) * FOREST_SPACING_M
        })
    })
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

    /// The strip of ground the view can show: each line of sight reaches from where it can
    /// first meet the ground to where it has passed under it. On steep ground that is a long
    /// way along the view, however close the zoom.
    #[allow(clippy::too_many_arguments)]
    fn ground_reach(
        &self,
        target_world: DVec3,
        eye_dir: Vec3,
        cam_right: Vec3,
        cam_up: Vec3,
        half_width_m: f32,
        out_w: u32,
        out_h: u32,
    ) -> ground::GroundReach {
        let at = target_world.as_vec3();
        let hh = half_width_m * out_h as f32 / out_w.max(1) as f32;
        let toward = glam::Vec2::new(-cam_right.z, cam_right.x);
        let toward = if toward.dot(eye_dir.xz()) < 0.0 { -toward } else { toward }.normalize();
        // Level ground under the screen: all there is to go by off the world's edge.
        let level = hh / eye_dir.y.max(0.2) + 12.0;
        let mut reach = ground::GroundReach {
            at: [at.x, at.z],
            toward_eye: toward.to_array(),
            along: [f32::MAX, f32::MIN],
            half_across: half_width_m,
            margin: 0.25 * half_width_m + 24.0,
        };
        let cell = self.scale.cell_m as f32;
        let (w, h) = (self.world_w_cells, self.world_h_cells);
        if self.elev_cells.len() != w * h || w == 0 {
            reach.along = [-level, level];
            return reach;
        }
        let sample_h = |wx: f32, wz: f32| -> f32 {
            let gx = (wx / cell - 0.5).clamp(0.0, (w - 1) as f32);
            let gz = (wz / cell - 0.5).clamp(0.0, (h - 1) as f32);
            let ix0 = gx.floor() as usize;
            let iz0 = gz.floor() as usize;
            let ix1 = (ix0 + 1).min(w - 1);
            let iz1 = (iz0 + 1).min(h - 1);
            let tx = gx - ix0 as f32;
            let tz = gz - iz0 as f32;
            let e00 = self.elev_cells[iz0 * w + ix0].max(self.sea_level_m);
            let e10 = self.elev_cells[iz0 * w + ix1].max(self.sea_level_m);
            let e01 = self.elev_cells[iz1 * w + ix0].max(self.sea_level_m);
            let e11 = self.elev_cells[iz1 * w + ix1].max(self.sea_level_m);
            let e0 = e00 + (e10 - e00) * tx;
            let e1 = e01 + (e11 - e01) * tx;
            (e0 + (e1 - e0) * tz) * self.scale.relief_scale
        };

        // The heights the finished ground may stand at here: as read from the ground itself.
        // Until that is back (browser: a frame or two), from the world map's: the relief the
        // synthesis adds (crags, tors, gorges; synth.wgsl) grows with the map's slope.
        let band = |wx: f32, wz: f32| -> (f32, f32) {
            if let Some(b) = self.heights.band(wx, wz) {
                return b;
            }
            let g = sample_h(wx, wz);
            let d = cell;
            let gx = sample_h(wx + d, wz) - sample_h(wx - d, wz);
            let gz = sample_h(wx, wz + d) - sample_h(wx, wz - d);
            let steep = ((gx * gx + gz * gz).sqrt() / (2.0 * d) / 0.4).min(1.0);
            (g - 30.0 - 60.0 * steep, g + 45.0 + 95.0 * steep)
        };

        let step_t = (half_width_m * 0.1).clamp(8.0, 60.0);
        let max_t = 2_400.0_f32;
        for sy in [-1.0_f32, -0.5, 0.0, 0.5, 1.0] {
            for sx in [-1.0_f32, -0.5, 0.0, 0.5, 1.0] {
                let p0 = at + cam_right * (sx * half_width_m) + cam_up * (sy * hh);
                // Measured from where the line of sight meets level ground, which from the edges
                // of a wide view is a long way off.
                let mid_t = (at.y - p0.y) / eye_dir.y.max(0.2);
                let mut t = mid_t + max_t;
                let mut above = (p0 + eye_dir * t).y;
                let mut met = false;
                while t >= mid_t - max_t {
                    let p = p0 + eye_dir * t;
                    let (low, high) = band(p.x, p.z);
                    if met && p.y < low {
                        break; // under the ground: nothing further shows
                    }
                    // Does this step of the sight line (from `above` down to here) cross them?
                    if above >= low && p.y <= high {
                        met = true;
                        let a = (p - at).xz().dot(toward);
                        let pad = step_t * eye_dir.xz().length();
                        reach.along = [reach.along[0].min(a - pad), reach.along[1].max(a + pad)];
                    }
                    above = p.y;
                    t -= step_t;
                }
            }
        }
        if reach.along[0] > reach.along[1] {
            reach.along = [-level, level];
        }
        reach.within([self.world_w_cells as f32 * cell, self.world_h_cells as f32 * cell])
    }
}

/// How much wider than the view asks for a shadow map drawn while zooming is, so that it covers
/// the next few frames too.
const ZOOM_SHADOW_ROOM: f32 = 1.18;

/// Half the side of the shadow map's window, in half widths of the view: all the ground on
/// screen lies in it, corners too, whatever the window's shape and the turn.
fn shadow_reach(sun: Vec3, cam_right: Vec3, eye_dir: Vec3, aspect: f32) -> f32 {
    let right = (-sun).cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(-sun).normalize_or(Vec3::Y);
    // Half the view's height, laid along the ground.
    let deep = Vec3::new(eye_dir.x, 0.0, eye_dir.z).normalize_or(Vec3::Z) / (aspect * eye_dir.y.max(0.2));
    let reach = |axis: Vec3| axis.dot(cam_right).abs() + axis.dot(deep).abs();
    (reach(right).max(reach(up)) * 1.01).max(1.45)
}

/// A pipeline of cdlod_light.wgsl that covers the picture.
fn light_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    [light_bgl, group]: [&wgpu::BindGroupLayout; 2],
    label: &str,
    entry: &str,
    constants: &[(&str, f64)],
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(light_bgl), Some(group)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_light"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            targets: &[gbuf_target()],
            compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl Compose {
    fn pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        groups: [&wgpu::BindGroupLayout; 2],
        fire: bool,
        all: bool,
    ) -> wgpu::RenderPipeline {
        let on = |b| f64::from(u8::from(b));
        let label = if all { "cdlod light pipeline" } else if fire { "cdlod light pipeline, fire" } else { "cdlod light pipeline, lean" };
        light_pipeline(device, shader, groups, label, "fs_light", &[("AIR", on(all)), ("FIRE", on(fire)), ("DIRECT", on(all))])
    }
}

/// The compose pass (cdlod_light.wgsl `fs_light`), built for what a frame can hold.
struct Compose {
    /// Clear air, no fire near, things lit in their atlas: most frames.
    lean: wgpu::RenderPipeline,
    fire: wgpu::RenderPipeline,
    /// Weather, and the closest views: made when first wanted, to keep the start short.
    all: Option<wgpu::RenderPipeline>,
    shader: wgpu::ShaderModule,
}

/// The view that the shadow map was last drawn for.
#[derive(Clone, Copy)]
struct KeptShadow {
    target: DVec3,
    half_width_m: f32,
    core_half_m: f32,
    yaw_deg: f32,
    drawn_rev: u32,
}

impl KeptShadow {
    /// Whether the map still does for a view zoomed a little since: it is covered, and the
    /// map's texels are not much coarser than its own would be.
    fn serves(&self, target: DVec3, half_width_m: f32, wants_m: f32, yaw_deg: f32, drawn_rev: u32) -> bool {
        half_width_m >= 0.78 * self.half_width_m
            && f64::from(wants_m) + self.target.distance(target) <= f64::from(self.core_half_m)
            && self.yaw_deg == yaw_deg
            && self.drawn_rev == drawn_rev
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

/// How far off a dab its light looks (art pixels; ground_light.wgsl).
const LIGHT_READS_PX: f32 = 16.0;

/// The ground whose look changes with the settlements, and whose light does: the light of a dab reads
/// the looks round it, and what stands throws a shadow. `margin`, `lean` and `px_m` as for `Deco`.
fn changed_ground(changes: &[settlement::Change], sun: Vec3, margin: f32, lean: f32, px_m: f32) -> (Vec<ground::GroundBox>, Vec<ground::GroundBox>) {
    let mut looks = Vec::new();
    let mut light = Vec::new();
    // (Half as long again, for ground that falls away.)
    let away = -Vec2::new(sun.x, sun.z) / sun.y.max(0.1) * 1.5;
    for c in changes {
        let grown = |r: f32| [c.lo.as_vec2() - r, c.hi.as_vec2() + r];
        let far = c.far_px * SIZE_EXAGGERATION / settlement::HOUSE_SCALE as f32 <= px_m;
        if c.marks || far {
            let [lo, hi] = grown(margin + if far { c.height_m * lean } else { 0.0 });
            looks.push([lo.to_array(), hi.to_array()]);
            let r = LIGHT_READS_PX * px_m;
            light.push([(lo - r).to_array(), (hi + r).to_array()]);
        }
        // Trees make way for marks.
        let high = if c.marks { FOREST_TOP_M } else { c.height_m };
        let [lo, hi] = grown(margin);
        let steps = (away.length() * high / 12.0).ceil().max(1.0);
        light.extend((0..=steps as u32).map(|k| away * high * (k as f32 / steps)).map(|by| [(lo + by).to_array(), (hi + by).to_array()]));
    }
    (looks, light)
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

/// Bedrock per cell, for the tile's fine relief (synth.wgsl `sample_rock`):
/// r hardness 0..1, g soil depth (m), b bedded (0 massive .. 1 layered), a joint spacing (m).
/// What the rock *is* lives here; the relief it makes is the shader's rule.
/// 1 in every cell a stream's line runs through, 0 elsewhere (`valley_share` in synth.wgsl).
fn drain_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    levels: &river_sdf::RiverLevels,
    cell_m: f32,
) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let (w, h) = (world.terrain.width, world.terrain.height);
    let mut px = vec![0u8; w * h];
    for i in levels.cells(world, cell_m) {
        px[i] = 255;
    }
    let tex = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("cdlod drainage"),
            size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &px,
    );
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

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

/// Where people starting near cell `(sx, sy)` settle: the dry cell of most interest (interest
/// maps, after Emilien et al. 2012). They want room to build and till on gentle ground, water
/// at hand, good soil, a little height over the sea, and not to walk far. How much
/// water counts differs from one people to the next (`settlement::water_pull`).
fn snap_dry_hearth_site(
    world: &World,
    scale: &ScaleConfig,
    rivers: &[RiverSegment],
    sx: i64,
    sy: i64,
) -> DVec3 {
    let pull = settlement::water_pull(world.manifest.chosen_seed, sx, sy);
    hearth_site(world, scale, rivers, sx, sy, pull, 0.0, |_, _| true)
}

/// `snap_dry_hearth_site` for a people with a given pull to water, 0 to 1, and to woods (away
/// from them if it is below 0), who look only at
/// cells that are `allowed` (the hearth may lie a little outside, by a stream).
fn hearth_site(
    world: &World,
    scale: &ScaleConfig,
    rivers: &[RiverSegment],
    sx: i64,
    sy: i64,
    pull: f64,
    woods: f32,
    allowed: impl Fn(i64, i64) -> bool,
) -> DVec3 {
    const REACH: i64 = 9;
    const ROOM: i64 = 3;
    let t = &world.terrain;
    let r = REACH + ROOM;
    let channels = settlement::channel_cells(rivers, scale.cell_m, [sx - r, sy - r], [sx + r, sy + r]);
    let dry = |x: i64, y: i64, i: usize| {
        !settlement::open_water(t, i)
            && t.flags[i] & (flags::IS_RIVER | flags::IS_COAST) == 0
            && !channels.contains(&(x, y))
            && t.elevation_m[i] - t.sea_level_m > settlement::BUILD_M as f32
    };
    let interest = |x: i64, y: i64, i: usize| {
        let (mut room, mut n, mut water, mut trees) = (0.0_f32, 0.0_f32, f32::MAX, 0.0_f32);
        for dy in -ROOM..=ROOM {
            for dx in -ROOM..=ROOM {
                n += 1.0;
                let Some(j) = t.index(x + dx, y + dy) else { continue };
                trees += f32::from(t.canopy[j]) / 255.0;
                if dry(x + dx, y + dy, j) {
                    let climb = (t.elevation_m[j] - t.elevation_m[i]).abs();
                    let grade = climb / (scale.cell_m as f32 * ((dx * dx + dy * dy) as f32).sqrt().max(1.0));
                    room += (1.0 - grade / 0.25).max(0.0);
                } else {
                    water = water.min(((dx * dx + dy * dy) as f32).sqrt());
                }
            }
        }
        let far = (((x - sx).pow(2) + (y - sy).pow(2)) as f32).sqrt();
        let over_sea = ((t.elevation_m[i] - t.sea_level_m) / 10.0).clamp(0.0, 1.0);
        3.0 * room / n + 2.2 * pull as f32 / water.max(1.0) + t.moisture[i] + 0.5 * over_sea - 0.15 * far + woods * trees / n
    };
    let best = (-REACH..=REACH)
        .flat_map(|dy| (-REACH..=REACH).map(move |dx| (sx + dx, sy + dy)))
        .filter(|(x, y)| allowed(*x, *y))
        .filter_map(|(x, y)| t.index(x, y).filter(|i| dry(x, y, *i)).map(|i| (x, y, interest(x, y, i))))
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .map_or((sx, sy), |b| (b.0, b.1));
    let near = glam::DVec2::new(best.0 as f64 + 0.5, best.1 as f64 + 0.5) * scale.cell_m;
    let site = settlement::river_site(world, scale.cell_m, rivers, near, pull);
    DVec3::new(site.x, 0.0, site.y)
}

/// Moves `target` (canonical metres) to the nearest position whose view puts every world point at
/// the same place within its screen pixel, and tells where the picture then lies. Orthographic, so
/// a whole-pixel camera move is a whole-pixel image move: panning never resamples the world, nor
/// does the height, which follows the ground (view.rs `settle`).
fn snap_to_pixels(
    target: DVec3,
    yaw_deg: f32,
    pitch_deg: f32,
    half_width_m: f32,
    out_w: u32,
    out_h: u32,
) -> (DVec3, things::Place) {
    let (sy, cy) = (yaw_deg as f64).to_radians().sin_cos();
    let (sp, cp) = (pitch_deg as f64).to_radians().sin_cos();
    let half_h = half_width_m as f64 * out_h as f64 / out_w.max(1) as f64;
    let ax = 2.0 * half_width_m as f64 / out_w.max(1) as f64; // metres per pixel across
    let ay = 2.0 * half_h / out_h.max(1) as f64 / sp.max(0.05); // ground metres per pixel up
    let az = ax / cp.max(0.05); // metres of height per pixel up
    let right = DVec3::new(cy, 0.0, -sy);
    let fwd = DVec3::new(-sy, 0.0, -cy);
    let (r, f) = (target.dot(right), target.dot(fwd));
    let (nr, nf, ny) = ((r / ax).round(), (f / ay).round(), (target.y / az).round());
    let at = target + right * (nr * ax - r) + fwd * (nf * ay - f) + DVec3::Y * (ny * az - target.y);
    let (_, near, far) = config::ortho_depth(half_width_m);
    let into = fwd * cp - DVec3::Y * sp;
    let place = things::Place { px: [nr as i64, -(nf + ny) as i64], depth: at.dot(into) / f64::from(far - near) };
    (at, place)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The corners of the view have shadows too, in a window of any shape and at any turn.
    #[test]
    fn the_shadow_map_covers_the_views_corners() {
        let (b, h) = sun_angles_deg();
        let (b, h) = (b.to_radians(), h.to_radians());
        let sun = Vec3::new(h.cos() * b.sin(), h.sin(), -h.cos() * b.cos()).normalize();
        let half = 300.0;
        let origin = FloatingOrigin::snapped(DVec3::ZERO, 16.0);
        for aspect in [2.4, 1.78, 1.6, 1.33, 1.0, 0.56] {
            for yaw in (0..360).step_by(15) {
                let (view_proj, eye, right, _) = origin.ortho_view_proj(DVec3::ZERO, yaw as f32, 36.0, half, aspect);
                let sun_vp = build_sun_vp(Vec3::ZERO, sun, half * shadow_reach(sun, right, eye, aspect));
                for corner in [[-1.0, -1.0], [-1.0, 1.0], [1.0, -1.0], [1.0, 1.0]] {
                    let near = view_proj.inverse().project_point3(Vec3::new(corner[0], corner[1], 0.5));
                    let ground = near - eye * (near.y / eye.y);
                    let s = sun_vp.project_point3(ground);
                    assert!(s.x.abs() <= 1.0 && s.y.abs() <= 1.0, "aspect {aspect}, yaw {yaw}: {s}");
                }
            }
        }
    }

    /// After snapping, a world point lands at the same place within its pixel whatever the
    /// target.
    #[test]
    fn pixel_snap_is_stable() {
        let (w, h) = (1280_u32, 720_u32);
        let (aw, ah) = (w, h);
        let half_w = 1_700.0_f32;
        let p = DVec3::new(20_123.4, 0.0, 15_876.5);
        let frac = |target: DVec3| {
            let (t, _) = snap_to_pixels(target, 45.0, 36.0, half_w, w, h);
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
                k as f64 * 0.71,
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

    /// The picture moves by as many pixels, and as deep, as `Place` says.
    #[test]
    fn the_picture_lies_where_its_place_says() {
        let (w, h, half_w) = (1280_u32, 720_u32, 900.0_f32);
        let p = DVec3::new(20_123.4, 31.0, 15_876.5);
        for yaw in [0.0_f32, 45.0, 210.0] {
            let seen = |target: DVec3| {
                let (t, place) = snap_to_pixels(target, yaw, 36.0, half_w, w, h);
                let o = FloatingOrigin::snapped(t, 16.0);
                let (vp, ..) = o.ortho_view_proj(t, yaw, 36.0, half_w, w as f32 / h as f32);
                let c = (vp * o.to_local(p).extend(1.0)).as_dvec4();
                ([(c.x + 1.0) * 0.5 * f64::from(w), (1.0 - c.y) * 0.5 * f64::from(h), c.z], place)
            };
            let (a, at_a) = seen(DVec3::new(20_000.0, 12.0, 16_000.0));
            let (b, at_b) = seen(DVec3::new(20_140.0, 95.0, 15_910.0));
            for k in 0..2 {
                let moved = (at_b.px[k] - at_a.px[k]) as f64;
                assert!(moved != 0.0 && (a[k] - b[k] - moved).abs() < 0.02, "yaw {yaw}: {a:?} {b:?}");
            }
            assert!((a[2] - b[2] - (at_b.depth - at_a.depth)).abs() < 1e-6, "yaw {yaw}: {a:?} {b:?}");
        }
    }

    /// The tree window holds the view's footprint at every turn and keeps its cells while
    /// the camera moves within a step.
    #[test]
    fn tree_window_covers_the_view_and_stays_put() {
        for hw in [150.0f32, 1_500.0, 2_800.0] {
            let (_, side) = tree_window(DVec3::ZERO, hw, [1920, 1080], 36.0);
            let hd = hw as f64 / (16.0 / 9.0) / 36f64.to_radians().sin();
            let reach = (hw as f64).hypot(hd);
            for k in 0..400 {
                let t = DVec3::new(30_000.0 + k as f64 * 37.3, 0.0, 51_000.0 - k as f64 * 21.7);
                let (c, s) = tree_window(t, hw, [1920, 1080], 36.0);
                assert_eq!(s, side);
                let span = s as f64 * FOREST_SPACING_M;
                for (v, c0) in [(t.x, c[0]), (t.z, c[1])] {
                    let lo = c0 as f64 * FOREST_SPACING_M;
                    assert!(v - lo > reach && lo + span - v > reach, "view off the window at {v}");
                }
            }
        }
        let a = tree_window(DVec3::new(30_000.0, 0.0, 30_000.0), 1_500.0, [1500, 1000], 36.0);
        let b = tree_window(DVec3::new(30_010.0, 0.0, 29_990.0), 1_500.0, [1500, 1000], 36.0);
        assert_eq!(a, b);
        assert_eq!(tree_share(5.0), 1.0);
        assert_eq!(tree_share(40.0), 0.0);
    }
}

/// Uploads worldgen's land cover (one texel per cell) for `cover.wgsl`:
/// r = canopy | cover << 8, g = species_a | species_b << 8, b = species_mix | stand_age << 8,
/// a = habitat | coldest month << 8 (season.rs `cold_byte`).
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
        texels.push(u16::from(t.habitat[i]) | u16::from(season::cold_byte(t.cold_month_c[i])) << 8);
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
