//! The view dumper: everything the renderer needs to draw one frame again, and a replay
//! that draws it and says where it doesn't match.
//!
//! A dump (`*.view.json`) holds
//! - what the world was generated from (`WorldRecipe`) and a fingerprint of the result, so a
//!   replay knows it is looking at the same world;
//! - the camera as asked for, and every value the renderer derived from it for that frame
//!   (`FrameRecord`: pixel-snapped target, floating origin, view and sun matrices, shadow and
//!   tile windows, art pixel, animation time, season, ...);
//! - region and parcel borders, the environment switches the renderer reads, the build and a
//!   hash of the shaders and palette it ran with, and a hash of the picture when there is one.
//!
//! Where dumps come from:
//! - `--cdlod out.ppm ...` writes `out.ppm.view.json` beside the picture;
//! - any headless tool with `VIEW_DUMP_DIR=dir` writes `dir/NNNN.view.json` + `dir/NNNN.png` for
//!   every frame it renders (visual and world evals, sweeps, animations);
//! - the window: F9 or View > Dump view (natively a json + png in `view-dumps/`; in the
//!   browser the json goes to the clipboard and the console).
//!
//! `worldgen-viewer --view-replay dump.view.json [out.png]` regenerates the world, renders the
//! frame cold and compares: world fingerprint, every derived frame value, the picture's hash
//! and, when the original png is beside the dump, its pixels. Anything that differs is a gap:
//! state the frame depends on that the dump doesn't hold (exit code 3).

use std::collections::BTreeMap;

use glam::DVec3;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;

/// Bumped when a field changes meaning; a replay refuses a dump of another version.
pub const DUMP_VERSION: u32 = 1;
pub const DUMP_FORMAT: &str = "worldgen-viewer/view-dump";

/// Environment variables the renderer reads. A replay sets them as the dump recorded them
/// (TREE_SEASON is read once per process, so before anything renders).
pub const RENDER_ENV: &[&str] = &[
    "TREE_SEASON",
    "VIEWER_WEATHER",
    "CDLOD_SUN",
    "CDLOD_NO_TREES",
    "CDLOD_REGIONS",
    "SHOW_PARCELS",
    "RAILWAYS",
    "CITIZENS",
    "WARSHIPS",
    "VILLAGE_DENSITY",
    "VIEWER_SHADER_DIR",
];

/// What a world is generated from: the arguments of `world::generate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldRecipe {
    pub preset: String,
    pub seed: u64,
    pub players: u32,
    /// `world::ROOMS` index.
    pub room: usize,
    pub shape: crate::world::Shape,
}

/// Enough of a generated world to tell whether a replay generated the same one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorldPrint {
    pub width: usize,
    pub height: usize,
    pub wrap_x: bool,
    pub sea_level_m: f32,
    pub generator_version: u32,
    pub chosen_seed: u64,
    pub preset: String,
    pub players: u32,
    pub metres_per_cell: f32,
    /// FNV-1a over elevation, water level and flags of every cell.
    pub terrain_fnv: String,
    pub river_segments: u32,
}

impl WorldPrint {
    pub fn of(world: &World, river_segments: u32) -> Self {
        let t = &world.terrain;
        let m = &world.manifest;
        let mut h = Fnv::new();
        h.bytes(bytemuck::cast_slice(&t.elevation_m));
        h.bytes(bytemuck::cast_slice(&t.water_level_m));
        h.bytes(&t.flags);
        Self {
            width: t.width,
            height: t.height,
            wrap_x: t.wrap_x,
            sea_level_m: t.sea_level_m,
            generator_version: m.generator_version,
            chosen_seed: m.chosen_seed,
            preset: m.params.preset.clone(),
            players: m.params.players,
            metres_per_cell: m.params.metres_per_cell,
            terrain_fnv: h.hex(),
            river_segments,
        }
    }
}

/// Every value the renderer derived for one frame (`render_live`), in the units it used.
/// A replay derives them again and compares, so a change in any of them shows.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FrameRecord {
    // The camera as asked for.
    /// The point looked at, world metres (x east, y up, z south), before pixel snapping.
    pub target_m: [f64; 3],
    pub half_width_m: f32,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    /// Output picture, pixels.
    pub out_px: [u32; 2],

    // Derived.
    /// The target moved to whole screen pixels (what is actually drawn about).
    pub target_snapped_m: [f64; 3],
    pub aspect: f32,
    /// Floating origin subtracted before upload (world metres, 16 m steps).
    pub origin_m: [f64; 3],
    pub focus_local: [f32; 3],
    /// Column-major, floating-origin local space.
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    /// Unit vector from the target toward the eye.
    pub eye_dir: [f32; 3],
    pub cam_right: [f32; 3],
    pub cam_up: [f32; 3],
    /// Eye position, world metres; distance from the target and the clip planes, metres.
    pub eye_m: [f64; 3],
    pub cam_dist_m: f32,
    pub near_m: f32,
    pub far_m: f32,
    /// Metres per screen pixel across, and along the ground up the screen.
    pub m_per_px: [f32; 2],
    pub art_scale_px: u32,
    pub art_px_m: f32,
    pub sun_bearing_deg: f32,
    pub sun_height_deg: f32,
    /// Unit vector toward the sun.
    pub sun_dir: [f32; 3],
    pub shadow_core_half_m: f32,
    pub shadow_half_m: f32,
    pub shadow_centre_m: [f64; 3],
    pub shadow_cell: [f32; 3],
    pub sun_view_proj: [[f32; 4]; 4],
    /// Terrain tile: min x, min z, span x, span z (world metres), and its step.
    pub tile_rect: [f32; 4],
    pub tile_step_m: f32,
    /// Tree lattice window: first cell and side (cells of FOREST_SPACING_M).
    pub tree_cell0: [i64; 2],
    pub tree_side: u32,
    pub tree_share: f32,
    pub forest_top_m: f32,
    /// The ground the view can show: first and last metre along the line of sight from the
    /// target, towards the eye (zeros in dumps from before it was recorded).
    #[serde(default)]
    pub ground_along_m: [f32; 2],
    /// Nearest hearth in view (local metres, w = 1 when there is one).
    pub hearth: [f32; 4],
    pub landmarks: usize,
    pub houses: u32,
    /// Path segments, plots, settlement groups.
    pub deco: [u32; 3],
    /// Animation time the shaders saw, seconds, and whether it was set (else the wall clock).
    pub time_s: f32,
    pub time_fixed: bool,
    /// 0 summer, 1 autumn, 2 winter, 3 spring.
    pub season: i32,
    #[serde(default)]
    pub weather: weather::Weather,
    pub river_count: u32,
    pub world_m: [f64; 2],
    pub sea_level_m: f32,
    pub wrap_x: bool,
}

/// What this frame reused from earlier frames. Not compared by a replay (a cold replay
/// rebuilds everything); kept so a mismatch can be traced to a cache.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FrameHistory {
    /// Frames rendered since the world was loaded, this one included.
    pub frame_index: u64,
    pub tile_rebuilt: bool,
    pub shadow_redrawn: bool,
    pub trees_changed: bool,
    /// The previous frame's camera, for replaying with the same caches warm.
    pub prev: Option<CameraRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraRecord {
    pub target_m: [f64; 3],
    pub half_width_m: f32,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub out_px: [u32; 2],
    pub time_s: f32,
}

/// Region and parcel borders as the renderer was given them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BordersRecord {
    pub selected: Option<u32>,
    /// Parcel under the pointer and what a click would do ("none", "add", "remove").
    pub hover: Option<(u32, String)>,
    pub show_parcels: bool,
    pub ownership_fnv: Option<String>,
    /// Filled when the dump is written from the game state it was drawn from.
    pub regions: Vec<RegionRecord>,
}

/// What the player knew of each cell (fog.rs), and whether its edges had come to rest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FogRecord {
    pub width: usize,
    pub height: usize,
    /// Run lengths along the rows: `<n>u` unknown, `<n>r` remembered, `<n>s` in sight.
    pub cells: String,
    pub at_rest: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionRecord {
    pub id: u32,
    pub label: String,
    pub colour: [u8; 3],
    pub player: u8,
    pub parcels: Vec<u32>,
}

/// The window's view state beyond what the renderer saw (only from the app).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppRecord {
    pub yaw_goal_deg: f32,
    pub grounded: bool,
    pub pixels_per_point: f32,
    /// The cell under the pointer.
    pub hover_cell: Option<(i64, i64)>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildRecord {
    pub crate_version: String,
    pub git: String,
    pub target: String,
    pub debug_assertions: bool,
    /// FNV-1a of each WGSL module the pipelines were built from, and of the palette.
    pub shaders_fnv: Vec<String>,
    pub palette_fnv: String,
    /// True when the shaders differ from the ones built in (VIEWER_SHADER_DIR).
    pub shaders_from_disk: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageRecord {
    /// Beside the dump, when written.
    pub file: Option<String>,
    pub size: [u32; 2],
    /// FNV-1a of the RGBA8 bytes, row by row with no padding.
    pub rgba_fnv: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewDump {
    pub format: String,
    pub version: u32,
    /// Who wrote it: "app", "cdlod", "VIEW_DUMP_DIR", ...
    pub source: String,
    pub unix_time_s: u64,
    pub recipe: Option<WorldRecipe>,
    pub world: WorldPrint,
    pub scale: ScaleRecord,
    pub frame: FrameRecord,
    pub history: FrameHistory,
    pub borders: Option<BordersRecord>,
    /// `None`: no fog.
    #[serde(default)]
    pub fog: Option<FogRecord>,
    pub app: Option<AppRecord>,
    pub env: BTreeMap<String, String>,
    pub constants: BTreeMap<String, f64>,
    pub build: BuildRecord,
    pub image: Option<ImageRecord>,
    /// How to draw it again.
    pub replay: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScaleRecord {
    pub cell_m: f64,
    pub relief_scale: f32,
    pub river_min_half_width_m: f32,
    pub river_max_half_width_m: f32,
    pub river_max_depth_m: f32,
}

impl From<ScaleConfig> for ScaleRecord {
    fn from(s: ScaleConfig) -> Self {
        Self {
            cell_m: s.cell_m,
            relief_scale: s.relief_scale,
            river_min_half_width_m: s.river_min_half_width_m,
            river_max_half_width_m: s.river_max_half_width_m,
            river_max_depth_m: s.river_max_depth_m,
        }
    }
}

impl From<&ScaleRecord> for ScaleConfig {
    fn from(s: &ScaleRecord) -> Self {
        Self {
            cell_m: s.cell_m,
            relief_scale: s.relief_scale,
            river_min_half_width_m: s.river_min_half_width_m,
            river_max_half_width_m: s.river_max_half_width_m,
            river_max_depth_m: s.river_max_depth_m,
        }
    }
}

/// The renderer's dump bookkeeping (one field of `CdlodRenderer`).
#[derive(Debug, Default)]
pub struct DumpState {
    pub recipe: Option<WorldRecipe>,
    pub world: WorldPrint,
    pub last: Option<(FrameRecord, FrameHistory)>,
    pub frames: u64,
    pub borders: Option<BordersRecord>,
    /// Frames written to VIEW_DUMP_DIR so far.
    pub written: u32,
}

/// FNV-1a, 64 bit: small, dependency-free and stable across platforms.
pub struct Fnv(u64);

impl Fnv {
    pub fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    pub fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 ^= u64::from(x);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
    pub fn hex(&self) -> String {
        format!("{:016x}", self.0)
    }
}

pub fn fnv_hex(b: &[u8]) -> String {
    let mut h = Fnv::new();
    h.bytes(b);
    h.hex()
}

fn v3(v: Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn d3(v: DVec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn hover_name(k: borders::HoverKind) -> &'static str {
    match k {
        borders::HoverKind::None => "none",
        borders::HoverKind::Add => "add",
        borders::HoverKind::Remove => "remove",
    }
}

fn hover_kind(s: &str) -> borders::HoverKind {
    match s {
        "add" => borders::HoverKind::Add,
        "remove" => borders::HoverKind::Remove,
        _ => borders::HoverKind::None,
    }
}

/// The renderer's constants a frame depends on (a replay on other code shows them changed).
fn constants() -> BTreeMap<String, f64> {
    [
        ("ART_SCALE", ART_SCALE as f64),
        ("TILE_RES", TILE_RES as f64),
        ("SHADOW_CORE_RES", SHADOW_CORE_RES as f64),
        ("SHADOW_STEP", SHADOW_STEP as f64),
        ("SHADOW_RES", SHADOW_RES as f64),
        ("MAX_RIVER_SEGMENTS", MAX_RIVER_SEGMENTS as f64),
        ("FOREST_SPACING_M", FOREST_SPACING_M),
        ("TREE_WINDOW_MAX", TREE_WINDOW_MAX as f64),
        ("TREE_WINDOW_STEP", TREE_WINDOW_STEP as f64),
        ("MAX_TREE_PARTS", MAX_TREE_PARTS as f64),
        ("FOREST_TOP_M", FOREST_TOP_M as f64),
        ("PROP_SIDE", PROP_SIDE as f64),
        ("TREE_TRUE_SIZE_M", TREE_TRUE_SIZE_M as f64),
        ("SIZE_EXAGGERATION", SIZE_EXAGGERATION as f64),
        ("SMOKE_PUFFS", SMOKE_PUFFS as f64),
        ("HOUSE_SCALE", settlement::HOUSE_SCALE),
        ("SUN_BEARING_DEG", SUN_BEARING_DEG as f64),
        ("SUN_HEIGHT_DEG", SUN_HEIGHT_DEG as f64),
        ("VIEW_PITCH_DEG", crate::view::PITCH_DEG as f64),
        ("VIEW_MIN_HALF_W_M", crate::view::MIN_HALF_W_M as f64),
        ("VIEW_MAX_HALF_W_M", crate::view::MAX_HALF_W_M as f64),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

fn build_record() -> BuildRecord {
    let shaders: Vec<_> = (0..shaders::ALL.len()).map(shaders::source).collect();
    let from_disk = shaders
        .iter()
        .zip(shaders::ALL)
        .any(|(s, built)| s.as_ref() != built);
    #[cfg(not(target_arch = "wasm32"))]
    let palette = std::env::var("VIEWER_SHADER_DIR")
        .ok()
        .and_then(|d| std::fs::read_to_string(std::path::Path::new(&d).join("art/palettes/materials.gpl")).ok())
        .unwrap_or_else(|| palette::MATERIALS_GPL.to_string());
    #[cfg(target_arch = "wasm32")]
    let palette = palette::MATERIALS_GPL.to_string();
    BuildRecord {
        crate_version: env!("CARGO_PKG_VERSION").to_string(),
        git: option_env!("VIEWER_GIT").unwrap_or("unknown").to_string(),
        target: if cfg!(target_arch = "wasm32") { "wasm32" } else { std::env::consts::ARCH }.to_string(),
        debug_assertions: cfg!(debug_assertions),
        shaders_fnv: shaders.iter().map(|s| fnv_hex(s.as_bytes())).collect(),
        palette_fnv: fnv_hex(palette.as_bytes()),
        shaders_from_disk: from_disk,
    }
}

fn render_env() -> BTreeMap<String, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        RENDER_ENV
            .iter()
            .filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v)))
            .collect()
    }
    #[cfg(target_arch = "wasm32")]
    {
        BTreeMap::new()
    }
}

/// The borders as `set_borders` gave them, and the regions behind them when `game` is known.
pub fn borders_record(
    game: Option<&sim::GameState>,
    selected: Option<sim::RegionId>,
    hover: Option<(sim::ParcelId, borders::HoverKind)>,
    show_parcels: bool,
    with_regions: bool,
) -> BordersRecord {
    BordersRecord {
        selected: selected.map(|r| r.0),
        hover: hover.map(|(p, k)| (p.0, hover_name(k).to_string())),
        show_parcels,
        ownership_fnv: game.map(|g| format!("{:016x}", g.ownership_hash())),
        regions: match game {
            Some(g) if with_regions => g
                .regions()
                .map(|(id, r)| RegionRecord {
                    id: id.0,
                    label: r.label.clone(),
                    colour: r.colour.0,
                    player: r.player.0,
                    parcels: g.parcels_of(id).map(|p| p.0).collect(),
                })
                .collect(),
            _ => Vec::new(),
        },
    }
}

/// A game over `world`'s parcels holding the recorded regions: each is founded on its first
/// parcel and grown into the rest through the same actions a player sends.
pub fn rebuild_game(world: &World, regions: &[RegionRecord]) -> sim::GameState {
    let mut game = crate::regions::base_game(world);
    let mut sorted: Vec<&RegionRecord> = regions.iter().collect();
    sorted.sort_by_key(|r| r.id);
    for r in sorted {
        let Some(&first) = r.parcels.first() else { continue };
        let Ok(id) = game.add_region(
            r.label.clone(),
            sim::Colour(r.colour),
            sim::ParcelId(first),
            sim::PlayerId(r.player),
        ) else {
            continue;
        };
        let mut left: Vec<u32> = r.parcels[1..].to_vec();
        // Grow outward until nothing more joins (a region split by shrinking keeps only the
        // part connected to its first parcel; the ownership hash then shows the gap).
        loop {
            let before = left.len();
            left.retain(|&p| match game.grow_into(id, sim::ParcelId(p)) {
                Some(a) => game.apply(sim::PlayerId(r.player), &a).is_err(),
                None => true,
            });
            if left.is_empty() || left.len() == before {
                break;
            }
        }
    }
    game
}

impl CdlodRenderer {
    /// What the world on screen was generated from (tools and the app set it after
    /// `load_world`), so a dump can regenerate it.
    pub fn set_recipe(&mut self, recipe: WorldRecipe) {
        self.dump.recipe = Some(recipe);
    }

    /// The last frame's derived values, if a frame has been drawn since the world loaded.
    pub fn last_frame(&self) -> Option<&FrameRecord> {
        self.dump.last.as_ref().map(|(f, _)| f)
    }

    /// Everything needed to draw the last frame again. `game` fills in the regions behind
    /// the borders; `rgba` (the frame's pixels) records its hash.
    pub fn view_dump(
        &self,
        source: &str,
        game: Option<&sim::GameState>,
        app: Option<AppRecord>,
        image: Option<(&[u8], [u32; 2], Option<String>)>,
    ) -> Option<ViewDump> {
        let (frame, history) = self.dump.last.clone()?;
        let mut borders = self.dump.borders.clone();
        if let (Some(b), Some(g)) = (borders.as_mut(), game) {
            b.regions = borders_record(Some(g), None, None, false, true).regions;
        }
        // Railways are switched while running too (View > Railways): what was drawn counts.
        let mut env = render_env();
        env.remove("RAILWAYS");
        env.remove("CITIZENS");
        if self.citizens_on {
            env.insert("CITIZENS".into(), "1".into());
        }
        if self.railways_on {
            env.insert("RAILWAYS".into(), "1".into());
        }
        let unix_time_s = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Some(ViewDump {
            format: DUMP_FORMAT.to_string(),
            version: DUMP_VERSION,
            source: source.to_string(),
            unix_time_s,
            recipe: self.dump.recipe.clone(),
            world: self.dump.world.clone(),
            scale: self.scale.into(),
            frame,
            history,
            borders,
            fog: self.fog.vision().map(|v| FogRecord {
                width: v.width,
                height: v.height,
                cells: v.to_runs(),
                at_rest: self.fog.at_rest(),
            }),
            app,
            env,
            constants: constants(),
            build: build_record(),
            image: image.map(|(rgba, size, file)| ImageRecord {
                file,
                size,
                rgba_fnv: fnv_hex(rgba),
            }),
            replay: "cargo run --release --no-default-features --manifest-path worldgen/viewer/Cargo.toml -- --view-replay <this file> [out.png]".to_string(),
        })
    }

    /// Notes the borders the renderer was given, for the next dump.
    pub(super) fn note_borders(
        &mut self,
        game: Option<&sim::GameState>,
        selected: Option<sim::RegionId>,
        hover: Option<(sim::ParcelId, borders::HoverKind)>,
        show_parcels: bool,
    ) {
        self.dump.borders = Some(borders_record(game, selected, hover, show_parcels, false));
    }

    /// The headless hook: with VIEW_DUMP_DIR set, every rendered snapshot is written there as
    /// `NNNN.png` with its `NNNN.view.json`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn auto_dump(&mut self, rgba: &[u8], size: [u32; 2]) {
        let Some(dir) = std::env::var_os("VIEW_DUMP_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        let n = self.dump.written;
        self.dump.written += 1;
        let png = format!("{n:04}.png");
        let res = std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .and_then(|_| write_png(&dir.join(&png), size, rgba))
            .and_then(|_| {
                let d = self
                    .view_dump("VIEW_DUMP_DIR", None, None, Some((rgba, size, Some(png.clone()))))
                    .ok_or("no frame")?;
                write_dump(&dir.join(format!("{n:04}.view.json")), &d)
            });
        if let Err(e) = res {
            eprintln!("VIEW_DUMP_DIR: {e}");
        }
    }
}

/// Fills in a frame's record (called at the end of `render_live`).
#[allow(clippy::too_many_arguments)]
pub(super) fn record_frame(
    r: &mut CdlodRenderer,
    asked: CameraRecord,
    target_snapped: DVec3,
    origin: FloatingOrigin,
    view_proj: Mat4,
    eye_dir: Vec3,
    cam_right: Vec3,
    cam_up: Vec3,
    sun: Vec3,
    shadow: (f32, f32, DVec3, [f32; 3]),
    sun_vp: Mat4,
    tile: ([f32; 4], f32),
    art_px_m: f32,
    hearth: [f32; 4],
    landmarks: usize,
    houses: u32,
    deco: [u32; 3],
    ground_along_m: [f32; 2],
    forest_top_m: f32,
    time_fixed: bool,
    caches: (bool, bool, bool),
) {
    let [out_w, out_h] = asked.out_px;
    let aspect = out_w as f32 / out_h.max(1) as f32;
    let (cam_dist_m, near_m, far_m) = config::ortho_depth(asked.half_width_m);
    let focus_local = origin.to_local(target_snapped);
    let eye_local = focus_local + eye_dir * cam_dist_m;
    let eye_m = origin.origin_m + DVec3::new(eye_local.x as f64, eye_local.y as f64, eye_local.z as f64);
    let m_across = 2.0 * asked.half_width_m / out_w.max(1) as f32;
    let m_up = m_across / asked.pitch_deg.to_radians().sin().max(0.05);
    let (tree_cell0, tree_side) = tree_window(target_snapped, asked.half_width_m, aspect, asked.pitch_deg);
    let (ww, wh) = r.world_size_m();
    let frame = FrameRecord {
        target_m: asked.target_m,
        half_width_m: asked.half_width_m,
        yaw_deg: asked.yaw_deg,
        pitch_deg: asked.pitch_deg,
        out_px: asked.out_px,
        target_snapped_m: d3(target_snapped),
        aspect,
        origin_m: d3(origin.origin_m),
        focus_local: v3(focus_local),
        view_proj: view_proj.to_cols_array_2d(),
        inv_view_proj: view_proj.inverse().to_cols_array_2d(),
        eye_dir: v3(eye_dir),
        cam_right: v3(cam_right),
        cam_up: v3(cam_up),
        eye_m: d3(eye_m),
        cam_dist_m,
        near_m,
        far_m,
        m_per_px: [m_across, m_up],
        art_scale_px: super::dab_px(asked.half_width_m, out_w),
        art_px_m,
        sun_bearing_deg: sun_angles_deg().0,
        sun_height_deg: sun_angles_deg().1,
        sun_dir: v3(sun),
        shadow_core_half_m: shadow.0,
        shadow_half_m: shadow.1,
        shadow_centre_m: d3(shadow.2),
        shadow_cell: shadow.3,
        sun_view_proj: sun_vp.to_cols_array_2d(),
        tile_rect: tile.0,
        tile_step_m: tile.1,
        tree_cell0,
        tree_side,
        tree_share: tree_share(art_px_m),
        forest_top_m,
        ground_along_m,
        hearth,
        landmarks,
        houses,
        deco,
        time_s: asked.time_s,
        time_fixed,
        season: season(),
        weather: r.weather,
        river_count: r.river_count,
        world_m: [ww, wh],
        sea_level_m: r.sea_level_m,
        wrap_x: r.wrap_x,
    };
    r.dump.frames += 1;
    let prev = r.dump.last.as_ref().map(|(f, _)| CameraRecord {
        target_m: f.target_m,
        half_width_m: f.half_width_m,
        yaw_deg: f.yaw_deg,
        pitch_deg: f.pitch_deg,
        out_px: f.out_px,
        time_s: f.time_s,
    });
    let history = FrameHistory {
        frame_index: r.dump.frames,
        tile_rebuilt: caches.0,
        shadow_redrawn: caches.1,
        trees_changed: caches.2,
        prev,
    };
    r.dump.last = Some((frame, history));
}

pub fn write_dump(path: &std::path::Path, d: &ViewDump) -> Result<(), String> {
    let s = serde_json::to_string_pretty(d).map_err(|e| e.to_string())?;
    std::fs::write(path, s).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn write_png(path: &std::path::Path, size: [u32; 2], rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size[0], size[1]);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(rgba).map_err(|e| e.to_string())
}

/// An 8-bit RGBA png, or a binary ppm (`--cdlod`'s output) with alpha 255.
#[cfg(not(target_arch = "wasm32"))]
fn read_image(path: &std::path::Path) -> Result<(Vec<u8>, [u32; 2]), String> {
    if path.extension().is_some_and(|e| e == "ppm") {
        let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        // "P6 <w> <h> 255" then RGB bytes.
        let mut fields = Vec::new();
        let mut i = 0;
        while fields.len() < 4 && i < b.len() {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let s = i;
            while i < b.len() && !b[i].is_ascii_whitespace() {
                i += 1;
            }
            fields.push(String::from_utf8_lossy(&b[s..i]).into_owned());
        }
        let num = |k: usize| fields.get(k).and_then(|f| f.parse::<u32>().ok());
        let (Some("P6"), Some(w), Some(h), Some(255)) = (fields.first().map(String::as_str), num(1), num(2), num(3)) else {
            return Err(format!("{}: not a binary 8-bit ppm", path.display()));
        };
        let rgb = b.get(i + 1..i + 1 + (w * h * 3) as usize).ok_or("ppm too short")?;
        let rgba = rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
        return Ok((rgba, [w, h]));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(file));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("png too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(info.buffer_size());
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(format!("{}: not 8-bit RGBA", path.display()));
    }
    Ok((buf, [info.width, info.height]))
}

/// Paths where two JSON values differ, numbers compared to a relative `tol`.
pub fn json_diffs(path: &str, a: &Value, b: &Value, tol: f64, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, va) in x {
                let p = format!("{path}.{k}");
                match y.get(k) {
                    Some(vb) => json_diffs(&p, va, vb, tol, out),
                    None => out.push(format!("{p}: {va} vs (missing)")),
                }
            }
            for (k, vb) in y {
                if !x.contains_key(k) {
                    out.push(format!("{path}.{k}: (missing) vs {vb}"));
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (va, vb)) in x.iter().zip(y).enumerate() {
                json_diffs(&format!("{path}[{i}]"), va, vb, tol, out);
            }
        }
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap_or(f64::NAN), y.as_f64().unwrap_or(f64::NAN));
            if (x - y).abs() > tol * x.abs().max(y.abs()).max(1.0) {
                out.push(format!("{path}: {x} vs {y}"));
            }
        }
        _ if a != b => out.push(format!("{path}: {a} vs {b}")),
        _ => {}
    }
}

/// `worldgen-viewer --view-replay dump.view.json [out.png]`: draw a dumped frame again and
/// report every way it differs. Exit code 3 when there is a gap.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_replay(args: &[String]) -> Result<(), String> {
    let dump_path = std::path::PathBuf::from(args.first().ok_or("usage: --view-replay dump.view.json [out.png]")?);
    let text = std::fs::read_to_string(&dump_path).map_err(|e| format!("{}: {e}", dump_path.display()))?;
    let dump: ViewDump = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", dump_path.display()))?;
    if dump.format != DUMP_FORMAT || dump.version != DUMP_VERSION {
        return Err(format!(
            "{} is {} v{}, this build reads {DUMP_FORMAT} v{DUMP_VERSION}",
            dump_path.display(),
            dump.format,
            dump.version
        ));
    }
    let out = args.get(1).cloned().unwrap_or_else(|| {
        let s = dump_path.to_string_lossy();
        format!("{}.replay.png", s.strip_suffix(".view.json").unwrap_or(&s))
    });
    let mut gaps: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    // The process's environment as the frame saw it. TREE_SEASON is read once, so this goes
    // before anything renders.
    for k in RENDER_ENV {
        // SAFETY: single-threaded here: nothing else has started yet.
        unsafe {
            match dump.env.get(*k) {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }

    let build = build_record();
    if build.git != dump.build.git {
        notes.push(format!("code: dump from {}, replaying on {}", dump.build.git, build.git));
    }
    let mut code = Vec::new();
    json_diffs("constants", &serde_json::to_value(&dump.constants).unwrap(), &serde_json::to_value(constants()).unwrap(), 0.0, &mut code);
    if build.shaders_fnv != dump.build.shaders_fnv {
        code.push(format!("shaders: {:?} vs {:?}", dump.build.shaders_fnv, build.shaders_fnv));
    }
    if build.palette_fnv != dump.build.palette_fnv {
        code.push(format!("palette: {} vs {}", dump.build.palette_fnv, build.palette_fnv));
    }
    if dump.build.shaders_from_disk {
        notes.push("the dump's shaders came from VIEWER_SHADER_DIR; it is set again from the dump".into());
    }

    let recipe = dump.recipe.clone().ok_or(
        "the dump has no world recipe (the tool that wrote it didn't call set_recipe): can't regenerate the world",
    )?;
    let t0 = std::time::Instant::now();
    let world = crate::world::generate(&recipe.preset, recipe.seed, recipe.players, recipe.room, &recipe.shape)
        .map_err(|e| e.to_string())?;
    println!(
        "world {} seed {} room {}: {} ms",
        recipe.preset,
        recipe.seed,
        recipe.room,
        t0.elapsed().as_millis()
    );

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|e| format!("no adapter: {e}"))?;
    println!("adapter: {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("view replay"),
        required_limits: tools::big_buffers(&adapter),
        ..Default::default()
    }))
    .map_err(|e| format!("no device: {e}"))?;

    let mut renderer = CdlodRenderer::new(&device, (&dump.scale).into());
    renderer.load_world(&device, &queue, &world);
    renderer.set_recipe(recipe);
    let mut world_diffs = Vec::new();
    json_diffs(
        "world",
        &serde_json::to_value(&dump.world).unwrap(),
        &serde_json::to_value(&renderer.dump.world).unwrap(),
        0.0,
        &mut world_diffs,
    );
    gaps.extend(world_diffs);

    let game = dump.borders.as_ref().map(|b| {
        let game = if b.regions.is_empty() && dump.env.contains_key("CDLOD_REGIONS") {
            crate::regions::dummy_game(&world).0
        } else {
            rebuild_game(&world, &b.regions)
        };
        let fnv = format!("{:016x}", game.ownership_hash());
        if b.ownership_fnv.as_ref().is_some_and(|h| *h != fnv) {
            gaps.push(format!(
                "borders: ownership {} vs {fnv} (regions {})",
                b.ownership_fnv.as_deref().unwrap_or("-"),
                if b.regions.is_empty() { "not recorded" } else { "rebuilt" }
            ));
        }
        game
    });
    if let Some(b) = &dump.borders {
        renderer.set_borders(
            &queue,
            game.as_ref(),
            b.selected.map(sim::RegionId),
            b.hover.as_ref().map(|(p, k)| (sim::ParcelId(*p), hover_kind(k))),
            b.show_parcels,
        );
    }

    if let Some(r) = &dump.fog {
        let v = fog::Vision::from_runs(r.width, r.height, &r.cells).ok_or("the dump's fog cells don't fill its map")?;
        renderer.set_vision(&device, Some(&v));
        if !r.at_rest {
            gaps.push("fog: its edges were still rolling back; replayed at rest".into());
        }
    }

    let f = &dump.frame;
    let target = DVec3::from_array(f.target_m);
    renderer.time_override_s = Some(f.time_s);
    renderer.weather = f.weather;
    if !f.time_fixed {
        notes.push(format!(
            "the original frame ran on the wall clock; replayed at its recorded time {:.4} s",
            f.time_s
        ));
    }
    let rgba = renderer.render_snapshot(&device, &queue, target, f.half_width_m, f.yaw_deg, f.pitch_deg, f.out_px[0], f.out_px[1])?;
    let mut again = renderer.last_frame().cloned().ok_or("no frame recorded")?;
    // The replay fixes the time by design; compare everything else.
    again.time_fixed = f.time_fixed;
    let mut frame_diffs = Vec::new();
    json_diffs("frame", &serde_json::to_value(f).unwrap(), &serde_json::to_value(&again).unwrap(), 1e-6, &mut frame_diffs);
    gaps.extend(frame_diffs);

    // The ground lattice behind the frame, one point a row, for measuring what was drawn.
    if let Ok(csv) = std::env::var("VIEW_LATTICE") {
        if let Some(pts) = renderer.read_ground_lattice(&device, &queue)? {
            let mut text = String::from("x_m,z_m,bed_m,water_m,bank_m,moist,flow_x,flow_z,bank_feat,white\n");
            for p in pts.iter().filter(|p| p.key[3] != 0) {
                let sp = f32::from_bits(p.key[2] as u32);
                text += &format!(
                    "{},{},{},{},{},{},{},{},{},{}\n",
                    p.key[0] as f32 * sp, p.key[1] as f32 * sp,
                    p.f0[0], p.f0[1], p.f0[2], p.f0[3], p.f1[0], p.f1[1], p.f1[2], p.f1[3]
                );
            }
            std::fs::write(&csv, text).map_err(|e| format!("{csv}: {e}"))?;
            println!("wrote the ground lattice to {csv}");
        }
    }

    let size = [f.out_px[0].max(64), f.out_px[1].max(64)];
    write_png(std::path::Path::new(&out), size, &rgba)?;
    println!("wrote {out}");
    if let Some(img) = &dump.image {
        let fnv = fnv_hex(&rgba);
        if fnv == img.rgba_fnv {
            println!("picture: identical ({fnv})");
        } else {
            let mut msg = format!("picture: {} vs {fnv}", img.rgba_fnv);
            let orig = img.file.as_ref().map(|f| dump_path.parent().unwrap_or(std::path::Path::new(".")).join(f));
            match orig.as_deref().map(read_image) {
                Some(Ok((o, osize))) if osize == size => {
                    let (mut n, mut max) = (0usize, 0u8);
                    let mut diff = vec![0u8; o.len()];
                    for (i, (a, b)) in o.chunks_exact(4).zip(rgba.chunks_exact(4)).enumerate() {
                        let d = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
                        if d > 0 {
                            n += 1;
                            max = max.max(d);
                        }
                        let v = (d as u32 * 8).min(255) as u8;
                        diff[i * 4..i * 4 + 4].copy_from_slice(&[v, v, v, 255]);
                    }
                    let diff_path = format!("{}.diff.png", out.strip_suffix(".png").unwrap_or(&out));
                    write_png(std::path::Path::new(&diff_path), size, &diff)?;
                    msg += &format!(
                        "; {n} of {} pixels differ ({:.3}%), by up to {max}; diff x8 in {diff_path}",
                        size[0] * size[1],
                        100.0 * n as f64 / (size[0] * size[1]) as f64
                    );
                }
                Some(Ok((_, osize))) => msg += &format!("; original is {osize:?}, replay {size:?}"),
                Some(Err(e)) => msg += &format!("; original unreadable: {e}"),
                None => {}
            }
            gaps.push(msg);
        }
    } else {
        notes.push("the dump holds no picture hash; only the frame values were compared".into());
    }

    for n in &notes {
        println!("note: {n}");
    }
    if !code.is_empty() {
        println!("code differs from the dump's (expected gaps if the picture differs):");
        for c in &code {
            println!("  {c}");
        }
    }
    if gaps.is_empty() {
        println!("REPRODUCED: every recorded value and the picture match");
        Ok(())
    } else {
        println!("GAP: {} difference(s) the dump doesn't explain:", gaps.len());
        for g in &gaps {
            println!("  {g}");
        }
        std::process::exit(3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_diffs_finds_changed_numbers_and_strings() {
        let a = serde_json::json!({"x": 1.0, "v": [1.0, 2.0], "s": "a", "only_a": 1});
        let b = serde_json::json!({"x": 1.0 + 1e-9, "v": [1.0, 2.5], "s": "b"});
        let mut d = Vec::new();
        json_diffs("f", &a, &b, 1e-6, &mut d);
        assert_eq!(d.len(), 3, "{d:?}");
        assert!(d.iter().any(|l| l.starts_with("f.v[1]")));
        assert!(d.iter().any(|l| l.starts_with("f.s")));
        assert!(d.iter().any(|l| l.starts_with("f.only_a")));
    }

    /// Regions recorded from a game rebuild to the same ownership.
    #[test]
    fn rebuilt_game_has_the_same_owners() {
        let w = crate::world::generate("continents", 7, 4, 1, &crate::world::Shape::default()).unwrap();
        let (game, sel) = crate::regions::dummy_game(&w);
        let rec = borders_record(Some(&game), sel, None, false, true);
        assert!(!rec.regions.is_empty());
        let again = rebuild_game(&w, &rec.regions);
        assert_eq!(again.ownership_hash(), game.ownership_hash());
    }

    /// A dump survives a JSON round trip unchanged.
    #[test]
    fn frame_record_round_trips() {
        let f = FrameRecord { target_m: [1.5, 2.25, 3.125], time_s: 0.1, season: 2, ..Default::default() };
        let v = serde_json::to_value(&f).unwrap();
        let back: FrameRecord = serde_json::from_value(v.clone()).unwrap();
        let mut d = Vec::new();
        json_diffs("frame", &v, &serde_json::to_value(&back).unwrap(), 0.0, &mut d);
        assert!(d.is_empty(), "{d:?}");
    }
}
