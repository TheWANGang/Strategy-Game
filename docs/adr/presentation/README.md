# Presentation decisions

How the game is drawn and controlled, in the browser and natively, in the `web` and
`native` apps.

## Records

- [0013: Rendering generated worlds (guidance)](0013-rendering-generated-worlds.md)

[ADR 0012](../architecture/0012-worldgen-and-sim-boundary.md) (proposed) proposes a 2D
painted pixel map (*Noita*-style) with local visual effects and semantic zoom.

## Open questions

| Question | Also affects |
|----------|--------------|
| Technology: a game engine (for example Bevy), a lightweight library (for example macroquad), or a web UI framework | architecture (how much is shared between web and native) |
| Art style and how much art we can realistically produce | game-design |
