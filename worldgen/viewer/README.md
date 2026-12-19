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

- Drag: pan. Right-drag: rotate (the tilt is fixed at 45°). Scroll: zoom.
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
- `renderer.rs` + `terrain.wgsl`: per-cell data is uploaded once to a storage buffer. The
  vertex shader builds every cell's column (a top and the two walls facing the camera), so
  there are no vertex buffers and almost no CPU work per frame. It renders to a
  low-resolution target that is scaled up with crisp pixels.
- Rendered as fake sprites: 3D terrain drawn like pixel art. Zoom moves in whole-pixel
  steps and the scene snaps to the pixel grid; voxels are never larger than about a pixel;
  light comes in flat bands with ordered dithering; `post.wgsl` adds outlines from depth;
  trees are billboard sprites that always face the camera.
- `overlay.wgsl`: routes and places, drawn once faintly through terrain and once normally.
- `app.rs`: the egui tool UI. The renderer doesn't depend on egui.
