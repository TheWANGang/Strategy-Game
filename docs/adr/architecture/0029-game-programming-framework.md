# ADR 0029: A game programming framework: rules, session, and presentation

Status: **Proposed**

Builds on [ADR 0004](../sim/0004-deterministic-sim.md) (deterministic, pure `sim`),
[ADR 0007](../game-design/0007-design-pillars.md) (design pillars, simultaneous turns),
[ADR 0012](../netv2/0012-public-private-state.md) (public and private state),
[ADR 0013](../netv2/0013-hidden-state-proofs-mpc.md) (hidden-state proofs and MPC),
[ADR 0018](../netv2/0018-zk-proofs.md) (zero-knowledge proofs),
[ADR 0022](../game-design/0022-logistics-model.md) (logistics),
[ADR 0023](0023-worldgen-and-sim-boundary.md) (worldgen and the simulation boundary),
[ADR 0024](../presentation/0024-rendering-generated-worlds.md) (rendering generated worlds),
[ADR 0027](../game-design/0027-tiers-of-play-and-timescales.md) (tiers of play), and
[ADR 0028](../presentation/0028-world-representation-and-rendering.md) (world representation).

## Context

This is a turn-based strategy game about nations, logistics, and generated worlds
([ADR 0007](../game-design/0007-design-pillars.md), [ADR 0022](../game-design/0022-logistics-model.md),
[ADR 0027](../game-design/0027-tiers-of-play-and-timescales.md)). The rules live in `sim`,
and everything else exists to feed it orders and show its results.

Networking v2 intends to work like this: peers submit **sealed order sets** for a turn;
`sim` resolves the turn from **public state + each player's private state + the committed
orders**, deterministically; each player receives a **filtered view**; `sim` exposes
**canonical encodings** for commitments made elsewhere; `sim` emits **events** describing
what happened so presentation can animate it; and a **state hash** detects divergence.
The networking v2 records are not all committed yet, so the sim's contract is what the
framework work defines now.

Meanwhile the forces that already constrain the design are:

- **Purity and determinism** ([ADR 0004](../sim/0004-deterministic-sim.md)): no IO, clock,
  threads, floats, or iteration over hashed collections; no external crates unless
  allowlisted (`external = []` today).
- **Simultaneous orders** ([ADR 0007](../game-design/0007-design-pillars.md), pillar 7):
  everything that happens "at the same time" still needs a deterministic total order.
- **Hidden information** ([ADR 0007](../game-design/0007-design-pillars.md), pillar 6;
  [ADR 0012](../netv2/0012-public-private-state.md), [ADR 0013](../netv2/0013-hidden-state-proofs-mpc.md)):
  a seat must not learn what it may not see.
- **Proofs and MPC** ([ADR 0013](../netv2/0013-hidden-state-proofs-mpc.md),
  [ADR 0018](../netv2/0018-zk-proofs.md)): the same rules must eventually be expressible
  as a circuit or a secret-shared computation, which needs a schema known at compile time.
- **Presentation** ([ADR 0024](../presentation/0024-rendering-generated-worlds.md),
  [ADR 0028](../presentation/0028-world-representation-and-rendering.md)): a `wgpu`
  renderer that must be driven by game state and animate what changed.

Today `sim` has one placeholder mechanic (labelled regions over parcels), the app crates
are mostly empty, and there is no framework connecting them. We need that shape now,
because later work on the session and on presentation will build against it.

## Decision

### 1. Three planes

| Plane | Crate | Owns | Never does |
|-------|-------|------|------------|
| Rules | `sim` | State, commands, resolution phases, view projection, events, canonical encodings, seeded randomness, state hash | IO, networking, clock, rendering |
| Session | `client` | Turn phases, collecting and sealing order sets, submission, view and report delivery, reconnect and catch-up | Re-implement rules, draw anything |
| Presentation | `native`, `web` | Composition ECS, input mapping, art and sound | Invent gameplay facts, read hidden state |

- **Rules in `sim`** are pure and use closed types: enums and structs known to the
  compiler, no runtime registry. A game is a function of state and commands.
- **The session in `client`** is the runtime around one seat: it asks the player for
  orders, seals them, submits them, waits for the turn result, and delivers the new view
  and events to presentation. It owns the turn state machine, not the rules.
- **Presentation in the apps** is a composition layer that turns a `PlayerView` and a
  `TurnReport` into pixels and sound, and turns input into order drafts. It may not
  change state directly; input goes back through the session.

### 2. The mechanic authoring template: five sockets

Every mechanic contributes to all five sockets. A mechanic that changes state but skips
one of them is not finished.

| Socket | In `sim` | The mechanic author provides |
|--------|----------|------------------------------|
| State | `GameState` slices | Id-indexed integer stores (vectors indexed by id, `BTreeMap` by id), public and per-player private |
| Commands | command enums | Intent types whose shape encodes structural constraints, with state-level legality checks separated |
| Resolution | a phase of the turn pipeline | A deterministic step with total-order tie-breaks |
| View | `PlayerView` projection | What each seat may see, field by field |
| Events | `TurnReport` entries | Canonical, encodable facts about what changed |

- **State** is data only: integers, ids, and enums in `Vec`s and `BTreeMap`s keyed by id.
  A mechanic adds its own slice rather than a generic component. Private slices are per
  seat and never enter the public encoding.
- **Commands** are intent types. Their shape encodes what cannot be expressed: a region
  grow names an owned parcel and a neighbour index, so it cannot name a distant parcel.
  What depends on the state (ownership, control, the turn) is checked separately and
  returns an `ActionError`. An order set is checked sequentially, as if its earlier
  actions had already applied, so a legal set cannot fail halfway at resolve.
- **Resolution** is one deterministic step in a fixed turn pipeline. Every "simultaneous"
  conflict gets a total order: player id first, then entity id. Pipeline order is part of
  the rules and must be documented.
- **View** is an explicit per-seat projection. It is built by copying listed fields, never
  by cloning the state, so a field added to the state cannot silently leak. The static
  world is an input every seat already has and is not repeated.
- **Events** are canonical entries in the turn report. They carry facts (ids, amounts),
  not drawing instructions. Presentation animates them; if an event does not say it
  happened, presentation must not show it.

### 3. A closed static data model, not a dynamic plugin registry

`sim` is a statically known schema: command enums, state structs, and a fixed phase order
in code. There is no ECS, no plugin registry, and no rules loaded at runtime.

The reason is the whole contract around the rules:

- **Canonical encoding and hashing** need a known set of fields in a known order. A
  runtime registry has no stable schema to encode.
- **Proofs and MPC** ([ADR 0013](../netv2/0013-hidden-state-proofs-mpc.md),
  [ADR 0018](../netv2/0018-zk-proofs.md)) compile the rules to circuits. A circuit is a
  fixed program; it cannot dispatch to a plugin chosen at runtime.
- **Determinism** forbids iteration over hashed collections and any order that depends on
  registration or allocation. A fixed enum and a fixed phase list are the simplest way to
  keep every order explicit.
- **No external crates**: an ECS would have to be allowlisted in `Cargo.toml`, and none
  is.

The ECS authoring *feel* is still available without a generic component store:
**slices are components** (`owners: Vec<Option<RegionId>>`, `regions: BTreeMap<RegionId,
Region>`, and one slice per future mechanic) and **phases are systems** (each mechanic is
a step in the pipeline). Queries are iterations in id order. Adding a mechanic means
adding a slice, a command variant, a phase, a view field, and an event variant: the same
five edits as an ECS, with the schema kept closed.

### 4. The turn contract

Because the networking v2 records are not committed, this record fixes the sim side:

- `FIRST_TURN` is 0. The state carries the turn.
- An `OrderSet` is `{ player, turn, orders: Vec<Action> }`, one per seat per turn. Its
  canonical encoding is little-endian and hand-written.
- `check_orders(player, set)` validates the set sequentially and all-or-nothing.
- `resolve_turn(orders)` sorts sets by `PlayerId` with a stable sort, resolves each set
  whole against the state the earlier sets produced, records events in that order, lists
  refused sets in the report, and increments the turn at the end. It never panics.
- `encode_public` is the canonical public encoding; `state_hash` is a stable FNV-1a over
  it, for desync checks and replay agreement. It is not a cryptographic commitment.
- `view(player)` is the seat's projection; it is canonically encoded and hashable too.

### 5. Presentation composition: `bevy_ecs` standalone, not full Bevy

The native presentation app composes its world with **`bevy_ecs` used standalone**, as a
library, with the existing `wgpu` renderer ([ADR 0024](../presentation/0024-rendering-generated-worlds.md),
[ADR 0028](../presentation/0028-world-representation-and-rendering.md)) driven by ECS
systems. Entities are the things on screen (map features, units, labels, animation
instances, sound emitters); systems do input mapping, view diffing, animation, and render
extraction.

[ADR 0024](../presentation/0024-rendering-generated-worlds.md) rejected **full Bevy** for
the standalone world viewer, and this decision does not reverse it: the viewer stays as
it is. Using `bevy_ecs` alone keeps the composition benefits without the engine costs
(large WebAssembly downloads and slow builds), and keeps the same `wgpu` stack the
renderer already uses.

Upgrade paths are deliberately cheap:

- **Standalone `bevy_ecs` → full Bevy** if the game wants Bevy's asset, audio, scene, or
  UI ecosystem later. The ECS code moves with minimal changes.
- **Standalone `bevy_ecs` → a hand-rolled ECS** if the schedule or query model fights the
  renderer. Keeping systems small and data-oriented makes both directions affordable.

### 6. The art and sound contract

Presentation reads only semantic ids, never gameplay internals. An **`ArtManifest`** maps
those ids to assets:

| Semantic id | Example assets |
|-------------|----------------|
| material | terrain palette and pixels |
| place kind | sprite or shape set |
| route kind | line style and markers |
| era | palette, architecture set |
| event kind + magnitude | animation and sound |

`sim` events are the only channel between rules and presentation. Presentation never
invents gameplay facts: if a region grew, a `RegionGrew` event says which region, from
which parcel, to which parcel, and for which player. The manifest may supply several
visual choices for the same id, but it cannot add a fact the event does not carry. A
missing manifest entry falls back to a placeholder and is reported, not guessed.

## Consequences

- **`sim`:** the framework contracts (`OrderSet`, turn resolution, `TurnReport`, `Event`,
  `PlayerView`, seeded `Rng`, `encode_public`, `state_hash`) are implemented with the
  region mechanic as the first customer. The crate's contract is in
  [`crates/sim/README.md`](../../../crates/sim/README.md).
- **`client`:** gains a turn/session state machine around these contracts; it does not
  own rules.
- **`native` and `web`:** presentation is composed with an ECS. Adding `bevy_ecs` to
  `apps/native` is a later change to that app's manifest, not part of this record's
  implementation.
- **Easier:** networking v2 can be written against a concrete sim contract; proofs can
  target a fixed schema; replays and desync checks share one encoding; presentation has
  one event stream and one manifest instead of reaching into state.
- **Harder:** every mechanic now has to fill five sockets and keep encodings stable.
  Canonical encodings are forever once peers commit to them, so they need versioning and
  golden tests. The static schema means more boilerplate (enum variants, match arms) than
  a dynamic registry, in exchange for hashability and provability.
- **Risk:** a closed schema can grow into a large central enum and a large `GameState`.
  The slices-as-components discipline is what keeps each mechanic's state and code
  separable.

## Alternatives considered

- **Full Bevy for the game presentation:** rejected. It brings its own renderer, window,
  asset, and audio stacks, duplicating the `wgpu` renderer, with large WebAssembly
  downloads and slow builds ([ADR 0024](../presentation/0024-rendering-generated-worlds.md)).
  The viewer already rejected it, and this record keeps that decision.
- **`hecs` for presentation:** lighter and simpler, but fewer tools (no schedule, fewer
  system parameter conveniences) and a smaller ecosystem to grow into. `bevy_ecs`
  standalone was chosen because it is the same model whether or not the project later
  adopts more of Bevy.
- **A hand-rolled mini-ECS:** full control and no dependency, but it reinvents queries,
  scheduling, and change detection, and becomes its own maintenance project before the
  game exists.
- **A dynamic ECS or plugin registry inside `sim`:** the tempting shortcut for authoring
  speed. Rejected because canonical encoding, state hashing, and circuit compilation all
  require a statically known schema, and because a dynamic registry brings an external
  crate and nondeterministic iteration order into the pure core.
- **Data-driven rules (RON, JSON, or a scripting language) in `sim`:** designers could
  tune without recompiling, but it needs a parser crate, a runtime schema, and a
  sandbox, and it makes proofs harder. Tuning data that is pure data (unit stats) can
  still be constants or tables in code.
- **One monolithic `GameState` with ad-hoc methods and no template:** fastest for the
  first mechanic, but hidden information leaks, events are an afterthought, and every
  new mechanic reinvents turn ordering and encoding.
- **A separate sim crate per mechanic:** isolates code, but splits the shared turn
  pipeline, order set, and state encoding, and multiplies boundary churn.

## Open questions

1. **Private state:** its exact fields and encoding, once
   [ADR 0012](../netv2/0012-public-private-state.md) and
   [ADR 0013](../netv2/0013-hidden-state-proofs-mpc.md) are committed. Milestone 1 has a
   `PrivateState` placeholder only.
2. **Turn pipeline:** a fixed global phase list, or a static per-mechanic ordering? How do
   phases from different mechanics interleave, and where do logistics graph passes sit
   relative to movement and combat?
3. **Encoding versioning:** how canonical encodings are versioned and domain-separated,
   and whether the proof circuits share the exact byte layout or a parallel spec.
4. **State hash strength:** is FNV-1a enough for desync checks, with a cryptographic hash
   used only for cross-peer commitments, or should `state_hash` itself be cryptographic?
5. **Order set shape:** one flat `Vec<Action>` forever, or per-mechanic sections with tags
   as the command set grows? How is a seat's control over several nations or entities
   represented?
6. **`ArtManifest`:** its schema, its owner (apps, an art pipeline, or worldgen for
   material and place ids), and how missing entries are surfaced.
7. **Web presentation:** does the browser app also use `bevy_ecs` standalone, or a
   lighter composition given the wasm weight budget?
