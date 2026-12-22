# ADR 0031: Game state is one entity-component table

Status: **Proposed**

Builds on [ADR 0004](0004-deterministic-sim.md) (deterministic, pure `sim`) and
[ADR 0023](../architecture/0023-worldgen-and-sim-boundary.md) (worldgen outside `sim`).

## Context

The game is heading towards many kinds of thing in one continuous world: named villagers,
settlements, the officials who run them, roads, parcels of land, and rules that cascade
along allegiances (see the direction storybook in `docs/vision`). Implementing each feature
as its own subsystem with its own state would make every new idea a new module, a new save
format and a new thing to keep in step across machines.

Networking needs the opposite: one state, changed only by commands, that every peer can
reproduce exactly and check by hash.

## Decision

`sim` holds game state as an entity-component table:

- An **entity** is an id (`ecs::Entity`) handed out in order and never reused.
- A **component** is plain data. Each component type has one `ecs::Store`, ordered by entity
  id. A world is declared once with `define_world!`, listing its stores.
- A **system** is a plain function `fn(&mut World, &mut Vec<Event>)`. Systems run every tick
  in one explicit `ecs::Schedule`. The order is part of the rules.
- **Commands** are the only input. A tick applies the tick's commands in order, then runs the
  schedule. **Events** describe what happened, for presentation; they never change state.
- Everything follows ADR 0004: integers and `ecs::Permille` instead of floats, ordered
  collections only, randomness only from the seeded `ecs::Rng` held in the state, and a
  `state_hash` over every store for desync checks.
- Presentation reads the state and events and may interpolate, animate and smooth freely on
  the client. Nothing the camera does reaches the sim: what is simulated in detail (a
  settlement "in hand") is set by a command, so every peer agrees on it.

The store is hand-written rather than a third-party ECS. General-purpose engines are built
around parallel scheduling and archetype storage whose iteration order is not a promise they
make, and `sim` takes no external crates without review. A table of ordered maps (later dense
vectors) indexed by id is what ADR 0004 already describes.

`sim::realm` is a first template on top of the table: settlements, office holders whose
temperament follows from loyalty, scarcity and connection, reports that can differ from the
real stock, and rules that cascade along allegiances. It is a starting point to replace rule
by rule, not a design commitment.

## Consequences

- A new rule is a new component and a system, added to the world and the schedule.
- Saves, replays and desync checks cover everything in the table with no extra work beyond
  implementing `StateHash` for new components.
- `region` keeps working alongside; nothing depends on `ecs` or `realm` until a client
  chooses to.
- Iterating ordered maps is slower than a parallel archetype ECS. Hot stores can move to
  dense vectors behind the same interface if profiling asks for it.
- Systems cannot run in parallel. That is the price of a fixed order.

## Alternatives considered

- **A third-party ECS (for example `bevy_ecs`) run single-threaded:** a large dependency
  whose ordering and hashing guarantees we would have to audit and pin, for features we would
  switch off.
- **One subsystem per feature with its own state:** simpler for the first few features, but
  each needs its own save format, hash and command handling, and ideas cannot share data.
