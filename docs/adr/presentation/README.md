# Presentation decisions

How the game is drawn and controlled in the `native` and `web` apps. The mesh transport
works on both (`transport-native`, `transport-web`), so the game targets both.

## Records

- [0024: Rendering generated worlds](0024-rendering-generated-worlds.md)
- [0028: World representation and rendering](0028-world-representation-and-rendering.md)
- [0029: Multi-scale CDLOD, 2.5D volume substrate, view-ray art-pixel surfacer, and demodulated radiance](0029-cdlod-floating-origin-renderer.md)
- [0034: Railways as a drawn layer over the world](0034-railways-as-a-drawn-layer.md)

[ADR 0023](../architecture/0023-worldgen-and-sim-boundary.md) and ADR 0024 (both proposed)
propose a 2.5D isometric, *Noita*-style pixel view with rotation, rendered with `wgpu`
(WebGPU in the browser), with `egui` for tooling.

## Open questions

| Question | Also affects |
|----------|--------------|
| Whether `egui` suits the game's interface long-term, or only tooling (rendering is `wgpu`, see ADR 0024) | architecture |
| How to keep relief from hiding strategic elements (transparency) | game-design |
| Art style and how much art we can realistically produce | game-design |
