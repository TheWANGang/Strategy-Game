# ADR 0014: Deforestation and forestry

Status: **Proposed**

Builds on [ADR 0008](0008-generated-geography.md) (generated geography),
[ADR 0009](0009-ancient-to-modern.md) (technology changes the world) and
[ADR 0011](0011-logistics-model.md) (places produce from the land around them).

## Context

Worlds start with generated forests ([ADR 0012](../architecture/0012-worldgen-and-sim-boundary.md),
section 7). Historically, civilisations cleared forest for farms, fuel and building, and
only later learned to replant. Letting players reshape the land this way makes growth
visible and gives forests a cost when they're lost.

## Decision

- **Forests can be cleared.** Players clear forest near their places, for timber or to
  make room for farmland and building. Cleared land stays open.
- **Forests don't grow back by themselves.** Lost forest is gone until the player's
  civilisation unlocks **forestry**.
- **With forestry, forests can be replanted**, but only where trees can thrive:
  - near farmland;
  - on well-watered ground: close to rivers, and on flat land with high rainfall.

  Dry, high or cold ground that was cleared stays open.
- **The change is visible on the map.** Cleared and replanted land is drawn as such, and
  seen by rivals only where they can see it ([ADR 0007](0007-design-pillars.md), pillar 6).

## Consequences

- Forest cover becomes game state that changes during play. Generated vegetation is
  only the starting point; the game records what has been cleared or replanted.
- Timber is a resource that can run out locally, so where a place stands, and what it
  has already cleared, matters more over a long game.
- Forest's effects on movement, reach and concealment change as land is cleared.

## Open questions

1. What clearing costs (time, workers) and yields (timber, new farmland).
2. Which era unlocks forestry.
3. How long replanted forest takes to mature, and whether it yields less than old forest.
4. Exact water and rainfall thresholds for replanting, and how close "near farmland" is.
