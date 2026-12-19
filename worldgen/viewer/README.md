# World viewer

Interactive 2.5D isometric viewer for evaluating generated worlds, per
[ADR 0013](../../docs/adr/presentation/0013-rendering-generated-worlds.md). It generates
worlds in the browser (WebAssembly) and renders them with `wgpu` on **WebGPU**.

Its own Cargo workspace, like `worldgen`, so the root workspace and CI are untouched.

## Try it

Published to GitHub Pages from the `explore/worldgen` branch by
[`viewer-pages.yml`](../../.github/workflows/viewer-pages.yml). Needs a WebGPU browser:
recent Chrome or Edge, Firefox 141+ on Windows, or Safari 26.

Link to a world with `?preset=frontier&seed=7&size=0` (`size`: 0 = 512×512, 1 = 768×768,
2 = 1024×1024).

## Controls

- Drag: pan. Right-drag: rotate. Scroll: zoom (the camera tilts lower as you zoom in).
- Q / E: rotate 45°. WASD or arrows: pan. R: home view. O: overlay. Tab: panel.
- Hover a cell for its data (elevation, climate, flags, resources).
- Side panel: preset, seed, size; layer (composite or diagnostic views); relief, terraces,
  grain, sun; strategic overlay (routes, places, starts, shown faintly through terrain).

## Run locally

```bash
cargo install trunk            # once
cd worldgen/viewer
trunk serve --release          # then open http://127.0.0.1:8080
```

Natively (same code, Vulkan/Metal/DirectX):

```bash
cargo run --release --manifest-path worldgen/viewer/Cargo.toml -- continents 42
```

Tests (shader validation, and reading a generated world through the format):

```bash
cargo test --release --manifest-path worldgen/viewer/Cargo.toml
```

## How it works

- `world.rs` reads `terrain.bin` and `world.json` exactly as
  [`FORMAT.md`](../FORMAT.md) describes. Even in-browser generation goes through the
  encoded format, so the format stays the contract.
- Two rendering engines, both independent of egui; switch under View → Engine.
- `stylized.rs` (default, the style test): the world as a smooth mesh, drawn at about
  330 pixels tall and scaled up in whole pixels.
  - `stylized.wgsl`: light falls into four bands whose colours shift hue: shadows go
    blue-violet, light goes warm. Small clumps of texture push light across band edges, so
    it reads as painted. Sun shadows come from a shadow map fitted around the view.
    - Trees are a trunk plus about 30 small camera-facing leaf cards. Each card is lit as
      part of one rounded crown and as a small clump of its own.
    - Rivers are ribbons along smoothed, slightly meandering courses.
    - Farmland is a patchwork of fields.
  - `stylized_post.wgsl`: soft outlines in a darker, cooler shade of the object's own
    colour (never black), highlights on ground creases, haze with distance, sky, a slight
    vignette.
  - When trees would be under about 7 pixels per cell, they turn into a canopy texture.
- `renderer.rs`: the earlier engine, which also draws diagnostic layers and the overlay.
  - `bake.wgsl` (compute, once per world): bakes a fine height field, several samples per
    cell, from the cells. Coastlines come from a continuous field with domain warping, so
    they don't follow the cell grid. It adds fine relief (ridged on steep ground), river
    channels along each cell's `flow_dir`, and tree crowns of varied, irregular shapes as part
    of the surface.
  - `march.wgsl` (every frame): traces each screen pixel through that field. There's no
    terrain geometry, so every pixel gets its own material texture, sun light, shadow and
    sky light. Water shows depth, the seabed, foam and glints. Haze and a little dithering
    finish it.
  - `post.wgsl`: subtle outlines from depth. `overlay.wgsl`: routes and places, drawn once
    faintly through terrain and once normally.
- `snapshot.rs`: renders one frame natively, without a window, for checking the look:
  `cargo run --release -- --snapshot out.ppm continents 42 45 8` (preset, seed, rotation,
  zoom; add `480 300 -1 0 traced` for the earlier engine). Uses any Vulkan device, including Mesa's software driver.
- `app.rs`: the egui tool UI. The renderer doesn't depend on egui.
