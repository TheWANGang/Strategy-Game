# Presentation decisions

How the game is drawn and controlled in the `native` and `web` apps. The mesh transport
works on both (`transport-native`, `transport-web`), so the game targets both.

## Records

- [0024: Rendering generated worlds](0024-rendering-generated-worlds.md)
- [0028: World representation and rendering](0028-world-representation-and-rendering.md)
- [0029: Multi-scale CDLOD, 2.5D volume substrate, view-ray art-pixel surfacer, and demodulated radiance](0029-cdlod-floating-origin-renderer.md)
- [0034: Soft fog boundaries and exposed high ground](0034-fog-of-war-and-high-ground.md)
- [0035: Railways as a drawn layer over the world](0035-railways-as-a-drawn-layer.md)
- [0036: Parcels are stored as a tree, by difference](../sim/0036-parcel-tree.md) (in sim; §5 is
  how buildings change form without popping)
- [0037: People: one look, moved by the places they are in](0037-people-one-look-many-movers.md)
- [0038: Canals as a drawn layer over the world](0038-canals-as-a-drawn-layer.md)
- [0039: Crossings worked out by shaders from the lines alone](0039-crossings-worked-out-by-shaders.md)
- [0040: One field for all water, and routes drawn by hand](0040-one-water-and-routes-drawn-by-hand.md)

[ADR 0023](../architecture/0023-worldgen-and-sim-boundary.md) and ADR 0024 (both proposed)
propose a 2.5D isometric, *Noita*-style pixel view with rotation, rendered with `wgpu`
(WebGPU in the browser), with `egui` for tooling.

## Open questions

| Question | Also affects |
|----------|--------------|
| Whether `egui` suits the game's interface long-term, or only tooling (rendering is `wgpu`, see ADR 0024) | architecture |
| How to fade fog without revealing hidden strategic information; how high-ground sight and exposure work (see [ADR 0034](0034-fog-of-war-and-high-ground.md)) | game-design, sim |
| Art style and how much art we can realistically produce | game-design |
