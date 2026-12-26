# sim

The implementation of the game rules. Everything else exists to feed commands into `sim`
and show its results.

What the rules are is decided in [game-design](../../docs/adr/game-design/README.md);
how they are implemented is decided in [sim](../../docs/adr/sim/README.md).

## Responsibilities

- Public state, each player's private state, and the random inputs the rules need.
- Checking whether a player's orders are legal.
- Resolving a turn from public state, private states, and committed orders.
- Producing what each player is allowed to see (their view).
- Canonical encodings of public and private slices, for commitments made elsewhere.
- Describing what happened when a turn resolves, so the presentation can animate it.

## Not responsible for

Networking, encoding for the wire, hashing, proofs, timing, persistence, or presentation.

## Rules

- Deterministic: the same state and command always give the same result, on every
  native platform. No floats, no clock, no hashed-collection iteration, no
  threads. Enforced by `#![deny(...)]` in `src/lib.rs` and `clippy.toml`.
- No IO, and no external crates unless added to the `external` allowlist in the root
  `Cargo.toml` (a boundary change). `serde` is there only to describe the state, so that others
  can save it; it is not an encoding for the wire or for commitments.
- A save of an older version can still be read: new state in `src/town` has a serde default, and
  what is kept by good, job or the like is written by name (`src/town/saved.rs`).
- Never panics on a command it has accepted as legal.

## Depends on

Nothing.

## Interface

Not defined yet. A proposed shape is in `src/ecs` (an entity-component table, see
[ADR 0031](../../docs/adr/sim/0031-entity-component-state.md)) with a first template of rules
in `src/realm`, which nothing depends on yet. `src/town` is the village demo of
[ADR 0032](../../docs/adr/game-design/0032-core-gameplay-loop.md): an experiment on the same
table, played in the game (`apps/game`) (`Town::found`, `apply`, `step`). What a player decides there
is an `Order` (`src/town/orders.rs`), which can be written down and sent: `County::live` carries out a day's orders
and lets the day pass, and copies that get the same orders stay the same. An order may come from anybody, so one that
makes no sense is refused and changes nothing. `src/ambition.rs` is how that
demo is won (`Ambitions::deal`, `keep`, `judge`): an experiment too, which departs from
[ADR 0021](../../docs/adr/game-design/0021-length-winning-and-staying-in.md). Waiting on [ADR 0004](../../docs/adr/sim/0004-deterministic-sim.md),
[ADR 0012](../../docs/adr/netv2/0012-public-private-state.md), the open questions in
[sim](../../docs/adr/sim/README.md), and the rules in
[game-design](../../docs/adr/game-design/README.md).

## Testing

Unit and property tests within the crate. Replaying a recorded game must reproduce
the same state, checked by hash.
