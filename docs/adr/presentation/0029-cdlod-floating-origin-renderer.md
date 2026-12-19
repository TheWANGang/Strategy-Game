# ADR 0029: CDLOD, floating origin, and unified SDF terrain pipeline

Status: **Proposed**

Builds on [ADR 0023](../architecture/0023-worldgen-and-sim-boundary.md) (`worldgen` boundary),
[ADR 0024](0024-rendering-generated-worlds.md) (rendering generated worlds), and
[ADR 0028](0028-world-representation-and-rendering.md) (art pixels, volumetric pixel style,
hue-shifted ramps). Informed by [multi-scale rendering research](../../research/rendering-and-multiscale-worlds.md).

Refines and supersedes the **single detail-chunk terrain architecture** in ADR 0028
sections 2 and 6.

## Context

The unified `close/` renderer proved that one `wgpu` engine and art-pixel style can span
hamlet to continent, but it sits on structural compromises that block further quality and
performance:

1. **One hard-coded detail chunk:** only one region gets fine detail (`chunk_ground`,
   `in_chunk_cover`). Every other valley drops back onto a smeared 100 m B-spline grid with
   per-vertex 10-octave noise.
2. **Competing terrain/water truths:** the coarse grid, the B-spline field, floating
   Catmull-Rom river ribbons, the hamlet chunk, and CPU `field.rs` disagree slightly —
   producing seams, floating ribbons, and endless edge-case patches.
3. **No floating origin:** plain `f32` coordinates anchored to one corner degrade at larger
   scales and invite shadow/noise crawl.
4. **Redundant GPU work:** vertex and fragment shaders repeatedly evaluate 4×4 B-splines and
   noise octaves instead of sampling cached GPU terrain tiles.
5. **Tangled boundaries:** world data, appearance, and layout logic sit together.

## Decision

### 1. Canonical coordinates and a snapped camera-relative floating origin

- World truth lives in **canonical `f64` (or integer metre) coordinates** on CPU.
- Every frame, compute `origin = snap(camera_target)` and subtract it before uploading
  positions to the GPU. The GPU only ever operates on small local `f32` coordinates,
  eliminating jitter, shadow crawl, and shimmering grain at every zoom level.
- World-anchored pixel patterns (strata, soil grain, foam) hash **canonical integer cell IDs**
  derived from `origin + local_pos`.

### 2. Strict three-layer boundary

| Layer | Owns | Does *not* know about |
|-------|------|-----------------------|
| **1. World Truth** (`worldgen` / `sim`) | Immutable macro world (elevation, basins, rivers, climate, resources) + sparse runtime edits (cleared forest, roads, canals, floods) | Shaders, colours, camera, LOD, pixels |
| **2. Render World** (`cdlod` / tile cache) | `ScaleConfig`, floating origin, CDLOD quadtree, WGSL compute terrain/water/river-SDF tile cache, deterministic GPU scatter | Gameplay rules, UI, village logic |
| **3. Art-Pixel Pipeline** (`render_passes`) | Tight cached shadow map → clean G-buffer (albedo, normal, material tag, depth) → **single** hue-shifted lighting pass + contact AO → depth-based water & aerial haze → selective edge-outline post | Worldgen algorithms, simulation state |

### 3. CDLOD quadtree + compute-synthesized GPU tile cache

- **Geometry:** Use **Filip Strugar's CDLOD** — a **single static regular grid mesh**
  instanced across visible quadtree nodes.
  - Distance-based vertex-shader morphing smoothly collapses odd vertices toward even
    neighbours near each node's outer boundary: **no T-junctions, no skirts, no stitching
    strips, and zero dynamic vertex-buffer rebuilds**.
  - Native per-node AABB frustum culling and seamless support for multiple cameras (shadow
    cascades, reflections, diagnostics).
- **Terrain data:** Synthesize terrain tiles lazily on the GPU via a **WGSL compute shader**
  (`@workgroup_size(16, 16, 1)`), cached in an LRU atlas and recomputed **only** when a tile
  enters view or is dirtied by a runtime edit.

### 4. One source of truth: SDF-carved rivers, coasts, and canals

- Export rivers (and future player-drawn canals) as compact polyline segments in a GPU
  storage buffer.
- During compute tile synthesis, evaluate segment signed distance fields (`sdSegment`,
  blended at confluences with polynomial smooth-min `smin`) and write all derived fields
  into the **same cached tile texture**:
  - `bed_height` (metres)
  - `water_surface` (metres, or sentinel when dry)
  - `signed_bank_dist` (metres: negative inside channel, positive on dry land)
  - `material_hint` / `moisture`
- Terrain vertices, water depth/foam, wet darkened banks, riparian greening, and future
  bridges/trees all sample **that exact same tile**.

### 5. Explicit `ScaleConfig` (no buried magic factors)

- Cell ground size, vertical relief curve, river width curve, and foliage scale live in one
  small `ScaleConfig` struct shared by CPU quadtree bounds and GPU synthesis uniforms —
  making scale experiments trivial without rewriting shaders or worldgen.

### 6. Art-pixel discipline & WebGPU budget

- **Single quantization step:** hue-shifted ramps (cool violet-blue shadows, warm cream
  highlights) happen in **one** lighting pass. No double/triple-quantization and no random
  per-pixel speckle.
- **Structured materiality:** variation encodes geology and moisture (strata, damp rims,
  riparian greens, scree skirts) rather than uniform noise.
- **WebGPU limits from day 1:** keep storage buffers partitioned under the **128 MB**
  guaranteed minimum, workgroup shared memory ≤ **16 KB**, and **4-tap** (or 1-tap) shadows
  for banded cel shading.

## Consequences

- **Every valley in the world gets identical detail**, with constant, predictable frame cost
  and zero single-chunk seams.
- **Floating-ribbon river bugs disappear** because bed, bank, and water share one SDF field.
- **Safer future iteration:** villages, bridges, units, and UI can mount cleanly onto Layer 1
  and Layer 2 once terrain/water/forest look genuinely beautiful across every zoom.
- **Initial migration cost:** the new `worldgen/viewer/src/cdlod/` vertical slice runs
  alongside `close/` (via `--cdlod`) until it beats `close/` visually at every zoom, after
  which `close/` can be retired cleanly.

## Alternatives considered

- **Continue patching `close/`:** leaves the single-chunk hack, dual truths, and B-spline
  recomputation in place.
- **Classic Losasso-Hoppe geometry clipmaps:** tightly locked to one camera, harder for
  shadow cascades/reflections, and requires finicky toroidal shifting + L-strip stitching.
- **Monolithic pre-baked high-res heightmap:** exceeds WebGPU mobile/laptop storage limits
  and slows world generation.
