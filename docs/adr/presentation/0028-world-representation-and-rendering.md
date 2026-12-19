# ADR 0028: World representation and rendering

Status: **Proposed**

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

- Everything on screen is drawn in **art pixels** of one size, fixed in the world.
- At the closest zoom an art pixel is **0.25 m**. A door is about 4 × 8 pixels, a person
  about 10, a cottage about 30 across: about OpenTTD's level of detail, with a little
  more.
- Zooming closer only makes the pixels bigger. Zooming out, an art pixel stays at least
  one screen pixel, and the world's detail is filtered down.
- Terrain, buildings, people, smoke and water all share the size, so pixel sizes never
  mix.
- The picture is rendered at art-pixel resolution and scaled up. The camera is **not**
  snapped to the pixel grid: the image is shifted by the camera's leftover fraction of a
  pixel, so movement is smooth. Surfaces are sampled at fixed places in the world, so
  their pixels don't crawl as the camera moves.

### 2. The world in layers

| Layer | Resolution | Holds | Decided by |
|-------|------------|-------|------------|
| Sim grid | 100 m | parcels, fertility, forest, water, units, settlements as things | `sim`, the same on every machine |
| Detail field | about 1 m, in chunks | ground height and materials, rivers, plants and stones, building plots | generated from the sim grid, the seed and recorded changes, the same on every machine |
| Living fields | 1 to 25 m | wind, wetness, snow, wear, soot, water depth | presentation, steered by the sim |
| Art pixels | 0.25 m | the colour you see | the shader |

- The detail field is **generated when needed**, only around the camera, and is the same
  on every machine. Changes made by play (paths worn by walking, woods cleared, ground
  tilled or burnt) are recorded as **sparse edits** on top of it.
- Finer detail than the field (grass blades, pebbles, straw) is made by the shader at each
  art pixel's place in the world, so it costs no memory.
- Far out, the existing stylised map renderer is the distant view.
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

- There are **no hand-drawn sprite sheets**. Buildings, people and trees are simple 3D
  shapes drawn into art pixels with the material palettes, outlines and highlights.
- **Buildings** are made from parts by rules: walls, roof (thatch, turf or shingle by
  climate and era), door, windows and chimney.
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

### 7. Settlements grow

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
- **presentation:** a close-view renderer at art-pixel resolution, with material
  shading, shapes, particles and water. The existing renderer becomes the distant view.
- **Performance:** only the area around the camera is detailed; water and particles run
  only where something is happening.
- Floating-point results on screen can differ slightly between machines. That is
  acceptable because nothing on screen decides the game.

## Alternatives considered

- **Hand-drawn sprites.** The classic look, but every building, pose and angle needs
  drawing, and nothing could turn with the camera.
- **Smooth, high-resolution 3D.** Loses the pixel character and needs far more art.
- **Noita's full pixel physics everywhere.** Beautiful, but too costly at this world size
  and impossible to keep the same between players. Floods and smoke get the same feel
  more cheaply.
- **Pixels locked to the screen and a snapped camera.** Crisp, but movement jumps.

## Open questions

1. How fine the detail field needs to be (1 m or 0.5 m) and how big its chunks are.
2. How the close view hands over to the distant view while zooming.
3. The palette of each material, and how many materials there are.
4. How much of the settlement layout the player shapes, and how much grows by itself.
