# ADR 0035: Railways as a drawn layer over the world

Status: Proposed

Builds on [ADR 0028](0028-world-representation-and-rendering.md) (art pixels) and
[ADR 0029](0029-cdlod-floating-origin-renderer.md) (the renderer).

## Context

Railways belong to the industrial age, so they come and go in play while the generated world
stays. They need level ground, bridges and tunnels where the land gives none, and trains that
move while the view stands still. The renderer had no way to reshape ground after generation,
nor to draw anything that moves and casts a shadow.

## Decision

**A layer of its own.** The stored world is never changed. Lines are planned by the viewer
from the world and its settlements (`railway.rs`), and are off by default. The checkbox stands
in for the game, which will own where lines run.

**Planned as a surveyor would.** A least-cost way between two settlements, eased into curves.
The drawn ground is read back along it every 4 m, closer than the narrowest stream is wide.
The level never climbs steeper than 2.8 %, balances cut and fill, and clears all water by 5 m.
What carries the line follows from that level: earthworks, a viaduct over water and where the
fill passes 7 m, a tunnel where the cut passes 13 m.

**One rule for earthworks.** `synth_at` asks the railway last: near a line the ground lies no
higher than a cutting's slope and no lower than a bank's (`rail_ground.wgsl`). Everything that
reads the ground (dabs, shadows, trees, props) follows.

**Solids traced per dab.** Track, structures and trains are signed distance fields, drawn like
the houses (`rail_fields.wgsl`); their look is in `art/railway.wgsl`.

**Trains are a function of time.** Position, speed and every puff of steam follow from the
clock, so a frame can be drawn again from its view dump. Where a bridge lifts for ships, the
timetable allows for it ([ADR 0037](0037-canals-as-a-drawn-layer.md)).

**Moving shadows.** The shadow map of what stands is kept; trains are drawn over a copy of it.
While a train is in view, the ground's light is worked out every frame.

## Consequences

- Railways can be laid or taken up without a new world. Laying them synthesises the ground on
  screen again.
- The copied shadow map and the relit ground are the start of a path for other moving things
  (carts, ships, armies).
- A still view with a train in it costs more than one without. This has not been measured on a
  GPU.
- Lines are not part of the simulation: they carry nothing and every client plans its own. When
  the game owns them, it hands the renderer the way and the level and the planning goes.
- Only the world viewer changes.

## Alternatives considered

- **Cut the lines into the world at generation.** Ground could then not change back, and an
  age that has no railways would show their earthworks.
- **Meshes and sprites for trains.** They would need their own pixel grid and light, and would
  not turn with the camera as the rest does.
- **Drape the track over the ground.** No earthworks to build, but track on slopes no train
  could climb, and rails under water at every ford.
