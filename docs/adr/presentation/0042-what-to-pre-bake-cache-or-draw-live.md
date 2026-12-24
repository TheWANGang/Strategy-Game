# ADR 0042: What to pre-bake, cache or draw live

Status: **Accepted**

Builds on [ADR 0028](0028-world-representation-and-rendering.md) (one description for every
zoom, no baked sprites) and [ADR 0029](0029-cdlod-floating-origin-renderer.md) (ground built and
kept around the camera). Discussed in
[issue 31](https://github.com/TheWANGang/Strategy-Game/issues/31).

## Context

The viewer works out nearly everything while it runs: the ground at each zoom, trees, houses,
shadows and light. It is not yet fast enough on a typical laptop, so the question came up which
of this could be made ahead of time: compiled shaders, levels of detail, or the ground itself.

What we know:

- Worlds come from a seed, so nothing about a particular world exists when the game is built.
- The browser accepts shaders only as WGSL source. In wgpu 30.0.2, saving compiled pipelines
  works only on Vulkan, not on Metal or DirectX 12.
- A normal world for six players is 32 km across. The ground's shape alone, at one point per
  metre and 32 bytes a point, would take about 33 GB, and the closest zoom is finer than that.
- Baked tree sprites were tried on 2026-12-19 and replaced the next day. They jumped between
  sizes while zooming, shimmered, and read as pasted on.
- The camera has no perspective, so at a fixed zoom and turn an object keeps its shape on screen
  while the view pans.

## Decision

Each result the renderer needs goes into one of three groups:

1. **Pre-bake** what is the same for every world and every view, and small enough to download:
   palettes, swatches and shader source.
2. **Build when needed and keep** what depends on the world, the zoom or the turn of the camera,
   but not on the clock: ground shape and material, ground light and the shadow map, the drawn
   picture of trees, houses and props, compiled pipelines, and starting villages and roads. Keep
   it in memory for the session, and redo only what is stale.
3. **Leave live** what changes by itself or follows each screen pixel: people, animals, birds,
   boats, smoke, fire, water, weather, borders and the final picture.

Four rules follow:

- **No baked levels of detail** for trees, buildings or props. Detail keeps coming from one
  description, as in ADR 0028. The saving comes from keeping what was drawn.
- **Keep a result only if working it out again costs more than holding it.** Every cache needs a
  key made of all that it depends on, and a limit on its memory.
- **No caches on disk or in browser storage for now.** They must be thrown away whenever the
  generator changes. Remove wasted work first.
- **Pipelines used in ordinary play are made at start-up**, so that nobody meets a pause in the
  middle of a game. Those for features that are off by default may be made when first switched on.

## Consequences

- The download stays about the size it is now.
- Effort goes into reuse between frames: while the view is still, while it pans, and across zoom
  steps.
- The first view of new ground still has to be worked out on the player's machine, so the work
  of a zoom step has to be spread over frames or prepared ahead.
- Every visit pays again for generating and laying out the world.
- Only `worldgen/viewer` is affected. No crate boundary changes.

We would look at this again if panning still misses its target once drawn objects are reused, if
timings on a real GPU show that compiling shaders is a large part of start-up, or if we decide to
ship fixed worlds.

## Alternatives considered

- **Baked sprites or meshes for distant trees and houses:** cheap to draw, but tried and dropped
  for how they looked, and they would be a second description to keep in step.
- **Baking a whole world's ground:** far too large, and settlements and play change it.
- **Shipping compiled shaders:** impossible in the browser, and different for every GPU and
  driver natively.
- **Saving generated worlds, villages and roads between visits:** possible, but it adds storage
  and rules for when a copy is out of date, to save a few seconds at load.
- **Working everything out live:** the simplest, but repeats the same costly work every frame.
