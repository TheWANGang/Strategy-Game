# ADR 0013: Rendering generated worlds (guidance)

Status: **Proposed**

Builds on [ADR 0007](../game-design/0007-design-pillars.md) (readable network, low bookkeeping),
[ADR 0008](../game-design/0008-generated-geography.md) (realistic geography),
[ADR 0009](../game-design/0009-ancient-to-modern.md) (ancient to modern),
[ADR 0011](../game-design/0011-logistics-model.md) (visible supply, blockades, bottlenecks), and
[ADR 0012](../architecture/0012-worldgen-and-sim-boundary.md) (`WorldGeometry` and the `worldgen` boundary).

Exact input schema: [`worldgen/FORMAT.md`](../../../worldgen/FORMAT.md) (on branch `explore/worldgen`).

## Context

The experimental generator in `worldgen/` produces **data only** — no window, no images, no UI.
A later pass will build the first renderer (starting with static/contact-sheet inspection,
then interactive zoomable map rendering for `web` and `native`).

This record captures concrete guidance so the rendering pass works directly against the
exported data format, hits the *Noita*-style painted 2D look without cluttering strategic
clarity, and avoids coupling rendering to `worldgen` or `sim` internals.

## Decision

### 1. Consume the three exported files as read-only inputs

Every world directory provides:
- **`terrain.bin`** (`SGWTERR1`): flat little-endian planar raster (default `512 × 256`,
  `y = 0` north, row-major `y * width + x`) with `elevation_m`, `water_level_m`,
  `bathymetry_m`, `slope`, `temperature_c`, `moisture`, `wind_x`/`wind_y`, `flow_accum`,
  `flow_dir`, `basin_id`, `plate_id`, `material_id`, `biome_id`, `resource_mask`, `flags`,
  and `shade_seed`.
- **`terrain_summary.bin`** (`SGWSUMM1`): half-resolution integer summary grid (default
  `256 × 128`, ~128 KB) — useful for debugging what `sim` sees versus what players see.
- **`world.json`**: metadata, `places`, `routes` (with exact pixel polylines `path`),
  `candidate_canals` (with `path` and `elevation_profile_m`), `plates`, `basins`, `starts`,
  `validation`, and `stats`.

When `wrap_x` is true, treat column `width - 1` as adjacent to column `0` when shading,
drawing coastlines, panning the camera, and splitting polylines that cross the seam.

### 2. Use a four-layer rendering stack (never bake everything into one pass)

Keep layers separate so dynamic changes never rebuild the static terrain texture:

1. **Static base terrain texture (baked once on load):**
   - Base painterly colour from `material_id` (`0..=21`).
   - Deterministic per-pixel value/grain variation using `shade_seed` (`0..=255`) — never
     random per frame, so panning/zooming never shimmers.
   - Subtle NW directional hillshade computed from `elevation_m` and `slope` (stronger on
     hills/mountains, very soft on plains) so valleys, ridges, and mountain passes read
     immediately without 3D occlusion.
   - Bathymetry gradient from `bathymetry_m` (bright turquoise shelves → rich mid-ocean →
     deep indigo abyssal basins), with a crisp dark-ink coastline on `IS_COAST` edges and
     soft pale foam pixels on the shallow side.
   - Gentle biome blending: nudge grass/steppe/forest/desert shades slightly using
     continuous `moisture` and `temperature_c` so transitions look painted, not hard-stepped.
   - Rivers drawn thicker with `ln(flow_accum)` (thin highland streams → wide navigable
     lowland rivers → flared deltas using `IS_ESTUARY`), blended smoothly against
     `Alluvium` banks.
2. **Dynamic world-state overlay texture (re-uploaded when game state changes):**
   - **Nation borders & territory tint** (derived fill over `terrain_summary` / terrain cost):
     semi-transparent fill + crisp darker outer ink border so terrain texture still breathes
     underneath.
   - **Seasonal sea ice** driven by the `SEASONAL_ICE` flag bit and current season.
   - **Scars & infrastructure stamps:** cleared farmland, dirt roads → stone roads → rails,
     **carved canals** (with quay walls, sloped cut banks, lock-gate bars, and auto-bridges
     where crossing land routes), scorched battlegrounds.
   - **Fog of war** (if enabled by later game-design ADRs): muted parchment/ink tint over
     unexplored pixels rather than flat black.
3. **Crisp vector / icon strategic layer (resolution-independent):**
   - `routes` drawn along their exact `path` polylines with distinct styles per `RouteKind`:
     - `SeaLane`: subtle dashed line
     - `CoastalLane`: tighter dotted coastal curve
     - `River`: gentle chevron/highlight hugging the waterway
     - `LandRoad`: thin warm-earth/slate line
     - `MountainPass`: notched/ticked pass marker line
     - `CandidateCanal`: high-contrast cyan dashed cut (diagnostic/preview mode)
   - `places` with distinct minimal silhouettes per `PlaceKind` (`Harbour`, `RiverMouth`,
     `InlandHub`, `Strait`, `Pass`, `SeaZone`), scaling radius slightly with `capacity`.
   - `starts` highlighted clearly in diagnostic mode, with tooltip/label metrics for
     `early_score`, `industrial_score`, and `modern_score`.
   - Logistics overlays per [ADR 0011](../game-design/0011-logistics-model.md): supply lines,
     blockaded routes, bottlenecks, and stalled production alerts must sit cleanly on top.
4. **Local client-side animation layer (optional later, zero network cost):**
   - Animated shoreline waves and sea-lane glint.
   - Drifting cloud shadows and port/battle smoke aligned directly to exported
     `wind_x` / `wind_y`.
   - Water inflow particles when a carved canal opens.

### 3. Semantic zoom: rich pixels up close, clean atlas from afar

*Noita*-style pixel density can look noisy when zoomed out. Blend styling continuously with
zoom level:
- **Zoomed in:** full crisp pixel-material texture (nearest-neighbor or sharp pixel scaling),
  `shade_seed` grain, fine rivers, lock gates, tiny harbour piers, subtle resource flecks.
- **Zoomed out:** lightly smooth/desaturate terrain contrast, thicken ink coastlines and
  border outlines, boost route/choke-point/alert icon contrast, and suppress noisy fine
  resource dots so the logistics network reads at a glance ([ADR 0007](../game-design/0007-design-pillars.md), pillar 4).

### 4. Build diagnostic layers first to tune `worldgen`

Before building full game art or UI, the first renderer should support exporting or toggling
these diagnostic views over the exact same files (contact sheets of all 4 presets are ideal):
1. **Painterly composite** (base terrain + hillshade + rivers + coasts).
2. **Elevation & bathymetry** (grayscale/hypsometric ramp + `slope` check).
3. **Tectonic plates** (`plate_id` colours + velocity arrows from `plates` in `world.json`).
4. **Climate & rain shadows** (`temperature_c`, `moisture`, and `wind_x`/`wind_y` arrows).
5. **Basins & drainage** (`basin_id` colours + ocean vs. inland sea vs. lakes + rivers).
6. **Resources by era** (Ancient food/timber/stone/iron vs. Industrial `COAL` vs. Modern `OIL`, including offshore coastal shelf oil).
7. **Strategic graph overlay** (places, routes by kind, `candidate_canals` with elevation cross-sections, `starts`).

### 5. Handling the `wrap_x` seam cleanly

When `wrap_x` is true:
- Compute hillshade, coastline edge detection, and blur kernels modulo `width` along X.
- Split any `Route.path` or `CandidateCanal.path` segment where `|x1 - x0| > width / 2` so
  a single line never streaks horizontally across the whole screen.
- For interactive cameras, allow seamless horizontal scrolling by drawing wrapped copies or
  wrapping UV coordinates in the shader.

### 6. Canals & player-drawn previews

For `candidate_canals` (now) and freehand player-drawn canals ([ADR 0012](../architecture/0012-worldgen-and-sim-boundary.md), later):
- Render the cut cross-section intentionally: **water channel → masonry quay wall → sloped cut
  bank → towpath**, never flat blue rectangles punched into terrain.
- Show **lock gates** as crisp transverse bars where `elevation_profile_m` crosses steps
  above sea level.
- Display a compact **elevation cross-section strip** when hovering/previewing a canal so
  players immediately understand why low routes are cheap and hill crossings need locks.

### 7. Guardrails: what the renderer must not do

- Do **not** run simulation rules, pathfinding authority, or fairness calculations in the
  renderer. Render what `world.json`/`client` supplies.
- Do **not** mutate `terrain.bin` in place as the authoritative game state; apply visual
  edits (canals, roads, ice, scars) as a separate overlay/derived buffer so resetting or
  replaying events is trivial.
- Do **not** render hidden enemy information (enemy smoke, unspotted fleets, secret canal
  construction) unless present in the player's filtered view.
- Do **not** re-introduce tall 3D geometry that hides straits, passes, or sea lanes.

## Consequences

- **Fast start for the rendering pass:** the next agent can load `terrain.bin` and
  `world.json` immediately using `worldgen/FORMAT.md` without touching `worldgen/`.
- **Cheap multi-era scaling:** keeping base terrain separate from dynamic overlays means
  seasonal ice, growing cities, carved canals, and nation borders all update via small 2D
  texture writes — fast in both WASM and native.
- **Better feedback loop on `worldgen`:** diagnostic contact sheets will quickly reveal
  any ugly coastlines, misplaced straits, noisy passes, or lopsided resource clusters so we
  can tune `worldgen/` before locking in ADR 0012.

## Alternatives considered

- **Render directly inside `worldgen/`:** couples tuning art/palettes to terrain math and
  pulls windowing/image libraries into the generator.
- **Bake a single static PNG during generation:** quick for previews, but cannot support
  dynamic borders, seasonal ice, semantic zoom, canal carving, or fog of war.
- **3D voxel/heightfield mesh renderer:** adds chunk meshing complexity in WASM and risks
  occluding choke points behind tall peaks.

## Open questions

1. Rendering technology for interactive preview and final `web`/`native` apps (e.g. `wgpu`,
   `macroquad`, `egui`, or Bevy — tracked in [presentation/README.md](README.md)).
2. Exact colour palette / gouache-vs-ink-atlas art direction, once diagnostic composites are
   viewed side by side.
3. Whether `worldgen` should stay at `512 × 256` or generate a higher-resolution painterly
   map (`1024 × 512`) while keeping `terrain_summary.bin` at `256 × 128`.
4. Whether to render **subtle relief shadows** on mountains (cast shadows from NW sun) or
   keep strictly local slope hillshading for maximum route readability.
