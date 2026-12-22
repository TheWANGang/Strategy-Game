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

**State holds lines and movers, nothing else.** Railways, canals and roads as stretches, and where
the boats and trains are. A crossing is no one's state: it follows from the lines.

**One index for all that is built** (`works.rs`, `works_layout.wgsl`). A point is looked up once
(`works_find`) and every question about it is answered from that: the ground's shape, its paint,
whether a tree may stand. Open country costs one read. A new layer adds its stretches and a case
in one loop.

**A compute pass finds the crossings** (`crossings.wgsl`), when a line changes and not before. It
settles what stands there by one table and writes it into the same index:

| Road meets | Built |
| ---------- | ----- |
| narrow canal | humped arch |
| barge canal | timber drawbridge |
| ship canal | iron bascule between pier houses |
| railway near the ground | boards and gates |
| railway in a cutting | arch over it |
| railway on a high bank | arch through the bank |
| viaduct, tunnel, aqueduct | nothing: there is room |

The road is graded up or down to it, and only stretches near a crossing are marked for the ground
to look at.

**Nearness opens it.** Each frame a small pass picks the crossings in view and opens each by how
near a boat or a train on that line is. It draws them indirectly; nothing is read back.

## Consequences

- Building or removing a line needs no bookkeeping: the crossings are worked out anew.
- What the simulation must know, it has to decide itself: a train held at a bridge, what a crossing
  costs, whether one may be built. No answer comes back from the shaders.
- Until the game lays roads, `road_lead.rs` stands in: it leads them square across and clear of
  locks, and keeps one that strays over a railway on its side. It also makes the viewer's own
  walkers wait, by the distances the shader opens at. A test holds the two together.
- Two ways that meet at less than some 20 degrees get no crossing; the game's roads must avoid that.
- Any change to a line rebuilds the whole index. A game that builds all the time may want it in
  parts.
- A road under a viaduct may run into a pier.
- The cost on a GPU has not been measured.

## Alternatives considered

- **Crossings planned on the CPU.** Tried first. It draws the same, but they become something to
  store, time and keep in step with the lines.
- **Every layer testing for every other in its own shader.** Costs a lookup per layer at each dab,
  and no shader could grade a road toward a bridge it has not reached.
