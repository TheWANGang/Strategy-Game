# ADR 0023: World generation, terrain representation, and the simulation boundary

Status: **Proposed**

Builds on [ADR 0004](../sim/0004-deterministic-sim.md) (deterministic, pure `sim`),
[ADR 0007](../game-design/0007-design-pillars.md) (network of places and routes, low bookkeeping),
[ADR 0019](../game-design/0019-generated-geography.md) (generated, realistic geography stored once),
[ADR 0020](../game-design/0020-ancient-to-modern.md) (ancient to modern),
[ADR 0021](../game-design/0021-length-winning-and-staying-in.md) (open-ended play and staying in), and
[ADR 0022](../game-design/0022-logistics-model.md) (logistics: production, resources, and supply).

## Context

Three constraints pull against each other when turning generated geography into a playable game:

1. **Simulation purity.** `sim` forbids floats, IO, and hashed collections ([ADR 0004](../sim/0004-deterministic-sim.md)), whereas realistic terrain generation (noise, erosion, climate, coastlines) is far simpler and faster with floating-point maths. Because the host generates the world once and stores it ([ADR 0019](../game-design/0019-generated-geography.md)), the generator does not need bit-exact cross-platform reproduction during play.
2. **Playable clarity vs. organic growth.** [ADR 0007](../game-design/0007-design-pillars.md) makes the game a graph of major places and routes to avoid tile-by-tile micromanagement. Fixed, pre-carved provinces (like *Europa Universalis* or *Risk*), however, jump borders in big chunks and stop tiny ancient civilisations from growing organically into empty frontiers.
3. **Player freedom vs. artifacts.** Features like canals ([ADR 0020](../game-design/0020-ancient-to-modern.md)) are much more interesting if players can choose where to dig them rather than clicking only pre-baked icons. Yet letting players edit raw pixels freely produces ugly visual and geographic artifacts (slot canyons over mountains, 1-pixel diagonal leaks, drained lakes, capital moats) and breaks the place-and-route graph.

At the same time, [docs/research/world-generation.md](../../research/world-generation.md) notes that building a believable world is mostly a solved pipeline (coarse shape control, light erosion, rain shadows, biomes), while the real design effort belongs in compiling a good strategy graph and tuning fairness across eras.

## Decision

### 1. World generation lives in its own `worldgen` crate, outside `sim`

- Create a separate `worldgen` crate (to be added to `[workspace.metadata.architecture]` and `ARCHITECTURE.md` once this record is accepted).
- `worldgen` runs only at game start (called by `host`) and in offline tuning tools. It may use floating-point maths and approved third-party noise/math crates without weakening `sim`'s lints.
- `sim` remains pure, float-free, and free of world-generation code.
- A standalone interactive world viewer renders generated worlds and their overlaid graphs so generation can be tuned before building the full game client. It runs in the browser (Rust, `wgpu`, WebGPU), generates worlds there, and lives in `apps/game` (until December 2026 in `worldgen/viewer`; it has grown into the game) (see [ADR 0024](../presentation/0024-rendering-generated-worlds.md)).

### 2. Staged, raster-backed generation

Use a compact 2D raster grid as the geographic source of truth during generation (easier than a mesh alone for erosion, hydrology, wind/rain shadows, and painted pixel rendering), built in stages:

1. **Macro constraints from the preset** (for example *Archipelago*, *Continents*, *Inland sea*, *Frontier* from [ADR 0019](../game-design/0019-generated-geography.md)), so worlds reliably match the intended style instead of rejecting most seeds.
2. **Static fake tectonics + domain-warped noise:** coarse Voronoi plates with assigned drift vectors raise mountain belts, trenches, and island arcs where plates meet, blended with multi-octave noise. Full multi-million-year plate drift simulation is not required.
3. **Hydrology and light erosion:** sea level flooding, depression filling (e.g. Priority-Flood or Planchon-Darboux), light hydraulic erosion, and D8 flow accumulation so rivers carve valleys and always reach the sea or a basin.
4. **Climate, biomes, and deposits:** latitude and elevation temperature, simple prevailing-wind rain shadows, Whittaker-style land cover, and geological resources placed from turn 1 (including late-era coal and oil per [ADR 0020](../game-design/0020-ancient-to-modern.md)).
5. **Graph extraction and validation:** compile places, routes, straits, passes, harbours, and candidate corridors from the raster, then check viability, connectivity, contested choke points, and fairness across eras ([ADR 0019](../game-design/0019-generated-geography.md)). If a world fails, deterministically retry with a derived seed.

### 3. Output is three paired artifacts sharing stable integer IDs

Every generated world compiles down to three linked structures sharing `PlaceId` and `RouteId`:

| Artifact | Consumer | Contents | Mutability & hashing |
|----------|----------|----------|----------------------|
| `SimWorld` | `sim` | Pure-integer graph of places (harbours, river mouths/crossings, fertile plains, passes, straits, sea zones) and routes (sea lanes, rivers, land corridors, capacities, lengths, build/upgrade costs, resource tags). | Initial state input; changes stay small graph edits. |
| `TerrainSummary` | `sim` (read-only) | Compact integer grid (e.g. `256×256`, `elevation: u8` + `terrain_class: u8`, ~128 KB) for deterministic validation, costing, and border reach. | **Immutable.** Hashed once at game start; never copied into per-turn diffs or mutated pixel buffers. |
| `WorldGeometry` | presentation (`web`, `native`) | High-resolution material raster for the 2.5D isometric view (*Noita*-style pixels with material IDs, elevation, and seeded shade noise; significantly larger than today's `512×256`) plus pixel coordinates and polylines for every `PlaceId` and `RouteId`. | Updated locally on clients from small `sim` events (never synced pixel-by-pixel). |

### 4. A 2.5D isometric pixel world with local visual life — not pixel physics in `sim`

- **View and aesthetic:** Render the world as a **2.5D isometric** diorama with **rotation**: terrain has real relief, drawn in a *Noita*-style pixel look (dense material variation, crisp silhouettes) in the spirit of *Wild 'n Chill*-style isometric worlds, with local life such as animated wakes, drifting wind-aligned smoke, creeping winter ice, glowing cities and scarred battlegrounds. Relief makes valleys, ridges, passes and rain shadows readable at a glance.
- **Occlusion:** Relief can hide straits, passes and routes behind high ground. Rotation is the first answer; a **transparency solution** for terrain that hides useful elements (for example fading or cutting away occluding terrain near the cursor or around selected routes) is to be considered later. Height exaggeration is adjustable.
- **No per-pixel simulation in `sim`:** Water ripples, smoke, embers, ice creep, and canal-digging water inflow run locally on each client as presentation effects driven by compact, deterministic `sim` events. The host never sends pixel diffs over WebRTC, and hidden enemy activity (smoke, active digs, fleets) is never sent to players who cannot observe it ([ADR 0007](../game-design/0007-design-pillars.md), pillar 6).
- **Semantic zoom:** Rich pixel detail up close pairs with slightly desaturated terrain, crisp ink borders, elevated/bold route lines, and clear hub/alert badges when zoomed out, preserving legibility ([ADR 0007](../game-design/0007-design-pillars.md), pillar 4).

### 5. Civilisations grow organically by derived reach

- Players still interact primarily with **places and routes**, not individual tiles.
- Every owned hub radiates **reach** across `TerrainSummary` using deterministic integer cost (tie-broken by ID per [ADR 0004](../sim/0004-deterministic-sim.md)): cheap along plains, rivers, and roads; expensive over hills, forests, and deserts; blocked by high peaks.
- Borders therefore **paint organically pixel-by-pixel** along natural terrain. Unclaimed interiors stay genuinely empty in the ancient era and fill in as hubs grow, new outposts are founded, and roads/railways reduce terrain cost ([ADR 0020](../game-design/0020-ancient-to-modern.md)).
- Because territory fill is **derived** from hubs, routes, and `TerrainSummary`, painted borders do not need to be transmitted over the network or saved as pixel arrays.

### 6. Player-drawn infrastructure: sketch, validate, smooth, splice

Freehand player-drawn infrastructure (especially **canals**, and later roads/railways) uses one deterministic **integer-only** pipeline:

1. **Guided freehand sketch:** the player places a few integer waypoints (or drags a stroke simplified to 2–10 waypoints). A live preview runs the same validator as the host, colouring segments by feasibility/cost (cheap lowland, costly hill/lock, blocked peak/unowned/city core) and showing an elevation profile.
2. **Smooth and validate:** snap endpoints to navigable water, rivers, or existing canals; smooth with integer corner-cutting (no floats); reject self-intersections and loops; enforce territorial control, city-core protection, valid water-to-water endpoints, and maximum excavation depth.
3. **Artifact-free carving:** stamp channels with a guaranteed minimum width using integer rounded-capsule `distance²` (no 1-pixel diagonal leaks), flare entrances at coasts, taper a bank/quay cross-section profile, clean up tiny orphan slivers, and **auto-place bridges** where a canal crosses existing land routes.
4. **Automatic lock gates:** across moderate hills, step the channel with lock gates instead of carving impossible vertical slot canyons — and never drain elevated inland lakes into the sea.
5. **Splice into `SimWorld`:** mutable game state stores only the compact accepted command (`BuildCanal { waypoints, ... }`). On completion, `sim` splices a real `RouteId` into the graph (connecting to existing hubs or inserting a junction node), so network supply, resource connections, blockades, forts, and raids ([ADR 0022](../game-design/0022-logistics-model.md)) all work automatically with no special cases. Overlapping simultaneous-turn builds resolve deterministically (merge at a shared junction or reject/refund the conflicting segment).

### 7. Worldgen decides facts; the renderer only decorates

Anything the rules can depend on is generated (or, later, game state) at a fixed resolution and shared by every player. The renderer may add detail below that resolution only as decoration that never contradicts the rules.

- **Generated facts:** elevation, water, rivers (course and flow), climate, materials, resources, and **vegetation density and kind per cell**. Forest affects reach, movement, timber and possibly concealment, so it's a `worldgen` output (in `TerrainSummary` for `sim` and in `WorldGeometry` for presentation), not something each renderer infers from materials. Forest cover then changes during play ([ADR 0025](../game-design/0025-deforestation-and-forestry.md)): `TerrainSummary` keeps the generated starting cover, and `sim` records clearing and replanting as compact game state.
- **The human layer is game state, not terrain:** farmland, settlements and roads come from `sim` and the client's filtered view, not from `worldgen` materials. The one exception is the small amount of farmland that exists at the start where it forms naturally ([ADR 0025](../game-design/0025-deforestation-and-forestry.md)): `worldgen` marks those sites, and they become game state from turn 1. (`MaterialId::FarmlandPlain` is a misnomer to revisit: today it marks fertile plain, not farms.)
- **Ground shape below cell size is a fact, not decoration.** It decides where buildings fit and how troops move, so contours must match between players. The authoritative fine surface comes from shared data (generated once by the host and distributed with the world), possibly with a pre-computed navigation mesh or placement grid derived from it. Renderers draw that surface and may smooth between its samples, but must not add relief that changes what looks buildable or passable.
- **Pure decoration:** individual tree positions and shapes, river meanders within the generated course, ground texture, light, shadow, water effects. It's deterministic from the world seed so everyone sees the same world, but nothing in `sim` reads it.

## Consequences

- **Pure, tiny `sim`:** `sim` stays deterministic, fast to hash, cheap to save in browser IndexedDB ([ADR 0006](../multiplayer/0006-host-disconnect.md)), and light over WebRTC star ([ADR 0003](../net/0003-transport-webrtc-star.md)). `TerrainSummary` is static and hashed once.
- **Fast iteration on worlds:** `worldgen` can use floats, standard noise crates, and headless PNG contact sheets before any game UI exists.
- **Organic growth without micromanagement:** empires expand smoothly along rivers and valleys from ancient pockets to modern continents without asking players to claim tiles manually.
- **Real player freedom on canals** without breaking maps or needing special-case simulation rules.
- **New complexity to manage:**
  - `SimWorld`, `TerrainSummary`, and `WorldGeometry` must keep their `PlaceId`/`RouteId` mappings and polylines strictly in sync.
  - Graph compilation (harbour shelter scoring, strait pinch-point detection, pass routing, route pruning) and multi-era fairness scoring have no off-the-shelf crate and will take tuning by eye and play.
  - Freehand validation/smoothing must be written carefully in integer maths inside `sim` (or a small shared pure helper).
  - Presentation needs clean semantic zoom so dense pixel textures never hide routes or supply warnings, and a way to keep relief from hiding them (rotation now, transparency later).
- **Crates affected once accepted:**
  - Add `worldgen` to `[workspace.metadata.architecture]` in `Cargo.toml` and `ARCHITECTURE.md` (with no dependency on `net`, `protocol`, `lobby`, `host`, or `client`).
  - `host` depends on `worldgen` to generate a game's world at start.
  - `sim` accepts `SimWorld` + read-only `TerrainSummary`.
  - `web` and `native` render `WorldGeometry` with local visual effects.
  - *(No `Cargo.toml` or `ARCHITECTURE.md` changes are made until this ADR is accepted, per [ADR 0001](../process/0001-record-decisions.md).)*

## Alternatives considered

- **Put world generation inside `sim`:** forces erosion, noise, and climate into integer maths even though the host only generates the world once and stores it.
- **Flat top-down 2D painted map** (an earlier version of this record): nothing is ever occluded, but relief, valleys and passes are harder to read, and the world has less charm.
- **Free perspective 3D camera:** most flexible, but occlusion and camera handling get much harder, and readability of the network suffers.
- **Fixed static provinces (*Europa Universalis* / *Risk* style):** clean graph, but borders cannot grow organically; early civilisations feel oversized or cramped.
- **Manual tile claiming (fine hex/square grid):** organic growth, but invites tile-by-tile bookkeeping against [ADR 0007](../game-design/0007-design-pillars.md), pillar 4.
- **Pre-baked canal sites only:** simpler (removes the need for `TerrainSummary` in `sim`), but removes player creativity and surprise engineering choices.
- **True every-pixel cellular automata inside `sim`:** conflicts with WebRTC star bandwidth, per-turn state hashing, browser save sizes, and hidden-information filtering.

## Open questions

1. Exact resolutions for `TerrainSummary` and `WorldGeometry`, and whether world maps wrap horizontally. Worlds will need to be significantly larger than today's `512×256`.
2. Exact algorithms and spacing/pruning rules for harbour shelter scoring, strait detection, mountain pass routing, and keeping the route graph readable.
3. ~~Where the standalone world viewer lives~~ — answered: first `worldgen/viewer`, an interactive browser viewer, which has grown into the game and moved to `apps/game` ([ADR 0024](../presentation/0024-rendering-generated-worlds.md)).
4. Whether players can found new hubs anywhere viable on `TerrainSummary`, or only at extracted candidate sites (bays, river mouths, passes, oases).
5. Canal capacity tiers (e.g. shallow barge canal vs. ocean-ship canal, upgradable across eras) and whether neglected canals require maintenance or silt up.
6. Whether `worldgen` generates a fine polygon mesh internally before rasterising, or stays raster-only throughout.
7. The style of ground shape below cell size (smooth, terraced, stepped) and its resolution, since buildings and movement depend on it; and whether movement uses a pre-computed navigation mesh.
8. Parcels: worldgen outputs small natural areas bounded by rivers, ridges and coasts (`worldgen/FORMAT.md`). The game-state harness grows a dummy region parcel by parcel. Whether reach eventually spreads over parcels or stays organic over `TerrainSummary` (section 5) is open; organic reach is the likely long-term model.
