# ADR 0029: Multi-scale CDLOD, 2.5D volume substrate, view-ray art-pixel surfacer, and demodulated radiance

Status: **Proposed**

Builds on [ADR 0004](../sim/0004-deterministic-sim.md) (deterministic integer `sim`),
[ADR 0023](../architecture/0023-worldgen-and-sim-boundary.md) (`worldgen` boundary),
[ADR 0024](0024-rendering-generated-worlds.md) (rendering generated worlds),
[ADR 0026](../game-design/0026-scale-time-and-units.md) (scale), and
[ADR 0028](0028-world-representation-and-rendering.md) (art pixels, volumetric pixel style,
hue-shifted ramps). Informed by
[multi-scale rendering and place-making research](../../research/rendering-and-multiscale-worlds.md).

Refines and supersedes the **single detail-chunk terrain architecture** in ADR 0028
sections 2 and 6.

## Context

Prototyping both a continuous CDLOD heightfield renderer (`--cdlod`) and a literal stepped
column cube renderer (`--voxel`) on top of the same GPU river-SDF tile cache revealed the exact
architectural trade-off at the heart of a half-2D / half-3D pixel-art strategy game:

1. **Single-chunk `close/` doesn't scale:** hard-coding one fine detail chunk inside a coarse
   B-spline world creates seams, competing terrain/water truths, and redundant per-frame noise
   work.
2. **Smooth heightfields alone look polygonal up close:** even when downsampled to art-pixel
   resolution and filtered with sharp-bilinear upscaling, a featureless curved mesh betrays
   mathematical spline coastlines and blank planar slopes.
3. **Literal 3D voxel cubes break 2/2.5D serenity:** rasterizing discrete columns as 3D boxes
   exposes vertical stair walls across gentle beaches and meadows ("Lego contour rings"),
   fighting the painterly 2D tapestry presence of *Wild & Chill*, *Noita*, and our lookdev.
4. **Zoom-dependent scatter grids swim:** recomputing tree/prop spacing from current camera
   width causes forests to teleport across the ground during smooth zoom.
5. **Climatic moisture alone leaves blank plateaus:** upland plains with uniform rainfall read
   as monotonous flat sheets unless local drainage accumulation, concavity (soil depth), and
   aspect break them into real micro-habitats.

## Decision

### 1. Strict four-layer engine boundary

| Layer | Module / Crate | Precision & Rules | Owns | Does *not* know about |
|---|---|---|---|---|
| **1. Genesis** | `worldgen` | `f32`/`f64`, runs once at world creation | Uplift, fluvial erosion, hydrology, climate, initial forest & resources, compiled `SimWorld` + `TerrainSummary` | Shaders, cameras, frame rates, art pixels |
| **2. Law** | `crates/sim` | **Pure deterministic integers** (zero floats/IO) | Days/turns, units, Tobler walking reach, supply, forestry, settlement graphs, validated canal/road/bridge edits, flood rules | Meshes, textures, lighting, particle positions |
| **3. Representation** | `world_repr` (`cdlod` cache) | Canonical `f64` $\to$ snapped `f32` floating origin | `ScaleConfig`, CDLOD quadtree, cached GPU compute synthesis (`tile_tex`: bed, water, tapered river/ford SDF, TWI/regolith), world-fixed Töpfer scatter | Gameplay rules, turn resolution, UI |
| **4. Illusion** | `presentation` (WGSL passes) | Zoom-adaptive art-pixel grid + sRGB ramps | Orthographic view-ray micro-relief surfacer, demodulated G-buffer, shadow map, 2.5D Radiance Cascade GI & canopy sky occlusion, single hue-shifted ramp, selective object outlines, GPU sharp-bilinear present | Worldgen internals, simulation state mutations |

### 2. Canonical coordinates and snapped camera-relative floating origin

- World truth lives in **canonical `f64` metres** on CPU.
- Every frame subtracts `origin = snap(camera_target, 16 m)` before uploading GPU transforms and
  instances, eliminating `f32` jitter and shadow crawl across 50+ km worlds.
- World-anchored patterns, micro-relief clumps, and scatter hashes evaluate **canonical integer
  coordinates** reconstructed from `origin + local_pos`, so nothing crawls while panning.

### 3. `CDLOD -> 2.5D Volume Substrate -> Orthographic View-Ray Surfacer`

Instead of choosing between empty smooth triangles and blocky 3D cubes, we use volumes as an
**intermediate physical substrate** surfaced via short view-ray marching:

- **Macro-to-meso carrier (`50 km -> 2 m`):** Filip Strugar's **CDLOD** instances one static
  grid mesh across frustum-culled quadtree nodes with vertex-shader geomorphing — zero seams,
  zero vertex-buffer churn, native multi-camera shadow support, and full horizon silhouettes.
- **Unified GPU compute tile substrate (`tile_synth.wgsl`, `@workgroup_size(16, 16, 1)`):**
  Lazily synthesizes and caches `(bed_height_m, water_surface_m, signed_bank_dist_m,
  eco_twi_moisture)` in one `Rgba32Float` tile texture:
  - **Tapered rivers & natural gravel fords:** river polyline SDFs (`sdSegment` blended with
    polynomial `smin`) taper headwaters cleanly to hairline springs (`taper_p0`) and lift
    gentle straight reaches into shallow wading **cobble fords** (`depth < 0.9 m`) contrasting
    with deeper outer-bend pools.
  - **Physical place-making (Beven & Kirkby TWI + regolith concavity):** combines upslope
    drainage area $A$ and slope $\tan\beta$ into Topographic Wetness Index
    $\text{TWI} = \ln(A / (\tan\beta + \epsilon))$, paired with 5-tap Laplacian concavity
    $\nabla^2 h$ (deep alluvial/peaty soil in hollows vs. thin stony regolith and exposed crag
    ribs on convex plateau knolls) and solar insolation.
- **Close orthographic view-ray micro-relief surfacer (Policarpo relief march):**
  At playable close zooms, each art pixel marches a short 6-step orthographic view ray through a
  world-anchored 2.5D volumetric micro-heightfield (overlapping rounded grass clumps, sedge
  tussocks, ford & beach cobbles, exposed crag bedrock ribs, stratified cliff ledges). Every
  pixel resolves to **one discrete material identity** (spatial tuft/stone interleaving, never
  muddy RGB blending) — delivering rich 2.5D pixel depth without polygonal sheets or Lego rings.

### 4. World-fixed scatter with Töpfer's Radical Law

- Trees, boulders, reeds, shrubs, and settlement hearths anchor to **fixed canonical world
  lattices** with deterministic per-site priority rank $p \in [0, 1)$.
- As view scale `half_width_m` widens, symbol survival follows **Töpfer's Radical Law**
  ($p < \sqrt{M_{\text{ref}} / M_{\text{view}}}$), easing crown scale smoothly near the
  threshold. Every tree stays rooted to its exact world coordinate with zero zoom swimming and
  constant GPU instance budgets.

### 5. Demodulated lighting, 2.5D Radiance Cascades, and GPU sharp-bilinear present

1. **Demodulated G-buffer** at zoom-adaptive art-pixel resolution (`3×` close, `2×` valley,
   `1×` continent — cutting close fragment work by $9\times$): stores **unlit discrete material
   albedo + emissive weight** and **micro-relief normal + silhouette class**.
2. **Deferred lighting & 2-interval 2.5D Radiance Cascade (`cdlod_light.wgsl`):** evaluates
   crisp sun shadows, drifting cloud shadows, and a noise-free 2-interval radial horizon/GI
   gather (near interval for sharp contact AO & hearth spill; far interval for deep
   forest-canopy sky occlusion, cliff bounce, and golden settlement firelight — zero TAA).
   Quantizes **once** through Gooch-style hue-shifted material ramps (cool cobalt-indigo shade
   to warm cream light).
3. **Selective object-only post (`cdlod_post.wgsl`):** applies foreground-tinted silhouette
   outlines **only** to standing objects (`trees`, `boulders`, `reeds`, `structures`), never
   terrain contours, plus Imhof scale-coupled elevation mist and sky gradient.
4. **GPU sharp-bilinear present (`cdlod_present.wgsl`):** upscales the art-pixel frame to full
   viewport resolution directly on the GPU for both interactive `app.rs` and headless snapshots.

## Consequences

- **One seamless visual language from 200 m clearing to 50 km continent:** close views gain
  self-occluding volumetric pixel clumps, rocky crags, wading cobble fords, canopy sky
  occlusion, and warm hearth radiance; regional views generalize cleanly into a calm painted
  relief map with zero mode-switch pop or tree swimming.
- **Ready for gameplay mounting:** future sparse `sim` edits (canals, worn paths, cleared
  woods, vernacular cottages, bridges) write directly into the cached 2.5D tile substrate.
- **WebGPU budget respected:** stays well inside 128 MB storage limits, caches tiles and shadow
  maps across stationary frames, and runs all heavy lighting/GI at `1/9`th screen pixel count
  in close views.

## Amendment (2026-12-20): dabs, one renderer

Decided by Benjamin. The art-pixel frame and its sharp-bilinear present are replaced by dabs:
every art pixel is a crisp 3-pixel square that faces the camera but belongs to the world (a
world-fixed ground lattice point, or a grid anchored at each object), placed at screen-pixel
precision. The G-buffer carries each pixel's dab centre and the light pass decides shade,
shadow, outline and crag lip once per dab; everything renders at screen pixels. See the art
log (docs/art/README.md, step 21).

The CDLOD view-ray renderer is now the only renderer. The `--voxel` 2.5D substrate path
(`voxel.wgsl`) and the separate close renderer (`--close`, `src/close/`) are removed, so there
are no co-existing drawing paths. Region and parcel borders were drawn only by the close
renderer and are not drawn until they are rebuilt in the dab renderer.
