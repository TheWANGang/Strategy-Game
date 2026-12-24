# ADR 0028: World representation and rendering

Status: **Accepted**

Builds on [ADR 0024](0024-rendering-generated-worlds.md) (rendering generated worlds),
[ADR 0026](../game-design/0026-scale-time-and-units.md) (scale) and
[ADR 0027](../game-design/0027-tiers-of-play-and-timescales.md) (tiers of play).

## Context

At the scale of ADR 0026, a map cell is 100 m. That is right for the rules, but far too
coarse to look real: a house, a path or a door is a small fraction of one cell. We want a
world that feels lifelike and alive: pixel materials in a calm, natural style (more
"wild and chill" than gritty), settlements that grow out of the land, people who look
like people, smoke from chimneys, and water that floods.

Rendering, the world's representation and settlement generation can't be designed
separately: what can be drawn depends on what the world holds.

## Decision

### 1. The art pixel

- Everything on screen is drawn in **art pixels** of one size at a time, a few screen
  pixels across (3 by default, 2 to 5 as a setting).
- Zoom is a ladder of **fixed levels**: at the closest an art pixel is **0.1 m**, and each
  level out is √2 bigger, up to whole-continent views. Between levels the view eases
  smoothly. At 0.25 m a door is about 4 × 8 pixels, a person about 10, a cottage about 30
  across: about OpenTTD's level of detail, with a little more.
- Terrain, buildings, people, smoke and water all share the size, so pixel sizes never
  mix. Small moving things (people, smoke) are snapped to whole art pixels.
- The camera turns in **45° steps**, eased.
- The picture is rendered at art-pixel resolution and scaled up with a sharp-bilinear
  filter: crisp pixels, without uneven pixel widths. The camera is **not** snapped to the
  pixel grid, so movement is smooth. Surfaces are sampled at fixed places in the world,
  so their pixels don't crawl as the camera moves.

### 2. The world in layers

| Layer | Resolution | Holds | Decided by |
|-------|------------|-------|------------|
| Sim grid | 100 m | parcels, fertility, forest, water, units, settlements as things | `sim`, the same on every machine |
| World field | continuous, everywhere | ground height and cover between and within cells | computed from the sim grid on the fly |
| Detail field | about 1 m, in chunks | ground height and materials, rivers, plants and stones, building plots | generated from the sim grid, the seed and recorded changes, the same on every machine |
| Living fields | 1 to 25 m | wind, wetness, snow, wear, soot, water depth | presentation, steered by the sim |
| Art pixels | 0.25 m | the colour you see | the shader |

- The detail field is **generated when needed**, only around the camera, and is the same
  on every machine. Changes made by play (paths worn by walking, woods cleared, ground
  tilled or burnt) are recorded as **sparse edits** on top of it.
- The **world field** covers the whole map, so there is no edge to the detailed world:
  the 100 m grid's heights are smoothed (a cubic B-spline over 4 × 4 cells) and fine
  relief is added at every scale from about 1.6 km down to a few metres, stronger on
  rugged land and fading out near water. Its cover comes from the cell's material,
  forest and temperature, with organic edges between cells. The CPU and the shader
  compute it the same way, so trees and the camera stand on the ground that is drawn.
- Detail field chunks (640 m, 1 m texels) blend into the world field over a 40 m border.
- Finer detail than the field (grass clumps, pebbles, straw) is made by the shader at each
  art pixel's place in the world, so it costs no memory. Detail smaller than an art pixel
  fades out rather than flickering.
- **One renderer covers every zoom**, from a hamlet to the whole continent. The ground is
  a grid of tiles that follows the view, with vertices about two art pixels apart; trees
  are placed on a lattice fixed in the world, fewer and bigger as the view widens. The
  old stylised map renderer is kept only until its overlays (parcels, regions, rings,
  hover and click) move across, then removed.
- Rivers are carved into the detail field at a width set by how much water they carry,
  not drawn a cell wide.

### 3. Pixel materials that blend

- Each patch of ground holds up to two materials and how much of each.
- Where they meet, each art pixel still shows **one** material, chosen by a rule for that
  pair: grass spreads into soil as tufts, gravel scatters as single stones, snow fills
  hollows, mud spreads where it is wet. Edges are soft and natural, but every pixel is a
  clean colour.
- Each material has its own palette. Light, shade and wetness move a colour along the
  palette rather than darkening it.

### 4. Everything is shapes, drawn in art pixels

- There are **no hand-drawn sprite sheets**. Buildings and people are simple 3D
  shapes drawn into art pixels with the material palettes, outlines and highlights.
- **Trees** (amended 2026-12-20, replacing the baked impostors of 2026-12-19) are
  **shape fields traced once per art pixel**, neither meshes pixelated afterwards nor baked
  sprites. Each tree is a signed distance field (crown envelope, foliage clumps, conifer
  tiers, bole) standing on a world-fixed lattice; each tree draws one screen box and
  sphere-traces its own field inside it per art pixel, writing material, tone, normal and
  depth into the G-buffer, and the shadow map is traced from the same boxes (amended
  2026-12-20: per-object boxes replaced a fullscreen trace, about three times cheaper, so
  phones can run it). Detail is limited by the art pixel in the field itself: clumps and
  tiers fade as they shrink towards two pixels, boles draw back into the crown, a crown of a
  few pixels takes the light of the ground's slope, and once the lattice nears two pixels
  the trees hand over cell by cell to a canopy height field drawn by the ground, built from
  world-fixed crown-group octaves that each fade in at two to four pixels. One
  description serves every zoom, so nothing swaps, pops or changes size. Baked sprites
  snapped between a few sizes and shimmered while zooming, and read as pasted on.
  Which species stands where, how dense and how old comes from worldgen's land cover (ADR
  0023 §7), never from the renderer.
- **Buildings** are made from parts by rules: walls, roof (thatch, turf or shingle by
  climate and era), door, windows and chimney. They are fields too, traced the same way as
  the trees, one box each (2026-12-20): parts sink away as they near two pixels and painted details
  appear only where they span one.
- **People** are small jointed figures with generated movement: walking, carrying,
  working, sitting by a fire. Each looks different.
- So everything shares one style, turns with the camera, is lit by the sun and takes the
  weather.

### 5. A world that moves

- One **wind** field sways grass and trees, carries smoke, and moves clouds.
- **Cloud shadows** drift over the land.
- **Pixel particles:** chimney smoke, fire, dust, mist, leaves and snow, moved by the wind
  and given off according to the sim (cooking, people indoors, the season).
- **Ground that remembers:** paths wear in where people walk, ground darkens after rain,
  snow settles and melts, fields change with the seasons.
- **Light:** the ambient day and night (ADR 0026), window glow and firelight.

### 6. Water

- On screen, water is simulated in the active area around the camera as shallow water
  (the "virtual pipes" method), so floods, overflowing streams and runoff move like
  water.
- For the rules, the **sim decides** floods in a simpler way that is the same on every
  machine: which parcels flood, how deep, for how long. The detailed simulation plays
  out inside those limits, so it can't disagree between players.

### 7. Volumetric pixel art

The look is soft, layered and calm: volumes drawn in pixels, not flat textures.

- **Grass** is a field of low rounded clumps, found by marching each pixel's view ray
  through a height field anchored to the world, so clumps overlap, stand up and cast short
  shadows.
- **No screen-space noise or dithering.** Every variation in colour is anchored to the
  world.
- **Lighting** is deferred: a sun shadow map, soft ambient and contact shading, a warm
  low sun, haze and ground mist that scale with zoom.
- **Outlines** are drawn selectively, on silhouettes of buildings, trees and people,
  never on the ground.
- To avoid: low-poly faceting, block terrain, realistic single blades, PBR-style
  materials.

### 8. Settlements grow

- A settlement's layout is game state, grown as people build: paths first (to water,
  wood and fields), then plots along them, then buildings placed by slope, shelter, water
  and neighbours (after Emilien et al., *Procedural generation of villages on arbitrary
  terrains*, 2012).
- The detail field turns the layout into yards, worn ground and clutter, and the building
  rules make the houses.

## Consequences

- **worldgen:** gains a detail-field generator and a settlement layout generator, both
  repeatable from the seed.
- **sim:** settlements become things with a layout. Flood rules are needed. Play
  records sparse edits to the land.
- **presentation:** one renderer at art-pixel resolution for every zoom, with material
  shading, shapes, particles and water. The existing stylised renderer is retired once
  its overlays have moved.
- **Performance:** only the area around the camera is detailed; water and particles run
  only where something is happening.
- Floating-point results on screen can differ slightly between machines. That is
  acceptable because nothing on screen decides the game.

## Alternatives considered

- **Hand-drawn sprites.** The classic look, but every building, pose and angle needs
  drawing, and nothing could turn with the camera. Baked impostor sprites for trees
  (tried 2026-12-19) avoid hand-drawing but jump between baked sizes while zooming; see §4.
- **Smooth, high-resolution 3D.** Loses the pixel character and needs far more art.
- **Noita's full pixel physics everywhere.** Beautiful, but too costly at this world size
  and impossible to keep the same between players. Floods and smoke get the same feel
  more cheaply.
- **Pixels locked to the screen and a snapped camera.** Crisp, but movement jumps.

## Open questions

1. How fine the detail field needs to be (1 m or 0.5 m) and how big its chunks are.
2. How detail chunks are streamed around the camera as it moves, so every settlement and
   not only the first gets its detail.
3. Rivers outside detail chunks: carved into the world field (for example from a distance
   field at about 50 m), rather than drawn as whole cells.
4. The palette of each material, and how many materials there are.
5. How much of the settlement layout the player shapes, and how much grows by itself.
