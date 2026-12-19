# Presentation decisions

How the game is drawn and controlled in the `native` app. Browser presentation is
out of scope while [ADR 0008](../netv2/0008-native-only.md) stands.

## Records

- [0013: Rendering generated worlds](0013-rendering-generated-worlds.md)

[ADR 0012](../architecture/0012-worldgen-and-sim-boundary.md) and ADR 0013 (both proposed)
propose a 2.5D isometric, *Noita*-style pixel view with rotation, rendered with `wgpu`
(WebGPU in the browser), with `egui` for tooling.

## Open questions

| Question | Also affects |
|----------|--------------|
| Whether `egui` suits the game's interface long-term, or only tooling (rendering is `wgpu`, see ADR 0013) | architecture |
| How to keep relief from hiding strategic elements (transparency) | game-design |
| Art style and how much art we can realistically produce | game-design |
