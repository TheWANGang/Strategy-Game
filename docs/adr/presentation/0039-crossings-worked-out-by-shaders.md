# ADR 0039: Crossings worked out by shaders from the lines alone

Status: Proposed

Builds on [ADR 0035](0035-railways-as-a-drawn-layer.md), [0037](0037-people-one-look-many-movers.md)
and [0038](0038-canals-as-a-drawn-layer.md).

## Context

Roads ran straight through canals and over railways. Every pair of layers could be taught of each
other, but pairs grow with the square of the layers, and each had a lookup of its own that every
dab of ground, tree and prop paid for. In time the game's state will hold what is built. It
should not have to hold, or be told of, how two things look where they meet.

## Decision

**State holds lines and movers, nothing else.** Railways, canals, rivers and roads as stretches, and where
the boats and trains are. A crossing is no one's state: it follows from the lines.

**One index for all that is built** (`works.rs`, `works_layout.wgsl`). A point is looked up once
(`works_find`) and every question about it is answered from that: the ground's shape, its paint,
whether a tree may stand. Open country costs one read. A new layer adds its stretches and a case
in one loop.

**Each layer states facts; one rule settles every meeting.** A compute pass (`crossings.wgsl`) runs
when a line changes and not before. For whatever a road meets, `facts` gives the level of its
rails or water, the land beside it, its width, the room needed over it, and whether masts need
more. `settle` looks at those and at what the road is for, never at which layer it is:

| What is met | Built for a lane | for a footpath | for cars |
| ----------- | ---------------- | -------------- | -------- |
| water, nothing tall on it (rivers) | arches | arch | arches |
| water with small boats | humped arch | swing bridge | swing bridge |
| water with barges' masts | timber drawbridge | swing bridge | swing bridge |
| water with ships | iron bascule | bascule | bascule |
| dry, level with the road | boards and gates | the same | the same |
| dry, in a cutting | arch over it | the same | the same |
| dry, on a high bank | arch through the bank | the same | the same |
| in a tunnel, on a viaduct or aqueduct | nothing: there is room | | |

A new kind of line adds a row of facts. Only a new kind of structure needs a new shape.

**Streams and canals go by level.** One lying more than 1.5 m under a canal's water passes below it
in a culvert; a higher one runs in through the bank, and out again on the far side if it goes on.
In the country the mouth is as the water made it, with planks for the towpath. In and about
villages, and by the larger locks, it is walled, with a sluice and a stone footbridge. Each side is
settled for itself. Rivers are in the index only near something built.

The road is graded up or down to it, and only stretches near a crossing are marked for the ground
to look at.

**Lines give each other room, and go by the land.** This is the viewer's own planning, until the
game plans. Every line is moved a little to the side of its planned way (`room.rs`), by one rule: off
what it runs beside, not off what it crosses, and along the slope to where the ground has the height
it would run at. The kinds differ only in numbers: how steep they care to run, how far out of their
way they go for it, how tight they bend.

| | Grade it seeks | How strictly |
|---|---|---|
| Railway | 1.8 % | fully; prefers valleys, turns only gently, shuns canals |
| Canal | 0.4 % | nearly so, but takes a steep place by locks; ship canals are cut straight |
| Road for cars | 3.5 % | nearly so |
| Lane | 7 % | half |
| Footpath | any | not at all |

Roads also keep out of fields and off river banks, except at their bridges.

**Nearness opens it.** Each frame a small pass picks the crossings in view and opens each by how
near a boat or a train on that line is. It draws them indirectly; nothing is read back.

## Consequences

- Building or removing a line needs no bookkeeping: the crossings are worked out anew.
- What the simulation must know, it has to decide itself: a train held at a bridge, what a crossing
  costs, whether one may be built. No answer comes back from the shaders.
- Until the game lays roads, `road_lead.rs` stands in: it leads them square across, clear of locks
  and stream mouths, and keeps one that strays over a railway or canal on its side. It gives the
  lock-keepers footpaths, and calls a road one for cars if two or more settlements on either side
  have no other way. It also makes the viewer's own
  walkers wait, by the distances the shader opens at. A test holds the two together.
- Two ways that meet at less than some 20 degrees get no crossing; the game's roads must avoid that.
- Any change to a line rebuilds the whole index. A game that builds all the time may want it in
  parts.
- Railways still plan their own bridges over rivers and canals; they do not go by `settle` yet.
- A road under a viaduct may run into a pier.
- The cost on a GPU has not been measured.

## Alternatives considered

- **Crossings planned on the CPU.** Tried first. It draws the same, but they become something to
  store, time and keep in step with the lines.
- **A rule for each pair of layers.** How this began. Every new layer would have needed one for
  each before it, and rivers, left out, ran straight through canals.
- **Every layer testing for every other in its own shader.** Costs a lookup per layer at each dab,
  and no shader could grade a road toward a bridge it has not reached.
