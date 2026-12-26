# ADR 0024: Rendering generated worlds

Status: **Proposed**. The rendering parts are being superseded by
[ADR 0028](0028-world-representation-and-rendering.md): one art-pixel renderer for every
zoom replaces the blocky-column view described here.

Builds on [ADR 0007](../game-design/0007-design-pillars.md) (readable network, low bookkeeping),
[ADR 0019](../game-design/0019-generated-geography.md) (realistic geography),
[ADR 0020](../game-design/0020-ancient-to-modern.md) (ancient to modern),
[ADR 0022](../game-design/0022-logistics-model.md) (visible supply, blockades, bottlenecks), and
[ADR 0023](../architecture/0023-worldgen-and-sim-boundary.md) (`WorldGeometry` and the `worldgen` boundary).

Exact input schema: [`worldgen/FORMAT.md`](../../../worldgen/FORMAT.md) (on branch `explore/worldgen`).

## Context

The experimental generator in `worldgen/` produces **data only**: no window, no images, no UI.
The first renderer is an interactive **world viewer** for evaluating and tuning generation.
Its rendering engine is meant to grow into the game's renderer.

This record sets the view, the technology, and concrete guidance so the renderer works
against the exported data format and doesn't couple to `worldgen` or `sim` internals.

## Decision

### 1. A 2.5D isometric, pixel-styled view with rotation

- The world is drawn as a **2.5D isometric** diorama: an orthographic camera at a fixed
  downward angle, with **rotation** around the vertical axis, zoom and pan.
- The look is ***Noita*-style pixels**, in the spirit of *Wild 'n Chill*-style isometric
  worlds: terrain built from blocky columns of material, rendered at a reduced internal
  resolution and scaled up with crisp, unsmoothed pixels.
- Relief is real, so valleys, ridges, passes and rain shadows read at a glance. Height
  exaggeration is adjustable.
- **Occlusion:** high ground can hide straits, passes and routes. Rotation is the first
  answer. A **transparency solution** (for example fading or cutting away terrain that
  hides the cursor, selected routes or important places) is to be considered later.

### 2. Technology

- **Rendering:** [`wgpu`](https://crates.io/crates/wgpu), targeting **WebGPU only** in the
  browser for now (no WebGL fallback), and Vulkan, Metal or DirectX natively from the same code.
- **Language:** Rust wherever it performs well, including in the browser via WebAssembly.
  Shaders in WGSL.
- **GPU-driven:** world data is uploaded to the GPU once when a world loads. Geometry is
  built in the vertex shader from that data, and switching views changes a uniform, not
  buffers. The CPU does almost nothing per frame. This is what makes browser rendering
  perform close to native.
- **Debug and tool UI:** `egui` (via `eframe`), which runs in the browser and natively.
  It suits tooling; whether it suits the game's own interface long-term is open. The
  rendering engine is kept independent of `egui`: it draws into its own render target,
  which the UI then displays, so the UI can be replaced without touching the renderer.
- **Generation in the browser:** the viewer runs `worldgen` itself, compiled to
  WebAssembly. To keep [`worldgen/FORMAT.md`](../../../worldgen/FORMAT.md) the real contract,
  the viewer reads generated worlds through the exported format (in memory), never
  through `worldgen`'s internal types.
- **Location:** `apps/game` (first `worldgen/viewer`), a separate crate with its own Cargo workspace, like
  `worldgen`, so the root workspace and CI stay untouched while experimenting.

### 3. Consume the exported files as read-only inputs

Every world provides:
- **`terrain.bin`** (`SGWTERR1`): flat little-endian planar raster (currently `512 × 256`,
  `y = 0` north, row-major `y * width + x`) with `elevation_m`, `water_level_m`,
  `bathymetry_m`, `slope`, `temperature_c`, `moisture`, `wind_x`/`wind_y`, `flow_accum`,
  `flow_dir`, `basin_id`, `plate_id`, `material_id`, `biome_id`, `resource_mask`, `flags`,
  and `shade_seed`.
- **`terrain_summary.bin`** (`SGWSUMM1`): half-resolution integer summary grid, useful for
  debugging what `sim` sees versus what players see.
- **`world.json`**: metadata, `places`, `routes` (with exact pixel polylines `path`),
  `candidate_canals` (with `path` and `elevation_profile_m`), `plates`, `basins`, `starts`,
  `validation`, and `stats`.

Worlds will become significantly larger than `512 × 256`, so the renderer must scale:
per-cell data in GPU buffers, no per-cell CPU work per frame, and room for level of detail.

When `wrap_x` is true, column `width - 1` is adjacent to column `0` for shading,
coastlines, neighbours, panning, and polylines that cross the seam.

### 4. Keep layers separate (never bake everything into one pass)

Dynamic changes must never rebuild the static terrain:

1. **Static terrain (built once on load):**
   - Columns of terrain from `elevation_m`, optionally stepped into terraces for the
     pixel look; water surfaces at `water_level_m`.
   - Base colour from `material_id` (`0..=21`), with deterministic per-pixel variation
     from `shade_seed` (`0..=255`), never random per frame, so nothing shimmers.
   - Lighting from a directional sun on the 2.5D geometry: lit tops, darker sides.
   - Water coloured by `bathymetry_m` (bright turquoise shelves, rich mid-ocean, deep
     indigo abyss), with crisp coastlines and pale foam on the shallow side.
   - Gentle biome blending using `moisture` and `temperature_c`.
   - Rivers wider with `ln(flow_accum)`, flaring into deltas at `IS_ESTUARY`.
2. **Dynamic world state (updated when game state changes):** nation borders and
   territory tint, seasonal sea ice (`SEASONAL_ICE`), infrastructure and scars (roads,
   rails, carved canals, battlegrounds), and fog of war if later records call for it.
3. **Strategic layer:** `routes` along their exact `path` polylines, styled per `RouteKind`
   (sea lane, coastal lane, river, land road, mountain pass, candidate canal); `places`
   with distinct silhouettes per `PlaceKind`, sized by `capacity`; `starts` with their
   era scores in diagnostic mode; and the logistics overlays from
   [ADR 0022](../game-design/0022-logistics-model.md) (supply, blockades, bottlenecks,
   stalled production) on top. In 2.5D, these sit on the terrain surface and must stay
   visible (see occlusion, section 1).
4. **Local animation (later, no network cost):** shoreline waves, sea-lane glint, cloud
   shadows and smoke following `wind_x`/`wind_y`, water flowing into newly opened canals.

### 5. Semantic zoom

- **Zoomed in:** full pixel detail, `shade_seed` grain, fine rivers, lock gates, piers,
  resource flecks.
- **Zoomed out:** calmer terrain contrast, thicker coastlines and borders, stronger route,
  choke-point and alert markers, and fewer fine details, so the logistics network reads at
  a glance ([ADR 0007](../game-design/0007-design-pillars.md), pillar 4).

### 6. Diagnostic views first, to tune `worldgen`

The viewer can switch instantly between views of the same world:
1. **Composite** (the normal view).
2. **Elevation and bathymetry**, with slope.
3. **Tectonic plates** (`plate_id`, with velocity arrows from `plates`).
4. **Climate and rain shadows** (`temperature_c`, `moisture`, wind).
5. **Basins and drainage** (`basin_id`, rivers).
6. **Resources by era** (food, timber, stone, iron; industrial `COAL`; modern `OIL`, including offshore).
7. **Strategic graph** (places, routes by kind, candidate canals with elevation profiles, starts).

### 7. Canals and player-drawn previews

For `candidate_canals` now, and player-drawn canals later
([ADR 0023](../architecture/0023-worldgen-and-sim-boundary.md)):
- Render the cut as a real channel: **water → masonry quay wall → sloped bank → towpath**.
- Show **lock gates** where `elevation_profile_m` steps up above sea level.
- Show an **elevation cross-section** when hovering or previewing a canal.

### 8. Guardrails: what the renderer must not do

- Do **not** run simulation rules, pathfinding authority, or fairness calculations in the
  renderer. Render what `world.json` or `client` supplies.
- Do **not** mutate terrain data as authoritative game state; apply visual edits (canals,
  roads, ice, scars) as separate derived layers so resetting or replaying is trivial.
- Do **not** invent gameplay-relevant facts. Vegetation, ground shape that affects building
  or movement, and the human layer come from shared data
  ([ADR 0023](../architecture/0023-worldgen-and-sim-boundary.md), section 7). Detail below
  cell size is decoration only, deterministic from the world seed.
- Do **not** render hidden enemy information unless it's in the player's filtered view.
- Do **not** let relief permanently hide straits, passes, sea lanes or alerts: the player
  must always have a way to see them (rotation now, transparency later).

## Consequences

- **One engine, web and native:** `wgpu` gives the same rendering code in the browser and on
  the desktop, and world generation runs in the browser too.
- **Fast iteration on worlds:** diagnostic views of every data layer are shader switches,
  so problems in generation show up immediately.
- **Browser support:** WebGPU only means older browsers, and some Linux and Android setups,
  can't run the viewer yet.
- **Separate layers keep updates cheap:** borders, ice, canals and growing cities update
  without touching the static terrain.
- **Occlusion is a real cost of 2.5D**, to be managed with rotation now and transparency later.

## Alternatives considered

- **Flat top-down 2D painted map** (an earlier version of this record): never occludes
  anything, but relief is harder to read and the world has less charm.
- **Free perspective 3D camera:** most flexible, but occlusion and camera handling get much
  harder, and readability suffers.
- **WebGL2 fallback:** reaches more browsers, but restricts GPU features (storage buffers in
  vertex shaders, compute) and adds a second path to test.
- **TypeScript with raw WebGPU:** equally fast on the GPU, but a second language, and no
  shared code with `worldgen` or a native build without extra work.
- **JavaScript engines with scene graphs (for example three.js):** CPU-side overhead per
  object and frame, which is what makes browser rendering slow.
- **Bevy:** a full engine with large WebAssembly downloads and slow builds; more than a
  viewer needs.
- **Render directly inside `worldgen/`:** couples art to terrain maths and pulls windowing
  libraries into the generator.
- **Bake a single static image during generation:** quick, but no rotation, dynamic layers,
  semantic zoom or diagnostic switching.

## Open questions

1. Whether `egui` suits the game's interface long-term, or only tooling.
2. The transparency solution for occluded strategic elements.
3. World size: how much larger than `512 × 256`, and the level-of-detail approach that
   scale needs.
4. Exact colour palette and art direction. A style test (cosy, stylised pixel art: a mesh
   drawn at low resolution, hue-shifted light bands, sun shadows, leaf-card trees, soft
   coloured outlines) is the viewer's default engine; it is on hold while the world data it
   should draw from is settled.
5. Continuous rotation, or snapping to fixed angles (for example every 45° or 90°) to keep
   pixels crisp.
6. Cast shadows from the sun, or only lighting on each face.
7. Generating in a background Web Worker so the interface stays responsive during generation.
