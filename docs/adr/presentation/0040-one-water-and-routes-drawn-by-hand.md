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

**The player draws the line, and the land gives way to it, within limits.** The line runs straight
from point to point, with rounded corners. It does not hunt for contours. What a canal needs is level
water, so between locks the land is dug down or banked up to meet it. How much depends on its size:

| Size   | Dug down at most | Banked up at most | One lock lifts | Bends aside at most |
| ------ | ---------------- | ----------------- | -------------- | ------------------- |
| Narrow | 5 m              | 5 m               | 4 m            | 140 m               |
| Broad  | 8 m              | 6.5 m             | 6.5 m          | 180 m               |
| Ship   | 22 m             | 10 m              | 17 m           | 240 m               |

- Digging, banking, locks, arches and bends all have a price, and the cheapest whole is taken. So a
  small hump is cut through, a long rise gets locks, and the line bends only round what would cost
  more to go through. Ship canals take no arches.
- Where nothing within the limits works, the line is red, with a mark at the place and the reason.
- **It shows why.** The line is pale where the land lies right, orange where it is dug down, blue where
  it is banked up, purple on arches and pink at locks. A view from the side shows land and water.
- **First the whole route is laid, then it is dug.** Laying touches nothing. It is dug on the player's
  word, all of it, from one end to the other, exactly as it was shown.
- The line answers the hand at once. It does not glide or trail behind.
- The land is judged on the drawn ground, a height every 16 m, without what was built on it. The
  world's own 100 m heights are too coarse to judge a few metres of digging.

**What is kept is the kind, the points, the finished line, the level at the start and each lock,**
in whole decimetres and centimetres. Every client then digs the same canal, and a later change to
the way-finding moves none already built.

## Consequences

- The simulation needs its own whole-number version of the field, for trade, fleets and blockades.
- Railways and roads can take the same tool, each with its own rules for the land.
- Drawing over a planned canal removes the planned one. Railways are not laid anew.
- Only canals send out boats. There is no traffic between harbours yet, and no steering clear:
  boats that share a water may pass through each other.
- A canal cannot yet join another canal.
- A small canal drawn close beside rapids can still end up on arches over the river's edge.
- On the web the field is read before the rivers' levels have settled to the drawn ground.
- The depth of digging, the banks and the locks are known before anything is dug, so a price can be
  put on them. There is none yet.
- The limits are first guesses, to be tuned by playing.
- The first line over new land waits for the ground to be read back. How long that takes has not been
  measured on a player's GPU.

## Alternatives considered

- **A list of links per kind of water** (river to canal, canal to sea). One more rule for each
  pair, and a drop in a river would have had no place in it.
- **Free splines.** The player would have to find the contours; most results would look wrong.
- **A line that follows the contours.** It was built and dropped: it wandered for reasons nobody could
  see, and ignored that builders move the land.
- **Digging up to each point as it is put down.** Built and dropped: the player could not look at the
  whole route before committing to it.
- **Digging the real canal as the pointer moves.** It was built and dropped: the whole canal and its
  locks jumped about with every move of the hand.
- **Keeping only the points.** Smaller, but any change to the way-finding would move old canals.
