# Art direction (the look)

The engine measures, art decides.

- **Engine** (`src/cdlod/`): how anything reaches the screen. Dabs, CDLOD, lattices,
  culling, screen boxes, closed-form hits, shadows, the G-buffer, and measurements (sun
  and sky visibility, silhouette edges).
- **Art** (this folder): what things are and how they read, using only what the engine
  offers. Palette, swatches, materials, light-to-shade mapping, ground and water looks.
  `src/cdlod/shaders.rs` lists which art files each shader module takes.

Art work touches only this folder. If a look needs something the engine can't express,
stop and write it up as an engine request: an ADR (`docs/adr/presentation/`) plus a
GitHub issue. Don't change the engine to get one element's look.

The look bible (intent, references, rules such as "nothing pops" and the contrast budget)
sits across both and lives in [`docs/art/README.md`](../../../docs/art/README.md).

Still in the engine, waiting to move: trees (`tree_parts.wgsl`), houses
(`house_fields.wgsl`), props and smoke (`prop_fields.wgsl`), far canopy tone
(`canopy.wgsl`), region border styling (`cdlod_light.wgsl`).
