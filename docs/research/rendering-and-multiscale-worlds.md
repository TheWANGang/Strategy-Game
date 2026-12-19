# Multi-scale rendering, half-voxel volumetric pixel art, and physical place-making

Research synthesis covering the academic papers, cartographic laws, geomorphological models,
and game-engine architectures behind a seamless, high-fidelity-yet-pixelated 2.5D strategy
world spanning river-ford clearings (`200 m`) to whole continents (`50+ km`) on `wgpu` / WebGPU.

## Sources reviewed

### I. Multi-scale terrain, floating origin, and LODs
- **Filip Strugar (2009)**, *Continuous Distance-Dependent Level of Detail for Rendering
  Heightmaps (CDLOD)* — quadtree of one static grid mesh, vertex-shader geomorphing, native
  frustum culling and multi-camera support (main ortho view + sun shadow cascades), zero
  stitching strips or T-junctions.
- **Frank Losasso & Hugues Hoppe (SIGGRAPH 2004)**, *Geometry Clipmaps: Terrain Rendering
  Using Nested Regular Grids* (and Asirvatham & Hoppe, *GPU Gems 2*, Ch. 2, 2005) — nested
  concentric rings and **toroidal texture updates** so panning only synthesizes newly exposed
  L-strips.
- **Chris Thorne (2005)**, *Using a Floating Origin to Improve Fidelity and Performance of
  Large, Distributed Virtual Worlds*, and **Kitten Space Agency / BRUTAL framework**
  (RocketWerkz / Ahwoo, 2024–2025) — canonical `f64`/integer coordinates on CPU converted to
  power-of-two snapped camera-relative `f32` GPU frames, zero-allocation GPU-first streaming.
- **WebGPU baseline browser limits** — `maxStorageBufferBindingSize` (128 MB guaranteed min),
  `maxComputeWorkgroupStorageSize` (16 KB min), `maxComputeInvocationsPerWorkgroup` (256 min),
  `maxTextureDimension2D` (8192 min), manual fetch on `Rgba32Float` without optional
  float-filtering extensions.

### II. Half-voxel / half-2D-3D representation and volumetric art-pixel surfacing
- **Alex Evans (Media Molecule, SIGGRAPH 2015)**, *Learning from Failure: a Survey of
  Promising, Unconventional and Mostly Abandoned Renderers for 'Dreams PS4'* — demonstrates
  why polygonized voxel cubes look stiff and blocky ("Lego contour rings") while **volumetric /
  SDF substrates surfaced via rays or splats** produce soft, painterly organic forms from
  simple CSG primitives.
- **Fábio Policarpo, Manuel M. Oliveira & João L. D. Comba (I3D 2005)**, *Real-Time Relief
  Mapping on Arbitrary Polygonal Surfaces* — short per-pixel view-ray intersection against a
  2.5D micro-heightfield produces self-occluding overlapping silhouettes (rounded grass
  clumps, cobbles, thatch, cliff strata) at a fraction of 3D voxel geometry cost.
- **Tomasz Stachowiak & Anastasia Opara (Embark / *Tiny Glade*, 2023–2024)** and **Dennis
  Gustafsson (*Teardown* / Voxagon, 2020–2022)** — curve/SDF-driven procedural structures
  adapting automatically to terrain slope, plus **albedo demodulation** (decoupling clean
  discrete material colour from smoothly gathered irradiance).
- **Petri Purho, Olli Harjola & Arvi Teikari (*Noita*, GDC 2019)**, *Exploring the Tech and
  Design of Noita* — every pixel resolves to **one discrete material identity** with physical
  state (`wetness`, `wear`, `scorch`, `strata`), never bilinearly smeared RGB mixtures.
- **Project Shadowglass** (Dominick John / Starhelm Studios), **t3ssel8r**, and the
  **Sharp-Bilinear Filter** — orthographic world-locked texel evaluation paired with
  sharp-bilinear upscaling (solid square pixel centres, 1-screen-pixel edge blend) so smooth
  camera motion never shimmers or warps pixel widths.

### III. Stylized lighting and 2.5D global illumination
- **Alexander Sannikov (Grinding Gear Games / *Path of Exile 2*, 2021–2024)**, *Radiance
  Cascades: A Novel Approach to Calculating Global Illumination* — radial interval cascades
  yielding **completely noise-free, zero-TAA real-time 2D/2.5D GI and sky occlusion** (warm
  hearth/campfire spill, sunlit cliff bounce, deep forest-canopy shade) in sub-millisecond
  WebGPU passes.
- **Amy Gooch, Bruce Gooch, Peter Shirley & Elaine Cohen (SIGGRAPH 1998)**, *A
  Non-Photorealistic Lighting Model for Automatic Technical Illustration* — chromatic cool-to-warm
  temperature shifting (cobalt-indigo sky shadows to warm golden-cream sunlight) so shadowed
  landforms remain rich and readable rather than muddying toward black.
- **Iñigo Quilez (2008–2023)**, *Analytical SDF Ambient Occlusion and Polynomial Smooth
  Minimum (`smin`)* — 4-tap normal/height occlusion and seamless river-confluence blending.

### IV. Cartographic generalization, human scale, and physical place-making
- **Friedrich Töpfer & W. Pillewizer (The Cartographic Journal, 1966)**, *The Principles of
  Selection (Töpfer's Radical Law)*: $n_f = n_a \sqrt{M_a / M_f}$ — mathematical law governing
  how many discrete map symbols (trees, boulders, cottages) survive as scale widens, preventing
  both sub-pixel clutter and zoom swimming when evaluated against fixed world priority hashes.
- **Eduard Imhof (1965 / 1982)**, *Cartographic Relief Presentation*, and **Bernhard Jenny &
  Tom Patterson (2007–2021)** — coupling relief exaggeration, detail-normal attenuation, and
  elevation mist continuously to view scale.
- **Johann Heinrich von Thünen (1826)**, *The Isolated State*, **Eric Higgs & Claudio
  Vita-Finzi (1972)**, *Site Catchment Analysis*, and **Waldo Tobler (1993)**, *Tobler's Hiking
  Function* ($W = 6 e^{-3.5 |S + 0.05|}$) — walking-time isochrones warped by slope and river
  crossings explain both gameplay reach and visual settlement zoning (gardens $\to$ strip
  fields $\to$ coppice $\to$ wilderness).
- **Jean Braun & Sean D. Willett (Geomorphology, 2013)**, *FastScape implicit $O(N)$ stream-power
  erosion* ($\partial h / \partial t = U - K A^m S^n$), **Guillaume Cordonnier et al.
  (SIGGRAPH 2016, 2017)**, **Richard Barnes et al. (2014)**, *Priority-Flood*, and **Xing Mei
  et al. (PG 2007)**, *Virtual Pipes shallow water* — linear-time dendritic valleys, water
  gaps, guaranteed drainage, and local active flood/canal water.
- **Keith Beven & Michael J. Kirkby (1979)**, *Topographic Wetness Index*
  ($\text{TWI} = \ln(A / (\tan\beta + \epsilon))$), and **Milosz Makowski et al. (SIGGRAPH
  2019)**, *Synthetic Silviculture* — combining TWI, Laplacian concavity ($\nabla^2 h$,
  regolith/soil depth vs. bare convex crags), and solar insolation ($\vec{n} \cdot \vec{s}$)
  defeats "blank plateaus" using real eco-hydrology rather than arbitrary noise blotches.
- **Eric Galin et al. (Eurographics 2010)** (*Procedural Roads*), **Arnaud Emilien et al.
  (Eurographics 2012)** (*Villages on Arbitrary Terrains*), **Guillaume Chen et al. (SIGGRAPH
  2008)** (*Tensor Fields*), and **Pascal Müller et al. (SIGGRAPH 2006)** (*CGA Shape
  Grammars*) — anisotropic slope/ford-seeking paths, contour-aligned field parcels, and
  vernacular slope-adapted building kits.

---

## Key architectural lessons ("settling performance and desire")

### 1. Why half-voxel / half-2D-3D works: volumes belong in the *substrate*, not as 3D Lego cubes
Our prototype comparison (`cdlod10` smooth mesh vs. `voxel` stepped 3D columns) isolated both
failure modes:
- **Smooth triangles alone** read as empty polygonal sheets at close range.
- **Literal rasterized 3D cubes** expose vertical block walls on every gentle beach and meadow,
  turning a serene 2.5D pixel painting into a 3D Lego diorama.
- **The synthesis (`CDLOD -> 2.5D Volume Substrate -> Orthographic View-Ray Surfacer`):**
  Keep CDLOD as the crack-free macro-to-meso carrier ($50\text{ km} \to 2\text{ m}$) and treat
  the close field ($< 600\text{ m}$) as an **intermediate 2.5D physical volume/height-material
  grid** (for zero-boolean canal/road/plinth CSG, pool-and-riffle ford bathymetry, and local
  occlusion). Surface that substrate **per art pixel** via short **orthographic view-ray
  micro-relief marching** (overlapping grass clumps, sedge tussocks, cobbles, exposed crag
  ribs, cliff strata ledges) resolving to **one discrete material identity** per pixel.

### 2. Physical place-making defeats blank plateaus without noise confetti
- Packing **Topographic Wetness Index ($\text{TWI}$)** and **Laplacian regolith concavity
  ($\nabla^2 h$)** directly into tile synthesis partitions every flat plateau and valley into
  damp peaty swales, lush alluvial benches, dry heather rises, and bare stony crags.
- Tapering river headwaters from upstream topology (`taper_p0`) and lifting gentle straight
  reaches into **shallow gravel fords** turns uniform mathematical SDF tubes into living
  rivers with readable ancient crossing points.

### 3. World-fixed Töpfer generalization eliminates zoom swimming
- Recomputing scatter grid spacing continuously from camera zoom causes trees and boulders to
  swim across the world while zooming.
- Anchoring candidates to a **fixed canonical world lattice** with deterministic priority rank
  $p \in [0, 1)$ and culling/scaling by **Töpfer's Radical Law**
  ($p < \sqrt{M_{\text{ref}} / M_{\text{view}}}$) keeps every tree rooted to its exact square
  metre of earth while maintaining optimal cartographic density from `200 m` to `20 km`.

### 4. Demodulated deferred lighting + 2D/2.5D Radiance Cascades
- Never stack texture quantization, Bayer grids, and post palette loops.
- Write **unlit discrete material colour + emissive weight** and **micro-relief normals +
  silhouette class** into the art-pixel G-buffer; gather **crisp sun shadows + 2-interval
  2.5D Radiance Cascade GI & canopy sky occlusion** in a dedicated lighting pass; quantize
  **once** through Gooch-style hue-shifted ramps; apply **selective object-only outlines** and
  **GPU sharp-bilinear upscaling**.
