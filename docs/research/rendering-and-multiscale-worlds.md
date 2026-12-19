# Multi-scale rendering, art-pixel discipline, and WebGPU optimization

Notes synthesizing existing engines, papers, and rendering techniques relevant to building
one seamless, high-fidelity-yet-pixelated world from close-up ground views out to continents
on `wgpu` / WebGPU.

## Sources reviewed

- **Kitten Space Agency / BRUTAL framework** (RocketWerkz / Ahwoo) — double-precision
  canonical coordinates, camera-relative floating origin, zero-allocation GPU-first design,
  low-level Vulkan control.
- **Filip Strugar, CDLOD** (*Continuous Distance-Dependent Level of Detail for Rendering
  Heightmaps*) — quadtree of one static grid mesh, distance-based vertex-shader morphing,
  no skirts/stitching/T-junctions, native frustum culling and multi-camera support.
- **Losasso & Hoppe (SIGGRAPH 2004) / Asirvatham & Hoppe (*GPU Gems 2*, Ch. 2), Geometry
  Clipmaps** — nested concentric rings, toroidal incremental texture updates, geomorphing.
- **Project Shadowglass** (Dominick John / Starhelm Studios) — conventional 3D geometry
  rendered through a pixel-stabilized dynamic-lighting pipeline without sub-pixel crawl.
- **t3ssel8r** (3D pixel art pipeline) — texel-locked coordinates, hue-shifted stepped
  lighting ramps, depth+normal Sobel edge highlights, ground-coupled foliage.
- **Teardown & Tiny Glade** — decoupled lighting/albedo (demodulation so shading can be
  filtered without blurring textures), low-res proxy rays/sub-native lighting grids, SDF/data
  representations where triangles fall short.
- **Lay of the Land** (Tooley1998) — GPU compute-accelerated chunk generation and meshing
  for high-density micro-scale terrain.
- **Noita** — structured pixel materiality (strata, damp rims, soot, organic state) rather
  than uniform random brightness noise.
- **WebGPU baseline browser limits** — `maxStorageBufferBindingSize` (128 MB guaranteed min),
  `maxComputeWorkgroupStorageSize` (16 KB min), `maxComputeInvocationsPerWorkgroup`
  (256 min), `maxTextureDimension2D` (8192 min).

## Key lessons and trade-offs

### 1. CDLOD beats classic Geometry Clipmaps for a multi-camera strategy game
| Criterion | Geometry Clipmaps | CDLOD (Quadtree + Static Grid) |
|---|---|---|
| Multiple cameras (shadows, reflections, minimap) | Rigidly locked to one viewer camera | Works natively with any camera or cascade |
| T-junctions & seams | Requires stitching rings / L-strips | Vertex shader morphs odd vertices to even neighbours — zero stitching |
| Frustum culling | Coarse, wastes triangles behind camera | Tight per-node AABB quadtree culling |
| CPU/VB churn | Rolling toroidal ring bookkeeping | One static grid mesh instanced per visible node |

**Wisdom:** Use **CDLOD** for geometry, paired with **toroidal/LRU GPU tile caching** for
synthesized terrain data — taking the best of both papers.

### 2. Precision & scale discipline (KSA / BRUTAL)
- Store world truth in **canonical coordinates** (`f64` or integer metres on CPU).
- Subtract a **snapped camera-relative floating origin** every frame so the GPU only ever
  sees small local `f32` values — eliminating jitter, shadow crawl, and shimmering noise at
  every zoom from 0.1 m to continental scale.
- Never let a single hard-coded "detail chunk" sit inside a separate coarse representation:
  **every** location on the map must stream through the exact same tile/LOD hierarchy.

### 3. One source of truth for terrain, water, and rivers (SDF carving)
- Separate heightfields, B-spline overlays, single detail chunks, and floating river ribbons
  inevitably drift apart and breed edge-case hacks.
- Represent rivers, coasts, and future canals as **segment/polyline SDFs** evaluated in a
  **WGSL compute pass** when a terrain tile is synthesized (or dirtied by an edit):
  - `bed_height`, `water_surface`, and `signed_bank_dist` live together in one cached tile
    texture.
  - Terrain vertices, trees, water depth/foam, and shoreline AO all sample that **exact
    same texture** — zero floating ribbons, zero per-vertex 10-octave noise loops.
  - Smooth-minimum (`smin`) blends river confluences naturally.

### 4. High-fidelity-yet-pixelated illusion (Shadowglass / t3ssel8r / Noita)
- **Single quantization step:** hue-shifted ramps (cool violet-blue shadows, warm cream
  highlights) belong in **one** lighting pass. Stacking texture quantization + terrain
  quantization + band lighting + post-process palette loops produces noisy confetti and
  wastes ALU.
- **Structured materiality over noise:** variation encodes meaning (rock strata along
  elevation, damp dark rims beside water, tuft clusters, moss on shaded faces).
- **World-anchored stability:** every pattern, grain, and foam threshold uses canonical
  integer world cell coordinates adjusted by floating origin — nothing crawls while panning.
- **Selective edge highlights:** depth+normal edge pass adds crisp 1-px highlights on
  convex sunlit ridges/roofs and cool-tinted silhouettes only on real depth breaks.
- **Decoupled lighting & albedo (Teardown / Tiny Glade):** keep albedo, normal, and depth
  clean in the G-buffer so AO, sun shadows, and local point lights compute separately and
  cheaply.

### 5. GPU & WebGPU optimization checklist
- **Cache computed terrain tiles** (`@workgroup_size(16, 16, 1)`); recompute *only* tiles
  entering view or dirtied by an edit (cleared forest, carved canal, flood).
- **Use 4-tap or 1-tap shadows** for banded pixel art — 16-tap PCF burns 4× bandwidth for a
  gradient the cel bands throw away.
- **Avoid giant monolithic storage buffers** so worlds stay inside WebGPU's 128 MB minimum
  storage-buffer limit on laptops/mobile.
- **Keep workgroup shared memory small** (≤ 16 KB guaranteed on WebGPU).
- **Scale instance/scatter density in the tile, not with CPU rebuilds:** trees and shrubs
  read the cached height/forest/river-SDF tile directly in the vertex/compute shader and
  cull sub-pixel trunks/cards before rasterization.

## What this means for our rendering architecture

1. **Keep `wgpu` / WebGPU** — the API is right; the single-chunk `close/` architecture was not.
2. **Adopt a strict 3-layer split:**
   - **World Truth** (`worldgen` / `sim`): immutable macro field + sparse runtime edits.
   - **Tile Cache & CDLOD** (`render_world`): floating origin, compute-synthesized height/water/river-SDF LRU tiles, single static CDLOD grid mesh, deterministic GPU scatter.
   - **Art-Pixel Pipeline** (`render_passes`): tight cached shadow map → clean G-buffer → single hue-shifted lighting pass (with contact AO & local fire/window light) → depth-based water & aerial haze → selective edge-outline post.
3. **Model scale deliberately:** fix ground-cell size, vertical relief curve, river-width curve, and tree scale in one self-contained config struct rather than burying magic `exaggeration()` factors across shaders.
