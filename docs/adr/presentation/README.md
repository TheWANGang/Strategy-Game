# Presentation decisions

How the game is drawn and controlled in the `native` app. Browser presentation is
out of scope while [ADR 0008](../netv2/0008-native-only.md) stands.

## Records

None yet. [ADR 0012](../architecture/0012-worldgen-and-sim-boundary.md) (proposed)
proposes a 2D painted pixel map (*Noita*-style) with local visual effects and semantic zoom.

## Open questions

| Question | Also affects |
|----------|--------------|
| Technology: a game engine (for example Bevy), a lightweight library (for example macroquad), or a web UI framework | architecture (how much is shared between web and native) |
| Art style and how much art we can realistically produce | game-design |
