# ADR 0040: One field for all water, and routes drawn by hand

- **Status:** Proposed
- **Date:** 2026-12-22
- **Area:** world viewer

## Context

The viewer placed canals by itself. In the game players will build them, so a better planner is
only half of what is needed: what a player draws without much thought should come out looking like
the best of what the planner makes. That look is the goal, and the test of a drawing tool.

Canals also knew rivers, lakes and seas as separate things, and boats never left the canal they
were on. To a boat it is all one water.

## Decision

**One field over all water** (`waters.rs`). Rivers, lakes and seas are read into the same places,
each with its level and its room from bank to bank. Places a boat can pass between are linked, and
what is linked is one body.

- A sea or a lake is open to boats. So is a river at least 7 m from middle to bank that lies still.
- Steeper than 0.3 % is a drop, unless the whole run of it falls less than half a metre. A drop
  parts two bodies. A canal is what joins them.
- The field only reads the water. How rivers look, their boulders and white water, stays with the
  ground shader. On slopes a boat takes, that shader leaves no stone large enough to stand out.
- Canals are planned and drawn on this field. Their boats sail out over it, to the next canal that
  opens into the same water, or out and back.
- **It looks like one water too.** The shade of water comes from its depth, so canals have a bed
  shaped like a river's: shallow at the edges, deep in the middle. Where a canal opens, its bed
  widens and runs into the other one, with no end wall and no line between them.
- No bank is ever built over a river. Canals keep 110 m away from a drop when they open into one.

**The player puts down a few points and the game finds the way between them.** It follows the land
as that kind of route must, and goes through every point. A poor way is allowed. One that cannot
be dug says why.

- While the player points, the way is only staked out: a dashed line that glides after the pointer.
- A point put down has the canal dug up to it, steadily outward, each lock built whole.
- What is dug stays, line and locks, when more points follow. The last bit before the newest point
  stays staked out until it is known which way the canal turns there.
- Moving a point, or taking one back, digs anew only from the first point that changed.

**What is kept is the kind, the points and the finished line, in whole decimetres,**
with the locks already built. Every client
then digs the same canal, and a later change to the way-finding moves none already built.

## Consequences

- The simulation needs its own whole-number version of the field, for trade, fleets and blockades.
- Railways and roads can take the same tool, each with its own rules for the land.
- Drawing over a planned canal removes the planned one. Railways are not laid anew.
- Only canals send out boats. There is no traffic between harbours yet, and no steering clear:
  boats that share a water may pass through each other.
- A canal cannot yet join another canal.
- A small canal drawn close beside rapids can still end up on arches over the river's edge.
- On the web the field is read before the rivers' levels have settled to the drawn ground.
- The locks of the stretch ahead are not shown before it is dug, so nor is its price.
- The time to dig while drawing has not been measured on a GPU.

## Alternatives considered

- **A list of links per kind of water** (river to canal, canal to sea). One more rule for each
  pair, and a drop in a river would have had no place in it.
- **Free splines.** The player would have to find the contours; most results would look wrong.
- **Digging the real canal as the pointer moves.** It was built and dropped: the whole canal and its
  locks jumped about with every move of the hand.
- **Keeping only the points.** Smaller, but any change to the way-finding would move old canals.
